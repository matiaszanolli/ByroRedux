// Single source of truth for constants that live in both Rust and GLSL.
// This file is included (via include!) by both:
//   - crates/renderer/src/shader_constants.rs   (library)
//   - crates/renderer/build.rs                   (build script → generates shader_constants.glsl)
//
// When updating a value here, rebuild with `cargo build -p byroredux-renderer`
// to regenerate the GLSL header, then recompile the affected GLSL shaders.

// Depth-buffer convention (#3308). Derived from the engine's single
// authority, `ACTIVE_DEPTH_MAPPING`, so the GLSL side cannot disagree with
// the projection / clear / compare state the Rust side installs — a stale
// GLSL copy would make every shader's background test answer backwards.
//
// The SPIR-V is still precompiled and checked in, so flipping the mapping
// means `cargo build -p byroredux-renderer` (regenerates the header) then
// recompiling the shaders that include it.
pub const BYRO_REVERSED_Z: u32 =
    byroredux_core::ecs::components::camera::ACTIVE_DEPTH_MAPPING.is_reversed() as u32;
pub const BYRO_DEPTH_CLEAR: f32 =
    byroredux_core::ecs::components::camera::ACTIVE_DEPTH_MAPPING.clear_value();

// Rec. 709 luma weights for linear-sRGB (R, G, B), emitted as the
// `LUMA_REC709` vec3. #4347 — every shader that weights a colour into a
// luminance used to retype these three numbers; a test in shader_constants.rs
// pins this array to `byroredux_core::radiometry::LINEAR_SRGB_LUMA`.
pub const LUMA_REC709: [f32; 3] = [0.2126, 0.7152, 0.0722];

// #5154 — dark-adaptation chroma compress (presentation.frag +
// `tonemap.rs`'s mirror). `EXPOSURE_METER_NEUTRAL` is the Frostbite
// middle-grey constant the meter produces at EV100 = 0 (exposure = 1.2 *
// 2^-EV100); `exposure.rs`'s EXPOSURE_CONSTANT resolves to it. As the
// meter lifts above that point, presentation desaturates the tonemapper
// input by 2^(-ADAPTATION_SAT_FALLOFF * lift_stops): one stop of lift
// costs a quarter stop of chroma — about 0.88 chroma at the 2× envelope
// cap (#5158, ~0.74 stops); `exposure ev` compensation can lift further.
// Lift-only — a bright scene never gains saturation.
pub const EXPOSURE_METER_NEUTRAL: f32 = 1.2;
pub const ADAPTATION_SAT_FALLOFF: f32 = 0.25;

// #5482 — the IMGS/IMAD cinematic contrast (presentation.frag's
// `gradeContrast` + `tonemap.rs`'s `grade_contrast` mirror). The pivot is
// middle grey in EXPOSED units — the meter's own output scale — so contrast
// stretches around the metered key whatever the adaptation. Below
// `GRADE_CONTRAST_TOE` the linear stretch hands over to a power law that
// approaches black instead of crossing it: the decompiled vanilla ISHDR
// pass's `lerp(avg, color, contrast)` floors every shade under
// `pivot * (1 - 1/contrast)` to zero, and Skyrim Community Shaders'
// `ISHDR.hlsl` ("Contrast modified to fix crushed shadows") blends in
// `pivot * (color/pivot)^contrast` by `saturate(power / 0.1)`; the toe is
// that 0.1.
pub const GRADE_CONTRAST_PIVOT: f32 = 0.18;
pub const GRADE_CONTRAST_TOE: f32 = 0.1;

// #5254 — the EV100 meter calibration, Frostbite §5.6: `EV100 =
// log2(L * S / K)` with the reflected-light meter constant K = 12.5
// (ISO 2720) and sensor sensitivity S = 100 (ISO 100). `vulkan/exposure.rs`
// resolves its constants from here, and the metering shader reads the
// ratio as a `#define` — hand-typing `8.0` in the shader let a retune of
// K (ISO 2720 allows 12.5 to 14) move the Rust mirror functions and the
// #5158 envelope tests while the GPU meter stayed behind.
pub const LIGHT_METER_CALIBRATION_K: f32 = 12.5;
pub const SENSOR_SENSITIVITY_S: f32 = 100.0;
pub const EXPOSURE_METER_S_OVER_K: f32 = SENSOR_SENSITIVITY_S / LIGHT_METER_CALIBRATION_K;

// Single-workgroup reductions (#5620). `exposure_meter.comp` and
// `sky_irradiance.comp` each reduce inside ONE workgroup with a shared-memory
// tree, so the workgroup width is coupled to the `shared[]` array sizes, the
// per-invocation sample stride and the first reduction step (width / 2) —
// all derived from these constants, never retyped. The host dispatches
// exactly one group (meter) / `SKY_SH_COEFFICIENTS` groups (irradiance).
pub const EXPOSURE_METER_WORKGROUP: u32 = 64;
/// The meter samples a `EXPOSURE_METER_SAMPLE_GRID`² grid across the image.
pub const EXPOSURE_METER_SAMPLE_GRID: u32 = 64;
pub const SKY_IRRADIANCE_WORKGROUP: u32 = 64;
/// L2 spherical harmonics: 9 RGB coefficients, one workgroup each; the
/// `SkyIrradiance` SSBO is `SKY_SH_COEFFICIENTS` `vec4`s.
pub const SKY_SH_COEFFICIENTS: u32 = 9;

const _: () = {
    // A halving tree reduction needs a power-of-two width.
    assert!(EXPOSURE_METER_WORKGROUP.is_power_of_two());
    assert!(SKY_IRRADIANCE_WORKGROUP.is_power_of_two());
};

// Cluster grid
pub const CLUSTER_TILES_X: u32 = 16;
pub const CLUSTER_TILES_Y: u32 = 9;
pub const CLUSTER_SLICES_Z: u32 = 24;
pub const CLUSTER_NEAR: f32 = 0.1;
pub const CLUSTER_FAR_FLOOR: f32 = 10_000.0;
pub const CLUSTER_FAR_FALLBACK: f32 = 50_000.0;
// Raised from 32 → 128 after the LIGH `falloff_exponent` plumb-through
// (which extended the per-light visible range to `radius * 2.5`)
// exposed densely-lit FO4 interior cells overflowing the cap. The
// cluster cull's `atomicAdd` gives arbitrary slot ordering when the
// actual light count exceeds the cap, so adjacent clusters drop
// DIFFERENT subsets of lights — producing visible tile boundaries on
// floors / walls (Institute Bioscience cargo room was the canonical
// regression). Buffer grows from 3456 * 32 * 4 = 442 KB to 3456 * 128
// * 4 = 1.7 MB — trivial against the multi-GB VRAM budget.
//
// 128 proved insufficient once the R2 GPU telemetry was exercised on
// Starfield: Cydonia measured 305 overlaps in its densest cluster and dropped
// 3,729 light references across 52 clusters. 512 retains the complete measured
// set with 68% headroom. The flat index list grows to 3456 * 512 * 4 = 6.75 MB
// per frame-in-flight and the workgroup-local index array to 2 KB, both modest
// on the renderer's 6 GB minimum target.
pub const MAX_LIGHTS_PER_CLUSTER: u32 = 512;

// ReSTIR reservoir word packing. The low ten bits store a scene-light index;
// their all-ones value is reserved as the packed invalid sentinel, so the
// upload capacity is a COUNT of 1023 and valid uploaded indices are 0..=1022.
// The remaining bits hold the stable surface ID used by spatial reuse.
//
// Keep this complete contract here rather than duplicating masks and shift
// literals between scene-buffer sizing and triangle.frag (#2778).
pub const RESERVOIR_LIGHT_BITS: u32 = 10;
pub const RESERVOIR_LIGHT_MASK: u32 = (1u32 << RESERVOIR_LIGHT_BITS) - 1;
pub const RESERVOIR_SURFACE_MASK: u32 = u32::MAX >> RESERVOIR_LIGHT_BITS;
pub const MAX_LIGHTS: usize = RESERVOIR_LIGHT_MASK as usize;

const _: () = {
    assert!(MAX_LIGHTS == 1023);
    assert!(RESERVOIR_SURFACE_MASK == 0x003f_ffff);
};

// ReSTIR-DI direct-light EMA (the shadow-ratio estimator in `triangle.frag`,
// #5369 / #5617). The per-surface history length is stored in a
// packHalf2x16 half and the EMA weight is `max(1/histLen, alphaFloor)`:
//
// - parked and scene-static (history mode >= `HISTORY_MODE_SCENE_STATIC`):
//   a 1024-frame tail with a 0.002 floor — measured on the Cornell penumbra
//   at one shadow ray per pixel (`cornell_parked_penumbra_converges_at_one_shadow_ray`);
// - camera or scene motion: a 16-frame tail with a 0.1 floor;
// - history touched by a moving blocker: a 0.3 floor through its settle period.
pub const RESTIR_HISTORY_CAP_PARKED: f32 = 1024.0;
pub const RESTIR_HISTORY_CAP_MOVING: f32 = 16.0;
pub const RESTIR_ALPHA_FLOOR_PARKED: f32 = 0.002;
pub const RESTIR_ALPHA_FLOOR_MOVING: f32 = 0.1;
pub const RESTIR_ALPHA_FLOOR_MOVER_TAINTED: f32 = 0.3;
// ReSTIR surface/plane compatibility gates shared by temporal reuse, decal
// substrate reuse and spatial-neighbour rejection in `triangle.frag`.
pub const RESTIR_SURFACE_NORMAL_COS: f32 = 0.906;
pub const RESTIR_TEMPORAL_DEPTH_FLOOR: f32 = 2.0;
pub const RESTIR_SUBSTRATE_DEPTH_FLOOR: f32 = 8.0;
pub const RESTIR_DEPTH_REL_TOL: f32 = 0.005;
pub const RESTIR_VIEW_COS_FLOOR: f32 = 0.1;
// Per-pixel mover taint: a pixel whose selected shadow ray hit an instance
// that moved this build (`INSTANCE_FLAG_MOVED_THIS_FRAME`) keeps the moving
// tail, and keeps it for this many hit-free frames past the moving cap before
// rejoining the parked tail, so a shadow an occluder leaves behind keeps
// fading at the faster mover-tainted floor.
pub const RESTIR_MOVER_SETTLE_FRAMES: f32 = 32.0;
// #6250 — capacity of the moved-surface-ID set (scene set binding 25): the
// per-frame list of stable surface IDs flagged `INSTANCE_FLAG_MOVED_THIS_FRAME`
// that the mover taint matches last frame's recorded occluder against. The
// list is scanned per reprojection, so it is capped rather than unbounded;
// every instance over the cap simply taints via the hit arm (or the K-jitter
// re-roll) a few frames later instead of the prev-occluder arm.
pub const RESTIR_MAX_MOVED_SURFACES: u32 = 64;

// Direct-shadow spatial filter (`shadow_filter.comp`): an edge-aware 5x5
// B3 a-trous pass over the per-pixel ReSTIR shadow ratio, the spatial half
// the ratio EMA lacked (shadows had no spatial filter at all, so they boiled
// in motion). Edge stops: geometric normal (power), view-ray distance against
// the local slope (scale, in units of the expected slope step), and the ratio
// itself (sigma, in ratio units: a 0-to-1 hard edge weighs exp(-1/sigma)).
pub const SHADOW_FILTER_NORMAL_POWER: f32 = 32.0;
pub const SHADOW_FILTER_DEPTH_SLOPE_SCALE: f32 = 2.0;
pub const SHADOW_FILTER_RATIO_SIGMA: f32 = 0.25;
// The ratio images are f16, and the GPU's float-to-half conversion rounds toward
// zero (#7781): near 1.0 a half-float step is 2^-11 below and 2^-10 above, so a
// pixel the filter leaves alone stores up to one step under its f32 raw ratio,
// and the composite's own half-float write then turns a correction of a few
// 1e-5 into a whole step of the shaded value (about 6e-4 of a lit pixel's
// luminance). A difference of at most this many ratio units is storage noise,
// not a filter result; the correction soft-thresholds by it (2^-10).
pub const SHADOW_FILTER_RATIO_DEADBAND: f32 = 0.0009765625;
// The correction fades with the centre pixel's history length: full strength
// up to this many frames (the moving tail's cap), then 1/length, so a ratio
// the EMA has already converged (a parked 1024-frame tail) is not blurred.
pub const SHADOW_FILTER_CONFIDENT_HISTORY: f32 = 16.0;
// The reservoir stores view-ray distance as a half-float (about one unit of
// step at 1 000-2 000 units); the depth edge-stop tolerates this fraction of
// the distance as quantization, or it reads the steps as depth edges and
// bands flat floors.
pub const SHADOW_FILTER_DEPTH_REL_TOL: f32 = 0.004;
// Penumbra-aware reach (PAF-003 / PAF-005, docs/engine/penumbra-aware-shadow-filter.md).
// The smallest kernel radius in pixels, so a sharp edge is still denoised
// across its own pixel.
pub const SHADOW_FILTER_RADIUS_MIN: f32 = 1.0;
// Fraction of the geometric radius w / 2f the kernel uses. The design's full
// half-penumbra measured too wide against A4 on the narrow sun penumbra (14 px
// 10-90 %): the chain's blur sigma reached 5-9 px and bled into the bands just
// outside it (sun-rung lit band 1.1e-3 -> 3.7e-3, width error 0.010 -> 0.020;
// 0.5 still 1.05e-3 / 0.013). A quarter keeps every sun-rung A4 band inside
// its budget (PRD section 12, revision 22).
pub const SHADOW_FILTER_PENUMBRA_RADIUS_SCALE: f32 = 0.25;
// RLT-SHD-012 (docs/prd/reference-lighting.md): each shadow ray's transmission is
// weighted by the receiver's cosine at that emitter sample over its cosine at the
// centre. The weight applies only where the centre cosine exceeds the larger of
// MIN_CENTRE and twice the disk's angular reach (below that the horizon clips the
// disk and the ratio is undefined: weight 1), and is capped at MAX so a grazing
// pixel cannot speckle. Provisional: set by the gates (issue #6721).
pub const SHADOW_COS_WEIGHT_MIN_CENTRE: f32 = 0.1;
pub const SHADOW_COS_WEIGHT_MAX: f32 = 4.0;
// The blocker search window: (2 * HALF + 1)^2 taps at this stride in pixels.
pub const SHADOW_FILTER_SEARCH_HALF: u32 = 4;
pub const SHADOW_FILTER_SEARCH_STRIDE: u32 = 2;
// M-LIGHT RLT-IBL-003: the split-sum environment BRDF table's side (set 1,
// binding 26; `scripts/gen_env_brdf_lut.py`, `include/env_brdf_lut.glsl`).
pub const ENV_BRDF_LUT_SIZE: u32 = 32;

// `GpuCamera.dof_params.w`: the history mode `restir_history_mode` encodes
// and `triangle.frag` decodes with two thresholds only — "camera parked" is
// `> HISTORY_MODE_PARKED - 0.5`, "scene-static (deep history)" is
// `> HISTORY_MODE_SCENE_STATIC - 0.5`. Mode 3 (parked, light-rig geometry
// static under intensity flicker) rides above the deep threshold.
pub const HISTORY_MODE_MOVING: f32 = 0.0;
pub const HISTORY_MODE_PARKED: f32 = 1.0;
pub const HISTORY_MODE_SCENE_STATIC: f32 = 2.0;
pub const HISTORY_MODE_RIG_STATIC: f32 = 3.0;

const _: () = {
    // packHalf2x16 halves are integer-exact only up to 2048: a deeper cap
    // would stall `histLen + 1` and freeze the EMA weight.
    const HALF_INTEGER_EXACT_MAX: f32 = 2048.0;
    assert!(RESTIR_HISTORY_CAP_PARKED <= HALF_INTEGER_EXACT_MAX);
    assert!(RESTIR_HISTORY_CAP_MOVING <= RESTIR_HISTORY_CAP_PARKED);
    assert!(RESTIR_ALPHA_FLOOR_PARKED <= RESTIR_ALPHA_FLOOR_MOVING);
    assert!(RESTIR_ALPHA_FLOOR_MOVING <= RESTIR_ALPHA_FLOOR_MOVER_TAINTED);
    assert!(RESTIR_ALPHA_FLOOR_MOVER_TAINTED <= 1.0);
    // The tainted count runs past the moving cap to the settle end; it must
    // stay integer-exact in the half it is stored in.
    assert!(RESTIR_HISTORY_CAP_MOVING + RESTIR_MOVER_SETTLE_FRAMES <= HALF_INTEGER_EXACT_MAX);
    // The thresholds sit half a step below their mode, so each mode is
    // strictly above its own threshold and the previous mode strictly below.
    assert!(HISTORY_MODE_MOVING < HISTORY_MODE_PARKED);
    assert!(HISTORY_MODE_PARKED < HISTORY_MODE_SCENE_STATIC);
    assert!(HISTORY_MODE_SCENE_STATIC < HISTORY_MODE_RIG_STATIC);
};

// Ray-query alpha-skip walk budget. Bounds any loop that walks a ray query
// past alpha-tested/uncovered geometry (reflection self-skips, water's
// foliage-cutout skips, opaque shadow-transmittance layering) — eight
// layers is enough for realistic authored foliage/grate stacks without
// letting a pathological stack turn one ray into an unbounded walk.
//
// #2265 / TD7-001 — previously hand-redeclared as `MAX_TRANSPARENT_SKIPS`
// (raytrace.glsl, water.frag) and `MAX_OPAQUE_LAYERS` (shadow_transport.glsl)
// at each call site; consolidated here so a future tuning pass has one
// value to change instead of three to find.
pub const MAX_ALPHA_SKIP_LAYERS: u32 = 8;

// #5249 — own-instance hops the transmission lobes' shadow ray may take
// before falling back to "lit" (#5192's conservative default). Each hop
// advances past one surface of the receiver's own body (the #5018
// light-side origin starts just inside it); the budget only has to cover
// a body's own surfaces along one lobe ray, never foreign blockers (the
// first foreign hit hands the leg to the shared alpha/glass-aware
// transport). Sibling budget of `MAX_ALPHA_SKIP_LAYERS` above — same
// order of body-surface crossings, so it shares the 8-layer sizing
// rationale rather than inventing a second number.
//
// The shader half of #5249 (`shadow_transport.glsl`'s
// `traceShadowTransmittanceSkippingInstance`) shipped using this name
// without the definition ever landing here, which left `triangle.frag`
// uncompilable from source and its committed `.spv` pair frozen at a
// pre-fix intermediate (the FNV-interior black-wall regression).
pub const MAX_TRANSMISSION_SELF_SKIPS: u32 = 8;

// RT reach budgets shared between `water.frag` and `triangle.frag`.
//
// #3745 / TD7-2026-08-30-01 — before this, both budgets were hand-typed
// literals at six call sites across the two shaders (`water.frag`'s own
// declarations, plus `triangle.frag:1092,1723,2712` for the reflection
// distance and `triangle.frag:2037`'s `REFRACT_MAX_REACH` plus its
// `:1723`/`:2025` re-issue sites for the refraction distance) with no
// shared definition — `water.frag`'s own comment claimed `DIST_FALLOFF`
// "matches triangle.frag", which was false: `0.0015` appeared nowhere in
// `triangle.frag`, and `triangle.frag` has no `DIST_FALLOFF` at all.
// Consolidated here so the claim is enforced, not aspirational.
pub const RT_REFLECTION_MAX_DIST: f32 = 5000.0;
pub const RT_REFRACTION_MAX_DIST: f32 = 2000.0;
/// The separate reach for the grazing-angle glass reflection ray.
pub const RT_GLASS_REFLECTION_MAX_DIST: f32 = 3000.0;
/// Sky visibility reach shared by sky-probe occlusion and GI path segments.
pub const RT_SKY_ESCAPE_MAX_DIST: f32 = 6000.0;
/// Ray query flags: opaque geometry only (0x1).
pub const RAY_FLAGS_OPAQUE: u32 = 0x1;
/// Distance-based reflection/refraction intensity falloff rate. Despite
/// `water.frag`'s pre-fix comment, `triangle.frag` has no matching
/// consumer today (its nearest analogue is the glass optical-thickness
/// `0.004`, a different quantity) — `water.frag` is the sole consumer.
/// Centralized here anyway per the single-source-of-truth doctrine this
/// file exists for, and so a future `triangle.frag` consumer of the same
/// quantity has one definition to reach for instead of retyping it.
pub const RT_DIST_FALLOFF: f32 = 0.0015;

// Vertex layout (global SSBO)
pub const VERTEX_STRIDE_FLOATS: u32 = 26;
// Skinned-vertex OUTPUT stride (`SkinSlot::output_buffer`) — position
// only, deliberately NOT the full 26-float input layout.
//
// #2170 — the slot output used to mirror the input stride so a deferred
// "Phase 3" (raster reading pre-skinned vertices as a VBO) could swap in
// without a layout change. Phase 3 never landed, `create_slot` omits the
// `VERTEX_BUFFER` usage it would need anyway (#681/MEM-2-6), and the only
// live consumer is the skinned-BLAS build, which reads the buffer as
// `R32G32B32_SFLOAT` and touches 12 of every 104 bytes. Provisioning the
// other 92 cost an 8.7x over-allocation per slot plus the bandwidth to
// write pass-through lanes nothing reads.
//
// If Phase 3 is ever revived it needs the full layout back AND the
// `VERTEX_BUFFER` usage bit — that is one commit, not a silent
// dependency on this constant.
//
// 3 floats = 12 B satisfies the AS-build requirement that `vertexStride`
// be a multiple of the vertex format's component size (4 B for f32).
pub const SKIN_OUTPUT_STRIDE_FLOATS: u32 = 3;
// position(0..3) color RGBA(3..7) normal(7..10) uv(10..12) — see
// crates/renderer/src/vertex.rs.
pub const VERTEX_COLOR_OFFSET_FLOATS: u32 = 3;
pub const VERTEX_NORMAL_OFFSET_FLOATS: u32 = 7;
pub const VERTEX_UV_OFFSET_FLOATS: u32 = 10;
pub const VERTEX_TANGENT_OFFSET_FLOATS: u32 = 22;
// Bone lanes are u32/f32 at these byte offsets; GLSL views the packed
// vertex SSBO through float words, so derive the corresponding word indices
// from the host ABI instead of repeating the lane numbers in shaders.
pub const VERTEX_BONE_INDICES_OFFSET_FLOATS: u32 =
    (std::mem::offset_of!(crate::Vertex, bone_indices) / 4) as u32;
pub const VERTEX_BONE_WEIGHTS_OFFSET_FLOATS: u32 =
    (std::mem::offset_of!(crate::Vertex, bone_weights) / 4) as u32;

// `GpuMaterial` as a flat word array, for the one shader that reads only a few of its alpha fields and
// does not declare the struct (`volumetrics_inject.comp`'s alpha-aware sun trace, VLM-SH-009). The
// struct itself lives in include/bindings.glsl beside the bindless-texture binding that set 0 of that
// shader cannot share, so it indexes `materialWords[materialId * GPU_MATERIAL_STRIDE_WORDS + WORD]`.
// Literals, because the build script that generates the header cannot see the host struct;
// `gpu_material_word_constants_match_the_host_struct` pins each to `size_of` / `offset_of`.
pub const GPU_MATERIAL_STRIDE_WORDS: u32 = 112;
// The roughness floor of the CPU resolve (`PbrMaterial::MIN_ROUGHNESS`, pinned by
// `the_shader_roughness_floor_is_the_resolve_floor`), which a roughness map obeys too.
pub const MATERIAL_MIN_ROUGHNESS: f32 = 0.04;
/// `GpuMaterial::material_flags`, the `MAT_FLAG_*` word.
pub const MATERIAL_FLAGS_WORD: u32 = 3;
pub const MATERIAL_ALPHA_THRESHOLD_WORD: u32 = 11;
pub const MATERIAL_OPACITY_MAP_WORD: u32 = 108;
pub const MATERIAL_ALPHA_TEST_FUNC_WORD: u32 = 20;
pub const MATERIAL_KIND_WORD: u32 = 21;
pub const MATERIAL_ALPHA_WORD: u32 = 22;
/// `u` then `v` (the next word).
pub const MATERIAL_UV_OFFSET_WORD: u32 = 25;
/// `u` then `v` (the next word).
pub const MATERIAL_UV_SCALE_WORD: u32 = 27;

// Splat lanes are packed 4×u8 unorm, NOT floats — see the WARNING block above
// `GlobalVertices` in include/bindings.glsl. Recover with
// `unpackUnorm4x8(floatBitsToUint(vertexData[base + N]))`; reading them as
// floats yields NaN/denormal garbage.
pub const VERTEX_SPLAT0_OFFSET_FLOATS: u32 = 20;
pub const VERTEX_SPLAT1_OFFSET_FLOATS: u32 = 21;

// Render-layer and analytic fog-shape ids are enum-backed GPU discriminants.
pub const RENDER_LAYER_ARCHITECTURE: u32 =
    byroredux_core::ecs::components::RenderLayer::Architecture as u32;
pub const RENDER_LAYER_CLUTTER: u32 = byroredux_core::ecs::components::RenderLayer::Clutter as u32;
pub const RENDER_LAYER_ACTOR: u32 = byroredux_core::ecs::components::RenderLayer::Actor as u32;
pub const RENDER_LAYER_DECAL: u32 = byroredux_core::ecs::components::RenderLayer::Decal as u32;
pub const FOG_VOLUME_SHAPE_SPHERE: u32 =
    byroredux_core::ecs::components::FogShape::Sphere as u32;
pub const FOG_VOLUME_SHAPE_ELLIPSOID: u32 =
    byroredux_core::ecs::components::FogShape::Ellipsoid as u32;
pub const FOG_VOLUME_SHAPE_BOX: u32 =
    byroredux_core::ecs::components::FogShape::Box as u32;
pub const FOG_VOLUME_SHAPE_CONE: u32 =
    byroredux_core::ecs::components::FogShape::Cone as u32;

// Exterior LAND terrain grid (#4052). Re-exported from
// `byroredux_core::math::coord` rather than retyped: the ground-cover scatter
// pass locates a cell's terrain vertices in the global vertex SSBO by
// inverting the same mapping `cell_loader/terrain.rs` used to build them, and
// a GLSL copy that drifted from the Rust one would not fail any test — it
// would silently sample a neighbouring vertex.
pub const LAND_GRID_VERTS: u32 = byroredux_core::math::coord::LAND_GRID_VERTS as u32;
pub const LAND_VERTEX_SPACING: f32 = byroredux_core::math::coord::LAND_VERTEX_SPACING;
pub const EXTERIOR_CELL_UNITS: f32 = byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
/// §12.3 ground-colour coupling (#4056): the blade vertex shader rebuilds
/// the terrain diffuse UV from world position with this factor, the same
/// factor `cell_loader/terrain.rs` authored the terrain vertices' UV with.
/// A drift would sample the grass's ground colour from the wrong texel —
/// visible only as a subtle colour mismatch against the terrain itself.
pub const LAND_TEXTURE_TILES_PER_CELL: f32 =
    byroredux_core::math::coord::LAND_TEXTURE_TILES_PER_CELL;

// Ground-cover chunking + the §11.1 sampling bench (#4052).
//
// `exal-groundcover.md` §4 makes the 512-unit chunk the unit of dispatch,
// culling and LOD selection — an 8×8 grid per exterior cell. The bench
// dispatches one workgroup per chunk for exactly that reason: a harness that
// batched samples some other way would not price the per-chunk setup the real
// scatter pays (chunk record fetch, cell-origin load, sequence scramble).
pub const GROUNDCOVER_CHUNK_UNITS: f32 = 512.0;

/// Width and per-species row height of the generated Tier-3 ground-cover
/// detail atlas. The #4056 plan requires a real per-species texture floor;
/// this compact resolution is a colour/detail lookup, while `d_ground`
/// supplies the non-repeating world-space density variation.
pub const GROUNDCOVER_DETAIL_ATLAS_EDGE: u32 = 16;
/// Terrain-normal perturbation of Tier-3's generated detail atlas. This is an
/// uncited visual calibration required by #4056; it is listed in
/// `exal-groundcover.md` §12.12 rather than hidden in GLSL.
pub const GROUNDCOVER_DETAIL_NORMAL_STRENGTH: f32 = 0.15;
pub const GROUNDCOVER_CHUNKS_PER_CELL_SIDE: u32 = 8;
/// No `u` suffix in GLSL — used in `layout(local_size_x = ...)`.
pub const GROUNDCOVER_BENCH_WORKGROUP: u32 = 64;
/// Vertices per blade in the raster half of the bench. §4's blade is a
/// quadratic Bezier ribbon whose near tier is 3 segments, i.e. 4 rings of 2
/// vertices. The raster consumer's whole point is that it samples once per
/// vertex per blade, so this factor is what separates its per-sample cost from
/// the scatter's.
pub const GROUNDCOVER_BENCH_BLADE_VERTS: u32 = 8;

// ── Ground-cover density field + scatter (§3/§4/§6, #4054) ──────────────
//
// Every *parameter* of the density field is canonical here and reaches GLSL
// through the generated header; the *formula* exists only in
// `include/groundcover_density.glsl`. §3 is explicit about why: a Rust mirror
// would be a second source of truth for something that must match exactly, and
// this codebase has already been bitten by that shape
// (`GpuInstance` across four shader files). Rust owns the numbers, GLSL owns
// the arithmetic, and there is exactly one copy of each.
//
// The cost, accepted in §3, is that the field is not unit-testable in the
// usual sense. It is pinned instead by the `groundcover.hist` density
// histogram over real cells (§11.3) — which is also how the values below get
// calibrated, since several are starting points rather than derived constants.

// #5177 removed `GROUNDCOVER_DEFAULT_AFFINITY` here (the fabricated default
// the pre-#4903 shader substituted for the unpainted base): no GLSL reads
// it, the contract test pins its absence, and the base's real affinity
// rides `GpuTerrainTile::base_cover_affinity` instead.

/// Sentinel water height meaning "no water plane in this cell"; see
/// `byroGcMoisture`, whose no-water path returns 1.0.
pub const GROUNDCOVER_NO_WATER: f32 = byroredux_core::ecs::components::groundcover::NO_WATER_HEIGHT;

/// §12.3 — `GpuGroundCoverCell::terrain_tile_slot` sentinel for a full tile
/// table. The blade fragment can still couple to the cell's BTXT base (#5174).
/// Slot 0 is valid.
pub const GROUNDCOVER_NO_TERRAIN_TILE: u32 =
    byroredux_core::ecs::components::groundcover::GROUNDCOVER_NO_TERRAIN_TILE;

/// Full-detail terrain's distance softening toward the distant-LOD look: how
/// many mip levels coarser the splat albedo is sampled at full softening
/// (`exp2(this)` widens the sampling gradients). 3 mips is 8x — the order of
/// the gap between the tiled splat layers and the baked LOD diffuse's fixed
/// resolution. A starting point to tune by eye, not a measured property.
pub const TERRAIN_LOD_SOFTEN_MIPS: f32 = 3.0;

/// Where the softening ramp starts, as a fraction of the distance of full
/// softening (`terrainTile.lodSoftenEnd`): the shader smoothsteps from
/// `ONSET_FRACTION * end` to `end`. The host's setting-to-distance mapping
/// reads the same value, so the documented onset cannot drift from the shader's.
/// A starting point to tune by eye, not a measured property.
pub const TERRAIN_LOD_SOFTEN_ONSET_FRACTION: f32 = 0.5;

/// `slope_gate` — terrain `normal.y` below which no ground cover grows, and
/// above which it is unattenuated. Smoothstepped between.
///
/// Not arbitrary: these are the cosines of the soil angle of repose. Loose
/// soil holds a slope to roughly 30–45° depending on moisture and grain, and
/// beyond that it sheds rather than accumulating; vegetation follows the soil.
/// `cos(45°) = 0.707`, `cos(30°) = 0.866`. This term alone removes the single
/// most artificial thing about vanilla grass, which carpets cliff faces
/// wherever the texture happened to be painted.
pub const GROUNDCOVER_SLOPE_GATE_START: f32 = 0.707;
pub const GROUNDCOVER_SLOPE_GATE_FULL: f32 = 0.866;

/// `moisture` — how far above the water plane the riparian bonus decays over,
/// and the floor it decays to.
///
/// **The floor is the important number.** §3: a cell with no water plane must
/// resolve this term to 1.0, not 0.0 — in a pure product one undefined factor
/// takes the whole field, and the failure mode is an entire worldspace with no
/// ground cover and nothing in the log. So the shader's no-water path returns
/// 1.0 outright, and this floor applies only to ground that *does* have a
/// water plane and sits well above it.
///
/// Calibration starting point (§11.3). 1200 units is a little under a third of
/// an exterior cell (4096) — far enough that a lake shore reads as lusher than
/// the ridge behind it, close enough that the whole map is not one gradient.
pub const GROUNDCOVER_MOISTURE_FALLOFF_UNITS: f32 = 1200.0;
pub const GROUNDCOVER_MOISTURE_FLOOR: f32 = 0.55;
/// Below the water plane, cover stops. Submerged ground is not a shoreline.
pub const GROUNDCOVER_MOISTURE_SUBMERGED_DEPTH: f32 = 24.0;

/// `shelter` — the discrete-Laplacian curvature term. `SCALE` converts the
/// raw second difference (world units over the sample stencil) into the
/// [-1, 1] range the gate consumes; `STRENGTH` is how much of the result is
/// allowed to modulate density, so 0 disables the term without removing it.
///
/// Calibration starting points (§11.3).
pub const GROUNDCOVER_SHELTER_CURVATURE_SCALE: f32 = 0.006;
pub const GROUNDCOVER_SHELTER_STRENGTH: f32 = 0.35;

/// `clump` — the organic term, and the load-bearing one.
///
/// §3 is emphatic: the splat authority is a 17×17 alpha grid per 2048-unit
/// quadrant, so bilinear sampling fixes the hard step but cannot manufacture
/// detail below ~128 units. Noise is the **only** term in the product with
/// authority above that frequency. A build that stubs this to 1.0 "for now"
/// reproduces the vanilla patch look exactly and looks like the design failed.
///
/// Two octaves per §3: a Worley/cellular field at ~600 units for clump
/// structure, times a low-amplitude fBm at ~4000 units for regional variation.
/// Both frequencies are the design's own numbers.
pub const GROUNDCOVER_CLUMP_CELL_UNITS: f32 = 600.0;
/// Contrast applied to the Worley field. Above 1.0 tightens clumps; the floor
/// keeps the gaps between them thin rather than bare, so clumping reads as
/// density variation rather than as holes.
pub const GROUNDCOVER_CLUMP_CONTRAST: f32 = 1.4;
pub const GROUNDCOVER_CLUMP_FLOOR: f32 = 0.18;
pub const GROUNDCOVER_REGION_UNITS: f32 = 4000.0;
/// Amplitude of the regional fBm, as a fraction. 0.35 means regional variation
/// moves density within [0.65, 1.0] — visible as one meadow being richer than
/// the next, never as a hard regional boundary.
pub const GROUNDCOVER_REGION_AMPLITUDE: f32 = 0.35;
/// Mean of the raw clump field (`byroGcClumpRaw`: Worley cells x regional fBm).
/// MEASURED, not chosen: a Rust port of the noise averages 0.468 over two
/// 54 km x 54 km areas 3e6 units apart, and the
/// `the_clump_mean_constant_matches_the_measured_field` test fails if a clump
/// constant is retuned without updating this. The shader divides the raw field
/// by it, so clumping REDISTRIBUTES the authored density without changing its
/// average (until now the raw field was multiplied in as-is, silently thinning
/// every sward to ~47% of its authored density).
pub const GROUNDCOVER_CLUMP_MEAN: f32 = 0.468;
/// Per-clump variation, drawn from the id of the clump's nearest Worley feature
/// (so a clump is internally coherent and neighbouring clumps differ): blade
/// height varies by +-`HEIGHT_VARIATION` and colour is shifted warm/cool by
/// `TINT_VARIATION`. Art direction, recorded as such.
pub const GROUNDCOVER_CLUMP_HEIGHT_VARIATION: f32 = 0.20;
pub const GROUNDCOVER_CLUMP_TINT_VARIATION: f32 = 0.08;
/// Meadow-scale blade-height field: a smooth value-noise field of this period
/// (world units) scales blade height by `1 +- HEIGHT_FIELD_VARIATION` (the
/// noise is concentrated near its middle, so the realised swing is about half
/// that), giving patches of taller and shorter grass. Art direction, recorded
/// as such, not a sourced value.
pub const GROUNDCOVER_HEIGHT_FIELD_UNITS: f32 = 280.0;
pub const GROUNDCOVER_HEIGHT_FIELD_VARIATION: f32 = 0.6;

/// `distance_fade` — tier 0's outer range and where the fade begins (§6).
///
/// **This is the only term `d_draw` adds over `d_ground`, and the only one the
/// accept/reject test may see.** Everything downstream reads `d_ground`; §3
/// spells out why (a view-faded value makes the shadow under a meadow lighten
/// as the camera retreats).
// WTHR cloud layers (#4230). A cloud sprite's UV tile scale is derived on
// the host as `baseline * CLOUD_REF_WIDTH / authored_width`, which makes its
// *texel* frequency `baseline * CLOUD_REF_WIDTH` whatever the sprite's size.
// `sky.glsl`'s analytic cloud mip was tuned against layer 0's baseline at the
// reference width, so the shader needs both numbers to give the other three
// layers the mip offset their finer decks call for. Both previously lived as
// private constants in `byroredux/src/scene/world_setup.rs`, where the shader
// could not see them.
pub const CLOUD_REF_WIDTH: f32 = 512.0;
pub const CLOUD_TILE_SCALE_LAYER_0: f32 = 0.15;

// The grass fade follows the games' own defaults: Skyrim's shipped
// `fGrassStartFadeDistance` (SkyrimPrefs / Ultra / High) and its
// `fGrassMaxStartFadeDistance` are 7000, and the fade range is
// `fGrassFadeRange` = 1000 (Fallout 3 / New Vegas `Fallout_default.ini`;
// Skyrim's own INI does not list it, so the sibling title's value is used).
// Every game gets Skyrim's distances: fade starts at 7000, gone at 8000.
// Only chunks in front of the camera are ever resident (a view wedge, see
// `render/groundcover.rs`), which is what makes this reach affordable: the
// ring holds `GROUNDCOVER_MAX_CHUNKS` wedge chunks, not a full disc of them.
pub const GROUNDCOVER_FADE_START: f32 = 7000.0;
pub const GROUNDCOVER_DRAW_DISTANCE: f32 = 8000.0;

/// Scatter dispatch shape. One workgroup per visible chunk, mirroring
/// `cluster_cull.comp` (§4).
pub const GROUNDCOVER_SCATTER_WORKGROUP: u32 = 64;
/// Candidate points each scatter thread draws. Total candidates per chunk is
/// `GROUNDCOVER_SCATTER_WORKGROUP × this` — 16,384 over a 512-unit chunk, one
/// candidate per 4 units (≈6 cm).
///
/// Raised from 64 (4,096 per chunk) on 2026-09-16 after the Skyrim exterior
/// capture at `2,-4` still read as isolated sprouts: 15% acceptance yielded
/// roughly 9 rendered blades/m². The limiter was not the cap, so scaling the
/// candidate budget retains every terrain-aware relative term — worn ground
/// stays thinner than meadow — while lifting the observed density to roughly
/// 36 blades/m², close to Outerra's ≈44 blades/m² full-detail reference.
/// See design §12.13.
pub const GROUNDCOVER_CANDIDATES_PER_THREAD: u32 = 256;
/// Fixed capacity of a chunk's blade slice.
///
/// §4: **this can overflow, and the overflow policy is part of the design.** A
/// chunk on rich flat ground at full density will hit the cap, the atomic
/// append must saturate rather than wrap, and the frame must not depend on
/// which threads won the race. That is what forces the progressive
/// low-discrepancy sequence — a blue-noise tile consumed in order is not
/// progressive, so truncating it leaves whatever the first N entries happen to
/// be, which clumps directionally in exactly the densest chunks.
///
/// Equal to the candidate count per chunk, so a chunk whose every candidate is
/// accepted never overflows; overflow can then only come from the cap being
/// lowered, never from the field. Derived rather than restated (#4377), so the
/// two tuning constants above cannot be edited out of step with it.
pub const GROUNDCOVER_MAX_BLADES_PER_CHUNK: u32 =
    GROUNDCOVER_SCATTER_WORKGROUP * GROUNDCOVER_CANDIDATES_PER_THREAD;
/// Ceiling on chunks resident in one frame: the chunks of the VIEW WEDGE, not a
/// disc. Only chunks in front of the camera (the horizontal field of view plus
/// a cache margin, capped at `VIEW_MAX_HALF_ANGLE`) and a small all-round disc
/// are ever resident, so the 8000-unit reach needs a sector of ~475 chunks at
/// the widest wedge the binary allows (a 180-degree sector) rather than the ~830 a full disc would —
/// bounded by the binary's `chunk_cap_covers_every_chunk_in_reach`. 512 holds
/// the blade buffer at `512 x 16,384 x 16 B` = 128 MiB (it was 64 MiB for a
/// 3000-unit disc of 256 slots).
///
/// The headroom is enforced rather than argued: the binary's
/// `chunk_cap_covers_every_chunk_in_reach` bounds the wedge from this file's
/// chunk size and draw distance, so a retune that outgrows the cap fails a test
/// instead of silently dropping chunks at runtime (#4338).
pub const GROUNDCOVER_MAX_CHUNKS: u32 = 512;
/// Density-histogram buckets (§11.3). The scatter tallies `d_ground` per
/// candidate so the field can be calibrated against real cells rather than
/// against a mirrored Rust function that would not be the thing shipping.
pub const GROUNDCOVER_HISTOGRAM_BUCKETS: u32 = 16;

// ── Blade geometry + wind (§4 "Blade geometry", §8, #4055) ──────────────

/// Segments in a tier-0 (near) blade. §4: a quadratic Bezier ribbon — base
/// point, a control point displaced by the bend, and a tip — drawn as one
/// triangle strip of `2N + 1` vertices, listed as `2N - 1` triangles
/// (`GROUNDCOVER_LIST_VERTS`). Three segments is the 7-vertex near blade.
pub const GROUNDCOVER_BLADE_SEGMENTS_NEAR: u32 = 3;
/// Segment-LOD tiers (near / mid / far) — one indirect stream each.
pub const GROUNDCOVER_LOD_TIERS: u32 = 3;
/// Segments in a tier-1 (mid) blade: the 5-vertex strip.
pub const GROUNDCOVER_BLADE_SEGMENTS_MID: u32 = 2;
/// Segments in a tier-2 (far) blade: one triangle, 3 vertices.
pub const GROUNDCOVER_BLADE_SEGMENTS_FAR: u32 = 1;
/// Blades per scatter point at each tier. The roots are the same fixed slab at
/// every tier; the far tiers keep a prefix of the near tuft (blades 0..k, which
/// share seeds with the near blades) and the vertex shader widens the survivors
/// so ground coverage is conserved (see `groundcover_lod.glsl`).
pub const GROUNDCOVER_BLADES_PER_POINT_MID: u32 = 2;
pub const GROUNDCOVER_BLADES_PER_POINT_FAR: u32 = 1;
/// Distance bands of the segment LOD, from the camera to the CHUNK centre (the
/// LOD unit is the 512-unit chunk, so a whole chunk changes level and morphs
/// together). Near blades (3 segments) up to `NEAR_END`, mid (2) up to
/// `MID_END`, far (1) beyond. Across the last `MORPH_UNITS` before each edge
/// the outgoing level's intermediate vertices slide onto the next level's
/// polyline, so the level switch (at exactly the edge) changes nothing visible.
///
/// Art direction, not sourced values: chosen so that a ~10-unit blade (the
/// arid/temperate palette heights are 4-14) is still ~15 px tall at the near
/// edge and ~7 px at the mid edge for a 1080p, 60-degree view, below which a
/// third/second segment stops being resolvable. Distance-keyed by design: the
/// level is a vertex-count decision, and the resolution-dependent anti-aliasing
/// floor stays pixel-keyed in the blade shader.
pub const GROUNDCOVER_LOD_NEAR_END: f32 = 600.0;
pub const GROUNDCOVER_LOD_MID_END: f32 = 1400.0;
pub const GROUNDCOVER_LOD_MORPH_UNITS: f32 = 200.0;
/// Where the blade tier's density fade starts. The blade tier's thinning is
/// paid back by widening the survivors (`GROUNDCOVER_FADE_COVERAGE_MAX_GAIN`),
/// so coverage stays level instead of stepping at one hard radius (the "bright
/// dense band" where density dropped while the blades' pixel-floor widening
/// kept growing their footprint); the authored-model tier's fade is not repaid.
/// It used to start well inside the draw distance (3000 against the model
/// tier's 7000). Since the reach change (`b731b01f5`) both tiers take Skyrim's
/// 7000-to-8000 fade, so this is the model tier's start, kept as its own knob
/// for the blade tier's compensated fade (#6030).
pub const GROUNDCOVER_BLADE_FADE_START: f32 = GROUNDCOVER_FADE_START;
const _: () = {
    assert!(
        GROUNDCOVER_FADE_START < GROUNDCOVER_DRAW_DISTANCE,
        "ground-cover density fade must start before its draw-distance end"
    );
    assert!(
        GROUNDCOVER_BLADE_FADE_START < GROUNDCOVER_DRAW_DISTANCE,
        "ground-cover blade fade must start before its draw-distance end"
    );
};
/// Largest widening a blade takes to pay back distance thinning, and the
/// largest total widening (LOD blade-count reduction x thinning) a blade may
/// take; coverage falls off gracefully past either (the terrain's own detail
/// layer carries the colour there).
pub const GROUNDCOVER_FADE_COVERAGE_MAX_GAIN: f32 = 3.0;
pub const GROUNDCOVER_COVERAGE_MAX_WIDEN: f32 = 6.0;
/// Where the quadratic Bézier's control point sits along the blade's UP axis:
/// half-way to the tip. This is geometry, not a visual tuning knob.
pub const GROUNDCOVER_BEZIER_CONTROL_FRACTION: f32 = 0.5;
/// How much of the tip's droop, wind and trampling offset the control point
/// carries (min..max by seed). The root lean always contributes at the chord
/// midpoint's share, which sets the resting root angle. A smaller carry bows
/// the blade toward its tip. The range gives neighbouring blades different arcs.
pub const GROUNDCOVER_BEZIER_BEND_CARRY_MIN: f32 = 0.05;
pub const GROUNDCOVER_BEZIER_BEND_CARRY_MAX: f32 = 0.30;
/// Numerical guards for zero-length blade/wind vectors; not artistic tuning.
pub const GROUNDCOVER_BLADE_VECTOR_EPSILON: f32 = 1.0e-4;
/// #5961 — `multiLayerRefractionScale` drives the view-dependent UV
/// offset of the inner layer's sample. Vanilla authors O(1) values
/// (0.5–1.2 across the Skyrim census), but no shipped reader pins the
/// transfer function, so this factor is the interpretive neutral — 1.0
/// of authored scale at a face-on-ish view offsets the inner layer by
/// ~this fraction of a UV, scaled further by the authored thickness.
/// 0 stays exactly the unoffset sample.
pub const MLP_REFRACTION_UV_PER_UNIT: f32 = 0.1;
pub const GROUNDCOVER_PROJECTED_DEPTH_EPSILON: f32 = 1.0e-3;
/// Blades the vertex shader grows from each accepted scatter point.
///
/// Outerra, "Procedural grass rendering" (2012): "At the most detailed level
/// there are 4 blades generated from a single point in the canopy texture",
/// over canopy data of "roughly 30cm" resolution
/// (<https://outerra.blogspot.com/2012/05/procedural-grass-rendering.html>).
/// The blades share the point's root and species and differ by their own seed
/// streams, multiplying the sward without adding scatter work. When this landed
/// the candidate grid matched Outerra's scale (512 / √1024 = 16 units ≈ 23 cm);
/// since the candidate budget rose (see `GROUNDCOVER_CANDIDATES_PER_THREAD`) the
/// grid is finer, and the justification is the resulting density, not the
/// spacing.
pub const GROUNDCOVER_BLADES_PER_POINT: u32 = 4;
/// Entries in the scatter's species selection table.
///
/// The scatter's per-candidate hash spends its low 24 bits on the accept test
/// and the blade seed, and its top 8 bits on the species. A table this size
/// maps those 8 bits straight to a species index, so selection by
/// `GroundCoverSpecies::climate_weight` (§7) costs one lookup and draws each
/// species with probability `buckets / 256`. The host fills it by
/// largest-remainder rounding with one bucket reserved for every species of
/// non-zero weight, so quantisation cannot silently drop a species the
/// palette says belongs here.
pub const GROUNDCOVER_SPECIES_TABLE_SIZE: u32 = 256;

// ── Authored-model tier (§12.12 Phase C, #4413) ─────────────────────────

/// Threads per authored-model workgroup. One workgroup per chunk in the
/// placement and emit phases.
pub const GROUNDCOVER_MODEL_WORKGROUP: u32 = 64;
/// Candidate slots per chunk in the placement slab. A chunk's candidate grid
/// is `ceil(GROUNDCOVER_CHUNK_UNITS / spacing)²`; the densest measured
/// spacing (`iMinGrassSize` 20, Skyrim SE and FO4) gives 26² = 676, so every
/// vanilla grid fits without truncation. Pinned by the binary's
/// `model_slab_holds_every_vanilla_candidate_grid`.
pub const GROUNDCOVER_MODEL_POINTS_PER_CHUNK: u32 = 1024;
/// Records one worldspace's tier can carry. Oblivion's 108 `GRAS` records
/// are the largest vanilla set.
pub const GROUNDCOVER_MODEL_MAX_RECORDS: u32 = 128;
/// Shapes across every record's model.
pub const GROUNDCOVER_MODEL_MAX_SHAPES: u32 = 256;
/// Hash stream of the candidate hash the plant's height scale draws from. Every per-plant
/// quantity reads its own stream: the record pick uses 4, yaw 5, wind phase 7 and the stable
/// surface id `6 + shape index`, so this one sits past the last of those (#6408; the scale used
/// the pick's stream and was confined to each record's pick bucket). A compile-time assert
/// below keeps it clear of the surface-id range.
pub const GROUNDCOVER_MODEL_SCALE_STREAM: u32 = 512;
const _: () = assert!(GROUNDCOVER_MODEL_SCALE_STREAM >= 6 + GROUNDCOVER_MODEL_MAX_SHAPES);
/// Instance slots the tier appends after the main instance list each frame.
/// An engine budget, not a game value: past it the layout phase grants every
/// record the same share of its placed plants, whole plants only (#4920), so
/// no record loses all of its instances and no plant loses one of its shapes.
pub const GROUNDCOVER_MODEL_MAX_INSTANCES: u32 = 32768;
/// The model shader's three phases, selected by push constant (see
/// `groundcover_models.comp`'s header).
pub const GROUNDCOVER_MODEL_PHASE_PLACE: u32 = 0;
pub const GROUNDCOVER_MODEL_PHASE_LAYOUT: u32 = 1;
pub const GROUNDCOVER_MODEL_PHASE_EMIT: u32 = 2;
/// Model-tier push-constant `flags` bit: the host has folded the authored
/// `GRAS` densities into the §3 affinity lanes (`AuthoredCover::localised`), and
/// the pick's lane-weighted union (`GcLocalPick.accept`) is that same value, so
/// the placement field must not multiply the affinity in a second time (#6027).
pub const GROUNDCOVER_MODEL_FLAG_AFFINITY_IN_PICK: u32 = 1;
/// Record flag bits: scale all three axes / tilt onto the terrain normal /
/// lean in the wind. The last is set by the host from the record's own
/// geometry — it draws an alpha-tested, non-decal shape, which is how every
/// card, frond and blade clump is authored and no rock or boulder is — never
/// from the model's name (#4921).
pub const GROUNDCOVER_MODEL_RECORD_FLAG_UNIFORM_SCALING: u32 = 1;
pub const GROUNDCOVER_MODEL_RECORD_FLAG_FIT_TO_SLOPE: u32 = 2;
pub const GROUNDCOVER_MODEL_RECORD_FLAG_SWAYS: u32 = 4;
/// Shape flag bit: the shape's own local transform scales non-uniformly.
pub const GROUNDCOVER_MODEL_SHAPE_FLAG_NON_UNIFORM: u32 = 1;
/// Low bits of `GcModelPoint.meta.x` that hold the record index; the candidate
/// index sits above them (`record | (candidate << RECORD_BITS)`).
pub const GROUNDCOVER_MODEL_RECORD_BITS: u32 = 8;
// #4923 — the packing only round-trips while both halves fit their bits.
const _: () = assert!(
    GROUNDCOVER_MODEL_MAX_RECORDS <= 1 << GROUNDCOVER_MODEL_RECORD_BITS,
    "every record index must fit GcModelPoint.meta.x's record bits"
);
const _: () = assert!(
    (GROUNDCOVER_MODEL_POINTS_PER_CHUNK as u64) << GROUNDCOVER_MODEL_RECORD_BITS <= 1 << 32,
    "every candidate index must fit above the record bits of meta.x"
);
/// `CoverWaterRule::gpu_code` values `gcWaterAdmits` switches on (#4923). The
/// binary's `CoverWaterRule` is the authority; the renderer test
/// `water_rule_codes_match_the_translated_rule` holds these to it.
pub const GROUNDCOVER_WATER_RULE_ABOVE_AT_LEAST: u32 = 0;
pub const GROUNDCOVER_WATER_RULE_ABOVE_AT_MOST: u32 = 1;
pub const GROUNDCOVER_WATER_RULE_BELOW_AT_LEAST: u32 = 2;
pub const GROUNDCOVER_WATER_RULE_BELOW_AT_MOST: u32 = 3;
pub const GROUNDCOVER_WATER_RULE_EITHER_AT_LEAST: u32 = 4;
pub const GROUNDCOVER_WATER_RULE_EITHER_AT_MOST: u32 = 5;
/// Salt separating the model candidate stream from the blade stream: both
/// derive from a chunk's seed, and must not place plants at blade roots.
pub const GROUNDCOVER_MODEL_SEED_SALT: u32 = 0x6D0D_E15A;
/// `gcCounts` layout: per-(chunk, record) counts, then their per-record
/// bases, then per-chunk totals, then per-shape (base, count) pairs, then
/// the stats words (demanded, emitted, 2 reserved).
pub const GROUNDCOVER_MODEL_COUNT_REGION: u32 =
    GROUNDCOVER_MAX_CHUNKS * GROUNDCOVER_MODEL_MAX_RECORDS;
pub const GROUNDCOVER_MODEL_BASE_REGION: u32 = GROUNDCOVER_MODEL_COUNT_REGION;
pub const GROUNDCOVER_MODEL_CHUNK_TOTAL_REGION: u32 = 2 * GROUNDCOVER_MODEL_COUNT_REGION;
pub const GROUNDCOVER_MODEL_SHAPE_REGION: u32 =
    GROUNDCOVER_MODEL_CHUNK_TOTAL_REGION + GROUNDCOVER_MAX_CHUNKS;
pub const GROUNDCOVER_MODEL_STATS_REGION: u32 =
    GROUNDCOVER_MODEL_SHAPE_REGION + 2 * GROUNDCOVER_MODEL_MAX_SHAPES;
pub const GROUNDCOVER_MODEL_STATS_WORDS: u32 = 4;

// ── Authored-model selection buffer (#4906) ─────────────────────────────

/// Resident terrain cells the ground-cover cell table can hold. Mirrors the
/// #4052 bench's cap: `--radius 3` resides 49 cells and this leaves room for
/// a wider ring without sizing every buffer for one nobody runs.
pub const GROUNDCOVER_MAX_CELLS: u32 = 128;
/// Lanes a cell's authored-cover masks carry: the BTXT base, then each splat
/// layer in the vertex splat lanes' order. Lane 0 is the base; lane `i + 1`
/// is splat layer `i`.
pub const GROUNDCOVER_MODEL_COVER_LANES: u32 = TERRAIN_SPLAT_LAYERS + 1;
/// 32-bit words of one lane's record bitset: bit `r` names record `r`.
pub const GROUNDCOVER_MODEL_COVER_MASK_WORDS: u32 = GROUNDCOVER_MODEL_MAX_RECORDS / 32;
/// Words one cell takes in the selection buffer's cover region.
pub const GROUNDCOVER_MODEL_COVER_CELL_WORDS: u32 =
    GROUNDCOVER_MODEL_COVER_LANES * GROUNDCOVER_MODEL_COVER_MASK_WORDS;
/// `gcSelection` layout: [`GROUNDCOVER_MODEL_MAX_RECORDS`] per-record weights
/// (`f32` bits: climate × authored density, 0 for a record that cannot place),
/// then the cover masks, `GROUNDCOVER_MODEL_COVER_CELL_WORDS` per resident
/// cell in `gcCells[]` order.
pub const GROUNDCOVER_MODEL_COVER_REGION: u32 = GROUNDCOVER_MODEL_MAX_RECORDS;
pub const GROUNDCOVER_MODEL_SELECTION_WORDS: u32 = GROUNDCOVER_MODEL_COVER_REGION
    + GROUNDCOVER_MAX_CELLS * GROUNDCOVER_MODEL_COVER_CELL_WORDS;
const _: () = assert!(
    GROUNDCOVER_MODEL_MAX_RECORDS.is_multiple_of(32),
    "the cover masks bitset the records in whole 32-bit words"
);

/// Wavelength of the wind flow-noise field, world units.
///
/// §8's requirement is that neighbouring blades sample a *continuous* field at
/// nearby points so they bend together — travelling gust waves across a meadow
/// rather than per-blade jitter, which is most of what sells grass as alive.
/// 1500 units is ~12 m: a gust front wide enough to read as weather crossing
/// the field, narrow enough that a meadow shows more than one at a time.
pub const GROUNDCOVER_WIND_NOISE_UNITS: f32 = 1500.0;
/// Maximum bend as a fraction of blade height, at full wind and zero
/// stiffness. Past ~0.8 the Bezier folds back through itself and the ribbon
/// self-intersects, which reads as flickering rather than as wind.
pub const GROUNDCOVER_WIND_MAX_BEND: f32 = 0.7;
/// Speed the wind field is advected downwind at, as a multiple of
/// `WindField::speed`. Gust *fronts* travel faster than the air; a factor of 1
/// makes the pattern appear frozen relative to the air it describes.
pub const GROUNDCOVER_WIND_ADVECTION_SCALE: f32 =
    byroredux_core::ecs::components::groundcover::WIND_ADVECTION_SCALE;
/// Local-gust constants (see `groundcover::local_gust`): the GLSL mirror reads
/// the core values, so grass and SpeedTree sway cannot drift apart.
pub const GROUNDCOVER_GUST_CELL_UNITS: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_CELL_UNITS;
pub const GROUNDCOVER_GUST_RADIUS_FRACTION: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_RADIUS_FRACTION;
pub const GROUNDCOVER_GUST_PERIOD_S: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_PERIOD_S;
pub const GROUNDCOVER_GUST_DURATION_S: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_DURATION_S;
pub const GROUNDCOVER_GUST_PROBABILITY: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_PROBABILITY;
pub const GROUNDCOVER_GUST_GAIN: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_GAIN;
pub const GROUNDCOVER_GUST_CALM_FLOOR: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_CALM_FLOOR;
pub const GROUNDCOVER_GUST_MIN_DRIFT_SPEED: f32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_MIN_DRIFT_SPEED;
pub const GROUNDCOVER_GUST_PHASE_SALT: u32 =
    byroredux_core::ecs::components::groundcover::WIND_GUST_PHASE_SALT;
/// The secondary wind mode's non-integer frequency ratio.
///
/// The ground-cover credibility track's Step 6 calls for a second mode at
/// `2.17×` the fundamental: an integer multiple makes the complete pose loop
/// visibly, while this ratio breaks that short repetition without adding a
/// second clock or a per-vertex noise sample.
pub const GROUNDCOVER_WIND_HARMONIC_FREQUENCY_MULTIPLIER: f32 = 2.17;
/// Secondary-mode and lateral-sway weight, relative to the downwind bend.
///
/// Step 6 specifies a lateral component of about a third of downwind motion;
/// using the same one-third contribution for the smaller harmonic keeps both
/// additions bounded under the existing maximum-bend contract.
pub const GROUNDCOVER_WIND_SECONDARY_AMPLITUDE: f32 = 1.0 / 3.0;
pub const GROUNDCOVER_WIND_LATERAL_FRACTION: f32 = 1.0 / 3.0;
/// `WindField::speed`'s ceiling — the denominator that turns it into a [0,1]
/// bend fraction. Re-exported so the shader and the translate boundary cannot
/// disagree about what "full wind" is.
pub const GROUNDCOVER_MAX_WIND_SPEED: f32 =
    byroredux_core::ecs::components::groundcover::MAX_WIND_SPEED;

/// Full turn in radians. Mathematical identity, named here so the seed-derived
/// yaw and wind phase share one exact conversion.
pub const GROUNDCOVER_TWO_PI: f32 = std::f32::consts::TAU;
/// Legacy wind-flow floor, rest-lean range, and stiffness attenuation.
///
/// These are the pre-#4378 shipping blade-shape values, named rather than
/// retuned. They remain uncited empirical shaping inputs; EXAL §12.12 records
/// that debt until Phase B replaces the engine palette with sourced dimensions.
pub const GROUNDCOVER_WIND_FLOW_FLOOR: f32 = 0.35;
pub const GROUNDCOVER_WIND_STIFFNESS_ATTENUATION: f32 = 0.7;
pub const GROUNDCOVER_REST_LEAN_BASE: f32 = 0.12;
pub const GROUNDCOVER_REST_LEAN_VARIATION: f32 = 0.10;
/// The angle off the ground normal at which a blade leaves its root, drawn
/// per blade (min..max by seed). Blades sharing a root used to start parallel,
/// so a tuft was one upright brush. Art direction, not a sourced leaf-angle
/// distribution (EXAL §12.9).
pub const GROUNDCOVER_ROOT_TILT_MIN_RADIANS: f32 = 4.0 * std::f32::consts::PI / 180.0;
pub const GROUNDCOVER_ROOT_TILT_MAX_RADIANS: f32 = 38.0 * std::f32::consts::PI / 180.0;
/// Heading step between consecutive blades of a tuft: the golden angle, whose
/// every prefix stays spread round the circle, so the blades a far LOD tier
/// keeps still fan apart.
pub const GROUNDCOVER_GOLDEN_ANGLE_RADIANS: f32 = 2.399_963;
/// Full width of the per-blade heading jitter on top of that step, so tufts
/// are not copies of one rotated rosette. Art direction.
pub const GROUNDCOVER_ROOT_HEADING_JITTER_RADIANS: f32 = 1.2;
/// Cap on the tip's offset from the root axis, as a fraction of blade length,
/// once root tilt, droop, wind and trampling are summed. Under 1 so a blade
/// cannot stretch, and keeps enough rise that its tangent never lies along its
/// facing (which would collapse the ribbon's width axis).
pub const GROUNDCOVER_MAX_LEAN_FRACTION: f32 = 0.98;
/// Terrain-normal blend used when a ribbon grows from a sloped triangle.
/// Migrated unchanged from the original shader literal (#4378); it is an
/// uncited compatibility value tracked in EXAL §12.12.
pub const GROUNDCOVER_TERRAIN_NORMAL_WEIGHT: f32 = 0.75;
/// Maximum seed-derived ribbon twist, in radians along a blade's length.
/// Migrated unchanged from the original shader literal (#4378); uncited as
/// recorded in EXAL §12.12.
pub const GROUNDCOVER_TWIST_RADIANS: f32 = 1.4;
/// Screen-space ribbon floor and cap for sub-pixel blades (§6).
/// These existing, uncited anti-aliasing shape values are named by #4378 and
/// recorded in EXAL §12.12; this change deliberately does not tune them.
pub const GROUNDCOVER_MIN_VISIBLE_HALF_WIDTH_PIXELS: f32 = 0.5;
pub const GROUNDCOVER_MAX_WIDTH_MULTIPLIER: f32 = 4.0;
/// Per-blade colour-jitter range. Existing visual variation, named without a
/// retune by #4378; its empirical status is recorded in EXAL §12.12.
pub const GROUNDCOVER_COLOUR_JITTER_MIN: f32 = 0.82;
pub const GROUNDCOVER_COLOUR_JITTER_MAX: f32 = 1.18;
/// The one brightness every blade's albedo is normalised to (linear
/// reflectance). A blade's colour is the ground's chroma (EXAL §12.3); its
/// brightness is deliberately NOT derived from the ground, so lighting alone
/// shapes it. 0.10 is the middle of the 0.05-0.15 reflectance range of real
/// grass that the previous luminance-anchor's measurement of the "blades
/// glow" fault quoted; it is an art-direction default, not a sourced value.
pub const GROUNDCOVER_NEUTRAL_LUMA: f32 = 0.10;
/// Multiplier on the terrain-UV derivatives the blade's ground-colour sample
/// uses. The ground colour is an average over a wider footprint than one
/// texel (16x = four mip levels up), so no blade inherits a single speck of
/// the soil's detail. Art-direction default, not a sourced value.
pub const GROUNDCOVER_GROUND_COLOUR_FOOTPRINT: f32 = 16.0;
/// Chroma push on the ground colour: a multiple of its OKLab chroma at
/// constant hue and lightness (1.0 = the ground's own saturation).
/// Art-direction default, not a sourced value.
pub const GROUNDCOVER_CHROMA_VIBRANCE: f32 = 1.6;
/// How much of a blade's colour source is the floor texture under its root,
/// where the ground also lists a grass record with its own colour; the rest is
/// that record's colour. Mixed in OKLab, higher at the root than at the tip so
/// the plant grows out of its ground (EXAL §12.3). A ground with no listed
/// colour takes the floor's colour whole. Art-direction defaults, not sourced
/// values.
pub const GROUNDCOVER_FLOOR_COLOUR_ROOT_SHARE: f32 = 0.8;
pub const GROUNDCOVER_FLOOR_COLOUR_TIP_SHARE: f32 = 0.35;
/// OKLab lightness below which the ground sample is "near-black": it has no
/// reliable chroma to hand on, so the blade keeps its own palette chroma
/// instead of the ground's (#6734). Art-direction default, not a sourced value.
pub const GROUNDCOVER_CHROMA_MIN_LIGHTNESS: f32 = 0.1;
/// Bisection steps `byroOklabToLinearInGamut` spends pulling a pushed chroma
/// back into the sRGB gamut (2^-6 of the chroma, far below an 8-bit step).
/// Precision of the search, not a look knob (#6734).
pub const GROUNDCOVER_GAMUT_BISECTION_STEPS: u32 = 6;
/// Offset of the meadow-scale height field's lattice (world period units), so
/// the noise does not sit on its own origin. Arbitrary decorrelation values,
/// not a look knob; any pair gives an equivalent field (#6734).
pub const GROUNDCOVER_HEIGHT_FIELD_OFFSET_X: f32 = 17.3;
pub const GROUNDCOVER_HEIGHT_FIELD_OFFSET_Y: f32 = 41.9;

// ── The light response (§12.1, §12.2, §12.5, §12.6; #4057) ──────────────
//
// Every term here is analytic — no ray, no probe, no bake step — and every
// number below is a physical quantity with a source, not a knob. §11.6, §11.7,
// §11.9 and §11.10 asked "what should this scalar be"; the answer they got is
// that three of the four are not free scalars at all once the canopy is
// modelled as what it is: a participating slab of leaves.

/// Beer–Lambert extinction coefficient `K` for a canopy of randomly oriented
/// leaves — the classic spherical leaf-angle-distribution value from
/// Monsi & Saeki (1953), still the textbook constant (Campbell & Norman,
/// *Environmental Biophysics*).
///
/// Grass is erectophile rather than spherical, so its true `K` is a little
/// lower with the sun high and a little higher with it low. The spherical
/// value is the neutral middle of that swing, and §12.5's `1/cos θ` already
/// carries the dominant part of the angular dependence.
pub const GROUNDCOVER_CANOPY_EXTINCTION_K: f32 = 0.5;
/// Leaf area per unit of canopy depth, at `d_ground == 1.0`, in inverse
/// Gamebryo units.
///
/// A dense temperate sward has a leaf area index of 3–5; taking LAI = 4 over
/// the ~10-unit canopy the default temperate species stands up
/// (`height_range` 6–14) gives 0.4 per unit. Together with `K` above this
/// makes §12.5's whole coefficient `k = K × LAD = 0.2`, so a full-density
/// sward transmits `exp(−2) ≈ 0.14` of vertical sun to the ground — which is
/// the measured order for photosynthetically active radiation reaching a
/// dense pasture floor, and the reason §11.9's "the one number between grass
/// tints the ground and grass paints a black hole" is now two numbers that
/// each have a unit and a meaning.
pub const GROUNDCOVER_CANOPY_LEAF_AREA_DENSITY: f32 = 0.4;
/// Floor on `cos θ` in §12.5's `1 / max(cos θ, ε)` path-length term.
///
/// A numerical guard, not a physical claim: it caps the traversed canopy at
/// 10× vertical, which is a sun ~5.7° above the horizon. Below that the sun
/// is reddened and dimmed by the atmosphere anyway, while an uncapped
/// `1/cos θ` drives the transmittance to zero and paints the terrain black
/// through the last minutes of every sunset.
pub const GROUNDCOVER_CANOPY_MIN_COS: f32 = 0.1;
/// Diffusivity factor: the mean `1 / cos θ` of an isotropic hemisphere, used
/// to turn §12.5's directional extinction into §12.1's ambient one.
///
/// This is Elsasser's constant from two-stream radiative transfer (`5/3`),
/// and it is why §12.1 needs **no strength parameter of its own** — the
/// answer to §11.6. Ambient occlusion and canopy shadow are the same
/// extinction through the same slab, integrated over the sky instead of along
/// the sun; a second independent "occlusion strength" scalar would be a way
/// for the two to disagree about how thick the same grass is.
pub const GROUNDCOVER_SKY_DIFFUSIVITY: f32 = 1.6666666;

/// Extinction through a blade's own thickness (§12.2), per unit of blade
/// width.
///
/// A single green leaf transmits ~5–10% of visible light (chlorophyll absorbs
/// the blue and red bands hard; the near-infrared it passes freely is not
/// rendered). `exp(−2.5 × 1.0) ≈ 0.08` puts a mid-width blade in that band,
/// and because the shader feeds this the *tapered* width the tip transmits
/// more than the base for free — which is §11.7's answer: one transmission
/// colour per species is enough, the height variation real leaves show falls
/// out of the taper rather than needing its own authored gradient.
pub const GROUNDCOVER_BLADE_TRANSMISSION_EXTINCTION: f32 = 2.5;
/// Normal-bending applied to the light vector before the transmission lobe is
/// evaluated, and the lobe's exponent — the two parameters of the
/// Barré-Brisebois & Bouchard translucency approximation (GDC 2011,
/// "Approximating Translucency for a Fast, Cheap and Convincing
/// Subsurface-Scattering Look"), inside the ranges that paper recommends
/// (distortion 0.1–0.5, power 1–16).
pub const GROUNDCOVER_TRANSMISSION_DISTORTION: f32 = 0.2;
pub const GROUNDCOVER_TRANSMISSION_POWER: f32 = 4.0;

/// Normal-incidence Fresnel reflectance of the blade cuticle (§12.6).
///
/// Derived, not chosen: plant cuticular wax has a refractive index of ~1.45,
/// so `F0 = ((1.45 − 1) / (1.45 + 1))² = 0.034`. It is a species-independent
/// property of the wax, which is why `GroundCoverSpecies::sheen` scales the
/// lobe's *amount* rather than its index.
pub const GROUNDCOVER_SHEEN_F0: f32 = 0.034;
/// Roughness of the Charlie sheen lobe (Estevez & Kulla 2017, the
/// fabric/fibre model glTF's `KHR_materials_sheen` adopted).
///
/// §11.10 asked whether one sheen scalar per species suffices. For the dry
/// case it does, and this is why: the *shape* of the lobe is a property of
/// fibres — a ribbed, curved blade — and does not vary between grasses, while
/// the amount does and is per-species. Wetness would change both, and stays
/// deferred with §12.3's weather coupling exactly as §11.10 proposed.
pub const GROUNDCOVER_SHEEN_ROUGHNESS: f32 = 0.3;

// ── Interaction displacement field (§12.4, #4058) ───────────────────────
//
// Grass that does not move when something walks through it is static scenery,
// whatever else is right about it. The field is structurally the same object
// as §8's wind: a small world-space texture centred on the camera, sampled by
// the blade vertex shader at the blade base. The difference — and the part
// that is easy to get wrong — is that it is **stateful**: accumulated and
// decayed per frame rather than re-rendered from scratch, so a trail persists
// behind a runner and fades instead of snapping upright at the boundary.

/// Field resolution, texels per side.
///
/// With the extent below this is 8 world units per texel. A human capsule is
/// 36 units across (`CharacterController::HUMAN`), so a footfall covers ~4.5
/// texels — enough for the bilinear fetch in the blade shader to draw a
/// channel with shape, and coarse enough that neighbouring blades sample
/// almost the same value and therefore part *together*, which is the whole
/// point of using a field rather than a per-blade test.
pub const GROUNDCOVER_INTERACTION_TEXELS: u32 = 256;
/// World-space extent of the field, one side.
///
/// Half an exterior cell, ~29 m. Interaction is only legible at close range —
/// a blade is 6–14 units tall — so the field does not need the 2000-unit draw
/// distance, and covering it at this resolution would cost 64× the memory to
/// animate grass nobody can see move.
pub const GROUNDCOVER_INTERACTION_UNITS: f32 = 2048.0;
/// Half-life of a disturbance, seconds.
///
/// **The recovery is the part that is easy to get wrong.** Blades snapping
/// upright the instant an entity passes reads worse than no interaction at
/// all, because it draws the eye straight to the boundary. Real grass springs
/// most of the way back in a second or two after a light pass, and a trail
/// through a tall sward lingers longer; 1.5 s is inside that range and errs
/// toward the trail, which is the half that sells the effect.
pub const GROUNDCOVER_INTERACTION_HALF_LIFE_SECONDS: f32 = 1.5;
/// Maximum bend a fully-disturbed blade takes, as a fraction of its height.
///
/// 0.9 lays the blade nearly flat without letting the Bezier tip pass through
/// the ground, which a value at or above 1 would do on a downslope.
pub const GROUNDCOVER_INTERACTION_MAX_BEND: f32 = 0.9;
/// Disturbers the host uploads per frame, nearest first.
///
/// The field is 2048 units across; 64 actors inside it is already a crowd, and
/// the compute pass costs one loop iteration per texel per disturber.
pub const GROUNDCOVER_INTERACTION_MAX_DISTURBERS: u32 = 64;
/// Compute workgroup side for the field update. No `u` suffix — used in
/// `layout(local_size_x = ...)`.
pub const GROUNDCOVER_INTERACTION_WORKGROUP: u32 = 8;

// Skinning. #3882 — re-exported rather than restated: this file's whole
// purpose is that a shared constant has one definition, and ~40 of its
// entries already resolve through `byroredux_core::`. The survey that fixes
// the ceiling at 144 (FO76 prewardress = 133) lives with the declaration in
// `byroredux_core::ecs::components::skinned_mesh`. Editing core's value used
// to leave the generated shader header stale until the renderer's own test
// suite ran; now it cannot compile out of step.
pub const MAX_BONES_PER_MESH: u32 = byroredux_core::ecs::components::MAX_BONES_PER_MESH as u32;

// Skin-compute workgroup width. Both `skin_vertices.comp` (1 invocation per
// vertex) and `skin_palette.comp` (1 invocation per bone slot) run a 1D
// 64-wide dispatch; the Rust dispatch group-count math in
// `vulkan/skin_compute.rs` (`*.div_ceil(SKIN_WORKGROUP_SIZE)`) re-exports
// this same const so the layout qualifier and the group count can't drift.
// Distinct from `WORKGROUP_X = 8` (the 2D image-pass tile width) — skinning
// is a flat 1D dispatch. Emitted with no `u` suffix so it works in the
// `layout(local_size_x = SKIN_WORKGROUP_SIZE)` qualifier. #1758 / TD7-001.
pub const SKIN_WORKGROUP_SIZE: u32 = 64;

// TSD-4.1 terrain displacement patches (#7152; `docs/engine/terrain-displacement.md`
// §3.1). A patch is a 64×64-quad lattice over one 256-unit (3.66 m) square of a
// LAND cell, 16×16 patches per cell, so the lattice step is 4 units (5.7 cm) and
// 32 lattice steps span one 128-unit LAND vertex spacing. `terrain_patch.comp`
// writes `TERRAIN_PATCH_VERTEX_COUNT` vertices per slot in place into a reserved
// mesh of the global vertex pool; `vulkan/terrain_patch.rs` reserves
// `TERRAIN_PATCH_SLOTS` of them at start-up and builds the shared lattice
// topology from the same constants.
pub const TERRAIN_PATCH_QUADS: u32 = 64;
pub const TERRAIN_PATCH_VERTS: u32 = TERRAIN_PATCH_QUADS + 1;
pub const TERRAIN_PATCH_VERTEX_COUNT: u32 = TERRAIN_PATCH_VERTS * TERRAIN_PATCH_VERTS;
pub const TERRAIN_PATCHES_PER_CELL_SIDE: u32 = 16;
/// Lattice steps per LAND vertex spacing (32): the cell's 1024-step lattice
/// over its 32 LAND quads.
pub const TERRAIN_PATCH_LATTICE_PER_LAND_SPACING: u32 =
    TERRAIN_PATCH_QUADS * TERRAIN_PATCHES_PER_CELL_SIDE / (LAND_GRID_VERTS - 1);
/// World units between lattice vertices (4.0).
pub const TERRAIN_PATCH_LATTICE_STEP: f32 =
    LAND_VERTEX_SPACING / TERRAIN_PATCH_LATTICE_PER_LAND_SPACING as f32;
/// The cell's lattice side, 1024 steps.
pub const TERRAIN_PATCH_CELL_LATTICE: u32 = TERRAIN_PATCH_QUADS * TERRAIN_PATCHES_PER_CELL_SIDE;
pub const TERRAIN_PATCH_SLOTS: u32 = 24;
/// The two-level lattice (#7152): a patch past the host's fine range draws at
/// every second lattice point — 32×32 quads at 8 units (11.4 cm), a quarter of
/// the triangles. Its vertices are the fine lattice's even ones, evaluated by
/// the same function, and a fine patch beside a coarse one snaps its odd
/// border vertices onto the coarse edge, so the levels meet without a crack.
/// Every slot reserves one mesh of each level.
pub const TERRAIN_PATCH_COARSE_STEP: u32 = 2;
pub const TERRAIN_PATCH_COARSE_QUADS: u32 = TERRAIN_PATCH_QUADS / TERRAIN_PATCH_COARSE_STEP;
pub const TERRAIN_PATCH_COARSE_VERTS: u32 = TERRAIN_PATCH_COARSE_QUADS + 1;
pub const TERRAIN_PATCH_COARSE_VERTEX_COUNT: u32 =
    TERRAIN_PATCH_COARSE_VERTS * TERRAIN_PATCH_COARSE_VERTS;
/// `TerrainPatchPush.offsets.w` packs the missing-neighbour mask in the low
/// bits and the coarse-neighbour mask above this shift (same 3×3 bit order).
pub const TERRAIN_PATCH_COARSE_MASK_SHIFT: u32 = 16;
/// #7221 — the SBT record offset a terrain patch's TLAS instance carries. The
/// renderer traces with ray queries only, so the field is otherwise always 0;
/// the ground-cover cover trace (`include/groundcover_cover.glsl`) reads it to
/// skip the patches, which are the terrain's own relief, not placed geometry.
pub const TLAS_SBT_TAG_TERRAIN_PATCH: u32 = 1;
/// One invocation per patch vertex. Emitted without the `u` suffix for the
/// `local_size_x` qualifier, like `SKIN_WORKGROUP_SIZE`.
pub const TERRAIN_PATCH_WORKGROUP: u32 = 64;
/// Edge readback samples per slot: the four border rows/columns, in the order
/// row 0, row `TERRAIN_PATCH_QUADS`, column 0, column `TERRAIN_PATCH_QUADS`.
pub const TERRAIN_PATCH_EDGE_SAMPLES: u32 = 4 * TERRAIN_PATCH_VERTS;
/// Readback words per slot: `TERRAIN_PATCH_EDGE_SAMPLES` (world Y, displacement)
/// pairs as float bits, then the slot's largest displacement (float bits, via
/// `atomicMax`) and three pad words.
pub const TERRAIN_PATCH_READBACK_WORDS: u32 = 2 * TERRAIN_PATCH_EDGE_SAMPLES + 4;

// Material kind enum (GpuMaterial.materialKind).
// Authoritative Rust-side values live in `scene_buffer/constants.rs`. #1401.
// The low-range (NIF-forwarded shader_type) values triangle.frag branches
// on are mirrored here too (#2770 / REN-D1-03, #7524): they need the same
// GLSL lockstep as the high-range engine-classified kinds below.
/// Decal slots per material — four named `GpuMaterial` fields
/// (`decalMap0Index`..`decalMap3Index`) built from the four decal indices,
/// matching `MaterialTextureSet::decals: [T; 4]` and the NIF importer's
/// `MAX_DECAL_SLOTS`. The three GLSL decal loops
/// (`ray_hit.glsl` ×2, `triangle.frag`) iterate `MATERIAL_DECAL_SLOTS` so
/// the count exists once per side of the shader boundary (#5848, the
/// #3879 lockstep class one level down).
pub const MATERIAL_DECAL_SLOTS: u32 = 4;
pub const MATERIAL_KIND_ENVMAP: u32 = 1;
pub const MATERIAL_KIND_SKIN_TINT: u32 = 5;
pub const MATERIAL_KIND_HAIR_TINT: u32 = 6;
pub const MATERIAL_KIND_MULTI_LAYER_PARALLAX: u32 = 11;
pub const MATERIAL_KIND_SPARKLE_SNOW: u32 = 14;
/// BSLightingShaderProperty type 16 — the eye environment map (#5961).
/// The iris-centred reflection reads the material's authored cubemap
/// (`envMapIndex`, the shader's EnvMap texture slot) with the reflection
/// vector derived from the packed `eyeLeftCenter`/`eyeRightCenter` +
/// `eyeCubemapScale`.
pub const MATERIAL_KIND_EYE_ENVMAP: u32 = 16;
pub const MATERIAL_KIND_GLASS: u32 = 100;
pub const MATERIAL_KIND_EFFECT_SHADER: u32 = 101;
pub const MATERIAL_KIND_NO_LIGHTING: u32 = 102;
pub const MATERIAL_KIND_FIRE_REFRACTION: u32 = 103;

// #4584 — presentation display-transform operator ids (`params.tonemapOp`,
// push constant). The authoritative consumer contract lives in
// `tonemap.rs`, which re-exports these; presentation.frag compares
// against the generated `#define`s.
pub const TONEMAP_OP_ACES: u32 = 0;
pub const TONEMAP_OP_AGX: u32 = 1;

// Explicit geometry visibility layers shared with the ECS emitter contract.
// Each TLAS instance carries exactly one category bit. `GpuLight.params.z`
// stores any union of these bits as an exactly representable f32 integer.
pub const VISIBILITY_LAYER_ARCHITECTURE: u32 =
    byroredux_core::lighting::VisibilityMask::ARCHITECTURE.bits() as u32;
pub const VISIBILITY_LAYER_STATIC_PROP: u32 =
    byroredux_core::lighting::VisibilityMask::STATIC_PROP.bits() as u32;
pub const VISIBILITY_LAYER_DYNAMIC_ACTOR: u32 =
    byroredux_core::lighting::VisibilityMask::DYNAMIC_ACTOR.bits() as u32;
pub const VISIBILITY_LAYER_FOLIAGE: u32 =
    byroredux_core::lighting::VisibilityMask::FOLIAGE.bits() as u32;
pub const VISIBILITY_LAYER_GLASS: u32 =
    byroredux_core::lighting::VisibilityMask::GLASS.bits() as u32;
pub const VISIBILITY_LAYER_EFFECT: u32 =
    byroredux_core::lighting::VisibilityMask::EFFECT.bits() as u32;
pub const VISIBILITY_MASK_ALL_OPAQUE: u32 =
    byroredux_core::lighting::VisibilityMask::ALL_OPAQUE.bits() as u32;
pub const VISIBILITY_MASK_SOLID: u32 =
    byroredux_core::lighting::VisibilityMask::SOLID.bits() as u32;
pub const VISIBILITY_MASK_FULL: u32 = byroredux_core::lighting::VisibilityMask::FULL.bits() as u32;

pub const ATTENUATION_MODEL_LEGACY_SOFT_RANGE: u32 =
    byroredux_core::lighting::AttenuationModel::LegacySoftRange as u32;
pub const ATTENUATION_MODEL_INVERSE_SQUARE: u32 =
    byroredux_core::lighting::AttenuationModel::InverseSquare as u32;
pub const WORLD_UNITS_PER_METER: f32 = byroredux_core::lighting::BETHESDA_UNITS_PER_METER;
/// Authored influence range -> compatibility cull-range multiplier (#3575
/// follow-up). `gpu_light_from_emitter` ships the *derived* value in
/// `GpuLight.position_radius.w`, so every shader that needs the authored
/// range back has to divide by this. Emitting it here keeps that recovery
/// tied to the same `byroredux_core` constant the upload multiplies by,
/// instead of four independent `0.5` literals.
pub const LEGACY_LIGHT_CULL_RANGE_MULTIPLIER: f32 =
    byroredux_core::lighting::LEGACY_LIGHT_CULL_RANGE_MULTIPLIER;
pub const ADIABATIC_FLAME_TEMPERATURE_K: f32 =
    byroredux_core::combustion::ADIABATIC_FLAME_TEMPERATURE_K;
pub const COMBUSTION_IGNITION_TEMPERATURE_K: f32 = byroredux_core::combustion::IGNITION_TEMPERATURE_K;
pub const COMBUSTION_MAX_TEMPERATURE_K: f32 = byroredux_core::combustion::MAX_TEMPERATURE_K;
pub const COMBUSTION_MAX_SPEED_MPS: f32 = byroredux_core::combustion::MAX_TRANSPORT_SPEED_MPS;
pub const COMBUSTION_FLAME_SOURCE_FLOOR_K: f32 = byroredux_core::combustion::FLAME_SOURCE_FLOOR_K;
pub const COMBUSTION_EXPLOSION_SOURCE_FLOOR_K: f32 =
    byroredux_core::combustion::EXPLOSION_SOURCE_FLOOR_K;
pub const COMBUSTION_NUCLEAR_SOURCE_FLOOR_K: f32 =
    byroredux_core::combustion::NUCLEAR_EXPLOSION_SOURCE_FLOOR_K;
pub const COMBUSTION_REACTION_RATE_PER_SECOND: f32 =
    byroredux_core::combustion::REACTION_RATE_PER_SECOND;
pub const COMBUSTION_RICH_SOOT_YIELD: f32 = byroredux_core::combustion::RICH_SOOT_YIELD;
pub const COMBUSTION_LEAN_SOOT_YIELD: f32 = byroredux_core::combustion::LEAN_SOOT_YIELD;
pub const COMBUSTION_SOOT_OXIDATION_RATE_PER_SECOND: f32 =
    byroredux_core::combustion::SOOT_OXIDATION_RATE_PER_SECOND;
pub const COMBUSTION_SOOT_SINGLE_SCATTER_ALBEDO_RGB: [f32; 3] =
    byroredux_core::combustion::SOOT_SINGLE_SCATTER_ALBEDO_RGB;
pub const COMBUSTION_SOOT_OXIDATION_START_TEMPERATURE_K: f32 =
    byroredux_core::combustion::SOOT_OXIDATION_START_TEMPERATURE_K;
pub const COMBUSTION_SOOT_OXIDATION_FULL_TEMPERATURE_K: f32 =
    byroredux_core::combustion::SOOT_OXIDATION_FULL_TEMPERATURE_K;
pub const EXPLOSION_EXPANSION_TIME_SECONDS: f32 =
    byroredux_core::combustion::EXPLOSION_EXPANSION_TIME_SECONDS;
pub const EXPLOSION_IMPULSE_DURATION_SECONDS: f32 =
    byroredux_core::combustion::EXPLOSION_IMPULSE_DURATION_SECONDS;
pub const NUCLEAR_EXPLOSION_EXPANSION_SCALE: f32 =
    byroredux_core::combustion::NUCLEAR_EXPLOSION_EXPANSION_SCALE;
pub const NUCLEAR_EXPLOSION_BUOYANCY_SCALE: f32 =
    byroredux_core::combustion::NUCLEAR_EXPLOSION_BUOYANCY_SCALE;
pub const NUCLEAR_EXPLOSION_SMOKE_MASS_SCALE: f32 =
    byroredux_core::combustion::NUCLEAR_EXPLOSION_SMOKE_MASS_SCALE;
pub const COMBUSTION_OVERPRESSURE_DISSIPATION_PER_SECOND: f32 =
    byroredux_core::combustion::OVERPRESSURE_DISSIPATION_PER_SECOND;
pub const COMBUSTION_MAX_PRESSURE_ACCELERATION_MPS2: f32 =
    byroredux_core::combustion::MAX_PRESSURE_ACCELERATION_MPS2;
pub const COMBUSTION_MAX_DILUTION_RATE_PER_SECOND: f32 =
    byroredux_core::combustion::MAX_DILUTION_RATE_PER_SECOND;
pub const COMBUSTION_VORTICITY_CONFINEMENT_SPEED_MPS: f32 =
    byroredux_core::combustion::VORTICITY_CONFINEMENT_SPEED_MPS;
pub const COMBUSTION_MAX_VORTICITY_ACCELERATION_MPS2: f32 =
    byroredux_core::combustion::MAX_VORTICITY_ACCELERATION_MPS2;
pub const COMBUSTION_TURBULENCE_COARSE_EDDY_SCALE_METERS: f32 =
    byroredux_core::combustion::TURBULENCE_COARSE_EDDY_SCALE_METERS;
pub const COMBUSTION_TURBULENCE_DETAIL_EDDY_SCALE_METERS: f32 =
    byroredux_core::combustion::TURBULENCE_DETAIL_EDDY_SCALE_METERS;
pub const COMBUSTION_TURBULENCE_COARSE_RISE_SPEED_MPS: f32 =
    byroredux_core::combustion::TURBULENCE_COARSE_RISE_SPEED_MPS;
pub const COMBUSTION_TURBULENCE_DETAIL_RISE_SPEED_MPS: f32 =
    byroredux_core::combustion::TURBULENCE_DETAIL_RISE_SPEED_MPS;
pub const COMBUSTION_AEROSOL_DISSIPATION_PER_SECOND: f32 =
    byroredux_core::combustion::AEROSOL_DISSIPATION_PER_SECOND;
pub const COMBUSTION_AEROSOL_LINGER_SECONDS: f32 =
    byroredux_core::combustion::AEROSOL_LINGER_SECONDS;
pub const COMBUSTION_AEROSOL_LIFT_ACCELERATION_MPS2: f32 =
    byroredux_core::combustion::AEROSOL_LIFT_ACCELERATION_MPS2;
pub const COMBUSTION_AEROSOL_LIFT_EXTINCTION_SCALE: f32 =
    byroredux_core::combustion::AEROSOL_LIFT_EXTINCTION_SCALE;
pub const COMBUSTION_COOLED_AEROSOL_SOURCE_TEMPERATURE_K: f32 =
    byroredux_core::combustion::COOLED_AEROSOL_SOURCE_TEMPERATURE_K;
pub const COMBUSTION_EXPLOSION_SMOKE_EXTINCTION_SCALE: f32 =
    byroredux_core::combustion::EXPLOSION_SMOKE_EXTINCTION_SCALE;
pub const COMBUSTION_FUEL_VAPOUR_REMOVAL_PER_SECOND: f32 =
    byroredux_core::combustion::FUEL_VAPOUR_REMOVAL_PER_SECOND;
pub const COMBUSTION_RADIANCE_REMOVAL_PER_SECOND: f32 =
    byroredux_core::combustion::RADIANCE_REMOVAL_PER_SECOND;
pub const COMBUSTION_THERMAL_COOLING_PER_SECOND: f32 =
    byroredux_core::combustion::THERMAL_COOLING_PER_SECOND;
pub const COMBUSTION_THERMAL_BUOYANCY_ACCELERATION_MPS2: f32 =
    byroredux_core::combustion::THERMAL_BUOYANCY_ACCELERATION_MPS2;
pub const COMBUSTION_VELOCITY_DAMPING_PER_SECOND: f32 =
    byroredux_core::combustion::VELOCITY_DAMPING_PER_SECOND;
pub const COMBUSTION_REACTION_HEAT_RESPONSE: f32 =
    byroredux_core::combustion::REACTION_HEAT_RESPONSE;
pub const FLAME_FUEL_BOUNDARY_HEIGHT_FRACTION: f32 =
    byroredux_core::combustion::FLAME_FUEL_BOUNDARY_HEIGHT_FRACTION;
pub const FLAME_REACTION_ZONE_HEIGHT_FRACTION: f32 =
    byroredux_core::combustion::FLAME_REACTION_ZONE_HEIGHT_FRACTION;
pub const FLAME_REACTION_ZONE_FADE_START_FRACTION: f32 =
    byroredux_core::combustion::FLAME_REACTION_ZONE_FADE_START_FRACTION;
pub const FLAME_SOURCE_LATERAL_SPEED_MPS: f32 =
    byroredux_core::combustion::FLAME_SOURCE_LATERAL_SPEED_MPS;
pub const FLAME_SOURCE_VELOCITY_RESPONSE_PER_SECOND: f32 =
    byroredux_core::combustion::FLAME_SOURCE_VELOCITY_RESPONSE_PER_SECOND;
pub const COMBUSTION_BFECC_ERROR_CORRECTION_STRENGTH: f32 =
    byroredux_core::combustion::BFECC_ERROR_CORRECTION_STRENGTH;
pub const COMBUSTION_BFECC_ERROR_TRACE_THRESHOLD: f32 =
    byroredux_core::combustion::BFECC_ERROR_TRACE_THRESHOLD;

// Renderer-local medium-optics approximation for point/spot in-scattering in
// the froxel injector. The sun path carries its dual-lobe asymmetry through
// `VolumetricsParams` (authored per weather record); local lights have no
// per-source phase authoring anywhere in the content, so these three replace
// the former isotropic 1/4π with a fixed soot-like lobe. Mildly forward with
// a backward back-lobe: firelit smoke glows brighter when the lamp shines
// through it toward the viewer than when it is lit from the viewer's side.
pub const COMBUSTION_LOCAL_LIGHT_PHASE_FORWARD_G: f32 = 0.35;
pub const COMBUSTION_LOCAL_LIGHT_PHASE_BACKWARD_G: f32 = -0.12;
pub const COMBUSTION_LOCAL_LIGHT_PHASE_MIX: f32 = 0.65;

// Interior shaft dust (VLM-INT-007, an engine choice like the exterior haze floor, VLM-HF-008): where the
// sun's ray has been PROVEN to pass through an authored aperture (a marked `SkyAperture` plane or a `LightShaft`
// cone), the sun term scatters off this much extra dust. A converted beam is a thin ribbon (FNV Nellis: about
// 8 m x 1.4 m, a 0.7 m sun slab) lit by a portal sun of about 1.0 through 0.01/m haze, which is physically
// right and below what an exposure-adapted frame resolves (measured, #6727). The gain exists only in the lit
// slab and only in the sun term, so it adds nothing to a dark room, follows the sun's direction and the hour, and
// is zero at night. 0.04/m is half the dust of the godray lab's room (0.08/m).
pub const INTERIOR_SHAFT_DUST_PER_METER: f32 = 0.04;
pub const INTERIOR_SHAFT_DUST_ALBEDO: f32 = 0.9;
/// Open-sky sun dust (`BYRO_SUN_DUST`) shaping by the sun's elevation sine: full strength at or below the
/// first, none at or above the second, smooth between. Flat dust washes a noon frame out entirely (measured
/// 2026-11-07), and a low sun is where a shaft reads.
pub const SUN_DUST_FULL_BELOW_SUN_SIN: f32 = 0.2;
pub const SUN_DUST_ZERO_ABOVE_SUN_SIN: f32 = 0.7;
/// How far past an alpha hole the froxel sun trace restarts its ray (VLM-SH-009), world units: enough to
/// clear the hit triangle's own plane, far below one froxel.
pub const SUN_ALPHA_STEP_BU: f32 = 0.1;

// Multiple-scattering energy compensation for the froxel in-scatter. The
// injector is single-scatter: every order >= 2 is dropped, which makes
// optically thick smoke read too dark and too contrasty against its own
// emission. Orders >= 2 are approximately isotropic and lose roughly one
// albedo per bounce, so a two-octave geometric series in the local medium's
// spectral single-scatter albedo recovers a bounded share of that energy
// without a second march. Weights are renderer-local optics shaping, not
// per-content authored values.
pub const COMBUSTION_MULTISCATTER_OCTAVE1_WEIGHT: f32 = 0.6;
pub const COMBUSTION_MULTISCATTER_OCTAVE2_WEIGHT: f32 = 0.3;

// Species phase (Phase 3, #6535). The steam lobe is the Jendersie & d'Eon 2023
// fog fit, evaluated at this effective droplet diameter (micrometres; the fit
// covers 5-50). The value is an artistic choice, not a measurement. A cell's
// species is carried by the field: a Steam source also writes its extinction
// into the optical texel's spare `w` lane, so `w / sigma_t` is the steam share
// of a cell (an albedo cannot tell them apart: authored smoke is always
// normalised to a peak albedo of 0.9). The octave eccentricity is the
// per-bounce shrink of the phase anisotropy (Unreal's documented default for
// the same Wrenninge parameter).
pub const COMBUSTION_STEAM_DROPLET_DIAMETER_UM: f32 = 10.0;
pub const COMBUSTION_OCTAVE_ECCENTRICITY: f32 = 0.5;
/// Texels across the baked phase table (`combustion_phase_bake.comp`): both
/// species' three octave lobes tabulated over the scattering angle, so
/// composite's per-sample light phase costs two fetches instead of a dozen
/// `pow`s. The axis is `sqrt(sqrt((1 - cos) / 2))`, which spends the texels on
/// the forward peak (steam's lobe is a few degrees wide); at 512 the narrowest
/// lobe spans ~35 of them.
pub const COMBUSTION_PHASE_TABLE_WIDTH: u32 = 512;

// Transported-combustion -> surface-light reduction. The froxel injector
// accumulates fixed-point radiant moments into this camera-centred grid; Rust
// drains the exact same ABI after the frame-slot fence. Keep the dimensions,
// domain, and quantization here so neither side can silently reinterpret a
// bin. 8 x 4 x 8 resolves distinct room-scale fires while keeping readback to
// 8 KiB per frame-in-flight slot (256 bins x 32 bytes).
pub const COMBUSTION_LIGHT_GRID_X: u32 = 8;
pub const COMBUSTION_LIGHT_GRID_Y: u32 = 4;
pub const COMBUSTION_LIGHT_GRID_Z: u32 = 8;
pub const COMBUSTION_LIGHT_GRID_COUNT: u32 =
    COMBUSTION_LIGHT_GRID_X * COMBUSTION_LIGHT_GRID_Y * COMBUSTION_LIGHT_GRID_Z;
pub const COMBUSTION_LIGHT_HALF_EXTENT_XZ_METERS: f32 = 32.0;
pub const COMBUSTION_LIGHT_HALF_EXTENT_Y_METERS: f32 = 16.0;
// 1/4096 radiant-intensity resolution keeps the 1e-3 irradiance cutoff
// representable even for centimetre-scale test scenes. Per-invocation values
// are still capped to 16 intensity units by the shader's 65535-word guard;
// bins accumulate those bounded contributions in u32.
pub const COMBUSTION_LIGHT_FIXED_SCALE: f32 = 4096.0;
// Luminous volume needs finer resolution: 1/65536 m^3 is a ~2.4 cm sphere.
pub const COMBUSTION_LIGHT_VOLUME_FIXED_SCALE: f32 = 65536.0;

// Shared by combustion_light_from_moment and the standalone candidate decoder.
pub const COMBUSTION_LIGHT_CUTOFF_IRRADIANCE: f32 = 1.0e-3;

pub const COMBUSTION_LIGHT_MIN_RANGE_METERS: f32 = 0.25;

pub const COMBUSTION_LIGHT_MAX_RANGE_METERS: f32 = 64.0;

/// `pointSpotAtten` treats half the uploaded cull radius as the physical
/// inverse-square reach and uses the second half as a smooth cull window.
pub const COMBUSTION_LIGHT_RANGE_EXTENSION: f32 = 2.0;

/// Art-directed gain for converting the transported fire field into a point
/// light. The moment is a froxel-integrated, escape-weighted source, while
/// the surface path evaluates it as one inverse-square emitter. Without this
/// calibration the flame is visible but contributes almost no room light.
/// Keep this separate from the volumetric emission so fire visibility and
/// surface illumination can be tuned independently.
pub const COMBUSTION_SURFACE_LIGHT_BOOST: f32 = 4.0;

const _: () = {
    assert!(COMBUSTION_LIGHT_GRID_COUNT == 256);
    assert!(COMBUSTION_LIGHT_FIXED_SCALE > 0.0);
    assert!(COMBUSTION_LIGHT_VOLUME_FIXED_SCALE > 0.0);
};

// Shared direct-shadow distance contract. These values apply to every
// environment; cell kind may change light sources and GI inputs, never the
// direct-light shadow reach. The trace distance covers the complete fade
// interval so the last shadowed samples taper out instead of ending early.
pub const SHADOW_FADE_START: f32 = 8_000.0;
pub const SHADOW_FADE_END: f32 = 12_000.0;
pub const DIRECTIONAL_SHADOW_TRACE_DISTANCE: f32 = SHADOW_FADE_END;

// Far-sun shadow pass tunables (RCG-CON-004). These are the bare literals
// that the far_sun_shadow.comp and triangle.frag shaders currently embed
// directly; adding them here makes the doc prose precise and enables
// compile-time checks.
pub const FAR_SUN_REACH: f32 = 8_000.0;
pub const FAR_SUN_MAX_TAPS: u32 = 48;
// The fade interval over which the screen‑space taper runs. The
// triangle.frag ramp is `SHADOW_FADE_END  →  SHADOW_FADE_END + FAR_SUN_RAMP_WIDTH`.
pub const FAR_SUN_RAMP_WIDTH: f32 = 600.0;

// The march's end fade, in tap numbers: a hit fades out between these two
// taps so the search ends without an edge. Not distances.
pub const FAR_SUN_TAP_MIN: f32 = 40.0;
pub const FAR_SUN_TAP_MAX: f32 = 48.0;

// Bias and thickness fractions (per‑ray‑depth multipliers) that the shaders
// clamp to fixed ranges. These mirror the inline constants in
// far_sun_shadow.comp lines 59‑60.
pub const FAR_SUN_BIAS_FRAC: f32 = 0.0015;
pub const FAR_SUN_THICKNESS_FRAC: f32 = 0.025;

const _: () = {
    assert!(SHADOW_FADE_START >= 0.0);
    assert!(SHADOW_FADE_START < SHADOW_FADE_END);
    assert!(DIRECTIONAL_SHADOW_TRACE_DISTANCE >= SHADOW_FADE_END);
    assert!(FAR_SUN_REACH > 0.0);
    assert!(FAR_SUN_MAX_TAPS > 2);
    // The end fade covers the last taps; below the first tap it would zero every hit.
    assert!(FAR_SUN_TAP_MIN > FAR_SUN_MAX_TAPS as f32 / 2.0);
    assert!(FAR_SUN_TAP_MIN < FAR_SUN_TAP_MAX);
    assert!(FAR_SUN_TAP_MAX <= FAR_SUN_MAX_TAPS as f32);
};

// Vulkan's instance mask is eight bits. Pin the complete cross-CPU/GPU
// contract and make accidental layer collisions a compile-time failure.
const _: () = {
    assert!(VISIBILITY_MASK_FULL <= 0xFF);
    assert!(VISIBILITY_MASK_FULL.count_ones() == 6);
    assert!(VISIBILITY_MASK_ALL_OPAQUE & VISIBILITY_LAYER_GLASS == 0);
    assert!(VISIBILITY_MASK_SOLID == VISIBILITY_MASK_ALL_OPAQUE | VISIBILITY_LAYER_GLASS);
    assert!(VISIBILITY_MASK_SOLID & VISIBILITY_LAYER_EFFECT == 0);
    assert!(
        VISIBILITY_MASK_FULL
            == VISIBILITY_MASK_ALL_OPAQUE | VISIBILITY_LAYER_GLASS | VISIBILITY_LAYER_EFFECT
    );
};

// Glass / IOR ray-work telemetry. GLASS_RAY_COST is the tier-0 estimate
// (one optional reflection + three refraction queries); the shader records
// two more estimated queries per adaptive quality tier as the budgeted
// march count grows (tiers grant 2→8 ray-pair opportunities; a single
// shadow-transport march's interface depth stays fixed at
// shadow_transport.glsl's shader-local MAX_GLASS_INTERFACES = 4 — #5848). GLASS_RAY_BUDGET is the tier-3 ceiling that
// `AdaptiveRayBudget::settings_for_tier` (ray_budget.rs) derives every
// tier's `glass_ray_limit` from (tiers 0-2 are /8, /4, /2 of this value) —
// #2686 / SAFE-D7-01 closed the prior state where the tier table was four
// independent literals that only happened to match this constant. The
// atomic counter itself is deliberately not a per-fragment admission pool:
// unordered winners split alpha glass between IOR and Fresnel paths and
// create permanent stipple. The controller chooses one coherent quality
// tier for the next frame instead; `glass_ray_limit` is retained in the
// GPU-side ABI for telemetry comparison only.
pub const GLASS_RAY_BUDGET: u32 = 2_097_152;
pub const GLASS_RAY_COST: u32 = 4;

// #3879 / TD7-2026-09-05-01 — the rest of the `GpuRayBudget` quality
// contract, on the same footing `GLASS_RAY_BUDGET` got in #2686.
//
// `AdaptiveRayBudget::settings_for_tier`'s tier-3 arm picks the values the
// CPU uploads; each consuming shader needs a *compile-time* ceiling for its
// bounded loop that is >= that tier-3 value. Before this, every one of these
// was an independently hand-typed GLSL literal — and the runtime clamp
// repeated it a second time on the next line (`clamp(rayBudget
// .directShadowSamples, 1u, 8u)` sat directly under `const int
// MAX_SHADOW_RAYS = 8;`). Raising a tier-3 value in ray_budget.rs was a
// silent no-op: the shader clamped the uploaded value back down to its own
// literal and the suite stayed green, because the guards asserted shader
// *source text* rather than the CPU/GPU relationship.
//
// These are emitted unsuffixed so a site can spell the type it needs
// (`int(MAX_PATH_SEGMENTS)` / `uint(MAX_PATH_SEGMENTS)`); GLSL treats a bare
// integer literal as `int`, so the uint clamps must cast explicitly.
pub const MAX_DIRECT_SHADOW_SAMPLES: u32 = 8;
pub const MAX_PATH_SEGMENTS: u32 = 6;
pub const MAX_SHADED_HITS: u32 = 2;
pub const MAX_FROXEL_LIGHTS: u32 = 8;

// The top adaptive quality tier. `settings_for_tier`'s `_ =>` arm is this
// tier, and `observe`'s escalation stops at `self.tier < MAX_RAY_QUALITY_TIER`.
pub const MAX_RAY_QUALITY_TIER: u32 = 3;

// The glass interface allowance grows by two estimated queries per quality
// tier, from 2 at tier 0 — so the tier-3 ceiling is `2 + 2 * 3`. This was a
// second independent literal (`const int MAX_REFRACT_PASSTHRUS = 8;`) with
// the tier count baked into it, which is why raising MAX_RAY_QUALITY_TIER
// alone would not have widened it.
pub const MAX_REFRACT_PASSTHRUS: u32 = 2 + 2 * MAX_RAY_QUALITY_TIER;

// First-bounce GI candidate pool. The shader ranks these locally, then stops
// after the first two VISIBLE contributors. Keeping eight candidates avoids a
// black bounce when the strongest one or two lamps are behind a wall without
// paying eight shadow rays on the common path.
pub const GI_HIT_LIGHT_CAP: u32 = 8;

// The "first two VISIBLE contributors" the comment above describes. #3880 —
// this was prose here and a separate hardcoded `const uint
// GI_VISIBLE_LIGHT_CAP = 2u;` in `include/lighting.glsl`, with no mechanical
// link between them; the provenance gate could not see it because include
// files were never scanned. Editing one and not the other changed what the
// pool means without changing what it does.
//
// #4017 — the consumer named above was `giHitIrradiance`, which had had no
// caller since `f8efde63` (2026-07-29) and has been deleted. The live
// consumer is `triangle.frag`'s `visibleLightLimit` at the
// `pathHitRadiance` call site, which #4017 repointed from a bare `2u` at
// the same time. Retuning this value now changes what renders; before, it
// changed nothing.
pub const GI_VISIBLE_LIGHT_CAP: u32 = 2;

// Mesh-ID G-buffer attachment (`R32_UINT`) ABI. Bit 31 is the
// ALPHA_BLEND_NO_HISTORY flag: when set, the low 31 bits switch into the
// alpha draw-index namespace and TAA/SVGF must treat the pixel as having no
// stable temporal history. Masking the bit off before comparing can alias
// unrelated surfaces, which is why `stableMeshIdsMatch` rejects rather than
// masks.
//
// #3881 — this is a genuine cross-CPU/GPU attachment contract, and it had no
// Rust-side definition at all: `scene_buffer/constants.rs`,
// `vulkan/context/helpers.rs` and `vulkan/pipeline.rs` each described the bit
// in prose, three independent restatements of a value with no code to point
// at. On the GLSL side it was declared once in `include/mesh_id.glsl` and
// hand-typed at five more sites, including the shader that *writes* it.
pub const MESH_ID_NO_HISTORY_BIT: u32 = 0x8000_0000;

// The complement — the stable-ID lane. Was `0x7FFFFFFFu` written out three
// times and never expressed as the complement of the bit above.
pub const MESH_ID_STABLE_MASK: u32 = !MESH_ID_NO_HISTORY_BIT;

// Chroma-preserving luminance ceiling for the complete one-pixel bounded-path
// sample before it enters SVGF. A single secondary GGX hit can line up with a
// point light's delta direction and produce a mathematically valid but extreme
// value at 1 spp; the temporal/spatial filters cannot average that heavy tail
// before it becomes a large low-frequency stain. Keep ordinary bounce energy
// untouched and bound only the outlier tail at the denoiser boundary.
//
// M-LIGHT RLT-GI-011 (2026-11-02): PI, was 1.0. Path hits now shade emitters
// in the primary lobe's non-/PI Lambert convention, so ordinary bounce
// samples are PI x their old values; at 1.0 the clamp cut ordinary bounce
// energy, against its own stated intent. PI keeps the same tail in the same
// units. Its bias is published by A7 (`--rt-test-no-gi-clamp`, RLT-GI-006).
pub const GI_SAMPLE_LUMINANCE_CLAMP: f32 = std::f32::consts::PI;

// Radiance cache level scheme (Radiance Cache and GI Coverage PRD,
// docs/prd/radiance-cache-gi-coverage.md; design docs/engine/radiance-cache.md).
// Level selection uses camera distance alone on a logarithmic series
// (RCG-LOD-001/-003/-004/-005); sceneScale, logarithmBase, and levelBias are
// the three named constants. SCENE_SCALE is the minimum voxel edge (RCG-LOD-004):
// 17.5 BU, 25 cm at 70 BU per metre. LEVEL_BIAS is the distance from which the
// levels climb, SCENE_SCALE / 0.05, 350 BU (5 m). From there on a voxel's edge is
// 0.0125 to 0.05 of its distance from the camera (the RCG-LOD-001 band, 2026-12-17);
// the 2026-12-13 refit (64, 4, 8) held no band, 2.6 to 6,630 over 5 to 400,000 BU.
pub const RADIANCE_CACHE_SCENE_SCALE: f32 = 17.5;
pub const RADIANCE_CACHE_LOGARITHM_BASE: f32 = 4.0;
pub const RADIANCE_CACHE_LEVEL_BIAS: f32 = 350.0;

// Radiance cache resolve (RCG-UPD-002): the two named knobs of the resolve pass.
// `STALE_FRAMES` is the eviction age: an entry no update path wrote for more
// than this many frames is evicted. It is written into the cache header word
// `cacheStaleFrames` each frame. `HISTORY_CAP` bounds the sample count one
// entry folds into its running average, so the blend weight of a new sample
// never falls below `1 / HISTORY_CAP` and the cache keeps following the scene.
// `STALE_FRAMES` is 8. It carried 4 until the occupancy measurement
// (docs/audits/RCG_phase1_miss_share_2026-12-21.md): on an FNV radius-12 exterior at tier 2
// a level-0 or level-1 voxel is landed on by few update paths in a frame, and at 4 frames
// 12.0% of lookups missed; at 8 frames 7.3% did, with 23.4k of 2^20 slots occupied and no
// measured cost. The reconvergence frame count RCG-UPD-002 publishes does not yet reflect it.
// `HISTORY_CAP` is a starting value, not a measured one: the Phase 1 numbers
// (the RCG-UPD-002 reconvergence frame count, the RCG-VAL-003 variance budget)
// are what set it.
pub const RADIANCE_CACHE_STALE_FRAMES: u32 = 8;
pub const RADIANCE_CACHE_HISTORY_CAP: u32 = 16;

// Caustic accumulation
pub const CAUSTIC_FIXED_SCALE: f32 = 65536.0;

// Compute workgroup sizes (bloom, volumetrics, SSAO, TAA)
pub const WORKGROUP_X: u32 = 8;
pub const WORKGROUP_Y: u32 = 8;
pub const WORKGROUP_Z: u32 = 8;

// Clustered light culling thread count (one warp/wavefront wide on
// every IHV: NVIDIA = 32, AMD = 64 wavefront but a 32-thread workgroup
// still maps cleanly to half a wave, Intel = 8/16/32 SIMD width
// negotiates fine at this size). Consumed by `cluster_cull.comp` via
// the `#include`d `#define` for both `layout(local_size_x = ...)` and
// the thread-strided light scan loop. Omitted `u` suffix on the
// generated `#define` so it can be used in the layout qualifier
// (GLSL allows int literals but not `uint` literals there).
pub const THREADS_PER_CLUSTER: u32 = 32;

// M58 — bloom contribution coefficient. 0.15 is a hand-tuned perceptual
// constant (tuned down from 0.20 on Prospector saloon: sun-lit windows +
// chandelier globes were producing halos that bled too far across
// walls), chosen so Bethesda's LDR-authored emissives (0–1 monitor-space
// range, not HDR cd/m²) read as obviously bloomed without flooding dim
// surfaces.
//
// It is NOT tuned to cancel the upsample pyramid's own DC gain (see
// `bloom_upsample.comp`'s #1275 note) — that additive, non-renormalised
// up-chain carries an inherent ~5× DC gain at mip 0 for a
// spatially-uniform bright source. The two effects compose rather than
// cancel: the 5× (pyramid) × 0.15 (this constant) = 0.75× figure below
// is the UN-THRESHOLDED DC bound; since `62a09fd9`,
// `bloom_downsample.comp`'s `DownsampleParams::bright_pass` applies
// `BLOOM_THRESHOLD`'s soft knee first, so the intensity multiplies the
// knee-filtered pyramid — a highlight-selective glow, with the measured
// effective sky contribution ~1.01× post-knee (see `BLOOM_THRESHOLD`
// below). Absorbing the 5× gain down to Frostbite SIGGRAPH 2015's 0.04
// reference (which assumes a renormalised, unit-gain pyramid) would take
// ≈0.008, not 0.15 — this constant is doing LDR-authoring compensation,
// not gain cancellation.
//
// Consumed by `bloom_apply.comp` (`scene.rgb + bloom * BLOOM_INTENSITY`)
// via the `#include`d `#define`; `composite.frag` mentions it in
// comments only. Rust reads the same generated `BLOOM_INTENSITY`. The global HDR
// emissive boost that would make this compensation unnecessary is named
// once, in `BLOOM_THRESHOLD`'s note below — see
// `feedback_color_space.md` for the policy discussion.
pub const BLOOM_INTENSITY: f32 = 0.15;

// M58 / sky-overdrive fix — bloom bright-pass knee.
//
// Measured defect (Skyrim SE, Tamriel 5,-24, weather `SkyrimCloudy`,
// deterministic `--camera-pos 5000,10500,-49000` capture): the sky
// rendered at a uniform linear 0.57-0.91 with its authored
// zenith->horizon gradient compressed to ~4% and the authored blue hue
// (WTHR zenith `[0.161, 0.380, 0.459]`, R/B = 0.35) washed to near-white
// (R/B = 0.81). Sampling the pre-bloom scene through the
// `composite_term` debug view and the post-bloom frame at the same
// camera isolated it: pre-bloom zenith `(0.335, 0.477, 0.539)`,
// post-bloom `(0.572, 0.822, 0.914)` — a flat **1.71x** multiply on all
// three channels, against the 1.75x that `BLOOM_INTENSITY`'s own
// derivation above predicts for a spatially-uniform source.
//
// That is bloom behaving exactly as documented, on content it was never
// meant to touch. With no bright-pass anywhere in the chain, the pyramid's
// "local blurred average" over a large uniform region converges to the
// region's own value, so `scene += bloom * BLOOM_INTENSITY` degenerates
// from a highlight glow into a **pure gain** — and the sky is the largest
// uniform bright region any exterior frame has. ACES then compresses the
// result into its shoulder, which is what destroys both the gradient and
// the hue: the defect is not that the sky is bright, it is that the sky is
// multiplied into the part of the curve that cannot represent it.
//
// The knee is a Karis/Jimenez soft threshold applied ONCE, when the
// pyramid is seeded from the scene (mip 0 of the down-chain); deeper
// levels must not re-apply it or the curve compounds per level.
// `DownsampleParams::bright_pass` carries the per-level enable.
//
// Values are chosen against the measured scene, not by feel:
//   * diffuse sky body measures 0.33-0.71 pre-bloom, so it must sit
//     below the knee's upper edge;
//   * the sun disc reaches `sun_color * sun_intensity * sun_glare` plus
//     the sky behind it (~1.8 for this weather), so it must sit above it.
// `THRESHOLD +/- KNEE` = [0.5, 1.5] separates them: the sky retains ~3%
// of its bloom (gain 1.71x -> ~1.02x) while the disc retains ~44%.
//
// Bethesda's LDR-authored emissives (0-1 monitor-space, the range
// `BLOOM_INTENSITY` was hand-tuned for) land in the knee's lower half and
// keep ~12% rather than the full broadband lift. That is a deliberate,
// visible reduction: they are 0-1 content being read as scene radiance,
// and the real fix is the global HDR emissive boost that
// `feedback_color_space.md` and `BLOOM_INTENSITY`'s note above both
// already name. Compensating for it here by dropping the threshold would
// only reinstate the sky gain this constant exists to remove.
// SKYAL volumetric cloud layer (`include/clouds.glsl`). Method follows
// Schneider & Vos, "The Real-Time Volumetric Cloudscapes of Horizon:
// Zero Dawn", SIGGRAPH 2015 Advances in Real-Time Rendering. Each value
// below is cited per constant (Schneider & Vos unless noted; the MS
// falloffs cite Skybolt as a secondary reference with owner sign-off) —
// the in-shader shape literals that are NOT here (height-gradient
// breakpoints, erosion strengths, advection/wind scales) are uncited and
// recorded as such in skyal.md §2.3 "Still open" (#4314).
//
// Shell altitudes in metres. The reference layer is 1.5 km base / 5 km
// top, which is the ordinary cumulus band.
pub const CLOUD_LAYER_BOTTOM: f32 = 1500.0;
pub const CLOUD_LAYER_TOP: f32 = 5000.0;
/// Planet radius in metres — the real one. The cloud layer is a spherical
/// shell rather than a plane so it curves away at the horizon instead of
/// terminating at an edge, which is what the UV-projected cloud planes
/// could never do (they need a `smoothstep` horizon fade to hide their
/// projection singularity).
pub const CLOUD_PLANET_RADIUS: f32 = 6_371_000.0;
/// Cheap-sample budgets for the adaptive cloud march (`clouds.glsl`).
/// Schneider & Vos 2015, slide 80: "we start with an initial potential 64
/// samples and end with a potential 128 at the horizon", because the ray
/// through the shell lengthens toward the horizon. The cheap step is the
/// ray length divided by this budget, interpolated on `dir.y`.
pub const CLOUD_CHEAP_SAMPLES_ZENITH: u32 = 64;
pub const CLOUD_CHEAP_SAMPLES_HORIZON: u32 = 128;
/// Hard bound on march iterations per ray. Derived so it never truncates
/// the adaptive march: cheap steps and cheap-capped full steps together
/// cover the ray once (<= 129); each cheap->full transition re-covers at
/// most one cheap step (<= 129 more); step-backs number <= 129; and
/// mean-free-path-limited full steps each add optical depth 1, so the
/// march exits (T < 0.01, depth ~4.6) after ~5 of them. That totals ~392;
/// 512 bounds it with margin. It is a loop bound, not an appearance knob.
pub const CLOUD_MAX_MARCH_ITERATIONS: u32 = 512;
/// How the view march searches for a cloud's surface after a cheap sample
/// finds one, and the longest step it takes inside cloud, both against the
/// cheap step (`clouds.glsl`). Chosen against a march with eight times the
/// samples and 32 sun samples: this pair renders almost the same.
pub const CLOUD_REFINE_SUBSTEPS: f32 = 4.0;
pub const CLOUD_IN_CLOUD_STEP_CAP: f32 = 0.5;
/// Self-shadow samples toward the sun per full view sample: six, per
/// Schneider & Vos 2015 slide 89 ("6 light samples per march"). They are
/// spaced geometrically from one mean free path out to the shell's top
/// (see `clouds.glsl`), not evenly, because even spacing aliased.
pub const CLOUD_LIGHT_STEPS: u32 = 6;
/// Two-lobe cloud phase function (`clouds.glsl` `cloud_phase`). Values from
/// Hillaire 2016, "Physically Based Sky, Atmosphere and Cloud Rendering in
/// Frostbite" (SIGGRAPH 2016 PBS course), slides 36/38: "2-lobe HG phase
/// with g0=0.8, g1=-0,5 and lerp=0.5". The forward lobe gives the silver
/// lining; the backward lobe keeps clouds lit when the sun is behind the
/// viewer. They replace an unsourced `max(HG(0.8), 0.7 * HG(-0.15))`.
pub const CLOUD_PHASE_G0: f32 = 0.8;
pub const CLOUD_PHASE_G1: f32 = -0.5;
pub const CLOUD_PHASE_BLEND: f32 = 0.5;
/// Multiple-scattering octaves (`clouds.glsl`). Method: Wrenninge et al.,
/// "Oz: The Great and Volumetric", SIGGRAPH 2013, as applied to clouds by
/// Hillaire 2016 course notes §5.8, Eq. 19-20 (p. 41) — N single-scattering
/// octaves summed, octave n using scattering × a^n and extinction × b^n.
/// Energy-conserving only while a <= b (§5.8). The phase takes c^n too, but on
/// its eccentricity g here, where Eq. 20 as printed scales the angle,
/// p(θ × c^n). Scaling g is the form attributed to Wrenninge's talk, which
/// has not been read: unverified.
///
/// N = 3: Hillaire's Figure 40 shows N=1 (single), N=2 (multi) and N=3 as
/// "exaggerated multi scattering". N = 3 lit cumulus interiors 3-4 levels
/// (8-bit) above N = 2 and left the sunlit rim unchanged; the owner chose it
/// with `CLOUD_POWDER_DEPTH_SCALE` on 2026-12-08 (SKYAL §2.6.6). The sun
/// calibration divides by the sum of a^n, so the extra octave does not raise
/// a thin cloud above a white surface.
pub const CLOUD_MS_OCTAVES: u32 = 3;
/// a, b, c. Hillaire publishes no values (§5.8); the Oz talk has not been
/// read. 0.5 for all
/// three is Skybolt's open-source implementation ("Rendering Planetwide
/// Volumetric Clouds in Skybolt", Prograda 2021), which cites the same method
/// and describes 0.5 as a falloff that "looks fine" — i.e. a secondary,
/// tuned reference, adopted with the project owner's explicit sign-off
/// (2026-09-13) rather than a primary citation. Satisfies a <= b.
pub const CLOUD_MS_SCATTERING_FALLOFF: f32 = 0.5;
pub const CLOUD_MS_EXTINCTION_FALLOFF: f32 = 0.5;
pub const CLOUD_MS_ECCENTRICITY_FALLOFF: f32 = 0.5;
/// Cloud extinction coefficient at density 1, per metre (`clouds.glsl`).
///
/// Hillaire 2016 course notes §5.2, citing Hess, Koepke & Schult 1998
/// ("Optical Properties of Aerosols and Clouds: The Software Package OPAC"):
/// measured water clouds have single-scattering albedo 1 and extinction in
/// [0.04, 0.06] m^-1 for stratus and [0.05, 0.12] m^-1 for cumulus at 550 nm,
/// so sigma_s = sigma_t. The layer is the cumulus band (1.5-5 km), so the
/// cumulus range applies.
///
/// The march's density field runs [0, 1] after the coverage remap, height
/// gradient and erosion, so density 1 is mapped to the top of the measured
/// cumulus range. Density is then the fraction of the densest measured
/// cumulus, and eroded edges and thin cloud fall naturally through the rest
/// of the range and below it. It replaces an unsourced 0.0016 — about 75x
/// too optically thin.
pub const CLOUD_EXTINCTION_PER_METER: f32 = 0.12;
/// Altitude in metres of the shell the authored WTHR cloud textures are drawn
/// on (`sky.glsl` `sky_upper_cloud_plane`), above the volumetric deck.
///
/// The textures are the games' own cloud art; the volumetric march is the low
/// deck in front of them. WMO International Cloud Atlas (2017), "Étages":
/// high-étage clouds (cirrus, cirrocumulus, cirrostratus) occur at 5-13 km in
/// temperate regions. 9 km is that range's midpoint, and it clears
/// [`CLOUD_LAYER_TOP`], so the plane is always behind the deck. At the zenith
/// the shell maps to the same UVs the former flat `dir.xz / dir.y` plane did.
pub const CLOUD_UPPER_PLANE_ALTITUDE: f32 = 9000.0;
/// How fast the wind carries clouds over the ground, m/s: the "near real
/// life" figure chosen with the user (2026-10-26). Not an authored value: the
/// Creation Kit gives WTHR wind speed only as a unitless 0-1 ("how windy it
/// is", `GetWindSpeed`), and the textured layers' scroll rates are UV per
/// second with no notion of altitude.
///
/// Two consumers, one figure:
/// * the textured WTHR layers on the upper shell are capped at it
///   (`cap_cloud_layer_drift`, `systems/weather.rs`). Their legacy rates are
///   ~1 700 m/s on the 9 km shell, so every textured layer under any wind
///   drifts at this cap;
/// * the volumetric deck travels at it under full wind (byte 255) and rises to
///   it linearly from a 10 m/s calm floor (`advance_deck_drift`,
///   `systems/weather.rs`, integrated on the host since #6939 and read by
///   `clouds.glsl` `cloud_wind_offset`). Over the vanilla WTHR records
///   (2026-11-11 scan of each master's DATA byte 0) that is about 11 m/s at the
///   Oblivion and Skyrim median weathers (byte 25), 12 m/s at FO3's and FNV's
///   (50), 15 m/s at FO4's (115) and 17 m/s in the strongest non-FX storms
///   (~178). A storm-morphology deck travels up to 1.7x faster
///   (`cloud_field_xz`).
pub const CLOUD_MAX_DRIFT_M_PER_S: f32 = 20.0;
/// Horizontal (at fair-weather morphology) and vertical frequency of the base
/// cloud-shape lookup and its weather map, per metre (`clouds.glsl`). The
/// volume tiles, so the field repeats every 1 / 0.00008 = 12.5 km. Predates
/// the sourced SKYAL pass and is not yet justified (skyal.md §2.3).
pub const CLOUD_BASE_NOISE_FREQUENCY: f32 = 0.00008;
/// Frequency of the high-frequency erosion lookup, per metre (`clouds.glsl`).
/// Same provenance as [`CLOUD_BASE_NOISE_FREQUENCY`].
pub const CLOUD_DETAIL_NOISE_FREQUENCY: f32 = 0.0009;
/// The share of the base volume's Worley fBm (its web, `1 - fbm`) taken out of
/// the Perlin-Worley channel to form the base cloud shape (SKYAL §2.6.4, after
/// Schneider & Vos 2017 slide 36). 1 is the slide's full remap; the value is
/// ours, chosen against the capture sheet.
pub const CLOUD_BASE_BILLOW_EROSION: f32 = 0.5;
/// How far above the column threshold the weather map reaches full local
/// coverage. Chosen by sweeping the Phase 0 measurements (SKYAL §2.6.1): wider
/// leaves fair skies nearly empty, narrower fills them.
pub const CLOUD_COLUMN_RAMP: f32 = 0.07;
/// The share of the cloud layer a cumulus stands in, over a column at the edge
/// of the weather map's cloud and over a full one (`cloud_top_fraction`). Of
/// the 3.5 km layer: about 175 and 525 m. Engine choices: the owner judged
/// 0.5-1.5 km far too tall, so fair cumulus are flattened.
pub const CLOUD_CUMULUS_TOP_MIN: f32 = 0.05;
pub const CLOUD_CUMULUS_TOP_MAX: f32 = 0.15;
/// The second weather-map lookup (`cloud_column_coverage`): its frequency as a
/// share of the base's, and its offset in tiles. 3/4 repeats every 16.7 km
/// against the base's 12.5 km, so the pair repeats where the drift wraps.
pub const CLOUD_WEATHER_SECOND_SCALE: f32 = 0.75;
pub const CLOUD_WEATHER_SECOND_OFFSET_U: f32 = 0.37;
pub const CLOUD_WEATHER_SECOND_OFFSET_V: f32 = 0.61;
/// Frequency of the swirl lookup, per metre: a whole number of periods (16) in
/// the drift's wrap distance.
pub const CLOUD_CURL_FREQUENCY: f32 = 0.00032;
/// How far the swirl displaces the erosion lookup at the cloud base, metres.
/// An engine choice.
pub const CLOUD_CURL_STRENGTH_M: f32 = 180.0;
/// How far downwind the top of the deck leans over its base at full authored
/// wind, metres. An engine choice (2017 slide 45 leans by wind, unnumbered).
pub const CLOUD_MAX_LEAN_M: f32 = 600.0;
/// Frequency of the lookup that creases cumulus into lumps, per metre, into the
/// base volume's three Worley channels: cells of about 260, 130 and 65 m, a
/// size fair-weather depths can show. A whole number of periods (24) in the
/// drift's wrap distance.
pub const CLOUD_LUMP_FREQUENCY: f32 = 0.00048;
/// Density cut from a crease. Strength, threshold and the ambient weight below
/// are engine choices, tuned against the capture sheet.
pub const CLOUD_LUMP_STRENGTH: f32 = 0.9;
/// How far from a Worley cell centre the crease starts: cutting from the centre
/// out shrank the clouds by two fifths.
pub const CLOUD_LUMP_CREASE: f32 = 0.35;
/// Weights for the three Worley fBm octaves (cells at 8/16/32 cells → ~260/130/65 m),
/// shared by the host's `billow_fbm` (detail volume R channel) and the shader's
/// `dot(…, CLOUD_WORLEY_FBM_WEIGHTS)` recombination of GBA at three sites. Kept
/// in lockstep so retuning the host weights can't desync the shader's recipe.
pub const CLOUD_WORLEY_FBM_WEIGHTS: [f32; 3] = [0.625, 0.25, 0.125];
/// How much of the sky light a point deep in a cumulus loses.
pub const CLOUD_AMBIENT_OCCLUSION: f32 = 0.65;
/// The share of the cloud layer sheet cloud stands in: about 630 m. This and
/// the sheet values below are engine choices, tuned against the preview and
/// capture sheets.
pub const CLOUD_SHEET_TOP: f32 = 0.18;
/// Frequency of the sheet's masses, per metre: broad swells about 1.25 km
/// across with heads of 625 m and less. A whole number of periods (10) in the
/// drift's wrap distance.
pub const CLOUD_SHEET_FREQUENCY: f32 = 0.0002;
/// A sheet's density where its mass is thinnest, against 1 where thickest.
pub const CLOUD_SHEET_THIN_DENSITY: f32 = 0.3;
/// How a sheet opens (`cloud_base_shape`), at every coverage: the sheet mass a
/// column must beat where the weather map stands at the host's threshold, and
/// how much that mass falls for each unit of map above it. An edge rises over
/// 0.3 of mass, so the slope sets how wide an edge is. Read through
/// `CLOUD_COLUMN_RAMP` and a shortfall of coverage, which are a step for a
/// sheet, an edge rose to 600 m of depth in about 85 m and a small cloud stood
/// as tall as a large one; at this slope it takes about 500 m. That read also
/// blended toward a full deck by the stratiform share, a function of coverage:
/// a type 0 deck went from 68% to 100% opaque between coverage 0.70 and 0.75.
/// Engine choices, set against the section harness and the capture sheet
/// (SKYAL §2.6.6, #7940).
pub const CLOUD_SHEET_OPENING: f32 = 0.5;
pub const CLOUD_SHEET_OPENING_SLOPE: f32 = 3.0;
/// `CLOUD_COLUMN_RAMP` for sheet weather.
pub const CLOUD_SHEET_RAMP: f32 = 0.4;
/// How far the thickest mass hangs below the thinnest, as a share of the layer.
pub const CLOUD_SHEET_HANG: f32 = 0.05;
/// Sky light under the thinnest and the thickest mass, against 1 for the mean.
/// A sheet's colour is nearly all sky light (`CLOUD_SHEET_SUN` takes a tenth of
/// the sun), and this is most of what shades it: at 1.6 and 0.65 a stratus held
/// a quarter of a cumulus's shading structure and read as flat (SKYAL §2.6.6,
/// #7940). Engine choices, set against the shading harness and the capture sheet.
pub const CLOUD_SHEET_BRIGHT: f32 = 2.0;
pub const CLOUD_SHEET_DARK: f32 = 0.5;
/// The share of that contrast a stratus takes, against 1 for stratocumulus: a
/// stratus has the more even base. It was 0.35, which left a stratus nearly
/// grey.
pub const CLOUD_SHEET_STRATUS_CONTRAST: f32 = 0.7;
/// How far the detail noise mottles a sheet's sky light, either side of 1: the
/// fine structure the mass map, a swell 625 m across at its finest, does not
/// hold. Only the detail volume the sample already reads, so it costs no fetch.
pub const CLOUD_SHEET_MOTTLE: f32 = 0.4;
/// The cloud's sunlit radiance, as a multiple of a white surface facing the
/// sun, above which it is rolled off toward the sun's side of the sky, and the
/// multiple it approaches (`clouds.glsl`). A departure from the sourced phase
/// function, chosen by eye: an engine choice to keep the silver lining without
/// the blown-out band. These two and `CLOUD_SHEET_SUN` are the owner's pick of
/// two captured strengths (2026-12-08).
pub const CLOUD_RIM_KNEE: f32 = 0.50;
pub const CLOUD_RIM_LIMIT: f32 = 0.60;
/// Share of the direct sunlight a sheet cloud takes, against 1 for cumulus.
/// Chosen by eye: at 1 the sheet's thin edges outline every opening.
pub const CLOUD_SHEET_SUN: f32 = 0.10;
/// Beer's-powder, `1 - exp(-k d)` on the cloud's sun term, d the optical depth
/// toward the sun (`clouds.glsl`). k = 2 is Schneider & Vos, "The Real-time
/// Volumetric Cloudscapes of Horizon Zero Dawn", SIGGRAPH 2015, slide 62. An
/// artistic approximation, not physics: it darkens the sun-facing edges, where
/// little cloud lies toward the sun. Slides 66-67 say only that the effect shows
/// looking away from the sun; the view weight `(1 - cos θ) / 2` is tuned
/// (SKYAL §2.6.6). It only darkens, so the octave sum's energy bound holds.
pub const CLOUD_POWDER_DEPTH_SCALE: f32 = 2.0;
/// Clear-air extinction for the aerial perspective between the viewer and the
/// cloud layers (`sky.glsl` `sky_air_optical_depth`). Earth parameters from
/// Hillaire 2020, "A Scalable and Production Ready Sky and Atmosphere
/// Rendering Technique" (EGSR), Table 1 (after Bruneton & Neyret 2008):
/// Rayleigh scattering (5.802, 13.558, 33.1) x 1e-6 m^-1 with an 8 km scale
/// height — Rayleigh does not absorb, so that is also its extinction — and Mie
/// scattering 3.996e-6 plus absorption 4.40e-6 m^-1 with a 1.2 km scale
/// height. Only the extinction is used: the in-scattered colour stays the
/// authored WTHR sky's, so the palette remains the games'.
pub const ATMOSPHERE_RAYLEIGH_EXTINCTION: [f32; 3] = [5.802e-6, 13.558e-6, 33.1e-6];
pub const ATMOSPHERE_RAYLEIGH_SCALE_HEIGHT: f32 = 8000.0;
pub const ATMOSPHERE_MIE_EXTINCTION: f32 = 8.396e-6;
pub const ATMOSPHERE_MIE_SCALE_HEIGHT: f32 = 1200.0;
/// Cloud-shadow map (`cloud_shadow.comp`): direct-sun transmittance through
/// the volumetric deck and the upper plane, per world position, so surfaces
/// get moving, position-dependent cloud shadows instead of one weather-wide
/// dimming factor. Texels per side of the camera-centred square.
pub const CLOUD_SHADOW_MAP_SIZE: u32 = 512;
/// Side of that square in metres. The base noise repeats every
/// 1 / [`CLOUD_BASE_NOISE_FREQUENCY`] = 12.5 km, so individual clouds are a few km
/// across: 64 km holds several cloud cells around the viewer in every
/// direction at 125 m per texel, which the bilinear sample resolves into
/// soft-edged shadows. Receivers beyond it take the edge texel.
pub const CLOUD_SHADOW_MAP_EXTENT: f32 = 64000.0;
/// Fraction of the map's width, measured in from each edge, over which the
/// bake fades the local deck shadows out to the uniform overcast term (the
/// map knows no local cloud beyond its edge).
pub const CLOUD_SHADOW_EDGE_FADE: f32 = 0.1;
/// Density samples per shadow column. They cover only the part of the layer
/// that can hold cloud (`cloud_ceiling`): at the zenith about 50 m apart under
/// cumulus and 80 m under sheet cloud. Ten is where the Phase 0 shadow measures
/// match a 128-sample reference. Spread over the whole 3.5 km, 16 samples gave a
/// few-hundred-metre cloud one or two.
pub const CLOUD_SHADOW_STEPS: u32 = 10;
/// Broad stratiform cover the discrete deck does not model. Coverage above
/// `CLOUD_OVERCAST_ONSET` — the "pleasant" weather's 0.40
/// (`fog_coverage_from_weather`), so clear and pleasant skies are untouched —
/// adds a uniform extinction that reaches `CLOUD_OVERCAST_OPTICAL_DEPTH` at
/// full coverage. 2.5 is the optical depth the removed weather-wide
/// `exp(-2.5 * coverage)` used for a full deck (about 8% of the sun left), so
/// overcast-class weathers (0.70 cloudy, 0.80 rain, 0.86 storm) keep a
/// comparable dark ground while the deck's local shadows ride on top. The
/// deck alone leaves a 0.70 sky as a few puffs over a sunlit ground
/// (skyal.md §2.5, "Known limitation").
pub const CLOUD_OVERCAST_ONSET: f32 = 0.4;
/// How far a volumetric cloud's chroma follows the weather's authored cloud
/// tint (`clouds.glsl`): 0 is physical white-ish scattering, 1 is the authored
/// cloud colour. The games' colour temperature and mood live in those tints
/// (FO3/FNV and each DLC author their own), so the puffs mostly follow them,
/// keeping a little physical colour so sunset and storm lighting still read.
pub const CLOUD_MOOD_CHROMA_WEIGHT: f32 = 0.75;
/// Coverage range over which the deck turns from scattered cumulus into a
/// continuous stratiform deck (`clouds.glsl` `cloud_morphology`): none at the
/// pleasant weather's 0.40 and below, full at the rain weather's 0.80.
pub const CLOUD_STRATIFORM_START: f32 = 0.55;
pub const CLOUD_STRATIFORM_FULL: f32 = 0.80;
pub const CLOUD_OVERCAST_OPTICAL_DEPTH: f32 = 2.5;
/// Third texture coordinate of the base-noise slice the cloud shell reads as
/// its 2D weather map: the centre of texel layer `CLOUD_BASE_SIZE / 2` (128 /
/// 2 = 64, so (64 + 0.5) / 128). Pinned against the host's threshold slice by
/// `cloud_column_threshold_selects_the_coverage_fraction_of_columns`.
pub const CLOUD_WEATHER_SLICE_W: f32 = 0.50390625;

pub const BLOOM_THRESHOLD: f32 = 1.0;
/// Half-width of the soft knee around [`BLOOM_THRESHOLD`] — the quadratic
/// ramp spans `THRESHOLD - KNEE ..= THRESHOLD + KNEE`. Zero would make the
/// bright-pass a hard cutoff and put a visible contour wherever the sky
/// crosses it.
pub const BLOOM_KNEE: f32 = 0.5;

// M55 — default volumetric far plane in Bethesda world units. Runtime
// shaders now receive this through their UBO because the reach is configurable;
// the generated define remains as the canonical default for diagnostics and
// shader-contract tests.
//
// The renderer deliberately preserves Gamebryo coordinates (70 units per
// metre). The original 200.0 value was documented and tuned as 200 metres but
// consumed directly beside world-space positions, truncating the volume at
// 2.86 m. 8,960 units gives the default 128 m reach; volumetric density
// is converted from 1/m to 1/world-unit on the host side in volumetrics.rs.
pub const VOLUME_FAR: f32 = 8_960.0;

// Per-instance flag bits on `GpuInstance.flags` (lower 16 bits — the
// upper 16 bits pack the terrain-tile slot, mirrored below as
// `INSTANCE_TERRAIN_TILE_SHIFT`/`_MASK`). Authoritative Rust-side values
// live in `crates/renderer/src/vulkan/scene_buffer/constants.rs`; this
// shader-side mirror is pinned equal via
// `instance_flag_bits_match_scene_buffer_consts` so the two layers
// can't drift. See #1190 (TD4-NEW-01). The reserved PRESKINNED bit
// (bit 6) is not emitted as a shader-side flag because nothing in
// GLSL reads it today; if it grows a consumer, add the bit + a
// matching `#define` to keep the include the single source of truth.
pub const INSTANCE_FLAG_NON_UNIFORM_SCALE: u32 = 1 << 0;
pub const INSTANCE_FLAG_ALPHA_BLEND: u32 = 1 << 1;
pub const INSTANCE_FLAG_CAUSTIC_SOURCE: u32 = 1 << 2;
pub const INSTANCE_FLAG_TERRAIN_SPLAT: u32 = 1 << 3;
// Bit offset/mask for the `RenderLayer` classification packed into
// bits 4..5 of `GpuInstance.flags` (#2045 / TD7-101). Previously
// hand-written as `INST_RENDER_LAYER_SHIFT`/`_MASK` directly in
// `triangle.frag` with no lockstep test, unlike every other
// `INSTANCE_FLAG_*` bit; pinned equal to
// `scene_buffer::constants::INSTANCE_RENDER_LAYER_SHIFT`/`_MASK` via
// `instance_render_layer_bits_match_scene_buffer_consts`. Consumed by
// the fragment shader's `DBG_VIZ_RENDER_LAYER` debug-viz branch.
pub const INSTANCE_RENDER_LAYER_SHIFT: u32 = 4;
pub const INSTANCE_RENDER_LAYER_MASK: u32 = 0x3;
pub const INSTANCE_FLAG_FLAT_SHADING: u32 = 1 << 7;
pub const INSTANCE_FLAG_LOD_BLOCK: u32 = 1 << 9;
// bit 10 — this instance moved this build: a rigid model matrix that differs
// from its previous one, or a skinned pose marked dirty. Read by
// `triangle.frag` on the selected shadow ray's hit to taint that pixel's
// direct-light history (the per-pixel replacement for the scene-wide
// "anything moved" gate).
pub const INSTANCE_FLAG_MOVED_THIS_FRAME: u32 = 1 << 10;
// bit 11 — a TSD-4 terrain displacement patch (#7152): its geometry carries part
// of the relief, so the fragment shader's TSD-3 parallax march covers only the
// rest (§3.6), or none with `terrain.patches parallax off`.
pub const INSTANCE_FLAG_TERRAIN_PATCH: u32 = 1 << 11;
// bit 8 — diffuse texture carries a genuine authored alpha channel
// (BC2/BC3/BC7/RGBA). Set CPU-side from the cached `handle_has_alpha`
// classification (`format_has_alpha`, which excludes BC1_RGBA). When
// CLEAR, `triangle.frag` pins `texColor.a` to 1.0 (unless an alpha test
// is active) so a BC1 3-colour-block texel (1-bit punch-through, not
// authored alpha) can't leak transparency into the discard / decalWeight
// / finalAlpha paths on a pure-blend mesh. See #1653.
pub const INSTANCE_FLAG_DIFFUSE_ALPHA: u32 = 1 << 8;
// Bit offset/mask for the terrain-tile slot packed into bits 16..31 of
// `GpuInstance.flags` (#470). This was the last packed field in `flags`
// that GLSL unpacked with hand-written literals — `triangle.frag` read
// `(inst.flags >> 16) & 0xFFFFu` while the CPU packed it with the named
// constants, exactly the pattern #2045 removed for the render-layer bits
// one field earlier. Pinned equal to
// `scene_buffer::constants::INSTANCE_TERRAIN_TILE_SHIFT`/`_MASK` via
// `instance_terrain_tile_bits_match_scene_buffer_consts` (#4027), so
// widening the window (`MAX_TERRAIN_TILES` is capped at 65535 *by this
// encoding*) can no longer leave the shader indexing `terrainTiles[]`
// through a stale window.
pub const INSTANCE_TERRAIN_TILE_SHIFT: u32 = 16;
pub const INSTANCE_TERRAIN_TILE_MASK: u32 = 0xFFFF;

// LAND splat geometry (#5113): `Vertex` carries splat weights as 2 × RGBA8
// unorm (`splat_weights_0`/`_1`), so the shader-side channel count is 8 and
// one lane word holds 4. Every consumer previously re-typed the bare `8`
// (the `GpuTerrainTile` array length on both sides of the SSBO, the three
// splat loops, the terrain packer's budget arithmetic) and the
// `i < 4 ? splat0 : splat1[i - 4]` lane split — #4496 pinned the packer's
// premise without naming the constant, and #4056 added a fourth shader
// loop after it closed. Sized from the same `Vertex` fields the weights
// upload from (`terrain_splat_constants_match_the_vertex_weight_lanes`),
// so growing the vertex lanes forces the whole chain to move together.
pub const TERRAIN_SPLAT_LAYERS: u32 = 8;
pub const TERRAIN_SPLAT_LANES_PER_WORD: u32 = 4;

// Per-material flag bits on `GpuMaterial.materialFlags`. Authoritative
// Rust-side values live in `crates/renderer/src/vulkan/material.rs`
// (`material_flag::*`); this shader-side mirror is pinned equal via
// `material_flag_bits_match_material_consts`. See #1190. build.rs emits
// these as `#define`s into `shader_constants.glsl`, so `triangle.frag`
// MUST get them from the `#include` — never hand-write them.
//
// Bits 5-9 (the #1147 Phase 2a / #1248-#1250 Disney BSDF + SSS +
// model-space-normals suite) were previously hand-written `#define`s in
// `triangle.frag` with no lockstep test; #1285 brought them into the
// generated header alongside bits 0-4.
pub const MAT_FLAG_VERTEX_COLOR_EMISSIVE: u32 = 1 << 0;
pub const MAT_FLAG_EFFECT_SOFT: u32 = 1 << 1;
pub const MAT_FLAG_EFFECT_PALETTE_COLOR: u32 = 1 << 2;
pub const MAT_FLAG_EFFECT_PALETTE_ALPHA: u32 = 1 << 3;
pub const MAT_FLAG_EFFECT_LIT: u32 = 1 << 4;
pub const MAT_FLAG_PBR_BSDF: u32 = 1 << 5;
pub const MAT_FLAG_TRANSLUCENCY: u32 = 1 << 6;
pub const MAT_FLAG_MODEL_SPACE_NORMALS: u32 = 1 << 7;
pub const MAT_FLAG_TRANSLUCENCY_THICK_OBJECT: u32 = 1 << 8;
pub const MAT_FLAG_TRANSLUCENCY_MIX_ALBEDO: u32 = 1 << 9;
// Non-occluding glass sheet/shell. This is a canonical behavior flag, not a
// BGEM provenance bit: any source translator may select it.
pub const MAT_FLAG_THIN_GLASS: u32 = 1 << 11;
// #2826 (REN-D19-02) — set when the bound MODEL_SPACE_NORMALS map's blue
// channel carries authored Z (three-channel FO4 `_msn`, BC3) rather than
// being empty (two-channel `_msn`, BC1). Distinguished from the DDS
// compression format at texture-load time; see `material_flag::
// MSN_HAS_AUTHORED_Z` in `vulkan/material.rs` for the full rationale.
pub const MAT_FLAG_MSN_HAS_AUTHORED_Z: u32 = 1 << 12;
pub const MAT_FLAG_SOFT_LIGHTING: u32 = 1 << 13;
pub const MAT_FLAG_RIM_LIGHTING: u32 = 1 << 14;
pub const MAT_FLAG_BACK_LIGHTING: u32 = 1 << 15;
/// M-LIGHT RLT-GI-010 — reference-rung material: purely Lambertian on the
/// engine side, to match the external renderer's plain `diffuse` BSDF. The
/// light loop drops its GGX lobe and (1 − F) diffuse weight, the primary
/// surface's GI throughput drops its (1 − F) weight, and the bounded path
/// evaluates and samples only the Lambert lobe at hits carrying it. Set only
/// by Cornell reference rungs; no content producer sets it. Bit 24: the first
/// of the free bits above the `EFFECT_LI` byte.
pub const MAT_FLAG_LAMBERTIAN_REFERENCE: u32 = 1 << 24;
/// M57 — hair-class material. See `material_flag::HAIR`.
pub const MAT_FLAG_HAIR: u32 = 1 << 25;
/// An authored shell that stands for the daylight outside an interior (what
/// shows through its broken windows). The froxel sun ray passes through it.
/// See `material_flag::DAYLIGHT_BACKDROP`.
pub const MAT_FLAG_DAYLIGHT_BACKDROP: u32 = 1 << 26;
/// M57 — see `material_flag::HAIR_ENGINE_CORE`.
pub const MAT_FLAG_HAIR_ENGINE_CORE: u32 = 1 << 27;
/// M57 — coverage below which the hair debug views cut a card's texel:
/// 90 / 255, the median authored alpha-test reference. Lower than the engine's
/// core threshold, so the views also show the fringe.
pub const HAIR_VIEW_MIN_COVERAGE: f32 = 90.0 / 255.0;
// `MAT_FLAG_EFFECT_LI_SHIFT` — bit offset for the 8-bit
// `BSEffectShaderProperty.lighting_influence` byte packed into bits
// 16-23 of `materialFlags`. Extract via
// `float((mat.materialFlags >> MAT_FLAG_EFFECT_LI_SHIFT) & 0xFFu) / 255.0`.
// Paired with `material_flag::EFFECT_LI_SHIFT` (Rust) and pinned by
// `material_flag_bits_match_material_consts`. See #890 Stage 2.
pub const MAT_FLAG_EFFECT_LI_SHIFT: u32 = 16;

// NOTE: `material_flag::BGSM_AUTHORED` (Rust-side bit 10) is
// NOT mirrored here — the shader is format-agnostic and doesn't
// branch on material provenance. BGSM → standardized PBR
// translation happens in `merge_external_material`, which writes
// `metalness_override` / `roughness_override` on the raw-tier
// `ImportedMesh`; `translate_material` then resolves those into
// `Material.{metalness,roughness}`. The Rust-side flag rides
// through for debug-server inspection only.
// See `feedback_format_translation.md`.

// High bit OR'd into `GpuMaterial.glossMapIndex` to tell the fragment shader
// "the gloss/smoothness mask lives in the NORMAL map's ALPHA channel"
// (Skyrim/Gamebryo normal-alpha-as-spec). Set per-draw CPU-side in
// `byroredux::render::static_meshes`; the shader masks it off for the index
// (`glossMapIndex & ~NORMAL_ALPHA_SPEC_BIT`) and samples `.a` instead of `.r`.
// Lockstep with `triangle.frag` and `byroredux::material_translate`, which
// re-exports this value rather than re-declaring it (#1500 / REN2-15).
pub const NORMAL_ALPHA_SPEC_BIT: u32 = 0x8000_0000;

// High bit OR'd into `GpuMaterial.parallaxMapIndex` to tell the fragment
// shader "this height map's values live in the ALPHA channel, not `.r`".
// Same mechanism and same value as `NORMAL_ALPHA_SPEC_BIT` above, on a
// different field — named separately because it encodes a different fact and
// the two are set from different predicates.
//
// #3530 — Oblivion's only authored parallax signal is
// `NiTexturingProperty`'s `APPLY_HILIGHT2` Apply Mode, and that game ships no
// separate height texture (`Oblivion - Textures - Compressed.bsa` has zero
// `_p.dds` entries), so the parser binds the NORMAL map into the height slot
// and flags the channel. Set per-draw CPU-side in
// `byroredux::render::static_meshes` from `Material.parallax_height_in_alpha`;
// `parallaxDisplaceUV` masks it off for the index and samples `.a`.
pub const PARALLAX_ALPHA_HEIGHT_BIT: u32 = 0x8000_0000;

// High bit OR'd into `GpuMaterial.tintMapIndex` to tell the fragment shader
// "the tint texture carries a usable ALPHA channel" — i.e. the
// `mix(albedo, albedo * tint.rgb, tint.a)` weight is authored data, not the
// sampler's format default. #4423 — the tint role's only vanilla producer is
// the Skin Tint shader's `*_sk.dds` map, which the Beyond Skyrim
// documentation defines as a light-diffusion (subsurface) input, and which
// ships BC1 (alpha-less: every sampled `.a` is 1.0). Multiplying its dark
// red RGB into albedo at full weight collapsed every Skyrim head, body and
// hands to 1/5–1/200 of their diffuse. The block therefore fires only when
// this bit says the alpha weight is real; alpha-less tint maps stay inert
// until the subsurface consumer (M56) exists. Set per-draw CPU-side in
// `byroredux::render::static_meshes` from the registry's `has_alpha` for the
// bound tint handle; the shader masks it off for the index.
pub const TINT_ALPHA_WEIGHT_BIT: u32 = 0x8000_0000;

// Water motion-kind enum (WATR-driven, mapped per-WATR record).
// Lockstep with `water.frag` and `byroredux/src/cell_loader/water.rs`.
pub const WATER_CALM: u32 = byroredux_core::ecs::components::water::WaterKind::Calm as u32;
pub const WATER_RIVER: u32 = byroredux_core::ecs::components::water::WaterKind::River as u32;
pub const WATER_RAPIDS: u32 = byroredux_core::ecs::components::water::WaterKind::Rapids as u32;
pub const WATER_WATERFALL: u32 =
    byroredux_core::ecs::components::water::WaterKind::Waterfall as u32;
pub const WATER_LAVA: u32 = byroredux_core::ecs::components::water::WaterKind::Lava as u32;
pub const DEFAULT_WATER_WAVE_AMPLITUDE: f32 =
    byroredux_core::ecs::components::water::DEFAULT_WATER_WAVE_AMPLITUDE;

/// Re-exported so `shader_constants.rs` emits the same value the canonical
/// `Material::default()` uses — #3459.
pub const DEFAULT_GLASS_BLUR_SCALE: f32 =
    byroredux_core::ecs::components::material::DEFAULT_GLASS_BLUR_SCALE;
/// See [`DEFAULT_GLASS_BLUR_SCALE`].
pub const DEFAULT_GLASS_REFRACTION_SCALE: f32 =
    byroredux_core::ecs::components::material::DEFAULT_GLASS_REFRACTION_SCALE;
// #5582 — `water.vert`'s low-frequency two-wave displacement. Owned by core
// beside `WEATHER_SCROLL_PER_BU_PER_S`, where the CPU crest sampler
// (`physics::water::authored_wave_height_with_weather`) reads the same
// names; these were shader-local literals the physics mirror re-typed.
pub const WATER_WAVE_DEFAULT_SCROLL_A: f32 =
    byroredux_core::ecs::components::water::WATER_WAVE_DEFAULT_SCROLL_A;
pub const WATER_WAVE_DEFAULT_SCROLL_B: f32 =
    byroredux_core::ecs::components::water::WATER_WAVE_DEFAULT_SCROLL_B;
pub const WATER_WAVE_RATE_MIN: f32 = byroredux_core::ecs::components::water::WATER_WAVE_RATE_MIN;
pub const WATER_WAVE_RATE_MAX: f32 = byroredux_core::ecs::components::water::WATER_WAVE_RATE_MAX;
pub const WATER_WAVE_MIX_A: f32 = byroredux_core::ecs::components::water::WATER_WAVE_MIX_A;
pub const WATER_WAVE_MIX_B: f32 = byroredux_core::ecs::components::water::WATER_WAVE_MIX_B;
pub const WATER_WAVE_PHASE_B_RATE: f32 =
    byroredux_core::ecs::components::water::WATER_WAVE_PHASE_B_RATE;
pub const WATER_WAVE_AMPLITUDE_MAX: f32 =
    byroredux_core::ecs::components::water::WATER_WAVE_AMPLITUDE_MAX;
pub const WATER_WAVE_SPATIAL_FLOOR_A: f32 =
    byroredux_core::ecs::components::water::WATER_WAVE_SPATIAL_FLOOR_A;

// Swell (`water.vert`): the wind-driven travelling wave of calm water, shared
// with the CPU crest sampler through core, plus the shoaling and breaking
// that reshape it over a rising bed.
pub const WATER_SWELL_WAVELENGTH_BU: f32 =
    byroredux_core::ecs::components::water::WATER_SWELL_WAVELENGTH_BU;
pub const WATER_SWELL_GRAVITY_BU_PER_S2: f32 =
    byroredux_core::ecs::components::water::WATER_SWELL_GRAVITY_BU_PER_S2;
pub const WATER_SWELL_BREAK_RATIO: f32 =
    byroredux_core::ecs::components::water::WATER_SWELL_BREAK_RATIO;
pub const WATER_SWELL_SHOAL_REF_DEPTH_BU: f32 =
    byroredux_core::ecs::components::water::WATER_SWELL_SHOAL_REF_DEPTH_BU;
pub const WATER_SWELL_SHOAL_GAIN_MAX: f32 =
    byroredux_core::ecs::components::water::WATER_SWELL_SHOAL_GAIN_MAX;

// The bed under a water plane rides in the mesh's vertex colour (unused on
// water otherwise): r = depth / WATER_BED_DEPTH_MAX, gb = the shoreward
// direction * 0.5 + 0.5, a = WATER_BED_VALID_ALPHA. Only a vertex whose alpha
// is within WATER_BED_VALID_ALPHA_TOL of that sentinel carries bed data;
// interior water, distant LOD water and every placed water mesh (authored
// vertex colours, alpha in k/255 steps) take the open-water path. The sentinel
// is deliberately not a k/255 value, so no 8-bit authored alpha can match it.
/// World units of depth at which the baked depth saturates.
pub const WATER_BED_DEPTH_MAX: f32 = 1024.0;
/// Vertex alpha of a vertex that carries bed data (not a multiple of 1/255).
pub const WATER_BED_VALID_ALPHA: f32 = 0.5004;
/// How far from the sentinel an alpha may be and still carry bed data.
pub const WATER_BED_VALID_ALPHA_TOL: f32 = 1.0e-4;
pub const WATER_SHORE_REFRACT_DEPTH: f32 =
    byroredux_core::ecs::components::water::WATER_SHORE_REFRACT_DEPTH;
pub const WATER_SHORE_REFRACT_MAX: f32 =
    byroredux_core::ecs::components::water::WATER_SHORE_REFRACT_MAX;
pub const WATER_SHORE_RIPPLE_TURN_SHARE: f32 =
    byroredux_core::ecs::components::water::WATER_SHORE_RIPPLE_TURN_SHARE;
pub const WATER_CLEAN_IOR: f32 = byroredux_core::ecs::components::water::WATER_CLEAN_IOR;

// #6526 — the underwater god-ray march (`composite.frag` `underwaterGodRays` /
// `underwaterSunVisibility`). The budgets are the cost: STEPS x (TAPS_BELOW +
// TAPS_ABOVE) = 144 depth taps per submerged pixel (PERF-2026-10-27-D5-01), so a
// retune of either has one home. The noise shaping (drift speeds, the ridge power)
// and the per-tap placement fractions stay documented locals in the shader: they are
// look, not budget, and the tap tables are one entry per tap. The focus scales are
// here because they are bound to the render-origin snap (#6495, below).
/// Samples along the view ray through the water column.
pub const UNDERWATER_GODRAY_STEPS: u32 = 24;
/// Occluder taps up the refracted sun ray (below the surface); the shader's
/// placement table has one fraction per tap.
pub const UNDERWATER_GODRAY_OCCLUDER_TAPS_BELOW: u32 = 3;
/// Occluder taps up the unrefracted sun ray above the surface (docks, hulls,
/// bridges overhead); one distance per tap in the shader.
pub const UNDERWATER_GODRAY_OCCLUDER_TAPS_ABOVE: u32 = 3;
/// Henyey-Greenstein forward-scatter anisotropy of the shafts.
pub const UNDERWATER_GODRAY_PHASE_G: f32 = 0.6;
/// Longest sun path (world units) the below-surface occluder taps reach along.
pub const UNDERWATER_GODRAY_OCCLUDER_REACH: f32 = 900.0;
/// A tap is blocked when the scene surface at its pixel lies in front of it by more
/// than `SLAB_MIN + SLAB_PER_DEPTH * clip.w` and less than `SLAB_MAX`.
pub const UNDERWATER_GODRAY_SLAB_MIN: f32 = 6.0;
pub const UNDERWATER_GODRAY_SLAB_PER_DEPTH: f32 = 0.01;
pub const UNDERWATER_GODRAY_SLAB_MAX: f32 = 160.0;
/// The march reaches at most this many fog spans along the view ray.
pub const UNDERWATER_GODRAY_SPAN_REACH: f32 = 1.5;
/// Sun elevation (`sunDirection.y`) under which there are no shafts, and the least
/// downward travel of the refracted ray that still makes one.
pub const UNDERWATER_GODRAY_MIN_SUN_ELEVATION: f32 = 0.05;
/// #6495 — the surface-focus pattern is evaluated in render-origin-relative space,
/// and the render origin moves in whole steps of `RENDER_ORIGIN_SNAP` (one exterior
/// cell). Both focus lattices tile with exactly that period, so a snap shifts the
/// input by whole tiles and the pattern stays anchored to the world instead of
/// re-seeding on every cell-grid crossing. Must equal `RENDER_ORIGIN_SNAP` (pinned
/// by a test; that constant lives outside this build-script-shared file).
pub const UNDERWATER_GODRAY_FOCUS_TILE: f32 = byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
/// Lattice cells per tile of the two focus layers: 4096 / 58 = 70.6 and
/// 4096 / 111 = 36.9 world units per cell (the pre-#6495 look was 70 and 37).
pub const UNDERWATER_GODRAY_FOCUS_CELLS_A: u32 = 58;
pub const UNDERWATER_GODRAY_FOCUS_CELLS_B: u32 = 111;
pub const WATER_WAVE_CARRIER_COUNT: f32 =
    byroredux_core::ecs::components::water::WATER_WAVE_CARRIER_COUNT;
pub const WATER_SHORE_WAVE_DEPTH_BU: f32 =
    byroredux_core::ecs::components::water::WATER_SHORE_WAVE_DEPTH_BU;
pub const WATER_SHORE_WAVE_REF_SLOPE: f32 =
    byroredux_core::ecs::components::water::WATER_SHORE_WAVE_REF_SLOPE;
pub const WATER_SWELL_SHORE_TOWARD_RAMP: f32 =
    byroredux_core::ecs::components::water::WATER_SWELL_SHORE_TOWARD_RAMP;
pub const WATER_SHORE_MIN_UPHILL_LEN: f32 =
    byroredux_core::ecs::components::water::WATER_SHORE_MIN_UPHILL_LEN;
/// Depth under which a swell crest breaks into foam.
pub const WATER_BREAKER_FOAM_DEPTH: f32 = 140.0;
/// Swell crest height (world units) at which breaker foam is at full strength.
pub const WATER_BREAKER_FOAM_FULL_AMPLITUDE: f32 = 8.0;
/// Depth over which the water's coverage fades to nothing at the waterline, so
/// the shore merges with the land (about a third of a metre at 70 BU/m).
pub const WATER_SHORE_FADE_DEPTH_BU: f32 = 20.0;
/// Smallest world distance the water caustics measure the wave slope's divergence over (#8129). A wider
/// pixel footprint replaces it.
pub const WATER_CAUSTIC_STEP_BU: f32 = 8.0;
/// Path length under water past which caustics stop gaining contrast: deeper, the focal lines blur into each
/// other.
pub const WATER_CAUSTIC_FOCUS_DEPTH_BU: f32 = 256.0;
/// Contrast of the water caustics over the thin-lens estimate, which alone moves a creek bed by only a few
/// percent. A look setting; it scales brightening and darkening alike, so the mean factor stays 1.
pub const WATER_CAUSTIC_GAIN: f32 = 4.0;
/// Largest share the caustics add to or take from the sunlight on the bed. Symmetric, so the clamp keeps the
/// mean factor at 1.
pub const WATER_CAUSTIC_MAX_SWING: f32 = 0.6;
/// World size of the larger lace patch in shore foam.
pub const WATER_SHORE_LACE_SCALE_BU: f32 = 24.0;
/// Strongest the shore foam gets, so it never becomes an opaque white strip.
pub const WATER_SHORE_FOAM_MAX: f32 = 0.45;
// River motion (`water.frag`), from the same bed field; owned by core
// (`WaterFlow::over_bed`) so the visible current and the force on floating
// bodies are one rule.
pub const WATER_RIVER_BANK_DEPTH: f32 =
    byroredux_core::ecs::components::water::WATER_RIVER_BANK_DEPTH;
pub const WATER_RIVER_BANK_ALIGN: f32 =
    byroredux_core::ecs::components::water::WATER_RIVER_BANK_ALIGN;
pub const WATER_RIVER_SPEED_MIN: f32 =
    byroredux_core::ecs::components::water::WATER_RIVER_SPEED_MIN;
pub const WATER_RIVER_DEPTH_FULL: f32 =
    byroredux_core::ecs::components::water::WATER_RIVER_DEPTH_FULL;
pub const WATER_WAVE_SPATIAL_FLOOR_B: f32 =
    byroredux_core::ecs::components::water::WATER_WAVE_SPATIAL_FLOOR_B;
pub const WATER_WAVE_FALLBACK_DIR_A: [f32; 2] =
    byroredux_core::ecs::components::water::WATER_WAVE_FALLBACK_DIR_A;
pub const WATER_WAVE_FALLBACK_DIR_B: [f32; 2] =
    byroredux_core::ecs::components::water::WATER_WAVE_FALLBACK_DIR_B;
// Exponent of `water.frag`'s `absorbWaterColumn` transmission curve,
// normalised so the column reaches exactly the deep tint at the end of the
// authored fog ramp. Empirical shape; the saturation is the contract.
pub const WATER_COLUMN_ABSORPTION_SHAPE: f32 = 2.0;
/// Period of `water.frag`'s dual-phase BGSM flow-map advection (#4930):
/// each phase's UV offset saw-tooths over this many seconds, so the
/// offset stays bounded at any uptime. Engine presentation constant, not
/// authored data: at the canonical `0.02` UV/s rate (flow-map scale 1) one
/// phase travels 0.08 UV — under a tenth of a tile — before it resets.
pub const WATER_FLOW_MAP_CYCLE_SECONDS: f32 = 4.0;

// Legacy rain controls (velocity / falloff / dampener) ride in the reserved
// fourth `normal_falloff` lane as three 10-bit `v / (v + 1)` quantised
// fields. `vulkan::water::{pack,unpack}_rain_controls` is the CPU half and
// `water.frag` the GPU half; both read these.
pub const WATER_RAIN_LANE_BITS: u32 = 10;
pub const WATER_RAIN_LANE_MASK: u32 = (1u32 << WATER_RAIN_LANE_BITS) - 1;
/// Quantisation scale: a lane holds `round(x * SCALE)` for `x` in `[0, 1)`.
pub const WATER_RAIN_LANE_SCALE: f32 = WATER_RAIN_LANE_MASK as f32;
/// Upper clamp on the `v / (v + 1)` code before quantising. It keeps the
/// decode `x / (1 - x)` finite (the largest representable control is
/// ~`LANE_MASK - 1`, not infinity), so a malformed authored value stays bounded.
pub const WATER_RAIN_ENCODED_MAX: f32 = 0.999;
/// Decoder denominator floor in `x / max(1 - x, EPSILON)`.
pub const WATER_RAIN_DECODE_EPSILON: f32 = 0.001;

// Material-authored value clamps shared across shader includes (TD7-2026-10-25-04).
// Schlick exponent: `pbr.glsl` (both Fresnel variants) and `lighting.glsl`'s
// rim-light exponent clamp an authored BSLighting/BGSM power to the same range,
// so the rim and the Schlick term can never disagree on one authored value.
pub const FRESNEL_POWER_MIN: f32 = 0.25;
pub const FRESNEL_POWER_MAX: f32 = 16.0;
/// Rim-light exponent when the material authors neither `rimlightPower` nor
/// `lightingEffect2` — nif.xml's declared `Lighting Effect 2` default.
pub const FRESNEL_RIM_DEFAULT_EXPONENT: f32 = 2.0;
// Parallax layer budget. The authored maximum is clamped to
// `[MIN, MAX]` and converges to `FLOOR` head-on. Primary rays spend up to 32
// layers; secondary (ray-hit) paths can visit several surfaces per pixel so they
// cap at 12. `MIN` equals `DEFAULT_PARALLAX_MAX_PASSES`, so an unauthored
// material keeps exactly its legacy pass count on both paths.
pub const PARALLAX_PASSES_MIN: f32 = 4.0;
pub const PARALLAX_PASSES_PRIMARY_MAX: f32 = 32.0;
pub const PARALLAX_PASSES_SECONDARY_MAX: f32 = 12.0;
pub const PARALLAX_PASSES_PRIMARY_FLOOR: f32 = 8.0;
pub const PARALLAX_PASSES_SECONDARY_FLOOR: f32 = 4.0;
/// Taps of `presentation.frag`'s radial blur beyond the centre sample. The
/// loop bound and both normalisers (`i / TAPS`, `/ (TAPS + 1)`) derive from it.
pub const PRESENTATION_RADIAL_TAPS: u32 = 6;

// Local fog-volume clustering (M55/Session 62). Lockstep with
// `volumetrics_inject.comp`'s `sampleLocalMedium` and
// `vulkan::volumetrics`, which derive their own `usize` copies from these
// (#2229 / REN-D3-02 — previously hand-duplicated as GLSL literals with no
// shared source, the same defect class as #1190/#1401).
/// Camera-centered world-space cluster resolution used for local fog.
pub const FOG_VOLUME_CLUSTER_DIM: u32 = 16;
/// World-space combustion local grid (tracking #6531, Phase 1 #6533): cells per
/// box edge, and the number of boxes stacked along Z in one atlas image. The
/// sim shader (`volumetrics_local_sim.comp`) and `vulkan::volumetrics::local_grid`
/// size dispatches, push constants and the stats buffer from these.
pub const LOCAL_GRID_DIM: u32 = 64;
pub const LOCAL_GRID_MAX_BOXES: u32 = 4;
/// Cells per brick edge of the occupancy bricks the sim writes and composite's
/// march skips empty space with (`LOCAL_GRID_DIM / LOCAL_GRID_BRICK` bricks per box axis).
pub const LOCAL_GRID_BRICK: u32 = 8;
/// Workgroup edge (x = y = z) of `volumetrics_local_sim.comp`: the shader's
/// `layout(local_size_*)` and `vulkan::volumetrics::local_grid`'s dispatch
/// (`LOCAL_GRID_DIM / this` groups per axis) share this one value (#6833), the
/// way the froxel passes share `WORKGROUP_X/Y/Z`. It must divide the box edge.
pub const LOCAL_SIM_WORKGROUP: u32 = 4;
/// Workgroup width of `combustion_phase_bake.comp` (a 1D dispatch over the
/// phase table's `COMBUSTION_PHASE_TABLE_WIDTH` columns); shader and host share
/// it for the same reason as [`LOCAL_SIM_WORKGROUP`] (#6833).
pub const COMBUSTION_PHASE_BAKE_WORKGROUP: u32 = 64;

const _: () = {
    // The sim dispatches `LOCAL_GRID_DIM / LOCAL_SIM_WORKGROUP` groups per axis
    // with no remainder group.
    assert!(LOCAL_GRID_DIM.is_multiple_of(LOCAL_SIM_WORKGROUP));
};
/// Width, in cells of the box, of the cross-fade at a box face: the local march
/// fades its density out and the froxels fade theirs in over this distance, so
/// gas crossing a face is not cut flat.
pub const LOCAL_GRID_FADE_CELLS: f32 = 16.0;
/// `BYRO_LOCAL_GRID_DEBUG` bits carried in the local-grid table's `info.w`:
/// composite skips the close-range march / the froxel pass skips the hand-off.
/// A diagnostic for telling a fault in the local grid from one in the froxels.
pub const LOCAL_GRID_DEBUG_NO_MARCH: u32 = 1;
pub const LOCAL_GRID_DEBUG_NO_HANDOFF: u32 = 2;
/// Composite marches eight samples per cell instead of one: the converged
/// reference the production step is measured against (#6534).
pub const LOCAL_GRID_DEBUG_DENSE_MARCH: u32 = 4;
/// Every transported cell takes the soot phase, as if no steam were present:
/// the A/B baseline for the species phase (#6535).
pub const LOCAL_GRID_DEBUG_NO_SPECIES: u32 = 8;
/// Bounded primitive references per cluster. FO3/FNV's busiest shipped cells
/// place more than 50 baked shafts within 512 world units of one another;
/// 64 avoids the obvious loss at the former 8-entry cap. Overflow keeps the
/// nearest volumes because the CPU input list is distance-sorted.
pub const MAX_FOG_VOLUMES_PER_CLUSTER: u32 = 64;
/// Candidate authored shaft apertures whose sun-swept footprints can reach a
/// cluster. Separate from density references so moving shafts cannot evict
/// smoke/fog from the existing bounded medium list.
pub const MAX_FOG_PORTALS_PER_CLUSTER: u32 = 128;
/// Authored box apertures passed to the composite so a modeled legacy shell
/// behind a window can be replaced by the outdoor sky. A 256-entry UBO stays
/// below Vulkan's 16 KiB minimum uniform-buffer range.
pub const MAX_COMPOSITE_SKY_APERTURES: u32 = 256;
/// Offset from a clear sun ray used to test whether architectural geometry
/// surrounds an unmarked opening in a sealed interior.
pub const FOG_APERTURE_RIM_PROBE_RADIUS_BU: f32 = 192.0;
/// Minimum absolute normal agreement among architectural rim hits.
pub const FOG_APERTURE_RIM_NORMAL_DOT_MIN: f32 = 0.9;
/// Maximum displacement of a rim hit from the first hit's plane.
pub const FOG_APERTURE_RIM_PLANE_TOLERANCE_BU: f32 = 24.0;
/// #7948 — how far in front of or behind an interior window's daylight card
/// its pane may sit (game units). The shipped New Vegas and Fallout 3 panes
/// are a few units from their card; the margin keeps a thick sash in range.
/// The spawn-time card match (`byroredux/src/fog.rs`) and the pane's
/// through-ray in `triangle.frag` (four times this, for oblique views) both
/// read it.
pub const WINDOW_CARD_PANE_DEPTH_BU: f32 = 64.0;

// Canonical local-medium profiles. Source-format/game interpretation ends at
// the FogVolume -> GpuFogVolume boundary; both Rust and GLSL consume these
// generated renderer-domain identifiers rather than maintaining parallel
// numeric tables.
pub const FOG_VOLUME_PROFILE_HOMOGENEOUS: f32 =
    byroredux_core::ecs::FogProfile::Homogeneous as u32 as f32;
pub const FOG_VOLUME_PROFILE_SMOKE: f32 = byroredux_core::ecs::FogProfile::Smoke as u32 as f32;
pub const FOG_VOLUME_PROFILE_FLAME: f32 = byroredux_core::ecs::FogProfile::Flame as u32 as f32;
pub const FOG_VOLUME_PROFILE_EXPLOSION: f32 =
    byroredux_core::ecs::FogProfile::Explosion as u32 as f32;
pub const FOG_VOLUME_PROFILE_EXPLOSION_OIL: f32 =
    byroredux_core::ecs::FogProfile::OilExplosion as u32 as f32;
pub const FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR: f32 =
    byroredux_core::ecs::FogProfile::NuclearExplosion as u32 as f32;
pub const FOG_VOLUME_PROFILE_LIGHT_SHAFT: f32 =
    byroredux_core::ecs::FogProfile::LightShaft as u32 as f32;
pub const FOG_VOLUME_PROFILE_STEAM: f32 = byroredux_core::ecs::FogProfile::Steam as u32 as f32;
pub const FOG_VOLUME_PROFILES: &[(&str, f32)] = &[
    (
        "FOG_VOLUME_PROFILE_HOMOGENEOUS",
        FOG_VOLUME_PROFILE_HOMOGENEOUS,
    ),
    ("FOG_VOLUME_PROFILE_SMOKE", FOG_VOLUME_PROFILE_SMOKE),
    ("FOG_VOLUME_PROFILE_FLAME", FOG_VOLUME_PROFILE_FLAME),
    ("FOG_VOLUME_PROFILE_EXPLOSION", FOG_VOLUME_PROFILE_EXPLOSION),
    (
        "FOG_VOLUME_PROFILE_EXPLOSION_OIL",
        FOG_VOLUME_PROFILE_EXPLOSION_OIL,
    ),
    (
        "FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR",
        FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR,
    ),
    (
        "FOG_VOLUME_PROFILE_LIGHT_SHAFT",
        FOG_VOLUME_PROFILE_LIGHT_SHAFT,
    ),
    ("FOG_VOLUME_PROFILE_STEAM", FOG_VOLUME_PROFILE_STEAM),
];

// Main-pass ray-query decomposition. The runtime `DBG_DISABLE_*` bits below
// preserve the compiled shader's register allocation and isolate avoided
// execution. `RT_COMPILE_ABLATION_MASK` selects the same feature groups at
// shader compile time so glslang/the driver may eliminate dead code and lower
// register pressure. Shipping builds keep the mask at zero.
pub const RT_ABLATION_DIRECT_SHADOW: u32 = 1 << 0;
pub const RT_ABLATION_GI: u32 = 1 << 1;
pub const RT_ABLATION_REFLECTION_GLASS: u32 = 1 << 2;
pub const RT_ABLATION_ALL_RAYS: u32 = 1 << 3;
pub const RT_COMPILE_ABLATION_MASK: u32 = 0;

// Structured, mutually-exclusive renderer correctness views. These values
// ride `GpuCamera.render_debug.x`; the legacy all-bits sentinel preserves the
// launch-time `BYROREDUX_RENDER_DEBUG` categorical selectors until an operator
// explicitly chooses a named runtime mode.
pub const RENDER_DEBUG_FINAL: u32 = 0;
pub const RENDER_DEBUG_SHADOW_VISIBILITY: u32 = 1;
pub const RENDER_DEBUG_SELECTED_LIGHT: u32 = 2;
pub const RENDER_DEBUG_DIRECT_ONLY: u32 = 3;
pub const RENDER_DEBUG_INDIRECT_ONLY: u32 = 4;
pub const RENDER_DEBUG_MATERIAL_LOBE: u32 = 5;
pub const RENDER_DEBUG_COMPOSITE_TERM: u32 = 6;
pub const RENDER_DEBUG_RT_LOD: u32 = 7;
pub const RENDER_DEBUG_VOLUMETRIC_TERM: u32 = 8;
pub const RENDER_DEBUG_MATERIAL_ROLE: u32 = 9;
// Water-pass oracles (WATAL W2/W3). `WATER_TERM` packs R = refraction ray
// missed, G = foam mask, B = output coverage; `WATER_NORMAL` is the
// perturbed shading normal; `WATER_REFL` is the reflection term alone
// (post-magnitude, post-Fresnel-mix). Every non-water surface renders a
// flat dim grey so the water footprint reads unambiguously.
pub const RENDER_DEBUG_WATER_TERM: u32 = 10;
pub const RENDER_DEBUG_WATER_NORMAL: u32 = 11;
pub const RENDER_DEBUG_TERRAIN_LOD: u32 = 12;
pub const RENDER_DEBUG_WATER_REFL: u32 = 13;
// Shadow-diagnostic views (2026-09-21 single-sided-wall light-leak
// investigation). `FACING_RATIO` paints dot(geometricNormal, V): green-grey
// where the geometric normal faces the camera, RED where it faces away —
// the class where authored/inverted normals send shadow-ray origin offsets
// behind the surface. `RESTIR_LIGHT` paints the per-pixel ReSTIR-selected
// light index as a stable categorical hue (black = no selection) so leaks
// name the light responsible.
pub const RENDER_DEBUG_FACING_RATIO: u32 = 14;
pub const RENDER_DEBUG_RESTIR_LIGHT: u32 = 15;
// `RESTIR_HISTORY` paints the direct-light shadow-ratio history per pixel:
// grey = history length over the active cap (white = full window), green
// tint = the deep scene-static tail, RED = history rejected this frame (one
// raw shadow ray), BLUE = a blended decal borrowing its surface's history.
pub const RENDER_DEBUG_RESTIR_HISTORY: u32 = 16;
// M-LIGHT RLT-GI-009 — the traced share of indirect light exactly as it
// enters `indirectLight`, including the SSAO factor that multiplies it in
// every ambient branch, and nothing of the untraced share (exterior SH9 sky
// × (1 − traced weight), interior authored ambient, the DALC cube). Like
// `INDIRECT_ONLY` it is single-frame, pre-SVGF and not multiplied by albedo.
pub const RENDER_DEBUG_TRACED_SHARE: u32 = 17;
// M-LIGHT RLT-SHD-009 — `DIRECT_ONLY` plus the shadow filter's correction
// U · (filtered − raw), which composite adds to the direct attachment for
// `final` but which every raw view (including `DIRECT_ONLY`) bypasses. The
// main pass shades it exactly like `DIRECT_ONLY`; composite adds the
// correction in its raw-view early return.
pub const RENDER_DEBUG_FILTERED_DIRECT: u32 = 18;
// The integrated froxel field's RADIANCE alone. `VOLUMETRIC_TERM` outputs `max(1 - exp(-radiance), opacity)`,
// so wherever a medium is dense it shows the medium's opacity, which does not depend on lighting; this view has
// no opacity floor, so a shaft's in-scattered light (and its absence) can be measured directly (#6727).
pub const RENDER_DEBUG_VOLUMETRIC_RADIANCE: u32 = 19;
pub const RENDER_DEBUG_SHADOW_FILTER_RADIUS: u32 = 20;
// RCG-DBG-001 — the radiance cache's level and whether the lookup hit, per pixel. Magenta is "no sample":
// the main pass paints it for every fragment until the cache's lookup exists.
pub const RENDER_DEBUG_RADIANCE_CACHE: u32 = 21;
// RCG-VAL-002 — the eligible-pixel mask: white where a pixel's primary surface meets the material
// conditions of GI eligibility (PRD §2), black elsewhere, with no ray-budget or distance term in it.
pub const RENDER_DEBUG_GI_ELIGIBLE: u32 = 22;
// SMM-OBS-003 — the opacity value the visible surface's coverage test reads: grey where an opacity map or
// constant supplies it, blue where it is the colour texture's alpha.
pub const RENDER_DEBUG_MATERIAL_OPACITY: u32 = 23;
// SMM-OBS-003 / -007 — the visible surface's base roughness or metalness, unlit; on a map-less mirror,
// the value the traced-hit sampling read where the reflection ray lands (magenta where it hits nothing).
pub const RENDER_DEBUG_MATERIAL_ROUGHNESS: u32 = 24;
pub const RENDER_DEBUG_MATERIAL_METALNESS: u32 = 25;
// HAIR-TAN-004 — the strand direction of hair-class surfaces as colour; grey elsewhere.
pub const RENDER_DEBUG_HAIR_TANGENT: u32 = 26;
// SMM-OBS-003 — the material-occlusion value the ambient terms receive after the SMM-AO-001 combine with
// screen-space occlusion and the floors; white where nothing darkens.
pub const RENDER_DEBUG_MATERIAL_OCCLUSION: u32 = 27;
/// #8129 — water pixels: R = refracted luminance without caustics, G = with them, B = 1 where they apply.
pub const RENDER_DEBUG_WATER_CAUSTIC: u32 = 28;
pub const RENDER_DEBUG_MODE_MAX: u32 = RENDER_DEBUG_WATER_CAUSTIC;
pub const RENDER_DEBUG_LEGACY_FLAGS: u32 = u32::MAX;

// The interior sky mode (TD7-2026-11-28-03), packed as a float into the composite's `sky_lower.w` and the camera's
// `interiorSky.x`. Host: `interior_sky_mode`; shaders: the predicates in `include/interior_sky.glsl`, which compare
// against midpoints between these values. 0 none (an exterior, or no outdoor palette).
pub const INTERIOR_SKY_NONE: u32 = 0;
// Show Sky: the whole cell is open to the sky.
pub const INTERIOR_SKY_SHOW_SKY: u32 = 1;
// An interior with an outdoor palette, whose sky shows only through marked openings (a sealed room is this mode with
// none).
pub const INTERIOR_SKY_BOUNDED: u32 = 2;
// How the froxel sun leaves the room, as `VolumetricsParams.render_origin.w` (host:
// `volumetric_open_sky_flag`). Closed: through authored apertures, architectural glass or a rimmed
// opening. Open: an exterior or a Show Sky interior, where a missed ray is lit. Backdrop: an
// interior wrapped in a `MAT_FLAG_DAYLIGHT_BACKDROP` shell, lit wherever the alpha-aware ray gets
// out past the room's own geometry.
pub const VOLUMETRIC_SKY_CLOSED: u32 = 0;
pub const VOLUMETRIC_SKY_OPEN: u32 = 1;
pub const VOLUMETRIC_SKY_BACKDROP: u32 = 2;

// Debug-viz bit flags packed into `jitter.z` by the renderer
// (`parse_render_debug_flags_env` + `GpuCamera` upload). Runtime-set
// via `BYROREDUX_RENDER_DEBUG=<bitmask>` env var or console for
// renderer-artifact bisection. Branches collapse to free no-ops when
// the env var is unset. Consumed by `triangle.frag` via the `#include`d
// `#define`s; this file is the single source of truth.

/// 0x1 — bypass parallax-occlusion mapping in the base-UV sampler.
pub const DBG_BYPASS_POM: u32 = 0x1;

/// 0x2 — bypass detail-map blend on the base albedo. Gated on the primary
/// combine in `triangle.frag` AND on every secondary-ray terminus through
/// `rayHitAlbedo` (reflection / GI / refraction / water-ray), so a
/// detail-map A/B shows the term's full contribution.
pub const DBG_BYPASS_DETAIL: u32 = 0x2;

/// 0x4 — visualize per-fragment world-space normal as colour.
pub const DBG_VIZ_NORMALS: u32 = 0x4;

/// 0x8 — visualize per-fragment tangent presence:
///   * green = tangent present (vertex shader fed authored or synthesized
///     data → Path 1 in `perturbNormal` fires).
///   * red = zero tangent → screen-space derivative fallback (Path 2).
///
/// Added under #783 follow-up.
pub const DBG_VIZ_TANGENT: u32 = 0x8;

/// 0x10 — skip the per-fragment normal-map perturbation entirely;
/// lighting uses the geometric vertex normal. Use to bisect whether a
/// chrome / posterization artifact originates from `perturbNormal`
/// (Path 1 or Path 2 TBN bug) or from downstream specular / ambient
/// code. Default-on path runs `perturbNormal`; this bit is the opt-out.
/// 2026-05-03 / #786 closeout reinstated the default-on behaviour after
/// the convention-swap fix at 5dde345 + the BSTriShape inline-tangent
/// decode at b63ab0c.
pub const DBG_BYPASS_NORMAL_MAP: u32 = 0x10;

/// 0x20 — bypass SVGF entirely: temporal accumulation copies the current
/// frame's indirect (no history, no firefly clamp) and the à-trous chain
/// copies its input, so composite reads the single-frame pre-SVGF signal.
/// M-LIGHT RLT-REF-018: the closure rung (RLT-REF-011) needs `final` to equal
/// filtered direct + `indirect_only` × albedo with nothing temporal between
/// them. Distinct from [`DBG_DISABLE_ATROUS`] (à-trous only) and
/// [`DBG_DISABLE_TEMPORAL`] (ReSTIR's temporal reuse, not SVGF's).
///
/// Recycled from `DBG_RESERVED_20` (2026-11-02), the last free slot of the
/// DBG_* word: pre-#1035 the bit was the `perturbNormal` opt-in and from #786
/// a no-op kept for old `BYROREDUX_RENDER_DEBUG=0x20` / `0x24` / `0x28`
/// scripts, of which none remains in the repository (only 2026-05 audit
/// notes cite them).
pub const DBG_DISABLE_SVGF: u32 = 0x20;

/// 0x40 — visualize the per-entity content-class render layer driving
/// the depth-bias ladder. Tints fragments by layer:
///   * Architecture (0) → grey
///   * Clutter (1)      → cyan
///   * Actor (2)        → magenta
///   * Decal (3)        → yellow
///
/// The 2-bit layer is packed into `gpuInstance.flags` bits 4..5
/// (`INSTANCE_RENDER_LAYER_SHIFT` / `_MASK` on the Rust side).
pub const DBG_VIZ_RENDER_LAYER: u32 = 0x40;

/// 0x80 — glass IOR refraction passthru-loop diagnostic (#789
/// follow-up). Tints glass fragments by where the loop terminated:
///   * black   — IOR not allowed (thin glass, RT globally disabled, or an
///     architectural window whose portal classification remained valid).
///   * red     — IOR fired but ray escaped scene (sky fallback).
///   * yellow  — terminated on first hit, no passthru (different texture
///     from start — desk / wall / non-glass behind the surface).
///   * green   — passthru ×1, then non-self terminus (one self skip,
///     then real scene geometry).
///   * cyan    — passthru ×2 with non-self terminus (two self skips +
///     real geometry, e.g. through one stacked beaker to wall behind).
///   * magenta — interface allowance exhausted, terminus STILL glass
///     (passthru never escaped the overlapping surfaces at this tier).
pub const DBG_VIZ_GLASS_PASSTHRU: u32 = 0x80;

/// 0x100 — disable specular antialiasing (`specularAaRoughness`).
/// Every per-light + RT-reflection BRDF site widens the authored
/// `roughness` by the screen-space normal-variance kernel before
/// feeding it to GGX/Smith. Setting this bit returns to the raw
/// authored roughness so the Kaplanyan-Hoffman 2016 bug-class
/// (corrugated normal map → bright/dark stripes at distance) can be
/// A/B'd against a regression suspect that turns out to be the spec-AA
/// itself. Default-on; this bit is the opt-out.
pub const DBG_DISABLE_SPECULAR_AA: u32 = 0x100;

/// 0x200 — display the raw SSAO occlusion value the main pass samples,
/// before the 0.2 floor, before DALC/ambient floors, and before it
/// multiplies anything. White = no occlusion; dark = occluded. Recycled
/// from the reserved slot (formerly the interior-only isotropic
/// directional-fill disable, retired when interior and exterior
/// directionals converged on the standard BRDF + RT-shadow contract).
/// The instrument that answers "is SSAO finding occlusion at all" — a
/// tone-diff A/B against `DBG_DISABLE_AO` cannot distinguish "AO applies
/// but the texture is white everywhere" from "AO applies and changes
/// nothing visible", which is exactly the ambiguity hit while auditing
/// AO coverage on the Cornell scene.
pub const DBG_VIZ_AO: u32 = 0x200;

/// 0x400 — bypass the per-vertex color modulation of albedo
/// (`albedo *= fragColor`). Bethesda bakes per-vertex lighting / AO into
/// static-geometry vertex colors; on coarsely-tessellated meshes (e.g.
/// FNV casino floor tiles — `NV_TOPS_CasLoRmMid01` carries vertex-luma
/// 0.16–1.00 over only 40 verts) that baked term interpolates across
/// large triangles into hard-edged bright/dark patches whose boundaries
/// follow the triangulation. Set this bit to confirm a "lighting error
/// only on certain polygons, at a fixed position" is the baked
/// vertex-color term rather than a dynamic / RT-side cause (Tops floor
/// diagnosis 2026-05-27). Does not affect `SOURCE_EMISSIVE` vertex mode
/// (that path routes vertex color through the emissive accumulator).
pub const DBG_BYPASS_VERTEX_COLOR: u32 = 0x400;

/// 0x800 — force ambient occlusion to 1.0 (disable both the screen-space
/// SSAO sample and the RT-AO term in `combinedAO`). Use to bisect whether
/// a hard-edged dark floor patch is AO over-darkening (vanishes with this
/// bit) versus a cast shadow / direct-light occlusion (persists). Paired
/// with `DBG_BYPASS_VERTEX_COLOR` these isolate the two most common
/// "lighting only on certain polygons" causes without touching shadows.
pub const DBG_DISABLE_AO: u32 = 0x800;

/// 0x1000 — revert point/spot lights to the pre-REND-#1451 attenuation:
/// the anti-pop-in cull window doing the ENTIRE attenuation job
/// (`atten = pow(clamp(1 − (d/R)², 0, 1), shape)`, `R = .w`). That
/// formula reads 75% at the authored radius (`d = R/2`) — the bright
/// near-zone ring (Lonesome Road / Ulysses Temple). Default-off path
/// now uses the OpenMW-style two-term model: a physical near-zone
/// falloff keyed to the AUTHORED radius (`knee = dofParams.z × .w`)
/// MULTIPLIED by a soft cull window that fades full→zero from the
/// authored radius out to `.w`. Set this bit to A/B the new model
/// against the legacy one in the same live session (no rebuild) while
/// running the REND-#1451 controlled bench. Also settable via the
/// `light.atten legacy on|off` console command (routes through the
/// `LightTuning` resource → `VulkanContext::light_atten_legacy`).
pub const DBG_LEGACY_LIGHT_ATTEN: u32 = 0x1000;

/// 0x2000 — disable multi-scatter energy compensation
/// (`multiScatterEnergyCompensation`, Fdez-Agüera 2019 / Filament). The
/// default-on path multiplies the single-scatter Cook-Torrance specular
/// lobe by `1 + F0·(1/Ess − 1)` to restore the energy lost to microfacet
/// masking as roughness rises — without it, rough conductors (brushed
/// steel, satin, cookware) progressively darken. The factor is a no-op at
/// low roughness (`Ess → 1`), so it cannot shift the RT reflection
/// roughness gate. Set this bit to A/B the compensated rough metal
/// against the legacy single-scatter look in one live session.
pub const DBG_DISABLE_MULTISCATTER: u32 = 0x2000;

/// 0x4000 — disable the SVGF spatial à-trous wavelet pass
/// (`svgf_atrous.comp`, Schied 2017 §4.3). The default-on path runs the
/// variance-guided edge-stopping wavelet filter after temporal
/// accumulation to remove the per-pixel GI variance the temporal pass
/// leaves behind (the noisy / slow-moiré floor). Setting this bit turns
/// every à-trous iteration into a pass-through copy, so the composite
/// samples the raw temporal-only result — the pre-Phase-4 look — for live
/// A/B in one session.
pub const DBG_DISABLE_ATROUS: u32 = 0x4000;

/// 0x8000 — disable ReSTIR-DI reservoir reuse for a trustworthy raw-direct
/// ablation. In the default production build (`ENABLE_LEGACY_WRS == 0`) this
/// keeps the current-frame streaming-RIS reservoir and its final visibility
/// sample, but disables temporal selection reuse, spatial neighbour reuse,
/// and the direct-radiance EMA. The result is the noisy one-frame direct-light
/// estimator needed to separate transport defects from reuse artifacts.
///
/// In an evaluation build with `ENABLE_LEGACY_WRS == 1`, the same bit still
/// selects the legacy 16-slot WRS arm for historical A/B captures. It is never
/// a no-op: changing its production meaning silently would invalidate the
/// fixed-camera lighting ladder.
pub const DBG_DISABLE_RESTIR: u32 = 0x8000;

/// 0x10000 — disable ReSTIR-DI **spatial** reservoir reuse (ReSTIR "P2",
/// Bitterli 2020 §5) while leaving the temporal reuse (`DBG_DISABLE_RESTIR`
/// path) active. The default-on path samples a small disk of neighbour
/// reservoirs from the *previous* frame's buffer around the reprojected
/// pixel, re-evaluates each neighbour's selected light against the **current**
/// surface (target pdf p̂), and combines them with the same 1/M streaming-RIS
/// estimator the temporal path uses — so a freshly disoccluded or fast-moving
/// pixel inherits many effective samples from its neighbourhood instead of
/// restarting from a single noisy frame. It also seeds the soft-shadow colour
/// EMA from valid neighbours on disocclusion (where temporal reprojection
/// fails), which is what visibly removes the "convergence resets on camera
/// motion" restart noise. Set this bit to A/B temporal-only ReSTIR against the
/// full spatiotemporal path in one live session.
pub const DBG_DISABLE_SPATIAL: u32 = 0x10000;

/// 0x20000 — #1874 diagnostic: visualise the per-fragment screen-space motion
/// vector (`outMotion`, the G-buffer velocity SVGF + TAA reproject with) as
/// colour, so the "ghosted diagonal double-image" can be root-caused live
/// without a RenderDoc capture. Encoding: `rg = 0.5 + motion.xy * scale`,
/// `b = 0.5` — a static camera reads flat grey `(0.5, 0.5, 0.5)` everywhere.
///
/// The decisive read for issue #1874's hypothesis H1 (a *spatially-uniform*
/// bad motion vector shared by SVGF and TAA): under this view a real camera
/// translation shows motion that **varies with depth** (near geometry tints
/// harder than far — parallax), whereas the suspected fault paints the **whole
/// screen one uniform non-grey tint** (a post-projection screen shift with no
/// depth dependence — a stale/jittered `prevViewProj`, not real motion). Park
/// the camera on the artifact and set this bit: uniform tint ⇒ camera-level
/// (`prevViewProj`/origin), depth-varying-but-localised-to-a-body tint ⇒
/// skinning. Diagnostic-only — gated entirely behind the debug bit, no effect
/// on normal rendering.
pub const DBG_VIZ_MOTION: u32 = 0x20000;

/// 0x40000 — disable ReSTIR-DI **temporal** reservoir and radiance-history
/// reuse while leaving current-frame sampling and (unless separately disabled
/// by [`DBG_DISABLE_SPATIAL`]) previous-frame spatial-neighbour reuse active.
/// This separates the two reuse dimensions for controlled evaluation:
///
/// - default: temporal + spatial reuse;
/// - `DBG_DISABLE_SPATIAL`: temporal-only;
/// - `DBG_DISABLE_TEMPORAL`: spatial-only;
/// - both bits: current-frame reservoir only.
///
/// Unlike `DBG_DISABLE_RESTIR`, this never selects the compile-time-gated
/// legacy WRS implementation. It keeps the same ReSTIR estimator and only
/// removes the centre-pixel temporal candidate plus its colour EMA history.
pub const DBG_DISABLE_TEMPORAL: u32 = 0x40000;

/// 0x80000 — display the fragment shader's resolved indirect-light signal
/// directly, before SVGF history and before multiplication by local albedo in
/// composite. This distinguishes "GI rays returned darkness" from
/// "denoising/compositing/exposure buried valid indirect energy".
pub const DBG_VIZ_RAW_INDIRECT: u32 = 0x80000;

/// 0x100000 — display final raster material classification. Opaque surfaces
/// are grey, alpha-tested surfaces green, alpha-blended surfaces red, and
/// glass blue. The diagnostic writes alpha=1 so blend-state membership is
/// visible as a solid classification rather than being obscured by the very
/// transparency defect under investigation.
pub const DBG_VIZ_MATERIAL_STATE: u32 = 0x100000;

/// 0x200000 — display only the stochastic ray-traced diffuse GI bounce,
/// excluding authored cell ambient, AO, reflections, direct light, and SVGF.
/// This is the decisive probe for whether the GI ray estimator contributes
/// energy in a real-content scene.
pub const DBG_VIZ_GI_BOUNCE: u32 = 0x200000;

/// 0x400000 — display the projection jitter and FSR reset contract as a
/// uniform diagnostic colour. Red/green encode the exact render-pixel jitter
/// mapped from `[-0.5, 0.5]` to `[0, 1]`; blue is 1 while an FSR history reset
/// is pending and 0 otherwise. This makes projection/dispatch phase drift and
/// forgotten camera-cut resets visible without a RenderDoc capture.
pub const DBG_VIZ_FSR_TEMPORAL: u32 = 0x400000;

/// 0x800000 — #2218 diagnostic: bisect which shading term first goes
/// non-finite (NaN/Inf). FO3 Megaton's exterior geometry saturates to pure
/// white and survives a 42x exposure crush untouched — a value that ignores
/// a 42x reduction is non-finite, not merely bright (`ACES(Inf) → 1.0`;
/// `NaN` propagates to white through tone mapping). Checks, upstream to
/// downstream: `indirect` (the raw stochastic GI bounce, pre-ambient/AO) →
/// `indirectLight` (adds authored ambient + AO) → `directLight` (the
/// ReSTIR-shaded, shadow-ray-gated direct term + emissive) — the terms that
/// feed the final composite. A fault reports at the earliest term it
/// reaches, since a non-finite value there also poisons every downstream sum.
///   magenta = `indirect` (GI bounce) non-finite
///   yellow  = `indirectLight` (ambient + GI + AO) non-finite
///   red     = `directLight` (direct + shadow + emissive) non-finite
///   green   = every checked term finite at this fragment
pub const DBG_VIZ_NONFINITE: u32 = 0x800000;

/// 0x1000000 — display the scale-aware RT ray-origin offset magnitude as
/// false colour. Blue is approximately 2^-16 world units (the near-origin
/// additive fallback); red is approximately 2^1 world units at large float
/// exponents. A surface that still shows uniform speckle while this view is
/// warm-coloured is not suffering from an undersized self-hit epsilon.
pub const DBG_VIZ_SHADOW_OFFSET: u32 = 0x1000000;

/// 0x2000000 — display the angle between the actual triangle-plane normal
/// used by RT visibility and the fully resolved shading normal. Green is
/// aligned; red is 90 degrees apart. A band localised to warm/red geometry
/// is the shadow-terminator class, not floating-point self-intersection.
pub const DBG_VIZ_NORMAL_DIVERGENCE: u32 = 0x2000000;

/// 0x4000000 — display only the resolved direct-light attachment, including
/// emissive but excluding authored ambient/GI, SVGF, and albedo remodulation.
/// Pair with [`DBG_DISABLE_RESTIR`] for the raw one-frame direct-transport rung
/// of the lighting ablation ladder.
pub const DBG_VIZ_DIRECT: u32 = 0x4000000;

/// 0x8000000 — skip primary direct-light shadow queries while retaining the
/// unshadowed light estimator. GI/reflection hit lighting can still issue its
/// own visibility queries; this bit isolates the shipping direct-shadow path.
pub const DBG_DISABLE_DIRECT_SHADOWS: u32 = 0x8000000;

/// 0x10000000 — skip the bounded diffuse GI path. Authored ambient, direct
/// lighting, reflections, SSAO, and every non-GI pass remain active.
pub const DBG_DISABLE_GI_RAYS: u32 = 0x10000000;

/// 0x20000000 — skip main-pass window portal, fire-refraction, glass IOR, and
/// glossy/metal reflection queries. Glass keeps its zero-ray Fresnel fallback.
pub const DBG_DISABLE_REFLECTION_GLASS_RAYS: u32 = 0x20000000;

/// 0x40000000 — skip every ray-query path in `triangle.frag`. TLAS build and
/// ray-query work in other pipelines remain intact, so baseline→this bit is
/// the main-pass ray budget rather than a whole-frame RT-off measurement.
pub const DBG_DISABLE_ALL_MAIN_RAYS: u32 = 0x40000000;

/// 0x80000000 — false-colour the final ReSTIR-selected light index. A stable
/// integer hash maps each SSBO index to a distinct colour; black means the
/// fragment had no valid reservoir selection. This makes a selected-index /
/// shadow-ray payload mismatch visible without conflating it with BRDF,
/// visibility, denoising, or composite energy.
pub const DBG_VIZ_SELECTED_LIGHT: u32 = 0x80000000;

/// Compound selector (not a new bit): false-colour the material shading lobe
/// while preserving every legacy one-bit debug flag. Enable it by setting both
/// `DBG_VIZ_MATERIAL_STATE` and `DBG_VIZ_SELECTED_LIGHT`; the shader checks
/// this exact combination before either constituent view.
pub const DBG_VIZ_MATERIAL_LOBES: u32 = DBG_VIZ_MATERIAL_STATE | DBG_VIZ_SELECTED_LIGHT;

/// Compound selector (not a new bit): false-colour the continuous `rtLOD`
/// value used by reflection/GI and portal-cost gates. Glass identity and thick
/// transmission are deliberately not distance-gated. Enable both bits.
/// This is the measurement surface required before retuning RT_LOD_SCALE.
pub const DBG_VIZ_RT_LOD: u32 = DBG_VIZ_MATERIAL_STATE | DBG_VIZ_GI_BOUNCE;

/// Compound selector (not a new bit): display the final selected direct-light
/// visibility before BRDF, ReSTIR weight, temporal accumulation, indirect,
/// composite, exposure, or tone mapping. Greyscale is luminance of the
/// material-aware RGB transmittance (black=blocked, white=fully visible);
/// magenta means no valid reservoir sample/ray existed for the fragment, so
/// "occluded" can never be confused with "nothing selected".
pub const DBG_VIZ_SHADOW_VISIBILITY: u32 = DBG_VIZ_SELECTED_LIGHT | DBG_VIZ_DIRECT;

/// Debug-viz views that are correctness oracles, keyed by **any one bit**:
/// if the flag word carries any of these, raw output is required.
///
/// #2978 — this catalog plus [`DBG_VIZ_RAW_OUTPUT_ALL`] is the single source
/// of truth for the raw-output policy. `build.rs` folds it into the
/// `DBG_VIZ_RAW_OUTPUT_ANY_MASK` / `DBG_VIZ_REQUIRES_RAW_OUTPUT(flags)`
/// header emit that `composite.frag` and `presentation.frag` consume, and
/// `shader_constants::debug_viz_requires_raw_output` evaluates the same two
/// catalogs in Rust. Before that the policy was hand-written once in Rust and
/// twice in GLSL, held together only by a four-literal `source.contains`
/// subset check — so a fifth view could land in Rust while both shaders went
/// on tone-mapping the oracle, with the whole suite green.
///
/// Note the compound views need no entry here: `DBG_VIZ_SHADOW_VISIBILITY`
/// and `DBG_VIZ_MATERIAL_LOBES` both contain `DBG_VIZ_SELECTED_LIGHT`, so
/// they already match on that bit.
pub const DBG_VIZ_RAW_OUTPUT_ANY: &[(&str, u32)] = &[
    ("DBG_VIZ_SELECTED_LIGHT", DBG_VIZ_SELECTED_LIGHT),
    ("DBG_VIZ_DIRECT", DBG_VIZ_DIRECT),
    ("DBG_VIZ_RAW_INDIRECT", DBG_VIZ_RAW_INDIRECT),
    ("DBG_VIZ_AO", DBG_VIZ_AO),
];

/// Correctness-oracle views keyed by an **exact compound**: every bit in the
/// mask must be set, because the constituent bits individually select a
/// different (non-oracle) view. `DBG_VIZ_RT_LOD` is `MATERIAL_STATE |
/// GI_BOUNCE`, and neither of those alone requires raw output.
///
/// Companion to [`DBG_VIZ_RAW_OUTPUT_ANY`]; see that constant for the #2978
/// rationale.
pub const DBG_VIZ_RAW_OUTPUT_ALL: &[(&str, u32)] = &[("DBG_VIZ_RT_LOD", DBG_VIZ_RT_LOD)];

/// Folded [`DBG_VIZ_RAW_OUTPUT_ANY`] mask. A `const fn` rather than a
/// `pub const DBG_…: u32` so it stays out of the `DBG_*` *bit* census that
/// `dbg_bits_catalog_covers_every_dbg_constant` counts — it is derived from
/// bits, not one of them.
pub const fn dbg_viz_raw_output_any_mask() -> u32 {
    let mut mask = 0u32;
    let mut i = 0;
    while i < DBG_VIZ_RAW_OUTPUT_ANY.len() {
        mask |= DBG_VIZ_RAW_OUTPUT_ANY[i].1;
        i += 1;
    }
    mask
}

/// Single source of truth for every `DBG_*` debug-viz bit, in emit order.
/// Both `build.rs` (GLSL header emit) and `shader_constants.rs`'s test
/// module (`generated_header_contains_all_defines` value-pin,
/// `triangle_frag_dbg_bits_not_redeclared` no-shadow guard, and
/// `dbg_bits_catalog_covers_every_dbg_constant`) drive off this single list,
/// so a new `DBG_*` constant can no longer land covered by only one (or
/// zero) of those three contracts. Pre-#1860 `build.rs` hand-emitted each
/// `DBG_*` `writeln!` separately and this catalog (then test-only, living in
/// `shader_constants.rs`) had drifted to 13 of 18 constants — the 5 newest
/// bits (`DBG_DISABLE_MULTISCATTER`/`ATROUS`/`RESTIR`/`SPATIAL`,
/// `DBG_VIZ_MOTION`) bypassed both the value-pin and the no-redeclare guard
/// silently. See #1482 (original catalog fix) / #1860 (this fix, moving the
/// catalog here so `build.rs` can drive its emit from it too).
///
/// **The `u32` is full.** #3563 — the 32 single-bit `DBG_*` constants cover
/// bits 0-31 with no gaps, so there is no free bit to allocate and a 33rd
/// bit could only be written as a duplicate of an existing value.
/// `dbg_bits_are_single_bit_and_pairwise_disjoint` (`shader_constants.rs`)
/// is what catches that; the pre-existing count-parity guard cannot, because
/// it compares entry counts, never values.
///
/// No recyclable slot remains: bit 9 became [`DBG_VIZ_AO`] and bit 5
/// [`DBG_DISABLE_SVGF`] (M-LIGHT, 2026-11-02). Future debug expansion must
/// use the named-view discriminant (`RenderDebugMode`, `render_debug.x`) or
/// coordinate with the history-dependent weather-surface payload already
/// carried in `GpuCamera.render_debug.w`; that lane is no longer an unused
/// flag word.
///
/// The last three entries are compound unions of bits already listed above
/// them, not bits of their own; the uniqueness guard skips them by name.
pub const DBG_BITS: &[(&str, u32)] = &[
    ("DBG_BYPASS_POM", DBG_BYPASS_POM),
    ("DBG_BYPASS_DETAIL", DBG_BYPASS_DETAIL),
    ("DBG_VIZ_NORMALS", DBG_VIZ_NORMALS),
    ("DBG_VIZ_TANGENT", DBG_VIZ_TANGENT),
    ("DBG_BYPASS_NORMAL_MAP", DBG_BYPASS_NORMAL_MAP),
    ("DBG_DISABLE_SVGF", DBG_DISABLE_SVGF),
    ("DBG_VIZ_RENDER_LAYER", DBG_VIZ_RENDER_LAYER),
    ("DBG_VIZ_GLASS_PASSTHRU", DBG_VIZ_GLASS_PASSTHRU),
    ("DBG_DISABLE_SPECULAR_AA", DBG_DISABLE_SPECULAR_AA),
    ("DBG_VIZ_AO", DBG_VIZ_AO),
    ("DBG_BYPASS_VERTEX_COLOR", DBG_BYPASS_VERTEX_COLOR),
    ("DBG_DISABLE_AO", DBG_DISABLE_AO),
    ("DBG_LEGACY_LIGHT_ATTEN", DBG_LEGACY_LIGHT_ATTEN),
    ("DBG_DISABLE_MULTISCATTER", DBG_DISABLE_MULTISCATTER),
    ("DBG_DISABLE_ATROUS", DBG_DISABLE_ATROUS),
    ("DBG_DISABLE_RESTIR", DBG_DISABLE_RESTIR),
    ("DBG_DISABLE_SPATIAL", DBG_DISABLE_SPATIAL),
    ("DBG_VIZ_MOTION", DBG_VIZ_MOTION),
    ("DBG_DISABLE_TEMPORAL", DBG_DISABLE_TEMPORAL),
    ("DBG_VIZ_RAW_INDIRECT", DBG_VIZ_RAW_INDIRECT),
    ("DBG_VIZ_MATERIAL_STATE", DBG_VIZ_MATERIAL_STATE),
    ("DBG_VIZ_GI_BOUNCE", DBG_VIZ_GI_BOUNCE),
    ("DBG_VIZ_FSR_TEMPORAL", DBG_VIZ_FSR_TEMPORAL),
    ("DBG_VIZ_NONFINITE", DBG_VIZ_NONFINITE),
    ("DBG_VIZ_SHADOW_OFFSET", DBG_VIZ_SHADOW_OFFSET),
    ("DBG_VIZ_NORMAL_DIVERGENCE", DBG_VIZ_NORMAL_DIVERGENCE),
    ("DBG_VIZ_DIRECT", DBG_VIZ_DIRECT),
    ("DBG_DISABLE_DIRECT_SHADOWS", DBG_DISABLE_DIRECT_SHADOWS),
    ("DBG_DISABLE_GI_RAYS", DBG_DISABLE_GI_RAYS),
    (
        "DBG_DISABLE_REFLECTION_GLASS_RAYS",
        DBG_DISABLE_REFLECTION_GLASS_RAYS,
    ),
    ("DBG_DISABLE_ALL_MAIN_RAYS", DBG_DISABLE_ALL_MAIN_RAYS),
    ("DBG_VIZ_SELECTED_LIGHT", DBG_VIZ_SELECTED_LIGHT),
    ("DBG_VIZ_MATERIAL_LOBES", DBG_VIZ_MATERIAL_LOBES),
    ("DBG_VIZ_RT_LOD", DBG_VIZ_RT_LOD),
    ("DBG_VIZ_SHADOW_VISIBILITY", DBG_VIZ_SHADOW_VISIBILITY),
];

/// #1799 / PERF-D5-NEW-01 — compile-time gate for the legacy 16-slot WRS
/// reservoir arrays (`resLight[16]` / `resWSel[16]`) that `DBG_DISABLE_RESTIR`
/// A/Bs against. `DBG_DISABLE_RESTIR` is a RUNTIME bit read from a uniform, so
/// even on the ~100% of production frames that take the ReSTIR path and never
/// touch those arrays, the compiler still had to budget their per-invocation
/// register / local-memory footprint — the declaration + init loop ran
/// unconditionally, ahead of the runtime `useRestir` branch that gated
/// everything else about them. glslangValidator's preprocessor, unlike the
/// runtime branch, can actually eliminate dead code — but only if the
/// legacy-WRS source text is behind a `#if`, not an `if` on a uniform value.
///
/// `0` (default): the legacy WRS arm — declarations, streaming writes, and
/// pass-2 shadow-ray reads — is preprocessed OUT of `triangle.frag` entirely.
/// `DBG_DISABLE_RESTIR` then disables all history/neighbour reuse while
/// retaining the current-frame reservoir, so the diagnostic remains useful
/// without reintroducing the legacy array footprint.
///
/// `1`: restores the pre-fix behavior verbatim — the legacy arrays exist and
/// `DBG_DISABLE_RESTIR` again live-toggles between the two paths at runtime.
/// Flip this to `1` and recompile `triangle.frag` to A/B; per the mechanism
/// #1758 established for `SKIN_WORKGROUP_SIZE`, that A/B now costs a shader
/// recompile instead of a per-frame register tax on every production build.
pub const ENABLE_LEGACY_WRS: u32 = 0;

// ---------------------------------------------------------------------------
// Generated-header emit table (#5097)
//
// The three-way hand-typing this table retires: a constant was declared here,
// hand-emitted by a `writeln!` in `build.rs` (choosing the `u` suffix or the
// `{:?}` float format by hand), and re-typed a third time in
// `shader_constants.rs`'s pin list — where a wrong suffix typed twice passed
// both gates. Now `SHADER_DEFINES` below is the one place the header's lines
// are declared, `build.rs` walks it, and the pin test re-renders it and
// compares the committed `shader_constants.glsl` byte for byte.
//
// Adding a constant is one edit plus one table line: declare it above, add
// its `shader_define!(Kind NAME)` row in its section (the sections and their
// order ARE the header), rebuild. The table-covers-all test in
// `shader_constants.rs` fails if the declaration landed without its row.
//
// #5808 — the generator (`ShaderValue`, `HeaderLine`, the header renderer and
// the row macros) lives in `shader_constants_gen.rs`, `include!`d ahead of this
// file by both consumers, so this file is the data alone. A row names its
// constant once: the macro `stringify!`s the header name from the identifier
// the value reads, so no row can emit one constant's value under another's
// name.

/// Every line of `shaders/include/shader_constants.glsl`, in emit order —
/// sections, comments and all. The table is the header.
pub const SHADER_DEFINES: &[HeaderLine] = &[
    HeaderLine::Blank,
    HeaderLine::Comment("Depth-buffer convention (#3308)"),
    shader_define!(UintPlain BYRO_REVERSED_Z),
    shader_define!(Float BYRO_DEPTH_CLEAR),
    shader_define!(Float MATERIAL_MIN_ROUGHNESS),
    HeaderLine::Blank,
    HeaderLine::Comment("Rec. 709 luma weights, linear sRGB (#4347)"),
    shader_define!(Vec3 LUMA_REC709),
    HeaderLine::Blank,
    HeaderLine::Comment("Cluster grid"),
    shader_define!(Uint CLUSTER_TILES_X),
    shader_define!(Uint CLUSTER_TILES_Y),
    shader_define!(Uint CLUSTER_SLICES_Z),
    shader_define!(Float CLUSTER_NEAR),
    shader_define!(Float CLUSTER_FAR_FLOOR),
    shader_define!(Float CLUSTER_FAR_FALLBACK),
    shader_define!(Uint MAX_LIGHTS_PER_CLUSTER),
    HeaderLine::Blank,
    HeaderLine::Comment("ReSTIR reservoir packing + scene-light upload count"),
    shader_define!(Uint MAX_LIGHTS as u32),
    shader_define!(Uint RESERVOIR_LIGHT_BITS),
    shader_define!(Uint RESERVOIR_LIGHT_MASK),
    shader_define!(Uint RESERVOIR_SURFACE_MASK),
    HeaderLine::Blank,
    HeaderLine::Comment("ReSTIR-DI direct-light EMA caps/floors + camera history mode (#5617)"),
    shader_define!(Float RESTIR_HISTORY_CAP_PARKED),
    shader_define!(Float RESTIR_HISTORY_CAP_MOVING),
    shader_define!(Float RESTIR_ALPHA_FLOOR_PARKED),
    shader_define!(Float RESTIR_ALPHA_FLOOR_MOVING),
    shader_define!(Float RESTIR_ALPHA_FLOOR_MOVER_TAINTED),
    shader_define!(Float RESTIR_SURFACE_NORMAL_COS),
    shader_define!(Float RESTIR_TEMPORAL_DEPTH_FLOOR),
    shader_define!(Float RESTIR_SUBSTRATE_DEPTH_FLOOR),
    shader_define!(Float RESTIR_DEPTH_REL_TOL),
    shader_define!(Float RESTIR_VIEW_COS_FLOOR),
    shader_define!(Float RESTIR_MOVER_SETTLE_FRAMES),
    shader_define!(Uint RESTIR_MAX_MOVED_SURFACES),
    shader_define!(Float SHADOW_FILTER_NORMAL_POWER),
    shader_define!(Float SHADOW_FILTER_DEPTH_SLOPE_SCALE),
    shader_define!(Float SHADOW_FILTER_RATIO_SIGMA),
    shader_define!(Float SHADOW_FILTER_RATIO_DEADBAND),
    shader_define!(Float SHADOW_FILTER_CONFIDENT_HISTORY),
    shader_define!(Float SHADOW_FILTER_DEPTH_REL_TOL),
    shader_define!(Float SHADOW_FILTER_RADIUS_MIN),
    shader_define!(Float SHADOW_FILTER_PENUMBRA_RADIUS_SCALE),
    shader_define!(Float SHADOW_COS_WEIGHT_MIN_CENTRE),
    shader_define!(Float SHADOW_COS_WEIGHT_MAX),
    shader_define!(Uint SHADOW_FILTER_SEARCH_HALF),
    shader_define!(Uint SHADOW_FILTER_SEARCH_STRIDE),
    shader_define!(UintPlain ENV_BRDF_LUT_SIZE),
    shader_define!(Float FAR_SUN_RAMP_WIDTH),
    shader_define!(Uint FAR_SUN_MAX_TAPS),
    shader_define!(Float FAR_SUN_REACH),
    shader_define!(Float FAR_SUN_BIAS_FRAC),
    shader_define!(Float FAR_SUN_THICKNESS_FRAC),
    shader_define!(Float FAR_SUN_TAP_MIN),
    shader_define!(Float FAR_SUN_TAP_MAX),
    shader_define!(Float HISTORY_MODE_MOVING),
    shader_define!(Float HISTORY_MODE_PARKED),
    shader_define!(Float HISTORY_MODE_SCENE_STATIC),
    shader_define!(Float HISTORY_MODE_RIG_STATIC),
    HeaderLine::Blank,
    HeaderLine::Comment("Ray-query alpha-skip walk budget (#2265 / TD7-001)"),
    shader_define!(Uint MAX_ALPHA_SKIP_LAYERS),
    HeaderLine::Comment("Transmission-lobe self-skip hop budget (#5249)"),
    shader_define!(Uint MAX_TRANSMISSION_SELF_SKIPS),
    HeaderLine::Blank,
    HeaderLine::Comment("RT reach budgets shared between water.frag and triangle.frag (#3745 / TD7-2026-08-30-01)"),
    shader_define!(Float RT_REFLECTION_MAX_DIST),
    shader_define!(Float RT_REFRACTION_MAX_DIST),
    shader_define!(Float RT_DIST_FALLOFF),
    HeaderLine::Comment("Glass reflection and sky escape reaches (triangle.frag, #7525)"),
    shader_define!(Float RT_GLASS_REFLECTION_MAX_DIST),
    shader_define!(Float RT_SKY_ESCAPE_MAX_DIST),
    HeaderLine::Comment("Ray query flags"),
    shader_define!(UintPlain RAY_FLAGS_OPAQUE),
    HeaderLine::Blank,
    HeaderLine::Comment("Vertex layout (global SSBO)"),
    shader_define!(Uint VERTEX_STRIDE_FLOATS),
    HeaderLine::Comment("Skinned-vertex output stride — position only (#2170)."),
    shader_define!(Uint SKIN_OUTPUT_STRIDE_FLOATS),
    shader_define!(Uint VERTEX_COLOR_OFFSET_FLOATS),
    shader_define!(Uint VERTEX_NORMAL_OFFSET_FLOATS),
    shader_define!(Uint VERTEX_UV_OFFSET_FLOATS),
    shader_define!(Uint VERTEX_BONE_INDICES_OFFSET_FLOATS),
    shader_define!(Uint VERTEX_BONE_WEIGHTS_OFFSET_FLOATS),
    HeaderLine::Comment("GpuMaterial as a flat word array (volumetrics_inject.comp's alpha-aware sun trace)."),
    shader_define!(Uint GPU_MATERIAL_STRIDE_WORDS),
    shader_define!(Uint MATERIAL_FLAGS_WORD),
    shader_define!(Uint MATERIAL_ALPHA_THRESHOLD_WORD),
    shader_define!(Uint MATERIAL_ALPHA_TEST_FUNC_WORD),
    shader_define!(Uint MATERIAL_OPACITY_MAP_WORD),
    shader_define!(Uint MATERIAL_KIND_WORD),
    shader_define!(Uint MATERIAL_ALPHA_WORD),
    shader_define!(Uint MATERIAL_UV_OFFSET_WORD),
    shader_define!(Uint MATERIAL_UV_SCALE_WORD),
    HeaderLine::Comment("Splat lanes are packed 4x u8 unorm, not floats — recover with"),
    HeaderLine::Comment("unpackUnorm4x8(floatBitsToUint(vertexData[base + N]))."),
    shader_define!(Uint VERTEX_SPLAT0_OFFSET_FLOATS),
    shader_define!(Uint VERTEX_SPLAT1_OFFSET_FLOATS),
    HeaderLine::Blank,
    HeaderLine::Comment("Exterior LAND terrain grid (#4052)"),
    shader_define!(Uint LAND_GRID_VERTS),
    shader_define!(Float LAND_VERTEX_SPACING),
    shader_define!(Float EXTERIOR_CELL_UNITS),
    shader_define!(Float LAND_TEXTURE_TILES_PER_CELL),
    shader_define!(Uint VERTEX_TANGENT_OFFSET_FLOATS),
    HeaderLine::Blank,
    HeaderLine::Comment("Ground-cover chunking + §11.1 sampling bench (#4052)"),
    shader_define!(Float GROUNDCOVER_CHUNK_UNITS),
    shader_define!(Uint GROUNDCOVER_DETAIL_ATLAS_EDGE),
    shader_define!(Float GROUNDCOVER_DETAIL_NORMAL_STRENGTH),
    shader_define!(Uint GROUNDCOVER_CHUNKS_PER_CELL_SIDE),
    shader_define!(UintPlain GROUNDCOVER_BENCH_WORKGROUP),
    shader_define!(Uint GROUNDCOVER_BENCH_BLADE_VERTS),
    HeaderLine::Blank,
    HeaderLine::Comment("Terrain distance softening toward the LOD look"),
    shader_define!(Float TERRAIN_LOD_SOFTEN_MIPS),
    shader_define!(Float TERRAIN_LOD_SOFTEN_ONSET_FRACTION),
    HeaderLine::Comment("Ground-cover density field + scatter (#4054)"),
    shader_define!(Uint GROUNDCOVER_NO_TERRAIN_TILE),
    shader_define!(Float GROUNDCOVER_NO_WATER),
    shader_define!(Float GROUNDCOVER_SLOPE_GATE_START),
    shader_define!(Float GROUNDCOVER_SLOPE_GATE_FULL),
    shader_define!(Float GROUNDCOVER_MOISTURE_FALLOFF_UNITS),
    shader_define!(Float GROUNDCOVER_MOISTURE_FLOOR),
    shader_define!(Float GROUNDCOVER_MOISTURE_SUBMERGED_DEPTH),
    shader_define!(Float GROUNDCOVER_SHELTER_CURVATURE_SCALE),
    shader_define!(Float GROUNDCOVER_SHELTER_STRENGTH),
    shader_define!(Float GROUNDCOVER_CLUMP_CELL_UNITS),
    shader_define!(Float GROUNDCOVER_CLUMP_CONTRAST),
    shader_define!(Float GROUNDCOVER_CLUMP_FLOOR),
    shader_define!(Float GROUNDCOVER_REGION_UNITS),
    shader_define!(Float GROUNDCOVER_REGION_AMPLITUDE),
    shader_define!(Float GROUNDCOVER_CLUMP_MEAN),
    shader_define!(Float GROUNDCOVER_CLUMP_HEIGHT_VARIATION),
    shader_define!(Float GROUNDCOVER_CLUMP_TINT_VARIATION),
    shader_define!(Float GROUNDCOVER_HEIGHT_FIELD_UNITS),
    shader_define!(Float GROUNDCOVER_HEIGHT_FIELD_VARIATION),
    shader_define!(Float GROUNDCOVER_FADE_START),
    shader_define!(Float CLOUD_REF_WIDTH),
    shader_define!(Float CLOUD_TILE_SCALE_LAYER_0),
    shader_define!(Float GROUNDCOVER_DRAW_DISTANCE),
    shader_define!(UintPlain GROUNDCOVER_SCATTER_WORKGROUP),
    shader_define!(UintPlain GROUNDCOVER_MODEL_WORKGROUP),
    shader_define!(Float GROUNDCOVER_WIND_NOISE_UNITS),
    shader_define!(Float GROUNDCOVER_WIND_MAX_BEND),
    shader_define!(Float GROUNDCOVER_WIND_ADVECTION_SCALE),
    shader_define!(Float GROUNDCOVER_GUST_CELL_UNITS),
    shader_define!(Float GROUNDCOVER_GUST_RADIUS_FRACTION),
    shader_define!(Float GROUNDCOVER_GUST_PERIOD_S),
    shader_define!(Float GROUNDCOVER_GUST_DURATION_S),
    shader_define!(Float GROUNDCOVER_GUST_PROBABILITY),
    shader_define!(Float GROUNDCOVER_GUST_GAIN),
    shader_define!(Float GROUNDCOVER_GUST_CALM_FLOOR),
    shader_define!(Float GROUNDCOVER_GUST_MIN_DRIFT_SPEED),
    shader_define!(Uint GROUNDCOVER_GUST_PHASE_SALT),
    shader_define!(Float GROUNDCOVER_WIND_HARMONIC_FREQUENCY_MULTIPLIER),
    shader_define!(Float GROUNDCOVER_WIND_SECONDARY_AMPLITUDE),
    shader_define!(Float GROUNDCOVER_WIND_LATERAL_FRACTION),
    shader_define!(Float GROUNDCOVER_MAX_WIND_SPEED),
    shader_define!(Float GROUNDCOVER_TWO_PI),
    shader_define!(Float GROUNDCOVER_WIND_FLOW_FLOOR),
    shader_define!(Float GROUNDCOVER_WIND_STIFFNESS_ATTENUATION),
    shader_define!(Float GROUNDCOVER_REST_LEAN_BASE),
    shader_define!(Float GROUNDCOVER_REST_LEAN_VARIATION),
    shader_define!(Float GROUNDCOVER_ROOT_TILT_MIN_RADIANS),
    shader_define!(Float GROUNDCOVER_ROOT_TILT_MAX_RADIANS),
    shader_define!(Float GROUNDCOVER_GOLDEN_ANGLE_RADIANS),
    shader_define!(Float GROUNDCOVER_ROOT_HEADING_JITTER_RADIANS),
    shader_define!(Float GROUNDCOVER_MAX_LEAN_FRACTION),
    shader_define!(Float GROUNDCOVER_TERRAIN_NORMAL_WEIGHT),
    shader_define!(Float GROUNDCOVER_TWIST_RADIANS),
    shader_define!(Float GROUNDCOVER_MIN_VISIBLE_HALF_WIDTH_PIXELS),
    shader_define!(Float GROUNDCOVER_MAX_WIDTH_MULTIPLIER),
    shader_define!(Float GROUNDCOVER_COLOUR_JITTER_MIN),
    shader_define!(Float GROUNDCOVER_COLOUR_JITTER_MAX),
    shader_define!(Float GROUNDCOVER_NEUTRAL_LUMA),
    shader_define!(Float GROUNDCOVER_GROUND_COLOUR_FOOTPRINT),
    shader_define!(Float GROUNDCOVER_CHROMA_VIBRANCE),
    shader_define!(Float GROUNDCOVER_FLOOR_COLOUR_ROOT_SHARE),
    shader_define!(Float GROUNDCOVER_FLOOR_COLOUR_TIP_SHARE),
    shader_define!(Float GROUNDCOVER_CHROMA_MIN_LIGHTNESS),
    shader_define!(Uint GROUNDCOVER_GAMUT_BISECTION_STEPS),
    shader_define!(Float GROUNDCOVER_HEIGHT_FIELD_OFFSET_X),
    shader_define!(Float GROUNDCOVER_HEIGHT_FIELD_OFFSET_Y),
    HeaderLine::Blank,
    HeaderLine::Comment("Ground-cover light response (§12.1/12.2/12.5/12.6, #4057)"),
    shader_define!(Float GROUNDCOVER_CANOPY_EXTINCTION_K),
    shader_define!(Float GROUNDCOVER_CANOPY_LEAF_AREA_DENSITY),
    shader_define!(Float GROUNDCOVER_CANOPY_MIN_COS),
    shader_define!(Float GROUNDCOVER_SKY_DIFFUSIVITY),
    shader_define!(Float GROUNDCOVER_BLADE_TRANSMISSION_EXTINCTION),
    shader_define!(Float GROUNDCOVER_TRANSMISSION_DISTORTION),
    shader_define!(Float GROUNDCOVER_TRANSMISSION_POWER),
    shader_define!(Float GROUNDCOVER_SHEEN_F0),
    shader_define!(Float GROUNDCOVER_SHEEN_ROUGHNESS),
    HeaderLine::Blank,
    HeaderLine::Comment("Ground-cover interaction field (§12.4, #4058)"),
    shader_define!(Float GROUNDCOVER_INTERACTION_UNITS),
    shader_define!(Float GROUNDCOVER_INTERACTION_HALF_LIFE_SECONDS),
    shader_define!(Float GROUNDCOVER_INTERACTION_MAX_BEND),
    shader_define!(Uint GROUNDCOVER_INTERACTION_TEXELS),
    shader_define!(Uint GROUNDCOVER_INTERACTION_MAX_DISTURBERS),
    shader_define!(UintPlain GROUNDCOVER_INTERACTION_WORKGROUP),
    shader_define!(Uint GROUNDCOVER_BLADE_SEGMENTS_NEAR),
    shader_define!(Uint GROUNDCOVER_BLADE_SEGMENTS_MID),
    shader_define!(Uint GROUNDCOVER_LOD_TIERS),
    shader_define!(Uint GROUNDCOVER_BLADE_SEGMENTS_FAR),
    shader_define!(Uint GROUNDCOVER_BLADES_PER_POINT_MID),
    shader_define!(Uint GROUNDCOVER_BLADES_PER_POINT_FAR),
    shader_define!(Float GROUNDCOVER_LOD_NEAR_END),
    shader_define!(Float GROUNDCOVER_LOD_MID_END),
    shader_define!(Float GROUNDCOVER_LOD_MORPH_UNITS),
    shader_define!(Float GROUNDCOVER_BLADE_FADE_START),
    shader_define!(Float GROUNDCOVER_FADE_COVERAGE_MAX_GAIN),
    shader_define!(Float GROUNDCOVER_COVERAGE_MAX_WIDEN),
    shader_define!(Uint GROUNDCOVER_BLADES_PER_POINT),
    shader_define!(Uint GROUNDCOVER_SPECIES_TABLE_SIZE),
    shader_define!(Uint GROUNDCOVER_CANDIDATES_PER_THREAD),
    shader_define!(Uint GROUNDCOVER_MAX_BLADES_PER_CHUNK),
    shader_define!(Uint GROUNDCOVER_MAX_CHUNKS),
    shader_define!(Uint GROUNDCOVER_MODEL_POINTS_PER_CHUNK),
    shader_define!(Uint GROUNDCOVER_MODEL_MAX_RECORDS),
    shader_define!(Uint GROUNDCOVER_MODEL_MAX_SHAPES),
    shader_define!(Uint GROUNDCOVER_MODEL_SCALE_STREAM),
    shader_define!(Uint GROUNDCOVER_MODEL_PHASE_PLACE),
    shader_define!(Uint GROUNDCOVER_MODEL_PHASE_LAYOUT),
    shader_define!(Uint GROUNDCOVER_MODEL_PHASE_EMIT),
    shader_define!(Uint GROUNDCOVER_MODEL_FLAG_AFFINITY_IN_PICK),
    shader_define!(Uint GROUNDCOVER_MODEL_RECORD_FLAG_UNIFORM_SCALING),
    shader_define!(Uint GROUNDCOVER_MODEL_RECORD_FLAG_FIT_TO_SLOPE),
    shader_define!(Uint GROUNDCOVER_MODEL_RECORD_FLAG_SWAYS),
    shader_define!(Uint GROUNDCOVER_MODEL_SHAPE_FLAG_NON_UNIFORM),
    shader_define!(Uint GROUNDCOVER_MODEL_RECORD_BITS),
    shader_define!(Uint GROUNDCOVER_WATER_RULE_ABOVE_AT_LEAST),
    shader_define!(Uint GROUNDCOVER_WATER_RULE_ABOVE_AT_MOST),
    shader_define!(Uint GROUNDCOVER_WATER_RULE_BELOW_AT_LEAST),
    shader_define!(Uint GROUNDCOVER_WATER_RULE_BELOW_AT_MOST),
    shader_define!(Uint GROUNDCOVER_WATER_RULE_EITHER_AT_LEAST),
    shader_define!(Uint GROUNDCOVER_WATER_RULE_EITHER_AT_MOST),
    shader_define!(Uint GROUNDCOVER_MODEL_SEED_SALT),
    shader_define!(Uint GROUNDCOVER_MODEL_COUNT_REGION),
    shader_define!(Uint GROUNDCOVER_MODEL_BASE_REGION),
    shader_define!(Uint GROUNDCOVER_MODEL_CHUNK_TOTAL_REGION),
    shader_define!(Uint GROUNDCOVER_MODEL_SHAPE_REGION),
    shader_define!(Uint GROUNDCOVER_MODEL_STATS_REGION),
    shader_define!(Uint GROUNDCOVER_MAX_CELLS),
    shader_define!(Uint GROUNDCOVER_MODEL_SELECTION_WORDS),
    shader_define!(Uint GROUNDCOVER_MODEL_COVER_LANES),
    shader_define!(Uint GROUNDCOVER_MODEL_COVER_MASK_WORDS),
    shader_define!(Uint GROUNDCOVER_MODEL_COVER_CELL_WORDS),
    shader_define!(Uint GROUNDCOVER_MODEL_COVER_REGION),
    shader_define!(Uint GROUNDCOVER_HISTOGRAM_BUCKETS),
    HeaderLine::Blank,
    HeaderLine::Comment("Ground-cover blade geometry guards"),
    shader_define!(Float GROUNDCOVER_BEZIER_CONTROL_FRACTION),
    shader_define!(Float GROUNDCOVER_BEZIER_BEND_CARRY_MIN),
    shader_define!(Float GROUNDCOVER_BEZIER_BEND_CARRY_MAX),
    shader_define!(Float GROUNDCOVER_BLADE_VECTOR_EPSILON),
    shader_define!(Float MLP_REFRACTION_UV_PER_UNIT),
    shader_define!(Float GROUNDCOVER_PROJECTED_DEPTH_EPSILON),
    HeaderLine::Blank,
    HeaderLine::Comment("Skinning"),
    shader_define!(Uint MAX_BONES_PER_MESH),
    shader_define!(UintPlain SKIN_WORKGROUP_SIZE),
    HeaderLine::Blank,
    HeaderLine::Comment("TSD-4.1 terrain displacement patches (#7152)"),
    shader_define!(Uint TERRAIN_PATCH_QUADS),
    shader_define!(Uint TERRAIN_PATCH_VERTS),
    shader_define!(Uint TERRAIN_PATCH_VERTEX_COUNT),
    shader_define!(Uint TERRAIN_PATCHES_PER_CELL_SIDE),
    shader_define!(Uint TERRAIN_PATCH_LATTICE_PER_LAND_SPACING),
    shader_define!(Uint TERRAIN_PATCH_CELL_LATTICE),
    shader_define!(Uint TERRAIN_PATCH_SLOTS),
    shader_define!(Uint TERRAIN_PATCH_COARSE_STEP),
    shader_define!(Uint TERRAIN_PATCH_COARSE_QUADS),
    shader_define!(Uint TERRAIN_PATCH_COARSE_VERTS),
    shader_define!(Uint TERRAIN_PATCH_COARSE_VERTEX_COUNT),
    shader_define!(Uint TERRAIN_PATCH_COARSE_MASK_SHIFT),
    shader_define!(Uint TLAS_SBT_TAG_TERRAIN_PATCH),
    shader_define!(Float TERRAIN_PATCH_LATTICE_STEP),
    shader_define!(UintPlain TERRAIN_PATCH_WORKGROUP),
    shader_define!(Uint TERRAIN_PATCH_EDGE_SAMPLES),
    shader_define!(Uint TERRAIN_PATCH_READBACK_WORDS),
    HeaderLine::Blank,
    HeaderLine::Comment("Material kind enum (`GpuMaterial.materialKind`)."),
    HeaderLine::Comment("Authoritative values: scene_buffer/constants.rs. #1401."),
    shader_define!(Uint MATERIAL_KIND_ENVMAP),
    shader_define!(Uint MATERIAL_KIND_SKIN_TINT),
    shader_define!(Uint MATERIAL_KIND_HAIR_TINT),
    shader_define!(Uint MATERIAL_KIND_MULTI_LAYER_PARALLAX),
    shader_define!(Uint MATERIAL_KIND_SPARKLE_SNOW),
    shader_define!(Uint MATERIAL_KIND_EYE_ENVMAP),
    HeaderLine::Comment("Decal slots per material — the GpuMaterial decal quartet (#5848)"),
    shader_define!(Uint MATERIAL_DECAL_SLOTS),
    shader_define!(Uint MATERIAL_KIND_GLASS),
    shader_define!(Uint MATERIAL_KIND_EFFECT_SHADER),
    shader_define!(Uint MATERIAL_KIND_NO_LIGHTING),
    shader_define!(Uint MATERIAL_KIND_FIRE_REFRACTION),
    shader_define!(Uint RENDER_LAYER_ARCHITECTURE),
    shader_define!(Uint RENDER_LAYER_CLUTTER),
    shader_define!(Uint RENDER_LAYER_ACTOR),
    shader_define!(Uint RENDER_LAYER_DECAL),
    shader_define!(Uint TONEMAP_OP_ACES),
    shader_define!(Uint TONEMAP_OP_AGX),
    shader_define!(Float EXPOSURE_METER_NEUTRAL),
    shader_define!(Float LIGHT_METER_CALIBRATION_K),
    shader_define!(Float SENSOR_SENSITIVITY_S),
    shader_define!(Float EXPOSURE_METER_S_OVER_K),
    HeaderLine::Comment("Single-workgroup tree reductions + SH coefficient count (#5620)"),
    shader_define!(UintPlain EXPOSURE_METER_WORKGROUP),
    shader_define!(UintPlain EXPOSURE_METER_SAMPLE_GRID),
    shader_define!(UintPlain SKY_IRRADIANCE_WORKGROUP),
    shader_define!(UintPlain SKY_SH_COEFFICIENTS),
    shader_define!(Float ADAPTATION_SAT_FALLOFF),
    shader_define!(Float GRADE_CONTRAST_PIVOT),
    shader_define!(Float GRADE_CONTRAST_TOE),
    shader_define!(Uint FOG_VOLUME_SHAPE_SPHERE),
    shader_define!(Uint FOG_VOLUME_SHAPE_ELLIPSOID),
    shader_define!(Uint FOG_VOLUME_SHAPE_BOX),
    shader_define!(Uint FOG_VOLUME_SHAPE_CONE),
    shader_define!(Uint VISIBILITY_LAYER_ARCHITECTURE),
    shader_define!(Uint VISIBILITY_LAYER_STATIC_PROP),
    shader_define!(Uint VISIBILITY_LAYER_DYNAMIC_ACTOR),
    shader_define!(Uint VISIBILITY_LAYER_FOLIAGE),
    shader_define!(Uint VISIBILITY_LAYER_GLASS),
    shader_define!(Uint VISIBILITY_LAYER_EFFECT),
    shader_define!(Uint VISIBILITY_MASK_ALL_OPAQUE),
    shader_define!(Uint VISIBILITY_MASK_SOLID),
    shader_define!(Uint VISIBILITY_MASK_FULL),
    shader_define!(Uint ATTENUATION_MODEL_LEGACY_SOFT_RANGE),
    shader_define!(Uint ATTENUATION_MODEL_INVERSE_SQUARE),
    shader_define!(Float WORLD_UNITS_PER_METER),
    shader_define!(Float LEGACY_LIGHT_CULL_RANGE_MULTIPLIER),
    shader_define!(Float ADIABATIC_FLAME_TEMPERATURE_K),
    shader_define!(Float COMBUSTION_IGNITION_TEMPERATURE_K),
    shader_define!(Float COMBUSTION_MAX_TEMPERATURE_K),
    shader_define!(Float COMBUSTION_MAX_SPEED_MPS),
    shader_define!(Float COMBUSTION_FLAME_SOURCE_FLOOR_K),
    shader_define!(Float COMBUSTION_EXPLOSION_SOURCE_FLOOR_K),
    shader_define!(Float COMBUSTION_NUCLEAR_SOURCE_FLOOR_K),
    shader_define!(Float COMBUSTION_REACTION_RATE_PER_SECOND),
    shader_define!(Float COMBUSTION_RICH_SOOT_YIELD),
    shader_define!(Float COMBUSTION_LEAN_SOOT_YIELD),
    shader_define!(Float COMBUSTION_SOOT_OXIDATION_RATE_PER_SECOND),
    shader_define!(Vec3 COMBUSTION_SOOT_SINGLE_SCATTER_ALBEDO_RGB),
    shader_define!(Float COMBUSTION_LOCAL_LIGHT_PHASE_FORWARD_G),
    shader_define!(Float COMBUSTION_LOCAL_LIGHT_PHASE_BACKWARD_G),
    shader_define!(Float COMBUSTION_LOCAL_LIGHT_PHASE_MIX),
    shader_define!(Float INTERIOR_SHAFT_DUST_PER_METER),
    shader_define!(Float INTERIOR_SHAFT_DUST_ALBEDO),
    shader_define!(Float SUN_ALPHA_STEP_BU),
    shader_define!(Float SUN_DUST_FULL_BELOW_SUN_SIN),
    shader_define!(Float SUN_DUST_ZERO_ABOVE_SUN_SIN),
    shader_define!(Float COMBUSTION_MULTISCATTER_OCTAVE1_WEIGHT),
    shader_define!(Float COMBUSTION_MULTISCATTER_OCTAVE2_WEIGHT),
    shader_define!(Float COMBUSTION_STEAM_DROPLET_DIAMETER_UM),
    shader_define!(Float COMBUSTION_OCTAVE_ECCENTRICITY),
    shader_define!(Uint COMBUSTION_PHASE_TABLE_WIDTH),
    shader_define!(Float COMBUSTION_SOOT_OXIDATION_START_TEMPERATURE_K),
    shader_define!(Float COMBUSTION_SOOT_OXIDATION_FULL_TEMPERATURE_K),
    shader_define!(Float EXPLOSION_EXPANSION_TIME_SECONDS),
    shader_define!(Float EXPLOSION_IMPULSE_DURATION_SECONDS),
    shader_define!(Float NUCLEAR_EXPLOSION_EXPANSION_SCALE),
    shader_define!(Float NUCLEAR_EXPLOSION_BUOYANCY_SCALE),
    shader_define!(Float NUCLEAR_EXPLOSION_SMOKE_MASS_SCALE),
    shader_define!(Float COMBUSTION_OVERPRESSURE_DISSIPATION_PER_SECOND),
    shader_define!(Float COMBUSTION_MAX_PRESSURE_ACCELERATION_MPS2),
    shader_define!(Float COMBUSTION_MAX_DILUTION_RATE_PER_SECOND),
    shader_define!(Float COMBUSTION_VORTICITY_CONFINEMENT_SPEED_MPS),
    shader_define!(Float COMBUSTION_MAX_VORTICITY_ACCELERATION_MPS2),
    shader_define!(Float COMBUSTION_TURBULENCE_COARSE_EDDY_SCALE_METERS),
    shader_define!(Float COMBUSTION_TURBULENCE_DETAIL_EDDY_SCALE_METERS),
    shader_define!(Float COMBUSTION_TURBULENCE_COARSE_RISE_SPEED_MPS),
    shader_define!(Float COMBUSTION_TURBULENCE_DETAIL_RISE_SPEED_MPS),
    shader_define!(Float COMBUSTION_AEROSOL_DISSIPATION_PER_SECOND),
    shader_define!(Float COMBUSTION_AEROSOL_LIFT_ACCELERATION_MPS2),
    shader_define!(Float COMBUSTION_AEROSOL_LIFT_EXTINCTION_SCALE),
    shader_define!(Float COMBUSTION_COOLED_AEROSOL_SOURCE_TEMPERATURE_K),
    shader_define!(Float COMBUSTION_EXPLOSION_SMOKE_EXTINCTION_SCALE),
    shader_define!(Float COMBUSTION_FUEL_VAPOUR_REMOVAL_PER_SECOND),
    shader_define!(Float COMBUSTION_RADIANCE_REMOVAL_PER_SECOND),
    shader_define!(Float COMBUSTION_THERMAL_COOLING_PER_SECOND),
    shader_define!(Float COMBUSTION_THERMAL_BUOYANCY_ACCELERATION_MPS2),
    shader_define!(Float COMBUSTION_VELOCITY_DAMPING_PER_SECOND),
    shader_define!(Float COMBUSTION_REACTION_HEAT_RESPONSE),
    shader_define!(Float FLAME_FUEL_BOUNDARY_HEIGHT_FRACTION),
    shader_define!(Float FLAME_REACTION_ZONE_HEIGHT_FRACTION),
    shader_define!(Float FLAME_REACTION_ZONE_FADE_START_FRACTION),
    shader_define!(Float FLAME_SOURCE_LATERAL_SPEED_MPS),
    shader_define!(Float FLAME_SOURCE_VELOCITY_RESPONSE_PER_SECOND),
    shader_define!(Float COMBUSTION_BFECC_ERROR_CORRECTION_STRENGTH),
    shader_define!(Float COMBUSTION_BFECC_ERROR_TRACE_THRESHOLD),
    HeaderLine::Blank,
    HeaderLine::Comment("Transported-combustion light-moment reduction"),
    shader_define!(Uint COMBUSTION_LIGHT_GRID_X),
    shader_define!(Uint COMBUSTION_LIGHT_GRID_Y),
    shader_define!(Uint COMBUSTION_LIGHT_GRID_Z),
    shader_define!(Uint COMBUSTION_LIGHT_GRID_COUNT),
    shader_define!(Float COMBUSTION_LIGHT_HALF_EXTENT_XZ_METERS),
    shader_define!(Float COMBUSTION_LIGHT_HALF_EXTENT_Y_METERS),
    shader_define!(Float COMBUSTION_LIGHT_FIXED_SCALE),
    shader_define!(Float COMBUSTION_LIGHT_VOLUME_FIXED_SCALE),
    shader_define!(Float COMBUSTION_LIGHT_CUTOFF_IRRADIANCE),
    shader_define!(Float COMBUSTION_LIGHT_MIN_RANGE_METERS),
    shader_define!(Float COMBUSTION_LIGHT_MAX_RANGE_METERS),
    shader_define!(Float COMBUSTION_LIGHT_RANGE_EXTENSION),
    shader_define!(Float COMBUSTION_SURFACE_LIGHT_BOOST),
    HeaderLine::Blank,
    shader_define!(Float SHADOW_FADE_START),
    shader_define!(Float SHADOW_FADE_END),
    shader_define!(Float DIRECTIONAL_SHADOW_TRACE_DISTANCE),
    HeaderLine::Blank,
    HeaderLine::Comment("Glass / IOR ray budget"),
    shader_define!(Uint GLASS_RAY_BUDGET),
    shader_define!(Uint GI_VISIBLE_LIGHT_CAP),
    HeaderLine::Comment("Mesh-ID attachment (R32_UINT): bit 31 is the ALPHA_BLEND_NO_HISTORY"),
    HeaderLine::Comment("flag; set, the low 31 bits are an alpha draw index, not a stable ID."),
    shader_define!(Uint MESH_ID_NO_HISTORY_BIT),
    shader_define!(Uint MESH_ID_STABLE_MASK),
    HeaderLine::Comment("#3879 — GpuRayBudget shader-side ceilings. Each must be >= the"),
    HeaderLine::Comment("matching tier-3 value in AdaptiveRayBudget::settings_for_tier,"),
    HeaderLine::Comment("which now reads these same constants. Unsuffixed - cast at use."),
    shader_define!(UintPlain MAX_DIRECT_SHADOW_SAMPLES),
    shader_define!(UintPlain MAX_PATH_SEGMENTS),
    shader_define!(UintPlain MAX_SHADED_HITS),
    shader_define!(UintPlain MAX_FROXEL_LIGHTS),
    shader_define!(UintPlain MAX_RAY_QUALITY_TIER),
    shader_define!(UintPlain MAX_REFRACT_PASSTHRUS),
    shader_define!(Uint GLASS_RAY_COST),
    HeaderLine::Blank,
    HeaderLine::Comment("One-bounce GI light cap (shadow ray per light at a bounce hit)"),
    shader_define!(Uint GI_HIT_LIGHT_CAP),
    shader_define!(Float GI_SAMPLE_LUMINANCE_CLAMP),
    shader_define!(Float RADIANCE_CACHE_SCENE_SCALE),
    shader_define!(Float RADIANCE_CACHE_LOGARITHM_BASE),
    shader_define!(Float RADIANCE_CACHE_LEVEL_BIAS),
    shader_define!(Uint RADIANCE_CACHE_STALE_FRAMES),
    shader_define!(Uint RADIANCE_CACHE_HISTORY_CAP),
    HeaderLine::Blank,
    HeaderLine::Comment("Caustic accumulation"),
    shader_define!(Float CAUSTIC_FIXED_SCALE),
    HeaderLine::Blank,
    HeaderLine::Comment("Compute workgroup sizes (bloom, volumetrics, SSAO, TAA)."),
    HeaderLine::Comment("Used in layout(local_size_x = WORKGROUP_X, ...) — no `u` suffix."),
    shader_define!(UintPlain WORKGROUP_X),
    shader_define!(UintPlain WORKGROUP_Y),
    shader_define!(UintPlain WORKGROUP_Z),
    HeaderLine::Blank,
    HeaderLine::Comment("Clustered light culling thread count (no `u` suffix — used in"),
    HeaderLine::Comment("`layout(local_size_x = THREADS_PER_CLUSTER)`)."),
    shader_define!(UintPlain THREADS_PER_CLUSTER),
    HeaderLine::Blank,
    HeaderLine::Comment("Bloom + volumetrics tunables (floats — always decimal)."),
    shader_define!(Float BLOOM_INTENSITY),
    shader_define!(Float BLOOM_THRESHOLD),
    shader_define!(Float BLOOM_KNEE),
    shader_define!(Float CLOUD_LAYER_BOTTOM),
    shader_define!(Float CLOUD_LAYER_TOP),
    shader_define!(Float CLOUD_PLANET_RADIUS),
    shader_define!(UintPlain CLOUD_CHEAP_SAMPLES_ZENITH),
    shader_define!(UintPlain CLOUD_CHEAP_SAMPLES_HORIZON),
    shader_define!(UintPlain CLOUD_MAX_MARCH_ITERATIONS),
    shader_define!(UintPlain CLOUD_LIGHT_STEPS),
    shader_define!(Float CLOUD_PHASE_G0),
    shader_define!(Float CLOUD_PHASE_G1),
    shader_define!(Float CLOUD_PHASE_BLEND),
    shader_define!(UintPlain CLOUD_MS_OCTAVES),
    shader_define!(Float CLOUD_MS_SCATTERING_FALLOFF),
    shader_define!(Float CLOUD_MS_EXTINCTION_FALLOFF),
    shader_define!(Float CLOUD_MS_ECCENTRICITY_FALLOFF),
    shader_define!(Float CLOUD_EXTINCTION_PER_METER),
    shader_define!(Float CLOUD_UPPER_PLANE_ALTITUDE),
    shader_define!(Float CLOUD_MAX_DRIFT_M_PER_S),
    shader_define!(Float CLOUD_BASE_NOISE_FREQUENCY),
    shader_define!(Float CLOUD_DETAIL_NOISE_FREQUENCY),
    shader_define!(Float CLOUD_BASE_BILLOW_EROSION),
    shader_define!(Float CLOUD_COLUMN_RAMP),
    shader_define!(Float CLOUD_CUMULUS_TOP_MIN),
    shader_define!(Float CLOUD_CUMULUS_TOP_MAX),
    shader_define!(Float CLOUD_WEATHER_SECOND_SCALE),
    shader_define!(Float CLOUD_WEATHER_SECOND_OFFSET_U),
    shader_define!(Float CLOUD_WEATHER_SECOND_OFFSET_V),
    shader_define!(Float CLOUD_CURL_FREQUENCY),
    shader_define!(Float CLOUD_CURL_STRENGTH_M),
    shader_define!(Float CLOUD_MAX_LEAN_M),
    shader_define!(Float CLOUD_LUMP_FREQUENCY),
    shader_define!(Float CLOUD_LUMP_STRENGTH),
    shader_define!(Float CLOUD_LUMP_CREASE),
    shader_define!(Vec3 CLOUD_WORLEY_FBM_WEIGHTS),
    shader_define!(Float CLOUD_AMBIENT_OCCLUSION),
    shader_define!(Float CLOUD_SHEET_TOP),
    shader_define!(Float CLOUD_SHEET_FREQUENCY),
    shader_define!(Float CLOUD_SHEET_THIN_DENSITY),
    shader_define!(Float CLOUD_SHEET_OPENING),
    shader_define!(Float CLOUD_SHEET_OPENING_SLOPE),
    shader_define!(Float CLOUD_SHEET_RAMP),
    shader_define!(Float CLOUD_SHEET_HANG),
    shader_define!(Float CLOUD_SHEET_BRIGHT),
    shader_define!(Float CLOUD_SHEET_DARK),
    shader_define!(Float CLOUD_SHEET_STRATUS_CONTRAST),
    shader_define!(Float CLOUD_SHEET_MOTTLE),
    shader_define!(Float CLOUD_RIM_KNEE),
    shader_define!(Float CLOUD_RIM_LIMIT),
    shader_define!(Float CLOUD_SHEET_SUN),
    shader_define!(Float CLOUD_POWDER_DEPTH_SCALE),
    shader_define!(Float CLOUD_REFINE_SUBSTEPS),
    shader_define!(Float CLOUD_IN_CLOUD_STEP_CAP),
    shader_define!(Vec3 ATMOSPHERE_RAYLEIGH_EXTINCTION),
    shader_define!(Float ATMOSPHERE_RAYLEIGH_SCALE_HEIGHT),
    shader_define!(Float ATMOSPHERE_MIE_EXTINCTION),
    shader_define!(Float ATMOSPHERE_MIE_SCALE_HEIGHT),
    shader_define!(Float CLOUD_SHADOW_MAP_SIZE as f32),
    shader_define!(Float CLOUD_SHADOW_MAP_EXTENT),
    shader_define!(Float CLOUD_SHADOW_EDGE_FADE),
    shader_define!(UintPlain CLOUD_SHADOW_STEPS),
    shader_define!(Float CLOUD_OVERCAST_ONSET),
    shader_define!(Float CLOUD_MOOD_CHROMA_WEIGHT),
    shader_define!(Float CLOUD_STRATIFORM_START),
    shader_define!(Float CLOUD_STRATIFORM_FULL),
    shader_define!(Float CLOUD_OVERCAST_OPTICAL_DEPTH),
    shader_define!(Float CLOUD_WEATHER_SLICE_W),
    shader_define!(Float VOLUME_FAR),
    HeaderLine::Blank,
    HeaderLine::Comment("Per-instance flag bits (`GpuInstance.flags`, lower 16 bits)."),
    HeaderLine::Comment("Authoritative values: scene_buffer/constants.rs. #1190."),
    shader_define!(Uint INSTANCE_FLAG_NON_UNIFORM_SCALE),
    shader_define!(Uint INSTANCE_FLAG_ALPHA_BLEND),
    shader_define!(Uint INSTANCE_FLAG_CAUSTIC_SOURCE),
    shader_define!(Uint INSTANCE_FLAG_TERRAIN_SPLAT),
    shader_define!(Uint INSTANCE_RENDER_LAYER_SHIFT),
    shader_define!(Uint INSTANCE_RENDER_LAYER_MASK),
    shader_define!(Uint INSTANCE_FLAG_FLAT_SHADING),
    shader_define!(Uint INSTANCE_FLAG_DIFFUSE_ALPHA),
    shader_define!(Uint INSTANCE_FLAG_LOD_BLOCK),
    shader_define!(Uint INSTANCE_FLAG_MOVED_THIS_FRAME),
    shader_define!(Uint INSTANCE_FLAG_TERRAIN_PATCH),
    shader_define!(Uint INSTANCE_TERRAIN_TILE_SHIFT),
    shader_define!(Uint INSTANCE_TERRAIN_TILE_MASK),
    HeaderLine::Comment("LAND splat geometry (#5113): channel count + lanes per vertex weight word."),
    shader_define!(Uint TERRAIN_SPLAT_LAYERS),
    shader_define!(Uint TERRAIN_SPLAT_LANES_PER_WORD),
    HeaderLine::Blank,
    HeaderLine::Comment("Per-material flag bits (`GpuMaterial.materialFlags`)."),
    HeaderLine::Comment("Authoritative values: vulkan/material.rs `material_flag::*`. #1190."),
    shader_define!(Uint MAT_FLAG_VERTEX_COLOR_EMISSIVE),
    shader_define!(Uint MAT_FLAG_EFFECT_SOFT),
    shader_define!(Uint MAT_FLAG_EFFECT_PALETTE_COLOR),
    shader_define!(Uint MAT_FLAG_EFFECT_PALETTE_ALPHA),
    shader_define!(Uint MAT_FLAG_EFFECT_LIT),
    shader_define!(Uint MAT_FLAG_PBR_BSDF),
    shader_define!(Uint MAT_FLAG_TRANSLUCENCY),
    shader_define!(Uint MAT_FLAG_MODEL_SPACE_NORMALS),
    shader_define!(Uint MAT_FLAG_TRANSLUCENCY_THICK_OBJECT),
    shader_define!(Uint MAT_FLAG_TRANSLUCENCY_MIX_ALBEDO),
    shader_define!(Uint MAT_FLAG_THIN_GLASS),
    shader_define!(Uint MAT_FLAG_SOFT_LIGHTING),
    shader_define!(Uint MAT_FLAG_RIM_LIGHTING),
    shader_define!(Uint MAT_FLAG_BACK_LIGHTING),
    shader_define!(Uint MAT_FLAG_LAMBERTIAN_REFERENCE),
    shader_define!(Uint MAT_FLAG_HAIR),
    shader_define!(Uint MAT_FLAG_HAIR_ENGINE_CORE),
    shader_define!(Uint MAT_FLAG_DAYLIGHT_BACKDROP),
    shader_define!(Float HAIR_VIEW_MIN_COVERAGE),
    shader_define!(Uint MAT_FLAG_MSN_HAS_AUTHORED_Z),
    shader_define!(Uint MAT_FLAG_EFFECT_LI_SHIFT),
    HeaderLine::Blank,
    HeaderLine::Comment("Normal-alpha-as-spec marker bit (OR'd into `GpuMaterial.glossMapIndex`)."),
    shader_define!(Uint NORMAL_ALPHA_SPEC_BIT),
    HeaderLine::Blank,
    HeaderLine::Comment("Alpha-channel-height marker bit (OR'd into `GpuMaterial.parallaxMapIndex`)."),
    shader_define!(Uint PARALLAX_ALPHA_HEIGHT_BIT),
    HeaderLine::Blank,
    HeaderLine::Comment("Tint-alpha-weight marker bit (OR'd into `GpuMaterial.tintMapIndex`)."),
    shader_define!(Uint TINT_ALPHA_WEIGHT_BIT),
    HeaderLine::Blank,
    HeaderLine::Comment("Water motion-kind enum (matches `byroredux::cell_loader::water::WaterKind`)."),
    shader_define!(Uint WATER_CALM),
    shader_define!(Uint WATER_RIVER),
    shader_define!(Uint WATER_RAPIDS),
    shader_define!(Uint WATER_WATERFALL),
    shader_define!(Uint WATER_LAVA),
    shader_define!(Float DEFAULT_WATER_WAVE_AMPLITUDE),
    shader_define!(Float WATER_COLUMN_ABSORPTION_SHAPE),
    shader_define!(Float WATER_FLOW_MAP_CYCLE_SECONDS),
    HeaderLine::Comment("Water legacy rain-control lane packing — CPU half is `vulkan::water::pack_rain_controls` (TD7-2026-10-25-03)."),
    shader_define!(Uint WATER_RAIN_LANE_BITS),
    shader_define!(Uint WATER_RAIN_LANE_MASK),
    shader_define!(Float WATER_RAIN_LANE_SCALE),
    shader_define!(Float WATER_RAIN_ENCODED_MAX),
    shader_define!(Float WATER_RAIN_DECODE_EPSILON),
    HeaderLine::Comment("Material-authored value clamps shared across shader includes (TD7-2026-10-25-04)."),
    shader_define!(Float FRESNEL_POWER_MIN),
    shader_define!(Float FRESNEL_POWER_MAX),
    shader_define!(Float FRESNEL_RIM_DEFAULT_EXPONENT),
    shader_define!(Float PARALLAX_PASSES_MIN),
    shader_define!(Float PARALLAX_PASSES_PRIMARY_MAX),
    shader_define!(Float PARALLAX_PASSES_SECONDARY_MAX),
    shader_define!(Float PARALLAX_PASSES_PRIMARY_FLOOR),
    shader_define!(Float PARALLAX_PASSES_SECONDARY_FLOOR),
    shader_define!(Uint PRESENTATION_RADIAL_TAPS),
    HeaderLine::Comment("`water.vert` two-wave displacement — shared with the CPU crest sampler (#5582)."),
    shader_define!(Float WATER_WAVE_DEFAULT_SCROLL_A),
    shader_define!(Float WATER_WAVE_DEFAULT_SCROLL_B),
    shader_define!(Float WATER_WAVE_RATE_MIN),
    shader_define!(Float WATER_WAVE_RATE_MAX),
    shader_define!(Float WATER_WAVE_MIX_A),
    shader_define!(Float WATER_WAVE_MIX_B),
    shader_define!(Float WATER_WAVE_PHASE_B_RATE),
    shader_define!(Float WATER_WAVE_AMPLITUDE_MAX),
    shader_define!(Float WATER_WAVE_SPATIAL_FLOOR_A),
    shader_define!(Float WATER_SWELL_WAVELENGTH_BU),
    shader_define!(Float WATER_SWELL_GRAVITY_BU_PER_S2),
    shader_define!(Float WATER_SWELL_BREAK_RATIO),
    shader_define!(Float WATER_SWELL_SHOAL_REF_DEPTH_BU),
    shader_define!(Float WATER_SWELL_SHOAL_GAIN_MAX),
    shader_define!(Float WATER_BED_DEPTH_MAX),
    shader_define!(Float WATER_BED_VALID_ALPHA),
    shader_define!(Float WATER_BED_VALID_ALPHA_TOL),
    shader_define!(Float WATER_SHORE_REFRACT_DEPTH),
    shader_define!(Float WATER_SHORE_REFRACT_MAX),
    shader_define!(Float WATER_SHORE_RIPPLE_TURN_SHARE),
    shader_define!(Float WATER_CLEAN_IOR),
    HeaderLine::Comment("Underwater god-ray march budgets and tuning (#6526)"),
    shader_define!(Uint UNDERWATER_GODRAY_STEPS),
    shader_define!(Uint UNDERWATER_GODRAY_OCCLUDER_TAPS_BELOW),
    shader_define!(Uint UNDERWATER_GODRAY_OCCLUDER_TAPS_ABOVE),
    shader_define!(Float UNDERWATER_GODRAY_PHASE_G),
    shader_define!(Float UNDERWATER_GODRAY_OCCLUDER_REACH),
    shader_define!(Float UNDERWATER_GODRAY_SLAB_MIN),
    shader_define!(Float UNDERWATER_GODRAY_SLAB_PER_DEPTH),
    shader_define!(Float UNDERWATER_GODRAY_SLAB_MAX),
    shader_define!(Float UNDERWATER_GODRAY_SPAN_REACH),
    shader_define!(Float UNDERWATER_GODRAY_MIN_SUN_ELEVATION),
    shader_define!(Float UNDERWATER_GODRAY_FOCUS_TILE),
    shader_define!(Uint UNDERWATER_GODRAY_FOCUS_CELLS_A),
    shader_define!(Uint UNDERWATER_GODRAY_FOCUS_CELLS_B),
    shader_define!(Float WATER_WAVE_CARRIER_COUNT),
    shader_define!(Float WATER_SHORE_WAVE_DEPTH_BU),
    shader_define!(Float WATER_SHORE_WAVE_REF_SLOPE),
    shader_define!(Float WATER_SWELL_SHORE_TOWARD_RAMP),
    shader_define!(Float WATER_SHORE_MIN_UPHILL_LEN),
    shader_define!(Float WATER_BREAKER_FOAM_DEPTH),
    shader_define!(Float WATER_BREAKER_FOAM_FULL_AMPLITUDE),
    shader_define!(Float WATER_SHORE_FADE_DEPTH_BU),
    shader_define!(Float WATER_CAUSTIC_STEP_BU),
    shader_define!(Float WATER_CAUSTIC_FOCUS_DEPTH_BU),
    shader_define!(Float WATER_CAUSTIC_GAIN),
    shader_define!(Float WATER_CAUSTIC_MAX_SWING),
    shader_define!(Float WATER_SHORE_LACE_SCALE_BU),
    shader_define!(Float WATER_SHORE_FOAM_MAX),
    shader_define!(Float WATER_RIVER_BANK_DEPTH),
    shader_define!(Float WATER_RIVER_BANK_ALIGN),
    shader_define!(Float WATER_RIVER_SPEED_MIN),
    shader_define!(Float WATER_RIVER_DEPTH_FULL),
    shader_define!(Float WATER_WAVE_SPATIAL_FLOOR_B),
    shader_define!(Vec2 WATER_WAVE_FALLBACK_DIR_A),
    shader_define!(Vec2 WATER_WAVE_FALLBACK_DIR_B),
    HeaderLine::Blank,
    HeaderLine::Comment("BGEM v21+ glass neutral pivots — `triangle.frag` divides the"),
    HeaderLine::Comment("authored scalars by these (#3459)."),
    shader_define!(Float DEFAULT_GLASS_BLUR_SCALE),
    shader_define!(Float DEFAULT_GLASS_REFRACTION_SCALE),
    HeaderLine::Blank,
    HeaderLine::Comment("Local fog-volume clustering (M55/Session 62)."),
    shader_define!(Uint FOG_VOLUME_CLUSTER_DIM),
    shader_define!(Uint LOCAL_GRID_DIM),
    shader_define!(Uint LOCAL_GRID_MAX_BOXES),
    shader_define!(Uint LOCAL_GRID_BRICK),
    shader_define!(UintPlain LOCAL_SIM_WORKGROUP),
    shader_define!(UintPlain COMBUSTION_PHASE_BAKE_WORKGROUP),
    shader_define!(Float LOCAL_GRID_FADE_CELLS),
    shader_define!(Uint LOCAL_GRID_DEBUG_NO_MARCH),
    shader_define!(Uint LOCAL_GRID_DEBUG_NO_HANDOFF),
    shader_define!(Uint LOCAL_GRID_DEBUG_DENSE_MARCH),
    shader_define!(Uint LOCAL_GRID_DEBUG_NO_SPECIES),
    shader_define!(Uint MAX_FOG_VOLUMES_PER_CLUSTER),
    shader_define!(Uint MAX_FOG_PORTALS_PER_CLUSTER),
    shader_define!(Uint MAX_COMPOSITE_SKY_APERTURES),
    shader_define!(Float FOG_APERTURE_RIM_PROBE_RADIUS_BU),
    shader_define!(Float FOG_APERTURE_RIM_NORMAL_DOT_MIN),
    shader_define!(Float FOG_APERTURE_RIM_PLANE_TOLERANCE_BU),
    shader_define!(Float WINDOW_CARD_PANE_DEPTH_BU),
    shader_define!(Float FOG_VOLUME_PROFILE_HOMOGENEOUS),
    shader_define!(Float FOG_VOLUME_PROFILE_SMOKE),
    shader_define!(Float FOG_VOLUME_PROFILE_FLAME),
    shader_define!(Float FOG_VOLUME_PROFILE_EXPLOSION),
    shader_define!(Float FOG_VOLUME_PROFILE_EXPLOSION_OIL),
    shader_define!(Float FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR),
    shader_define!(Float FOG_VOLUME_PROFILE_LIGHT_SHAFT),
    shader_define!(Float FOG_VOLUME_PROFILE_STEAM),
    HeaderLine::Blank,
    HeaderLine::Comment("Structured renderer correctness views (`GpuCamera.renderDebug.x`)."),
    shader_define!(Uint RENDER_DEBUG_FINAL),
    shader_define!(Uint RENDER_DEBUG_SHADOW_VISIBILITY),
    shader_define!(Uint RENDER_DEBUG_SELECTED_LIGHT),
    shader_define!(Uint RENDER_DEBUG_DIRECT_ONLY),
    shader_define!(Uint RENDER_DEBUG_INDIRECT_ONLY),
    shader_define!(Uint RENDER_DEBUG_MATERIAL_LOBE),
    shader_define!(Uint RENDER_DEBUG_COMPOSITE_TERM),
    shader_define!(Uint RENDER_DEBUG_RT_LOD),
    shader_define!(Uint RENDER_DEBUG_VOLUMETRIC_TERM),
    shader_define!(Uint RENDER_DEBUG_VOLUMETRIC_RADIANCE),
    shader_define!(Uint RENDER_DEBUG_MATERIAL_ROLE),
    shader_define!(Uint RENDER_DEBUG_WATER_TERM),
    shader_define!(Uint RENDER_DEBUG_WATER_NORMAL),
    shader_define!(Uint RENDER_DEBUG_TERRAIN_LOD),
    shader_define!(Uint RENDER_DEBUG_WATER_REFL),
    shader_define!(Uint RENDER_DEBUG_FACING_RATIO),
    shader_define!(Uint RENDER_DEBUG_RESTIR_LIGHT),
    shader_define!(Uint RENDER_DEBUG_RESTIR_HISTORY),
    shader_define!(Uint RENDER_DEBUG_TRACED_SHARE),
    shader_define!(Uint RENDER_DEBUG_FILTERED_DIRECT),
    shader_define!(Uint RENDER_DEBUG_SHADOW_FILTER_RADIUS),
    shader_define!(Uint RENDER_DEBUG_RADIANCE_CACHE),
    shader_define!(Uint RENDER_DEBUG_GI_ELIGIBLE),
    shader_define!(Uint RENDER_DEBUG_MATERIAL_OPACITY),
    shader_define!(Uint RENDER_DEBUG_MATERIAL_ROUGHNESS),
    shader_define!(Uint RENDER_DEBUG_MATERIAL_METALNESS),
    shader_define!(Uint RENDER_DEBUG_HAIR_TANGENT),
    shader_define!(Uint RENDER_DEBUG_MATERIAL_OCCLUSION),
    shader_define!(Uint RENDER_DEBUG_WATER_CAUSTIC),
    shader_define!(Uint RENDER_DEBUG_MODE_MAX),
    shader_define!(Uint INTERIOR_SKY_NONE),
    shader_define!(Uint INTERIOR_SKY_SHOW_SKY),
    shader_define!(Uint INTERIOR_SKY_BOUNDED),
    shader_define!(Uint VOLUMETRIC_SKY_CLOSED),
    shader_define!(Uint VOLUMETRIC_SKY_OPEN),
    shader_define!(Uint VOLUMETRIC_SKY_BACKDROP),
    shader_define!(Uint RENDER_DEBUG_LEGACY_FLAGS),
    HeaderLine::Blank,
    HeaderLine::Comment("Debug-viz bit flags (set via console for renderer bisects)."),
    shader_define!(Uint DBG_BYPASS_POM),
    shader_define!(Uint DBG_BYPASS_DETAIL),
    shader_define!(Uint DBG_VIZ_NORMALS),
    shader_define!(Uint DBG_VIZ_TANGENT),
    shader_define!(Uint DBG_BYPASS_NORMAL_MAP),
    shader_define!(Uint DBG_DISABLE_SVGF),
    shader_define!(Uint DBG_VIZ_RENDER_LAYER),
    shader_define!(Uint DBG_VIZ_GLASS_PASSTHRU),
    shader_define!(Uint DBG_DISABLE_SPECULAR_AA),
    shader_define!(Uint DBG_VIZ_AO),
    shader_define!(Uint DBG_BYPASS_VERTEX_COLOR),
    shader_define!(Uint DBG_DISABLE_AO),
    shader_define!(Uint DBG_LEGACY_LIGHT_ATTEN),
    shader_define!(Uint DBG_DISABLE_MULTISCATTER),
    shader_define!(Uint DBG_DISABLE_ATROUS),
    shader_define!(Uint DBG_DISABLE_RESTIR),
    shader_define!(Uint DBG_DISABLE_SPATIAL),
    shader_define!(Uint DBG_VIZ_MOTION),
    shader_define!(Uint DBG_DISABLE_TEMPORAL),
    shader_define!(Uint DBG_VIZ_RAW_INDIRECT),
    shader_define!(Uint DBG_VIZ_MATERIAL_STATE),
    shader_define!(Uint DBG_VIZ_GI_BOUNCE),
    shader_define!(Uint DBG_VIZ_FSR_TEMPORAL),
    shader_define!(Uint DBG_VIZ_NONFINITE),
    shader_define!(Uint DBG_VIZ_SHADOW_OFFSET),
    shader_define!(Uint DBG_VIZ_NORMAL_DIVERGENCE),
    shader_define!(Uint DBG_VIZ_DIRECT),
    shader_define!(Uint DBG_DISABLE_DIRECT_SHADOWS),
    shader_define!(Uint DBG_DISABLE_GI_RAYS),
    shader_define!(Uint DBG_DISABLE_REFLECTION_GLASS_RAYS),
    shader_define!(Uint DBG_DISABLE_ALL_MAIN_RAYS),
    shader_define!(Uint DBG_VIZ_SELECTED_LIGHT),
    shader_define!(Uint DBG_VIZ_MATERIAL_LOBES),
    shader_define!(Uint DBG_VIZ_RT_LOD),
    shader_define!(Uint DBG_VIZ_SHADOW_VISIBILITY),
    HeaderLine::Blank,
    HeaderLine::DbgVizRequiresRawOutput,
    HeaderLine::Blank,
    HeaderLine::Comment("Main-pass ray-query decomposition."),
    shader_define!(Uint RT_ABLATION_DIRECT_SHADOW),
    shader_define!(Uint RT_ABLATION_GI),
    shader_define!(Uint RT_ABLATION_REFLECTION_GLASS),
    shader_define!(Uint RT_ABLATION_ALL_RAYS),
    shader_overridable!(Uint RT_COMPILE_ABLATION_MASK),
    HeaderLine::Blank,
    HeaderLine::Comment("#1799 / PERF-D5-NEW-01 — compile-time gate for the legacy 16-slot"),
    HeaderLine::Comment("WRS reservoir arrays. 0 (default): preprocessed out of"),
    HeaderLine::Comment("triangle.frag entirely. 1: restores the pre-fix always-compiled"),
    HeaderLine::Comment("behavior for A/B against ReSTIR (requires a shader recompile)."),
    shader_define!(UintPlain ENABLE_LEGACY_WRS),
    HeaderLine::Blank,
];
