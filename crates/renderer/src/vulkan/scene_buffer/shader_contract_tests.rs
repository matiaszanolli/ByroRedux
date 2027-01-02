//! Shader-source contract tests.
//!
//! These read the GLSL sources with `include_str!` and assert *semantics*:
//! that debug views bypass non-transport frame-graph terms, that a zero GI
//! budget is a true no-ray floor, that normal alpha masks specular intensity
//! rather than roughness, and the GLSL↔Rust field-order cross-checks for
//! `GpuMaterial` / `GpuLight`.
//!
//! Split out of `gpu_instance_layout_tests.rs` under #2977 — they are not
//! layout tests, and sit beside the shader-constants suite
//! (`super::super::super::shader_constants`) they actually exercise.

use super::*;
use crate::shader_constants::{RESERVOIR_LIGHT_BITS, RESERVOIR_LIGHT_MASK, RESERVOIR_SURFACE_MASK};

/// #4846 — generated discriminants and the vertex's two bone lanes must stay
/// the only definitions consumed by the ray and compute paths.
#[test]
fn shader_discriminants_and_bone_lanes_use_generated_constants() {
    let header = include_str!("../../../shaders/include/shader_constants.glsl");
    let ray_hit = include_str!("../../../shaders/include/ray_hit.glsl");
    let skin = include_str!("../../../shaders/skin_vertices.comp");
    let inject = crate::source_scan::volumetrics_inject_glsl();
    // The aperture predicate moved with the GI escape (M-LIGHT RLT-IBL-006).
    let draw = include_str!("../context/sky_apertures.rs");
    for constant in [
        "VERTEX_BONE_INDICES_OFFSET_FLOATS",
        "VERTEX_BONE_WEIGHTS_OFFSET_FLOATS",
        "RENDER_LAYER_ARCHITECTURE",
        "FOG_VOLUME_SHAPE_SPHERE",
        "FOG_VOLUME_SHAPE_ELLIPSOID",
        "FOG_VOLUME_SHAPE_BOX",
        "FOG_VOLUME_SHAPE_CONE",
    ] {
        assert!(header.contains(&format!("#define {constant} ")));
    }
    assert!(ray_hit.contains("VERTEX_BONE_INDICES_OFFSET_FLOATS"));
    assert!(ray_hit.contains("VERTEX_BONE_WEIGHTS_OFFSET_FLOATS"));
    assert!(skin.contains("VERTEX_BONE_INDICES_OFFSET_FLOATS"));
    assert!(skin.contains("VERTEX_BONE_WEIGHTS_OFFSET_FLOATS"));
    assert!(inject.contains("layer == RENDER_LAYER_ARCHITECTURE"));
    assert!(inject.contains("FOG_VOLUME_SHAPE_BOX"));
    assert!(inject.contains("FOG_VOLUME_SHAPE_CONE"));
    assert!(draw.contains("FOG_VOLUME_SHAPE_BOX as f32"));
    assert!(draw.contains("FOG_VOLUME_SHAPE_CONE as f32"));
}

/// The ReSTIR history packs a selected light into ten bits and uses the
/// all-ones value as an invalid sentinel. The upload cap must leave that value
/// unoccupied; otherwise real light 1023 and "no selection" alias in temporal
/// and spatial reuse.
#[test]
fn max_lights_leaves_the_packed_restir_sentinel_unoccupied() {
    assert_eq!(MAX_LIGHTS, RESERVOIR_LIGHT_MASK as usize);
    assert_eq!(RESERVOIR_LIGHT_MASK, (1u32 << RESERVOIR_LIGHT_BITS) - 1);
    assert_eq!(RESERVOIR_SURFACE_MASK, u32::MAX >> RESERVOIR_LIGHT_BITS);

    let header = include_str!("../../../shaders/include/shader_constants.glsl");
    let shader = include_str!("../../../shaders/triangle.frag");
    assert!(header.contains("#define MAX_LIGHTS 1023u"));
    assert!(header.contains("#define RESERVOIR_LIGHT_BITS 10u"));
    assert!(header.contains("#define RESERVOIR_LIGHT_MASK 1023u"));
    assert!(header.contains("#define RESERVOIR_SURFACE_MASK 4194303u"));
    assert!(!shader.contains("const uint RESERVOIR_LIGHT_MASK"));
    assert!(shader.contains(">> RESERVOIR_LIGHT_BITS"));
    assert!(shader.contains("<< RESERVOIR_LIGHT_BITS"));
    assert!(shader.contains("explicit 1023 invalid value"));
}

/// #2265 / TD7-001 — the 8-layer ray-walk budget shared by
/// `traceReflection` (raytrace.glsl), water's foliage-cutout skip walk
/// (water.frag), and `traceShadowTransmittanceDetailed`
/// (shadow_transport.glsl) must come from the single `MAX_ALPHA_SKIP_LAYERS`
/// GLSL macro, not three independently hand-declared local constants that
/// can silently drift out of sync.
#[test]
fn alpha_skip_layer_budget_is_a_single_shared_constant() {
    let header = include_str!("../../../shaders/include/shader_constants.glsl");
    assert!(header.contains("#define MAX_ALPHA_SKIP_LAYERS 8u"));

    let raytrace = include_str!("../../../shaders/include/raytrace.glsl");
    let water = include_str!("../../../shaders/water.frag");
    let shadow_transport = include_str!("../../../shaders/include/shadow_transport.glsl");
    for (name, src) in [
        ("raytrace.glsl", raytrace),
        ("water.frag", water),
        ("shadow_transport.glsl", shadow_transport),
    ] {
        assert!(
            src.contains("int(MAX_ALPHA_SKIP_LAYERS)"),
            "{name} must bound its ray-walk loop with the shared MAX_ALPHA_SKIP_LAYERS"
        );
        assert!(
            !src.contains("MAX_TRANSPARENT_SKIPS") && !src.contains("MAX_OPAQUE_LAYERS"),
            "{name} must not re-introduce a locally hand-declared alpha-skip cap"
        );
    }
}

/// #5455 — the transmission lobes' self-skip walk is opaque-only, but its
/// foreign-hit handoff must carry the light's FULL visibility mask:
/// `traceShadowTransmittanceDetailed` runs its glass loop only when the
/// mask has `VISIBILITY_LAYER_GLASS`, so the opaque-only mask the walk
/// derives made glass panes invisible to the transmission half while its
/// reflection half was attenuated by the same pane.
#[test]
fn transmission_skip_walk_hands_the_full_mask_to_the_foreign_leg() {
    let shadow = include_str!("../../../shaders/include/shadow_transport.glsl");
    let body = shadow
        .split_once("vec3 traceShadowTransmittanceSkippingInstance(")
        .expect("the self-skip trace must exist")
        .1;
    let body = &body[..body.find("\n}\n").expect("function closes at column 0")];
    assert!(
        body.contains("uint mask = visibilityMask & VISIBILITY_MASK_ALL_OPAQUE;"),
        "the self-skip walk stays opaque-only"
    );
    let handoff = body
        .split_once("return traceShadowTransmittance(")
        .expect("the foreign-hit handoff")
        .1;
    let handoff = &handoff[..handoff.find(");").expect("handoff call closes")];
    assert!(
        handoff.trim_end().ends_with("visibilityMask"),
        "the foreign leg must receive the full visibilityMask, not the opaque-only walk mask: {handoff}"
    );
}

/// #5565 — the foreign-hit handoff above only runs when the skip walk finds
/// a foreign OPAQUE hit, and the walk (`VISIBILITY_MASK_ALL_OPAQUE`) cannot
/// see a glass pane. A segment holding the receiver's own body and a pane
/// but no other opaque blocker ended the walk on "no more hits" and returned
/// a bare `vec3(1.0)` — #5455's own repro, still unfixed after its pin
/// (which checks the handoff's argument text only). Every lit-returning exit
/// must finish with the glass leg of the remaining segment, and that leg
/// must hand the shared transport ONLY the glass bit (so its opaque loop sees
/// an empty mask and exits, and its glass loop runs).
#[test]
fn transmission_skip_walk_lit_exits_run_the_glass_leg() {
    let shadow = include_str!("../../../shaders/include/shadow_transport.glsl");

    let walk = shadow
        .split_once("vec3 traceShadowTransmittanceSkippingInstance(")
        .expect("the self-skip trace must exist")
        .1;
    let walk = &walk[..walk.find("\n}\n").expect("function closes at column 0")];
    assert!(
        !walk.contains("return vec3(1.0);"),
        "a lit-returning exit of the skip walk is a bare `return vec3(1.0)`: it \
         reports a segment lit without consulting the glass layer the opaque-only \
         walk cannot see (#5565)"
    );
    // The three exits: the walk found nothing, the advance ran out of
    // distance, and the skip budget was exhausted.
    assert_eq!(
        walk.matches("return traceShadowGlassLegRemaining(").count(),
        3,
        "all three lit-returning exits must run the glass leg"
    );

    let helper = shadow
        .split_once("vec3 traceShadowGlassLegRemaining(")
        .expect("the glass-leg helper must exist")
        .1;
    let helper = &helper[..helper.find("\n}\n").expect("helper closes at column 0")];
    assert!(
        helper.contains("uint glassOnly = visibilityMask & VISIBILITY_LAYER_GLASS;")
            && helper.contains("if (glassOnly == 0u || remaining <= 0.0) return vec3(1.0);"),
        "the glass leg is a no-op without the glass bit or without distance left"
    );
    let call = helper
        .split_once("return traceShadowTransmittance(")
        .expect("the glass leg delegates to the shared transport")
        .1;
    let call = &call[..call.find(");").expect("call closes")];
    assert!(
        call.trim_end().ends_with("glassOnly"),
        "the glass leg must hand the shared transport ONLY the glass bit, so its \
         opaque loop sees an empty mask and exits: {call}"
    );
}

/// #5369 — shadow-ray disk samples are dithered, not white. The ReSTIR
/// finalize rays draw from `ditheredSequence2` (R2 low-discrepancy in time,
/// IGN-rotated per pixel) rather than a per-(pixel, frame) PCG hash, whose
/// 1/sqrt(N) white error left the standing salt-and-pepper penumbra grain.
/// The helper's integer R2 recurrence must keep its exact 2^32 constants
/// (1/phi2 and 1/phi2^2), or the sequence silently degrades to a lattice.
#[test]
fn shadow_ray_disk_samples_are_dithered_low_discrepancy() {
    let math = include_str!("../../../shaders/include/math_common.glsl");
    let triangle = include_str!("../../../shaders/triangle.frag");
    assert!(math.contains("vec2 ditheredSequence2(uvec2 pixel, uint n, uint salt)"));
    // round(2^32 / phi2) and round(2^32 / phi2^2).
    let a1 = ((1.0f64 / 1.324_717_957_244_746) * 4_294_967_296.0).round() as u64;
    let a2 = ((1.0f64 / (1.324_717_957_244_746 * 1.324_717_957_244_746)) * 4_294_967_296.0).round() as u64;
    assert!(
        math.contains(&format!("n * {a1}u")) && math.contains(&format!("n * {a2}u")),
        "ditheredSequence2 must use the R2 constants {a1} / {a2}"
    );
    let finalize = triangle
        .split_once("int shadowRayCount = int(clamp(rayBudget.directShadowSamples")
        .expect("the ReSTIR finalize shadow-ray loop")
        .1;
    let finalize = &finalize[..finalize.find("transmissionSum += sampleTransmission").expect("loop tail")];
    assert!(
        finalize.contains("ditheredSequence2(shadowSequencePixel,")
            && !finalize.contains("hash2_pixel_frame("),
        "the finalize shadow rays must draw dithered samples, not the white hash"
    );
}

#[test]
fn shadow_rotation_follows_validated_receiver_history() {
    let src = include_str!("../../../shaders/triangle.frag");
    let validated = src.split_once("reprojValid = true;").unwrap().1;
    assert!(validated.contains(
        "shadowSequenceKey = rp.occluderAndShadowSequence >> (32u - RESERVOIR_LIGHT_BITS);"
    ));
    assert!(src.contains("reprojValid && shadowSequenceKey == 0u"));
    assert!(src.contains("dofParams.w < HISTORY_MODE_PARKED - 0.5"));
    assert!(src.contains("| (shadowSequenceKey << (32u - RESERVOIR_LIGHT_BITS));"));
}

/// M-LIGHT RLT-IBL-011: the light loop's specular lobe carries the factor PI
/// that puts it in the non-/PI diffuse convention (`diffuseBrdf = kD * albedo`),
/// so a highlight stands to diffuse as it does in the reference. Without it the
/// `materials-spec` conductors read 1/PI (PRD rev 44).
#[test]
fn light_loop_specular_is_in_the_non_pi_diffuse_convention() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    assert!(
        lighting.contains("vec3 specular = PI * (D * G * F) / max(4.0 * NdotV * NdotL, 0.01);"),
        "the light-loop GGX lobe must be scaled by PI (RLT-IBL-011)"
    );
    assert!(
        lighting.contains("diffuseBrdf = kD * albedo;"),
        "RLT-IBL-011 is defined against the non-/PI Lambert; revisit it if that changes"
    );
}

/// M-LIGHT RLT-IBL-001...004: the environment term is the split sum from the
/// exactly integrated table, honours the multiple-scattering bit, occludes the
/// probe share, reaches exterior dielectrics through the probe, and keeps the
/// traced ray for metals and authored environments below roughness 0.6.
#[test]
fn environment_specular_is_the_exact_split_sum_with_probe_occlusion() {
    let triangle = include_str!("../../../shaders/triangle.frag");
    let lut = include_str!("../../../shaders/include/env_brdf_lut.glsl");
    assert!(triangle.contains("#include \"include/env_brdf_lut.glsl\""));
    assert!(lut.contains("GENERATED by scripts/gen_env_brdf_lut.py"), "the table is generated, not hand-edited");
    // The table is a storage buffer (set 1 binding 26), not a shader constant:
    // a 1024-entry const array cost the main pass +2 to +8.5 ms (rev 48).
    assert!(lut.contains("layout(std430, set = 1, binding = 26) readonly buffer EnvBrdfLutBuffer"));
    assert!(!lut.contains("const vec2 ENV_BRDF_LUT["));
    assert!(lut.contains("const int n = int(ENV_BRDF_LUT_SIZE);"),
        "the side comes from the shader-constant registry");
    let env = triangle
        .split_once("bool traceEnvironmentRay = tracedEnvironment && roughness < 0.6;")
        .expect("RLT-IBL-002: the traced ray stays gated at roughness 0.6")
        .1;
    let env = &env[..env.find("if (isEyeEnvmap)").expect("the eye branch follows the environment block")];
    assert!(env.contains("vec2 envAB = envBRDFLut(NdotV, roughness);"), "RLT-IBL-003: the exact table");
    assert!(!env.contains("envBRDFApprox("), "the 2014 fit is 0.83-1.16 of the exact weights (rev 48)");
    assert!(!env.contains("(1.0 - roughness)"), "RLT-IBL-003 retired the (1 - roughness) heuristic");
    assert!(env.contains("DBG_DISABLE_MULTISCATTER"), "RLT-REF-008: the bit governs the environment term too");
    assert!(
        env.contains("environmentWeight *= multiScatterEnergyCompensation(F0, envAB.x + envAB.y);"),
        "#7372: compensate the single-scatter lobe with its own directional albedo"
    );
    assert!(env.contains("exp2(-16.0 * roughness - 1.0)"), "RLT-IBL-004: Lagarde's specular occlusion");
    // RLT-IBL-004 (rev 49): on an exterior the probe share is occluded by one
    // traced lobe sample that removes its own direction's sky radiance,
    // weighted G1(L) / (A + B); a sample below the surface traces nothing.
    assert!(env.contains("sampleVisibleGgxNormal(N_view, V, roughness, lobeRand)"));
    // #7369: the lobe ray is alpha-aware, like the direct-sun path. The binary trace
    // (`gl_RayFlagsOpaqueEXT`, never inspects the hit) made every alpha-tested leaf,
    // fence and grate a solid quad, where the SSAO form it replaced saw only the
    // texels that pass alpha.
    assert!(env.contains("float lobeBlocked = lobeNdotL > 0.0 ? traceOpaqueOcclusionAlphaAware("));
    assert!(
        !env.contains("traceShadowBinary("),
        "the sky-occlusion ray must not use the binary trace, which treats cutouts as solid (#7369)"
    );
    let transport = include_str!("../../../shaders/include/shadow_transport.glsl");
    let helper = transport
        .split_once("float traceOpaqueOcclusionAlphaAware(")
        .expect("#7369: the alpha-aware occlusion lives beside the direct path's walk")
        .1;
    let helper = &helper[..helper.find("\n}\n").expect("the helper's body ends")];
    assert!(
        helper.contains("traceShadowTransmittanceDetailed(")
            && helper.contains("VISIBILITY_MASK_ALL_OPAQUE")
            && helper.contains("return 1.0 - visibility.r;"),
        "the helper reports what the walk lets through, over the opaque layers only: {helper}"
    );
    // #7371: the table bakes the standard Schlick curve; an authored `fresnelPower` does not
    // reach this term (nifal.md), and the old dead `F` local is gone.
    assert!(!env.contains("mat.fresnelPower"), "the split-sum environment term reads no authored fresnel power (#7371)");
    assert!(env.contains("ggxSmithG1(lobeNdotL, roughness) / max(envAB.x + envAB.y, 1e-3)"));
    assert!(env.contains(
        "envColor -= lobeBlocked * probeShare * lobeWeight * exteriorSkyRadianceOr(lobeL, ambientFallback, 0.0);"
    ));
    // #7269: the traced block removes *sky* radiance, so it runs only where
    // `envColor` is the sky probe; an authored cubemap keeps the SSAO form.
    let traced = env
        .split_once("if (exteriorSkyProbe && probeShare > 0.0")
        .expect("the traced sky-occlusion block")
        .1;
    let condition = &traced[..traced.find(") {").expect("the block's condition ends")];
    assert!(condition.contains("&& rayBudget.qualityTier >= 1u"), "#7370: tier 0 uses SSAO");
    assert!(
        condition.contains("&& !hasAuthoredCubemap"),
        "the traced sky occlusion must skip authored-cubemap materials (#7269)"
    );
    assert!(triangle.contains("bool exteriorSkyProbe = jitter.w > 0.5 && exteriorSkyTint.w > 0.5;"),
        "RLT-IBL-001: exterior dielectrics read the probe");
    assert!(triangle.contains("&& !isEyeEnvmap && !lambertianReferenceEnv;"),
        "a Lambertian reference material carries no specular lobe (RLT-GI-010)");
}

/// M-LIGHT RLT-IBL-006: binding 27's `SkyAperturePlane` is three `vec4`s in
/// `GpuSkyAperturePlane`'s order after a `uvec4` header, so the 48 B stride the
/// host writes is the one the shader indexes.
#[test]
fn sky_aperture_plane_glsl_matches_gpu_sky_aperture_plane() {
    let bindings = include_str!("../../../shaders/include/bindings.glsl");
    let body = bindings
        .split_once("struct SkyAperturePlane {")
        .expect("SkyAperturePlane is declared in bindings.glsl")
        .1;
    let body = &body[..body.find("};").expect("struct body ends")];
    let fields: Vec<&str> = body
        .lines()
        .map(|l| l.split("//").next().unwrap().trim())
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(fields, ["vec4 center;", "vec4 halfExtents;", "vec4 inverseRotation;"]);
    assert_eq!(std::mem::size_of::<super::GpuSkyAperturePlane>(), 48);
    assert!(bindings.contains(
        "layout(std430, set = 1, binding = 27) readonly buffer SkyAperturePlanes {\n    uvec4 skyApertureHeader;\n    SkyAperturePlane skyApertures[];"
    ));
}

/// #7268 — the aperture planes are uploaded relative to the render origin
/// (`upload_sky_apertures`: `centre - render_origin`), and the GI path that
/// reaches `pathEnvironmentRadiance` is traced from the absolute
/// `fragWorldPos`. The aperture test must therefore take the path origin back
/// into render-origin space; testing the absolute origin displaced every plane
/// by the render origin, which is non-zero for any camera outside
/// `[0, RENDER_ORIGIN_SNAP)` on an axis.
#[test]
fn the_gi_aperture_test_takes_the_path_origin_into_render_origin_space() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let radiance = lighting
        .split_once("vec3 pathEnvironmentRadiance(vec3 origin, vec3 direction) {")
        .expect("pathEnvironmentRadiance is declared in lighting.glsl")
        .1;
    let radiance = &radiance[..radiance.find("\n}\n").expect("function body ends")];
    assert!(
        radiance.contains("pathCrossesSkyAperture(origin - renderOrigin.xyz, rayDir)"),
        "the GI escape must test apertures in their own render-origin-relative space"
    );
    assert!(
        lighting.contains("does the ray from `origin` (render-origin relative)"),
        "pathCrossesSkyAperture documents the space it expects"
    );
    let triangle = crate::MAIN_PASS_SOURCE;
    assert!(
        triangle.contains("vec3 fragWorldPos = fragWorldPosRel + renderOrigin.xyz;")
            && triangle.contains("pathEnvironmentRadiance(pathOrigin, pathDir)"),
        "the GI path still starts from the absolute world position this conversion assumes"
    );
}

/// RLT-SHD-012: each shadow ray's transmission is weighted by the receiver's
/// cosine at its emitter sample over the centre's, taken on the UNNORMALISED
/// offset vectors. Linear in the disk offset, the weight's mean over the disk
/// is exactly 1, so an unoccluded pixel keeps visibility 1. Normalising each
/// ray first leaves a second-order deficit on every lit pixel (it put the A4
/// penumbra lit band at 2.2e-3 against 9.2e-4), and weighting only
/// `triangle.frag.spv` leaves opaque geometry, which runs the early-test
/// variant, unweighted (`scripts/check-shader-artifacts.sh` rebuilds both).
#[test]
fn shadow_ray_transmission_is_cosine_weighted_on_unnormalised_vectors() {
    let triangle = include_str!("../../../shaders/triangle.frag");
    let finalize = triangle
        .split_once("int shadowRayCount = int(clamp(rayBudget.directShadowSamples")
        .expect("the ReSTIR finalize shadow-ray loop")
        .1;
    let finalize = &finalize[..finalize.find("transmissionSum += sampleTransmission").expect("loop tail")];
    assert!(
        finalize.contains("dot(N, shadowSampleVec)") && finalize.contains("dot(N, shadowCentreVec)"),
        "the cosine weight must be dot(N, sample offset) over dot(N, centre offset)"
    );
    assert!(
        !finalize.contains("dot(N, rayDir)"),
        "the weight must not use the normalised ray direction"
    );
    assert!(
        triangle.contains("transmissionSum += sampleTransmission * shadowCosWeight;"),
        "each ray's transmission must take the weight"
    );
}

/// The GI hemisphere direction takes the same dithered sampler as the shadow
/// rays: a white per-(pixel, frame) hash leaves SVGF grinding 1/sqrt(N) error,
/// and the pre-hash scalar IGN pair produced a grid moiré. The salt must stay
/// past every light index so the GI rotation never matches a shadow ray's.
#[test]
fn gi_hemisphere_samples_are_dithered_low_discrepancy() {
    let triangle = include_str!("../../../shaders/triangle.frag");
    assert!(
        triangle.contains(
            "vec2 giRand = ditheredSequence2(uvec2(gl_FragCoord.xy), uint(giSeed), MAX_LIGHTS);"
        ),
        "the GI hemisphere sample must draw from ditheredSequence2 salted with MAX_LIGHTS"
    );
}

/// The categorical selected-light oracle distinguishes a legitimate absence
/// (black) from a corrupt non-sentinel index (magenta).
#[test]
fn selected_light_debug_marks_out_of_range_indices_magenta() {
    let shader = include_str!("../../../shaders/triangle.frag");
    assert!(shader.contains("selectedLightDebug >= lightCount"));
    assert!(shader.contains("selectedLightDebug != 0xFFFFFFFFu"));
    assert!(shader.contains("selectedColor = vec3(1.0, 0.0, 1.0);"));
}

/// The selected-ray diagnostic is bounded to one atomically-claimed record
/// and carries the exact geometry/mask/hit/light payload required to
/// correlate the selected-light and visibility views.
#[test]
fn selected_ray_probe_is_bounded_and_captures_the_detailed_shadow_query() {
    let bindings = include_str!("../../../shaders/include/bindings.glsl");
    let shadow = include_str!("../../../shaders/include/shadow_transport.glsl");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let triangle = include_str!("../../../shaders/triangle.frag");
    // #3282 / TD1-2026-08-24-01 — the selected-ray ARM + its shared
    // host-to-shader barrier moved from `draw.rs` into
    // `build_and_upload_instances.rs`; the PUBLISH barrier (below) stays in
    // `draw_frame`'s own tail in `draw.rs`, untouched by that split.
    let build_instances = include_str!("../context/build_and_upload_instances.rs");
    let draw = include_str!("../context/draw.rs");

    assert!(bindings.contains("binding = 19) coherent buffer SelectedRayProbeBuffer"));
    assert!(shadow.contains("traceShadowTransmittanceDetailed("));
    assert!(lighting.contains("traceLightTransmittanceDetailed("));
    assert!(triangle.contains("atomicCompSwap(selectedRayProbeControl.y, 1u, 2u)"));
    assert!(triangle.contains("selectedRayProbeLightParams = lights[selectedLightDebug].params"));
    assert!(triangle.contains("atomicExchange(selectedRayProbeControl.y, 3u)"));
    let arm_barrier = build_instances
        .split_once("// Barrier: make the instance SSBO host write")
        .and_then(|(_, tail)| tail.split_once("// #1255").map(|(block, _)| block))
        .expect("selected-ray arm must precede the shared host-to-shader barrier");
    assert!(arm_barrier.contains("vk::PipelineStageFlags::HOST"));
    assert!(arm_barrier.contains("vk::AccessFlags::HOST_WRITE"));
    assert!(arm_barrier.contains("vk::PipelineStageFlags::FRAGMENT_SHADER"));
    assert!(arm_barrier.contains("vk::AccessFlags::SHADER_READ"));
    assert!(arm_barrier.contains("vk::AccessFlags::SHADER_WRITE"));

    let publish_barrier = draw
        .split_once("// Publish the bounded fragment-shader probe record to the host.")
        .and_then(|(_, tail)| {
            tail.split_once("// Soft-particle depth fade:")
                .map(|(block, _)| block)
        })
        .expect("selected-ray publish must have a fragment-to-host barrier");
    assert!(publish_barrier.contains("vk::PipelineStageFlags::FRAGMENT_SHADER"));
    assert!(publish_barrier.contains("vk::AccessFlags::SHADER_WRITE"));
    assert!(publish_barrier.contains("vk::PipelineStageFlags::HOST"));
    assert!(publish_barrier.contains("vk::AccessFlags::HOST_READ"));
}

const GPU_INSTANCE_GLSL: &str = include_str!("../../../shaders/include/gpu_instance.glsl");
const GPU_LIGHT_GLSL: &str = include_str!("../../../shaders/include/gpu_light.glsl");
const CLUSTER_ENTRY_GLSL: &str = include_str!("../../../shaders/include/cluster_entry.glsl");
const RESERVOIR_GLSL: &str = include_str!("../../../shaders/include/reservoir.glsl");
const WATER_PARAMS_GLSL: &str = include_str!("../../../shaders/include/water_params.glsl");
const BENCH_CELL_GLSL: &str = include_str!("../../../shaders/include/groundcover_bench_cell.glsl");
const BUFFER_REFERENCES_GLSL: &str =
    include_str!("../../../shaders/include/buffer_references.glsl");

/// Structs and `buffer_reference` blocks several shaders share, each with the
/// header that declares it and nothing that binds a resource.
const SHARED_GPU_STRUCT_HEADERS: &[(&str, &str, &str)] = &[
    (
        "struct GpuInstance",
        "include/gpu_instance.glsl",
        GPU_INSTANCE_GLSL,
    ),
    ("struct GpuLight", "include/gpu_light.glsl", GPU_LIGHT_GLSL),
    (
        "struct ClusterEntry",
        "include/cluster_entry.glsl",
        CLUSTER_ENTRY_GLSL,
    ),
    ("struct Reservoir", "include/reservoir.glsl", RESERVOIR_GLSL),
    (
        "struct WaterParams",
        "include/water_params.glsl",
        WATER_PARAMS_GLSL,
    ),
    (
        "struct BenchCell",
        "include/groundcover_bench_cell.glsl",
        BENCH_CELL_GLSL,
    ),
    (
        "buffer SkinnedVertexRef",
        "include/buffer_references.glsl",
        BUFFER_REFERENCES_GLSL,
    ),
    (
        "buffer MorphDeltaRef",
        "include/buffer_references.glsl",
        BUFFER_REFERENCES_GLSL,
    ),
    (
        "buffer MorphWeightRef",
        "include/buffer_references.glsl",
        BUFFER_REFERENCES_GLSL,
    ),
];

/// These structs were hand-copied into each shader, and the copies drifted more
/// than once (#417, #1916, #2748, #4850). The copies existed because the shared
/// `bindings.glsl` also declares the main pass's descriptor sets, which a shader
/// on another layout cannot include. So this pins both halves: a second
/// declaration fails here, and so does a resource declared in one of these
/// headers, which would bring back the reason to copy.
///
/// #6681 — a `buffer_reference` block needs a `layout(...)` of its own, and that
/// one is allowed: it declares a type and binds nothing, so it does not stop a
/// shader on another layout from including the header.
#[test]
fn shared_gpu_structs_are_declared_once() {
    for (decl, header, src) in SHARED_GPU_STRUCT_HEADERS {
        // A `buffer` block's name sits behind its qualifiers; a `struct` starts the line.
        let behind_qualifiers = decl.starts_with("buffer ");
        assert_eq!(
            shader_sources_declaring(decl, behind_qualifiers),
            [*header],
            "`{decl}` must be declared only in `{header}`: `#include` it instead of copying it."
        );
        let declares_resource = src.lines().any(|line| {
            let code = line.split("//").next().unwrap_or_default();
            code.contains("uniform")
                || code.contains("binding")
                || (code.contains("layout") && !code.contains("layout(buffer_reference"))
        });
        assert!(
            !declares_resource,
            "{header} must not bind a resource: a descriptor binding here stops shaders on \
             other layouts from including it."
        );
    }
}

/// #6681 — a copy of a `buffer_reference` block is found however its qualifiers are
/// written, and a forward declaration, which defines nothing, is not counted.
#[test]
fn block_qualifiers_are_stripped_in_any_order() {
    for code in [
        "layout(buffer_reference, std430) readonly buffer X {",
        "layout(buffer_reference) buffer X {",
        "readonly layout(buffer_reference) buffer X {",
        "layout(buffer_reference) readonly coherent buffer X {",
        "buffer X {",
    ] {
        assert_eq!(strip_leading_block_qualifiers(code), "buffer X {", "{code}");
    }
    assert_eq!(
        strip_leading_block_qualifiers("layout(buffer_reference) buffer X;"),
        "buffer X;"
    );
    assert_eq!(
        strip_leading_block_qualifiers("uniform CameraUBO {"),
        "uniform CameraUBO {"
    );
}

/// Regression: #417 — the declaration must name its required fields, and must
/// not regain a stale name. Presence-only (`src.contains(...)`): field order and
/// agreement with Rust are `gpu_instance_glsl_field_order_matches_rust_struct`.
/// This stays as a cheap complementary check for the specific stale-name /
/// missing-field regressions it was written against. `include_str!`, so it works
/// on machines without glslangValidator.
#[test]
fn gpu_instance_glsl_names_expected_fields() {
    assert!(
        !GPU_INSTANCE_GLSL.contains("uint _pad1"),
        "GpuInstance slot is still named `_pad1` — the pre-#417 layout."
    );
    for needle in [
        // R1 Phase 3 — material table indirection.
        "materialId",
        // Stable temporal-shadow identity, in the former avg-albedo padding lane.
        "surfaceId",
        // #2219 — skinned-instance deformed-vertex buffer address.
        "skinnedVertexAddress",
    ] {
        assert!(
            GPU_INSTANCE_GLSL.contains(needle),
            "GpuInstance must declare `{needle}` (R1 Phase 3+)."
        );
    }
    // R1 Phase 6 — these names lived on `GpuInstance` before the material-table
    // collapse. A reappearance means the refactor is being undone.
    let body = extract_struct_body(GPU_INSTANCE_GLSL, "struct GpuInstance")
        .expect("include/gpu_instance.glsl must declare `struct GpuInstance`");
    for stale in [
        "parallaxMapIndex",
        "parallaxHeightScale",
        "parallaxMaxPasses",
        "envMapIndex",
        "envMaskIndex",
        "uvOffsetU",
        "uvScaleU",
        "materialAlpha",
        "skinTintR",
        "hairTintR",
        "multiLayerEnvmapStrength",
        "eyeLeftCenterX",
        "eyeCubemapScale",
        "eyeRightCenterX",
        "multiLayerInnerThickness",
        "multiLayerRefractionScale",
        "multiLayerInnerScaleU",
        "sparkleR",
        "sparkleIntensity",
        "diffuseR",
        "ambientR",
        "falloffStartAngle",
        "falloffStopAngle",
        "falloffStartOpacity",
        "falloffStopOpacity",
        "softFalloffDepth",
    ] {
        assert!(
            !body.contains(stale),
            "per-material field `{stale}` reappeared on `struct GpuInstance` — R1 Phase 6 \
             dropped it. Read it from `materials[gpuInstance.materialId]` instead."
        );
    }
}

#[test]
fn restir_history_uses_stable_surface_id_not_instance_order() {
    let src = include_str!("../../../shaders/triangle.frag");
    assert!(
        src.contains("uint surfaceId = inst.surfaceId & RESERVOIR_SURFACE_MASK;"),
        "ReSTIR history must key surfaces by stable GpuInstance.surfaceId"
    );
    assert!(
        !src.contains("uint surfaceId = uint(fragInstanceIndex) + 1u;"),
        "per-frame sorted instance indices invalidate shadow history when actors reorder"
    );
}

#[test]
fn gbuffer_history_uses_stable_surface_id_but_caustics_keep_draw_lookup() {
    use crate::shader_constants::{MESH_ID_NO_HISTORY_BIT, MESH_ID_STABLE_MASK};

    let src = include_str!("../../../shaders/triangle.frag");
    assert!(
        src.contains("uint stableSurfaceId = inst.surfaceId & MESH_ID_STABLE_MASK;")
            && src.contains("alphaBlendFrag ? sortedInstanceId : stableSurfaceId"),
        "opaque TAA/SVGF history must use stable identity while alpha caustics keep the current draw index"
    );

    // #3881 — the two halves of the attachment ABI must stay complementary.
    // Previously the mask was the literal `0x7FFFFFFFu` at three sites and
    // was never expressed as the complement of the flag bit, so the two
    // could drift apart while every string assertion still matched.
    assert_eq!(
        MESH_ID_STABLE_MASK, !MESH_ID_NO_HISTORY_BIT,
        "the stable-ID lane must be exactly the complement of the no-history bit"
    );
    assert_eq!(
        MESH_ID_NO_HISTORY_BIT.count_ones(),
        1,
        "the no-history flag must be a single bit — the rest of the word is the ID"
    );
    assert!(
        src.contains("alphaBlendFrag ? MESH_ID_NO_HISTORY_BIT : 0u"),
        "the writer must set the flag by name, not by a hand-typed literal"
    );
}

/// Regression: #776 / #785 — `ui.vert` must read its texture index
/// from `inst.textureIndex` (per-instance), NOT from
/// `materials[inst.materialId].textureIndex`. The UI quad is
/// appended at `draw.rs` with `..GpuInstance::default()`, which
/// leaves `materialId = 0`. Post-#807 `materials[0]` is the
/// reserved neutral default — a UI shader that read it would
/// pull a neutral GpuMaterial (not an arbitrary scene material
/// as in the pre-#807 days), but the texture index would still
/// be wrong (the UI texture lives in `inst.textureIndex`, not
/// in any GpuMaterial slot). The guard stays as defense-in-depth
/// against future drift. See `scene_buffer/gpu_types.rs:191-197` for
/// the contract and `feedback_shader_struct_sync.md` for the
/// broader invariant.
///
/// #785 was a stale-hunk regression of #776 introduced by an
/// unrelated commit. Static source check so any future drift
/// fails `cargo test` without needing glslangValidator.
#[test]
fn ui_vert_reads_texture_index_from_instance_not_material_table() {
    let src = include_str!("../../../shaders/ui.vert");
    assert!(
        src.contains("fragTexIndex = inst.textureIndex"),
        "ui.vert: `fragTexIndex` must be assigned from \
             `inst.textureIndex` (the per-instance UI texture handle). \
             Reading `materials[inst.materialId].textureIndex` samples \
             the first scene material instead — see #776 / #785."
    );
    // Match syntactic declarations only — the surrounding comments
    // legitimately reference `MaterialBuffer` / `materials[…]` to
    // explain why the read is forbidden, and the test must not
    // catch its own documentation.
    assert!(
        !src.contains("buffer MaterialBuffer"),
        "ui.vert: must NOT declare a `MaterialBuffer` SSBO. The UI \
             vertex stage only consumes per-instance `textureIndex`; \
             pulling in the material table re-enables the #776 / #785 \
             failure mode."
    );
    assert!(
        !src.contains("struct GpuMaterial"),
        "ui.vert: must NOT declare `struct GpuMaterial`. Only \
             `include/bindings.glsl` declares the material struct \
             (binding 13; `triangle.frag` #includes it). See #776 / #785."
    );
    assert!(
        !src.contains("materials[inst"),
        "ui.vert: must NOT index into `materials[inst.…]`. The UI \
             quad's `materialId` is 0 (default-initialized), so any \
             read aliases the first scene material — see #776 / #785."
    );
}

/// Water's fragment ray path must resolve the real material at a committed
/// hit. The scene descriptor set already contains the material table and
/// global geometry buffers, and startup SPIR-V reflection validates their
/// union across triangle + water shaders. Keep the vertex shader on the
/// compact per-water-plane path while pinning the fragment shader to the
/// shared hit reconstruction contract.
#[test]
fn water_fragment_uses_shared_material_aware_ray_hits() {
    let vert = include_str!("../../../shaders/water.vert");
    let frag = include_str!("../../../shaders/water.frag");
    let hit = include_str!("../../../shaders/include/ray_hit.glsl");

    assert!(
        !vert.contains("include/bindings.glsl")
            && !vert.contains("buffer MaterialBuffer")
            && !vert.contains("materials["),
        "water.vert must remain on its compact per-plane instance path; \
         only committed fragment-ray hits need scene material lookup."
    );
    assert!(
        frag.contains("#include \"include/bindings.glsl\"")
            && frag.contains("#include \"include/ray_hit.glsl\""),
        "water.frag must consume the shared scene descriptors and hit helpers."
    );
    for needle in [
        "materials[inst.materialId]",
        "instIdx, primIdx, bary, direction, mat",
        "instIdx, primIdx, bary, inst, mat, uv, baseSample",
        // dbgFlags keeps the water-ray terminus on the shared DBG_BYPASS_DETAIL
        // contract (floatBitsToUint(jitter.z) is water.frag's decode of it).
        "rayHitAlbedo(mat, uv, baseSample.rgb, 0.0,",
        "rayHitEmission(mat, uv, baseSample.rgb, 0.0)",
    ] {
        assert!(
            frag.contains(needle),
            "water.frag must reconstruct committed hit material data via `{needle}`."
        );
    }
    for helper in [
        "vec2 getHitUV(",
        "vec2 resolveRayHitUV(",
        "float getHitVertexAlpha(",
        "bool rayHitHasCoverage(",
        "vec3 rayHitAlbedo(",
        "vec3 rayHitEmission(",
    ] {
        assert!(
            hit.contains(helper),
            "shared ray_hit.glsl is missing `{helper}`."
        );
    }
    assert!(
        !frag.contains("avgAlbedoR")
            && !frag.contains("avgAlbedoG")
            && !frag.contains("avgAlbedoB"),
        "water rays must not regress to the flat instance-average shortcut."
    );
}

/// Raster and every material-aware ray must agree on the complete authored
/// alpha expression. In particular, NiAlphaProperty makes vertex alpha
/// authoritative even when the shader's vertex-colour flags are clear.
#[test]
fn secondary_ray_coverage_includes_barycentric_vertex_alpha() {
    let hit = include_str!("../../../shaders/include/ray_hit.glsl");
    let shadow = include_str!("../../../shaders/include/shadow_transport.glsl");

    for needle in [
        "float getHitVertexAlpha(",
        "VERTEX_COLOR_OFFSET_FLOATS + 3u",
        "getHitVertexAlpha(instanceIdx, primitiveIdx, barycentrics)",
    ] {
        assert!(
            hit.contains(needle),
            "secondary-ray coverage is missing `{needle}`"
        );
    }
    assert!(
        shadow.contains("uint(hitIdx), uint(hitPrim), hitBary,"),
        "shadow traversal must pass committed-hit barycentrics into coverage"
    );
}

/// Regression for #3902 — `rayHitAlbedo` pre-fix applied only the constant
/// diffuse tint, dropping the five other texture-driven albedo-modifying
/// roles the raster path (`triangle.frag`) composes into `texColor`/
/// `albedo`: `decals[0..3]`, `tint`, `inner_layer`, `dark`, `detail`. RT
/// reflections/GI/water refraction therefore shaded a different surface
/// colour than the primary pass shows for the same surface. Pins that
/// `rayHitAlbedo` now samples all five, in the raster path's own order,
/// AND that every one of its four call sites was updated to the new
/// `(mat, uv, baseRgb, lod)` signature (the roles need `uv`/`lod` to
/// sample from — the pre-fix `(mat, baseRgb)` signature couldn't have
/// composed them at all); `dbgFlags` rides on the end so the detail role
/// honours the shared DBG_BYPASS_DETAIL gate.
#[test]
fn ray_hit_albedo_composes_every_raster_albedo_role() {
    let hit = include_str!("../../../shaders/include/ray_hit.glsl");

    assert!(
        hit.contains(
            "vec3 rayHitAlbedo(GpuMaterial mat, vec2 uv, vec3 baseRgb, float lod, uint dbgFlags) {"
        ),
        "rayHitAlbedo must take uv + an explicit lod to sample the \
         additional albedo-modifying roles — the pre-fix (mat, baseRgb) \
         signature had no way to — plus dbgFlags for the DBG_BYPASS_DETAIL gate."
    );

    let fn_start = hit
        .find("vec3 rayHitAlbedo(GpuMaterial mat")
        .expect("rayHitAlbedo definition must exist");
    let fn_body = &hit[fn_start..];
    let fn_end = fn_body
        .find("\nvec3 rayHitEmission(")
        .expect("rayHitAlbedo body must be followed by rayHitEmission");
    let fn_body = &fn_body[..fn_end];

    for (role, needle) in [
        ("decals", "mat.decalMap0Index"),
        ("decals", "mat.decalMap1Index"),
        ("decals", "mat.decalMap2Index"),
        ("decals", "mat.decalMap3Index"),
        (
            "diffuse tint",
            "vec3(mat.diffuseR, mat.diffuseG, mat.diffuseB)",
        ),
        ("tint map", "mat.tintMapIndex"),
        ("inner layer", "mat.innerLayerMapIndex"),
        (
            "inner layer kind gate",
            "MATERIAL_KIND_MULTI_LAYER_PARALLAX",
        ),
        ("dark map", "mat.darkMapIndex"),
        ("detail map", "mat.detailMapIndex"),
    ] {
        assert!(
            fn_body.contains(needle),
            "rayHitAlbedo is missing the {role} role (expected `{needle}`) — \
             a secondary ray would shade a different colour than the raster \
             pass on any surface using it (#3902)"
        );
    }
    // Every additional sample must use the caller-supplied explicit LOD,
    // not a hardcoded 0.0 — a blurred base sample (rough reflections,
    // refraction mip floor) must composite correspondingly blurred
    // decal/tint/inner-layer/dark/detail texels.
    assert_eq!(
        fn_body.matches("textureLod(").count(),
        5,
        "rayHitAlbedo must have exactly 5 additional-role sample call sites \
         (decals, tint, inner layer, dark, detail — one source-level \
         textureLod(...) call each; the decal loop's single call site \
         executes up to 4 times at runtime) via explicit-LOD textureLod, \
         matching sampleRayHitBase/rayHitEmission's existing secondary-ray \
         discipline. A different count means a role was dropped or a new \
         one was added without updating this pin."
    );

    // Every call site must thread uv + lod through, not the stale 2-arg form.
    for (file, src) in [
        (
            "raytrace.glsl",
            include_str!("../../../shaders/include/raytrace.glsl"),
        ),
        ("water.frag", include_str!("../../../shaders/water.frag")),
        ("triangle.frag + path_walk.glsl", crate::MAIN_PASS_SOURCE),
    ] {
        assert!(
            !src.contains("rayHitAlbedo(mat, baseSample.rgb)")
                && !src.contains("rayHitAlbedo(hitMat, hitBaseRgb)")
                && !src.contains("rayHitAlbedo(tMat, tAlbedo)")
                && !src.contains("rayHitAlbedo(hitMat, hitBase.rgb)"),
            "{file} must not call the pre-#3902 2-argument rayHitAlbedo form"
        );
    }
    assert_eq!(
        include_str!("../../../shaders/include/raytrace.glsl")
            .matches("rayHitAlbedo(")
            .count()
            + include_str!("../../../shaders/water.frag")
                .matches("rayHitAlbedo(")
                .count()
            + crate::MAIN_PASS_SOURCE
                .matches("rayHitAlbedo(")
                .count(),
        4,
        "expected exactly 4 rayHitAlbedo call sites (raytrace.glsl GI/reflection, \
         water.frag, triangle.frag refraction + GI bounce) — a new secondary-ray \
         terminus that samples albedo without this helper reintroduces #3902's \
         drift for that path"
    );
}

/// #2747 (REN-D10-02) regression. `getHitTriWorldPositions`'s header
/// promises ABSOLUTE world-space positions from both branches. Pre-fix
/// the rigid branch multiplied bind-pose vertices by `hi.model`, which
/// has been render-origin-RELATIVE since the markarth cascade
/// (`rebase_model_matrix` subtracts `render_origin` unconditionally),
/// while the skinned branch read `skin_vertices.comp`'s output, which is
/// ABSOLUTE (same convention `tlas_instance_transform` relies on for
/// `IDENTITY_VK_TRANSFORM`). No wrong pixels resulted (every consumer
/// only differences the three positions, and a uniform offset cancels),
/// but the mixed convention was a latent trap for a future absolute
/// consumer. Static source check: the rigid branch must lift with
/// `+ renderOrigin.xyz`, matching the skinned branch's frame.
#[test]
fn get_hit_tri_world_positions_returns_absolute_space_on_both_branches() {
    let hit = include_str!("../../../shaders/include/ray_hit.glsl");
    let fn_start = hit
        .find("void getHitTriWorldPositions(")
        .expect("getHitTriWorldPositions definition must exist");
    let fn_body = &hit[fn_start..];
    let fn_end = fn_body
        .find("\n}\n")
        .map(|i| i + 3)
        .expect("getHitTriWorldPositions body must close");
    let fn_body = &fn_body[..fn_end];

    // Skinned branch (already absolute — pin it stays that way).
    assert!(
        fn_body.contains("SkinnedVertexRef ref = SkinnedVertexRef(hi.skinnedVertexAddress);"),
        "skinned branch must still read skin_vertices.comp's absolute output"
    );

    // Rigid branch must lift `hi.model`'s render-origin-relative result
    // to absolute — the actual #2747 fix.
    for (w, v) in [("w0", "v0"), ("w1", "v1"), ("w2", "v2")] {
        let needle = format!("{w} = (hi.model * vec4({v}, 1.0)).xyz + renderOrigin.xyz;");
        assert!(
            fn_body.contains(&needle),
            "getHitTriWorldPositions: rigid branch must lift `{w}` to \
             absolute space (expected `{needle}`) — `hi.model` alone is \
             render-origin-RELATIVE, so returning it unlifted mismatches \
             the skinned branch's absolute convention (#2747)"
        );
    }
    assert!(
        !fn_body.contains("(hi.model * vec4(v0, 1.0)).xyz;"),
        "getHitTriWorldPositions: rigid branch must not reintroduce the \
         pre-#2747 unlifted (relative) assignment"
    );
}

/// #6213 — the EyeEnvmap block places the authored eye centres with
/// `instances[..].model`, which is render-origin-RELATIVE
/// (`rebase_model_matrix`), so it must measure them against
/// `fragWorldPosRel`. Measured against the absolute `fragWorldPos`, the
/// eye-to-fragment vector was the >= 4096-unit snapped origin offset: one
/// near-constant reflection direction for every iris fragment, and an
/// arbitrary left/right pick. Static source check: inside the block every
/// `fragWorldPos` read is the relative one.
#[test]
fn eye_envmap_measures_its_relative_centres_against_the_relative_position() {
    let frag = include_str!("../../../shaders/triangle.frag");
    let start = frag
        .find("if (isEyeEnvmap) {")
        .expect("the EyeEnvmap block must exist");
    let block = &frag[start..];
    let block = &block[..block
        .find("Lo += eyeEnv")
        .expect("the EyeEnvmap block must accumulate into Lo")];

    assert!(
        block.contains("instances[fragInstanceIndex].model"),
        "the eye centres are placed by the instance model"
    );
    assert!(
        block.contains("reflect(normalize(fragWorldPosRel - centerRel), N)"),
        "the eye reflection direction must be formed in render-origin-relative space"
    );
    for (at, _) in block.match_indices("fragWorldPos") {
        assert!(
            block[at..].starts_with("fragWorldPosRel"),
            "EyeEnvmap block reads the absolute `fragWorldPos` against \
             render-origin-relative eye centres (#6213): {}",
            &block[at..block.len().min(at + 60)]
        );
    }
}

/// #6261 — the eye cube is the eye's reflection, sampled at mip 0. Vanilla
/// eyes carry no roughness signal, so a `roughness`-driven LOD reads the
/// classifier's no-signal neutral (0.85 → LOD 6.8), which clamps the 32²
/// vanilla `eyecubemap.dds` to its 1×1 mip. Static source check: the
/// block's cube sample takes no `roughness` term.
#[test]
fn eye_envmap_samples_its_cube_at_mip_zero() {
    let frag = include_str!("../../../shaders/triangle.frag");
    let start = frag
        .find("if (isEyeEnvmap) {")
        .expect("the EyeEnvmap block must exist");
    let block = &frag[start..];
    let block = &block[..block
        .find("Lo += eyeEnv")
        .expect("the EyeEnvmap block must accumulate into Lo")];
    let sample = &block[block
        .find("textureLod(")
        .expect("the EyeEnvmap block samples its cube with textureLod")..];
    let sample = &sample[..sample.find(';').expect("statement end")];
    assert!(
        !sample.contains("roughness"),
        "the eye cube LOD must not come from `roughness` (#6261): {sample}"
    );
    assert!(sample.contains("0.0\n"), "the eye cube is sampled at LOD 0: {sample}");
}

/// Pin the scale-aware offset and its zero-tMin shadow traversal together.
/// Reintroducing a fixed world epsilon at either layer recreates acne at
/// large coordinates and light leaks at small/detail scale.
#[test]
fn shadow_transport_uses_scale_aware_ray_origin_offset() {
    let origin = include_str!("../../../shaders/include/ray_origin.glsl");
    let shadow = include_str!("../../../shaders/include/shadow_transport.glsl");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    for needle in [
        "vec3 offsetRayOrigin(vec3 p, vec3 n)",
        "vec3 relativePoint = p - renderOrigin.xyz",
        "intBitsToFloat(floatBitsToInt(relativePoint.x)",
        "return relativeOffset + renderOrigin.xyz",
        "const float INT_SCALE = 256.0",
        // #6607 — every component's move is floored at INT_SCALE ULPs of the
        // largest component, or a near-zero coordinate self-intersects.
        "float floorDistance = max(largest, ORIGIN) * (INT_SCALE / 8388608.0);",
        "greaterThan(abs(stepDelta), abs(floorDelta))",
    ] {
        assert!(
            origin.contains(needle),
            "robust offset is missing `{needle}`"
        );
    }
    assert!(
        shadow.contains("opaqueOrigin, 0.0, direction, opaqueRemaining")
            && shadow.contains("rayOrigin, 0.0, direction, remaining")
            && shadow.contains("advanceShadowRayPastHit("),
        "shadow transport must start at robustly offset origins and advance \
         past transparent hits without a fixed epsilon"
    );
    assert!(
        lighting.contains("offsetRayOrigin(p, n)"),
        "secondary-hit direct-light shadows must share the robust offset"
    );
}

/// Every main secondary-ray consumer must use the same scale-aware origin
/// contract. A fixed engine-unit epsilon cannot be correct in both a small
/// interior detail and Starfield's large-coordinate cells.
#[test]
fn all_secondary_ray_consumers_use_scale_aware_origins() {
    let origin = include_str!("../../../shaders/include/ray_origin.glsl");
    let reflection = include_str!("../../../shaders/include/raytrace.glsl");
    let triangle = include_str!("../../../shaders/triangle.frag");
    let water = include_str!("../../../shaders/water.frag");
    let caustic = include_str!("../../../shaders/caustic_splat.comp");

    assert!(origin.contains("vec3 offsetRayOriginForDirection("));
    for (source, name) in [
        (reflection, "reflection"),
        (triangle, "triangle"),
        (water, "water"),
        (caustic, "caustic"),
    ] {
        assert!(
            source.contains("offsetRayOriginForDirection("),
            "{name} rays must select the robust offset side from their outgoing direction"
        );
    }

    for (source, forbidden) in [
        (reflection, "rayOrigin, 0.05, direction"),
        (triangle, "pathOrigin, 0.05, pathDir"),
        (triangle, "fragWorldPos - N * 0.15"),
        (triangle, "fragWorldPos + N_bias * 0.1"),
        (water, "rayOrigin, 0.05, direction"),
        (water, "worldPos, 0.05, -surfaceNormal"),
        (water, "vWorldPos - Nsurface * 0.05, 0.05"),
        (caustic, "G + ns * 0.1"),
        (caustic, "G - ns * 0.1"),
        (caustic, "exitPoint + receiverDir * 0.1"),
        (caustic, "receiverOrigin, 0.05"),
    ] {
        assert!(
            !source.contains(forbidden),
            "secondary-ray transport reintroduced fixed offset/tMin `{forbidden}`"
        );
    }
}

/// A transport image is an oracle only if later frame-graph terms preserve
/// it. Pin the bypass through composite, temporal upscale, and presentation
/// so fog/bloom/ACES cannot make black, white, or isolated energy ambiguous.
///
/// #2978 — this used to assert that four hardcoded clause strings appeared in
/// each shader. That is a subset check against an expected set derived from
/// nothing: a fifth raw-output view added to the Rust predicate left both
/// shaders tone-mapping a correctness oracle with the suite green. Both
/// shaders now consume the generated `DBG_VIZ_REQUIRES_RAW_OUTPUT(flags)`
/// macro, so the policy has one definition; what this test guards is that
/// neither shader has re-grown a hand-written copy of it.
#[test]
fn correctness_debug_views_bypass_non_transport_frame_graph_terms() {
    use crate::shader_constants::{DBG_VIZ_RAW_OUTPUT_ALL, DBG_VIZ_RAW_OUTPUT_ANY};

    let composite = include_str!("../../../shaders/composite.frag");
    let presentation = include_str!("../../../shaders/presentation.frag");
    for (source, name) in [(composite, "composite"), (presentation, "presentation")] {
        assert!(
            source.contains("DBG_VIZ_REQUIRES_RAW_OUTPUT(dbgFlags)")
                && source.contains("RENDER_DEBUG_LEGACY_FLAGS")
                && source.contains("if (rawDebug)"),
            "{name} must preserve renderer correctness-oracle output via the \
             generated DBG_VIZ_REQUIRES_RAW_OUTPUT policy macro"
        );
        // Every catalog entry is covered by construction once the macro is
        // used. Iterating the catalogs here instead of listing literals
        // makes the reverse true too: a shader that re-spells any single
        // clause by hand has forked the policy and fails, however many
        // views the catalogs grow to.
        for (view, _) in DBG_VIZ_RAW_OUTPUT_ANY.iter().chain(DBG_VIZ_RAW_OUTPUT_ALL) {
            assert!(
                !source.contains(&format!("dbgFlags & {view}")),
                "{name} re-spells the raw-output policy for {view} by hand — \
                 it must consume DBG_VIZ_REQUIRES_RAW_OUTPUT instead (#2978)"
            );
        }
    }
    let post = include_str!("../context/post_passes.rs");
    assert!(post.contains("render_debug_requires_raw_output"));
    assert!(post.contains("force_native_debug"));
}

/// Tier zero is the pre-timing watchdog-safe floor. Zero path limits must
/// suppress the GI branch before its internal clamps turn them back into a
/// one-segment/one-hit workload.
#[test]
fn gi_zero_budget_is_a_true_no_ray_floor() {
    let triangle = crate::MAIN_PASS_SOURCE;
    assert!(
        triangle.contains("&& rayBudget.maxPathSegments > 0u")
            && triangle.contains("&& rayBudget.maxShadedHits > 0u"),
        "the outer GI gate must consume the tier-zero sentinels before the \
         path loop clamps active tiers"
    );
    // #3879 — the clamp ceilings now come from the generated header rather
    // than being retyped as literals, so match that spelling and pin the
    // relationship separately: tier 0 must be a true zero and every active
    // tier must sit at or under the shader ceiling.
    assert!(
        triangle.contains("clamp(rayBudget.maxPathSegments, 1u, uint(MAX_PATH_SEGMENTS))")
            && triangle.contains("clamp(rayBudget.maxShadedHits, 1u, uint(MAX_SHADED_HITS))"),
        "active GI tiers still require bounded non-zero loop limits"
    );

    use crate::vulkan::scene_buffer::ray_budget::AdaptiveRayBudget;
    let floor = AdaptiveRayBudget::settings_for_tier(0);
    assert_eq!(
        (floor.max_path_segments, floor.max_shaded_hits),
        (0, 0),
        "tier zero must upload true zeros — the outer gate is what makes it a \
         no-ray floor, since the inner clamps would turn any non-zero value \
         back into a one-segment workload"
    );
}

/// The legacy normal-map alpha lane is authored as specular intensity. It
/// must gate local-light specular and serve as the environment-reflection
/// fallback only when no dedicated environment mask is present. It must not
/// change roughness; dedicated gloss textures retain the roughness path.
#[test]
fn normal_alpha_masks_specular_intensity_not_roughness() {
    let triangle = include_str!("../../../shaders/triangle.frag");
    let branch_start = triangle
        .find("if (normalAlphaSpec) {")
        .expect("normal-alpha specular branch");
    let branch_end = triangle[branch_start..]
        .find("} else if (mat.roughnessMapIndex == 0u) {")
        .map(|offset| branch_start + offset)
        .expect("dedicated-gloss sibling branch");
    let normal_alpha_branch = &triangle[branch_start..branch_end];

    assert!(normal_alpha_branch.contains("specStrength *= normalAlphaSpecMask"));
    assert!(
        !normal_alpha_branch.contains("roughness"),
        "normal alpha must not be reinterpreted as gloss/roughness"
    );
    // Normal alpha is the env-reflection fallback mask for every kind
    // except MultiLayerParallax (kind 11, Skyrim ice) only: that kind
    // reflects unmasked, its normal alpha being a local specular mask
    // (FrozenLake01's averages 0.09). Kind 1 authors a strength too but
    // keeps the fallback (#7023).
    // Token-level, not whitespace-exact (#7023): scope to the initializer
    // and pin (a) an authored mask wins, (b) the fallback arm still reads
    // normal alpha, (c) kind 11 is the one exemption — any other
    // `MATERIAL_KIND_*` token here means another kind lost the fallback.
    let init_start = triangle
        .find("float environmentReflectionMask =")
        .expect("environment reflection mask initializer");
    let init_end = triangle[init_start..]
        .find(';')
        .map(|offset| init_start + offset)
        .expect("initializer terminator");
    let init: String = triangle[init_start..init_end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        init.contains("mat.envMaskIndex != 0u ? environmentMask"),
        "an authored environment mask must win: {init}"
    );
    assert!(
        init.contains("MATERIAL_KIND_MULTI_LAYER_PARALLAX ? 1.0 : normalAlphaSpecMask"),
        "kind 11 reflects unmasked and every other kind keeps the normal-alpha fallback: {init}"
    );
    assert_eq!(
        init.matches("MATERIAL_KIND_").count(),
        1,
        "only MultiLayerParallax is exempt from the normal-alpha fallback: {init}"
    );
    assert!(triangle.contains("* environmentReflectionMask * environmentStrength"));
}

/// Every secondary path that samples a committed material hit must resolve
/// the same parallax-displaced UV as the primary raster surface. The BVH
/// remains the authored triangle mesh; this pins material-space consistency,
/// not displaced silhouettes.
#[test]
fn secondary_ray_material_hits_resolve_parallax_uvs() {
    let hit = include_str!("../../../shaders/include/ray_hit.glsl");
    let raytrace = include_str!("../../../shaders/include/raytrace.glsl");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let shadow_transport = include_str!("../../../shaders/include/shadow_transport.glsl");
    let triangle = crate::MAIN_PASS_SOURCE;
    let water = include_str!("../../../shaders/water.frag");

    for needle in [
        "bool getRayHitTangentFrame(",
        "vec2 resolveRayHitUV(",
        "VERTEX_NORMAL_OFFSET_FLOATS",
        "VERTEX_TANGENT_OFFSET_FLOATS",
        // #3530 — masked before the bail test; sampling
        // `textures[0x8000000N]` would be a wildly out-of-bounds bindless
        // index, so the mask here is load-bearing, not cosmetic.
        "uint parallaxIdx = mat.parallaxMapIndex & ~PARALLAX_ALPHA_HEIGHT_BIT;",
        "parallaxIdx == 0u",
        "(dbgFlags & DBG_BYPASS_POM) != 0u",
        "textureLod(",
    ] {
        assert!(
            hit.contains(needle),
            "shared secondary-hit POM is missing `{needle}`."
        );
    }

    for (source_name, source, expected_calls) in [
        ("raytrace.glsl", raytrace, 1),
        ("lighting.glsl", lighting, 0),
        ("shadow_transport.glsl", shadow_transport, 2),
        ("triangle.frag", triangle, 2),
        ("water.frag", water, 1),
    ] {
        assert_eq!(
            source.matches("resolveRayHitUV(").count(),
            expected_calls,
            "{source_name} must route every material-sampling ray hit \
             through shared parallax UV resolution."
        );
        assert!(
            !source.contains("transformRayHitUV("),
            "{source_name} must not bypass shared parallax UV resolution."
        );
    }
}

/// Reflection colour belongs only to reflected radiance, and transmitted rays
/// must start on the opposite side of the view-facing water surface. These
/// source pins catch the exact coupling and self-intersection bugs that made
/// water render as a pale, flat slab.
#[test]
fn water_reflection_and_refraction_keep_distinct_two_sided_semantics() {
    let frag = include_str!("../../../shaders/water.frag");
    let trace_start = frag.find("vec3 traceWaterRay(").expect("traceWaterRay");
    let trace_end = frag[trace_start..]
        .find("// ── Beer-Lambert")
        .map(|offset| trace_start + offset)
        .expect("traceWaterRay section terminator");
    let trace = &frag[trace_start..trace_end];

    assert!(
        !trace.contains("tint_reflect"),
        "the shared water-ray terminus must not apply a reflection-only tint."
    );
    assert!(
        frag.contains(
            "reflColor = mix(push.tint_reflect.rgb, reflColor, clamp(push.tint_reflect.w, 0.0, 1.0));"
        ),
        "WATR reflection colour must be blended into reflected radiance explicitly, \
         by Reflectivity Amount (Creation Kit WaterType semantics)."
    );
    assert!(
        frag.contains("vec3 reflectionMiss = sceneFlags.yzw;")
            && frag.contains("float skyWeight = smoothstep(-0.2, 0.8, R.y);")
            && frag.contains(
                "reflectionMiss = exteriorSkyRadianceOr(R, mix(sceneFlags.yzw, skyTint.xyz, skyWeight));"
            ),
        "water reflection misses must see the baked sky cube outdoors (the directional \
         zenith/ambient gradient when the bake is absent, #4292) and cell ambient indoors."
    );
    assert!(
        frag.contains("offsetRayOriginForDirection(vWorldPos, N, Tdir)")
            && frag.contains("? (1.0 / max(ior, 1.0))")
            && frag.contains(": max(ior, 1.0);"),
        "refraction must select the robust transmission side and reverse eta underwater."
    );
}

/// SH-3 / #641 regression. The vertex shader must compose
/// `fragPrevClipPos` through the previous-frame bone palette so
/// motion vectors on skinned vertices encode actual joint motion.
/// Pre-#641 it composed through the current-frame palette, leaving
/// every actor body / hand / face pixel with a wrong motion vector
/// that SVGF + TAA reprojected as a ghost trail.
///
/// Static source check (no `glslangValidator` dependency): the
/// shader must declare a `bones_prev` SSBO at `set 1, binding 12`
/// and feed `prevWorldPos` (composed through `bones_prev`) into
/// `fragPrevClipPos = prevViewProj * …`.
#[test]
fn triangle_vert_uses_bones_prev_for_motion_vectors() {
    let src = include_str!("../../../shaders/triangle.vert");
    assert!(
        src.contains("binding = 12) readonly buffer BonesPrevBuffer"),
        "triangle.vert must declare a previous-frame bone palette \
             SSBO at `set 1, binding = 12` (SH-3 / #641). Without it \
             skinned vertices produce wrong motion vectors and SVGF / \
             TAA ghost actor limbs in motion."
    );
    assert!(
        src.contains("mat4 bones_prev[]"),
        "triangle.vert: `BonesPrevBuffer` must expose a `mat4 \
             bones_prev[]` array — same layout as `bones[]` so the \
             current and previous palettes can share `inBoneIndices`."
    );
    assert!(
        src.contains("fragPrevClipPos = prevViewProj * prevWorldPos"),
        "triangle.vert: `fragPrevClipPos` must project the \
             previous-frame skinned `prevWorldPos`, not the current \
             frame's `worldPos`. SH-3 / #641 — composing through \
             `bones[]` for both frames is the bug this test guards."
    );
    assert!(
        src.contains("xformPrev"),
        "triangle.vert: a separate `xformPrev` matrix must be \
             composed from `bones_prev` so `prevWorldPos` reflects \
             last frame's joint poses (SH-3 / #641)."
    );
}

#[test]
fn triangle_vert_uses_previous_rigid_model_buffer() {
    let src = include_str!("../../../shaders/triangle.vert");
    assert!(
        src.contains("binding = 18) readonly buffer PreviousModelBuffer"),
        "rigid motion requires the vertex-only previous-model SSBO"
    );
    assert!(
        src.contains("xformPrev = previousModels[gl_InstanceIndex]"),
        "rigid vertices must use the previous transform aligned to the current instance index"
    );
    assert!(
        !src.contains("xformPrev = inst.model"),
        "reusing the current model erases rigid object motion"
    );
}

/// #1486 / REN2-01 regression. Bone palettes are uploaded in ABSOLUTE
/// world space (`skin_vertices.comp` builds the skinned BLAS from the
/// same palette and the TLAS is absolute), but `viewProj` has been
/// camera-relative since the #markarth-precision cascade (36f66493).
/// The skinned vertex branch must therefore rebase the blended palette
/// matrix's translation by `renderOrigin` before projecting — without
/// it every skinned mesh rasterizes displaced by the full render
/// origin (≥4096 units, typically off-screen) whenever the camera
/// leaves the `[0,4096)³` origin box, and the unconditional
/// `fragWorldPos = worldPos + renderOrigin` double-adds the origin
/// for the skinned fragments that do remain visible.
///
/// Static source check (no `glslangValidator` dependency): both the
/// current- and previous-frame blended matrices must subtract
/// `renderOrigin` in the skinned branch.
#[test]
fn triangle_vert_skinned_branch_rebases_render_origin() {
    let src = include_str!("../../../shaders/triangle.vert");
    assert!(
        src.contains("xform[3].xyz -= renderOrigin.xyz"),
        "triangle.vert: the skinned branch must rebase the blended \
             bone-palette matrix translation by `renderOrigin` \
             (`xform[3].xyz -= renderOrigin.xyz`) so skinned geometry \
             projects in the same render-origin-relative space as the \
             rigid path (#1486 / REN2-01)."
    );
    assert!(
        src.contains("xformPrev[3].xyz -= renderOrigin.xyz"),
        "triangle.vert: the previous-frame blended matrix must get \
             the same `renderOrigin` rebase as `xform` — otherwise \
             skinned motion vectors are off by the full render origin \
             (#1486 / REN2-01)."
    );
}

/// REN-LOW L-9 / #2164 regression guard for the **#1496** varying
/// convention — the sibling of #1486's check above, which #1496 never got.
///
/// `triangle.vert` emits `fragWorldPosRel` render-origin-*relative*;
/// `triangle.frag` reconstructs the absolute `fragWorldPos` once at the
/// top of `main()`. The point of the split is that the four derivative
/// consumers keep differentiating the *relative* position, so `dFdx`/
/// `dFdy` form from small magnitudes and f32 quantization lands after
/// the derivative stage (pre-#1496 the absolute varying fed those
/// derivatives up to ~0.0156 u of ULP noise at `|world| ≥ 131k`).
///
/// Until this test, that convention was enforced only by shader
/// comments: `grep -rl fragWorldPosRel --include=*.rs` returned nothing
/// repo-wide, so renaming the varying — or quietly switching one
/// derivative consumer to the absolute local, which is the *easy*
/// mistake since both are in scope — compiled clean and passed every
/// renderer test while silently restoring the precision bug.
#[test]
fn triangle_shaders_keep_the_render_origin_relative_varying_convention() {
    let vert = include_str!("../../../shaders/triangle.vert");
    let frag = include_str!("../../../shaders/triangle.frag");

    assert!(
        vert.contains("fragWorldPosRel = worldPos.xyz"),
        "triangle.vert: the `location = 3` varying must be emitted \
         render-origin-RELATIVE (`fragWorldPosRel = worldPos.xyz`) — \
         emitting the absolute position re-introduces the #1496 \
         derivative-precision bug."
    );
    assert!(
        frag.contains("fragWorldPosRel + renderOrigin.xyz"),
        "triangle.frag: the absolute position must be reconstructed once \
         at the top of main() as `fragWorldPosRel + renderOrigin.xyz` \
         (#1496)."
    );

    // The four derivative consumers. Each must differentiate the
    // RELATIVE position, never the reconstructed absolute one.
    for (needle, what) in [
        (
            "cross(dFdx(fragWorldPosRel), dFdy(fragWorldPosRel))",
            "flat-shading normal",
        ),
        (
            "fragWorldPosRel,  // #1496 — derivative fallback stays origin-relative",
            "POM / parallaxDisplaceUV",
        ),
        (
            // #6345 — the base normal's TBN uses the gradient form with this
            // capture (taken before the terrain parallax march rewrote the
            // UV), so the relative-position derivative is read once, here.
            "vec3 splatPosdx = dFdx(fragWorldPosRel);",
            "derivative TBN (perturbNormalGrad via splatPosdx)",
        ),
        (
            "max(length(dFdx(fragWorldPosRel)), length(dFdy(fragWorldPosRel)))",
            "rtLOD footprint",
        ),
    ] {
        assert!(
            frag.contains(needle),
            "triangle.frag: the {what} consumer must take `fragWorldPosRel`, \
             not the reconstructed absolute `fragWorldPos` — differentiating \
             the absolute position is exactly the #1496 precision bug \
             (REN-LOW L-9 / #2164). Expected to find: `{needle}`"
        );
    }
}

/// #1488 / REN2-03 regression. Both caustic deposit writers trace in
/// ABSOLUTE world space (their landing points are lifted by
/// `+renderOrigin` / arrive absolute for the TLAS), but `viewProj` has
/// been camera-relative since the #markarth-precision cascade
/// (36f66493). Re-projecting the absolute landing point without
/// subtracting the origin displaces NDC by the full render origin —
/// the in-bounds guards then silently `continue`, dropping every
/// splat: glass caustics (#321) and water floor caustics (#1210
/// Phase E) vanished in all content outside the `[0,4096)³` origin
/// cell.
///
/// Static source check (no `glslangValidator` dependency): both
/// writers must rebase by `renderOrigin` inside the projection.
#[test]
fn caustic_writers_rebase_render_origin_before_reprojection() {
    let cases = [(
        "caustic_splat.comp",
        include_str!("../../../shaders/caustic_splat.comp"),
        "viewProj * vec4(P - renderOrigin.xyz, 1.0)",
    )];
    for (name, src, needle) in cases {
        assert!(
            src.contains(needle),
            "{name}: caustic deposit re-projection must subtract \
                 `renderOrigin` before multiplying by the camera-relative \
                 `viewProj` (expected `{needle}`); projecting the absolute \
                 landing point makes the NDC guard cull every splat at any \
                 non-zero render origin (#1488 / REN2-03)."
        );
    }
}

/// #2744 (REN-D10-01) regression. `cluster_cull.comp` differences a
/// near-plane corner against the camera position to get a view-ray
/// direction. That difference is a ~0.1-world-unit vector (the near
/// plane distance) — it must be formed from two RELATIVE (small-
/// magnitude) operands so f32 keeps full precision. Lifting either
/// operand to ABSOLUTE world space before the subtraction throws that
/// precision away: at exterior render-origin magnitudes (Markarth-scale,
/// `|world| ~ 176000`) adjacent cluster-tile boundaries collapse onto
/// the same f32, degenerating into zero-width frustum voxels that
/// silently drop point/spot lights from affected tiles.
///
/// Static source check (no `glslangValidator` dependency): the near
/// corners must stay unlifted (`ndcToWorldRel`, no `+ renderOrigin`) and
/// the ray direction must difference two RELATIVE quantities
/// (`nearCornersRel[i] - camRel`) — never `nearCorners[i] - camPos`,
/// which is what pre-fix code did once `ndcToWorld` lifted its result to
/// absolute before this subtraction ran.
#[test]
fn cluster_cull_differences_relative_positions_for_ray_direction() {
    let src = include_str!("../../../shaders/cluster_cull.comp");
    assert!(
        src.contains("vec3 ndcToWorldRel(vec2 ndcXY, float ndcZ, mat4 invViewProj) {"),
        "cluster_cull.comp: expected a RELATIVE-space unprojection helper \
             (`ndcToWorldRel`) — near-plane corners must not be lifted to \
             absolute before the ray-direction subtraction (#2744)."
    );
    // The relative helper's own body must NOT lift to absolute — i.e.
    // must not add `renderOrigin` before returning.
    let helper_start = src
        .find("vec3 ndcToWorldRel(")
        .expect("ndcToWorldRel definition must exist");
    let helper_body = &src[helper_start..helper_start + 400.min(src.len() - helper_start)];
    let helper_end = helper_body
        .find('}')
        .map(|i| i + 1)
        .unwrap_or(helper_body.len());
    let helper_body = &helper_body[..helper_end];
    assert!(
        !helper_body.contains("renderOrigin"),
        "cluster_cull.comp: `ndcToWorldRel` must return a RENDER-ORIGIN-\
             RELATIVE position — it must not reference `renderOrigin` at \
             all (#2744). Found in body: {helper_body:?}"
    );
    assert!(
        src.contains("vec3 camRel = camPos - renderOrigin.xyz;"),
        "cluster_cull.comp: expected an exact relative camera position \
             (`camRel = camPos - renderOrigin.xyz`) computed once before \
             the per-corner ray-direction loop (#2744)."
    );
    assert!(
        src.contains("normalize(nearCornersRel[i] - camRel)"),
        "cluster_cull.comp: the ray direction must difference two \
             RELATIVE quantities (`nearCornersRel[i] - camRel`) — \
             differencing already-absolute positions is the #2744 \
             precision bug."
    );
    assert!(
        !src.contains("nearCorners[i] - camPos"),
        "cluster_cull.comp: must not reintroduce the pre-#2744 \
             absolute-minus-absolute ray-direction difference."
    );
}

/// #2756 / REN-D10-05 regression. `ssao.comp`'s `cameraPos` UBO field is
/// fed `ssao_cam_rel = camera_pos - render_origin` from the host
/// (post_passes.rs) — camera-RELATIVE, in the same frame as `viewProj` /
/// `invViewProj` — even though the field used to be commented as absolute
/// "camera world position". The shader math was always correct (every use
/// is a same-frame difference), but the stale comment is exactly what a
/// future author reads before wiring in a new absolute-space consumer.
/// Static source check: the SSAOParams declaration must document the
/// field as camera-relative, and the host upload site must still compute
/// it that way.
#[test]
fn ssao_camera_pos_is_documented_as_render_origin_relative() {
    let shader_src = include_str!("../../../shaders/ssao.comp");
    assert!(
        shader_src.contains("CAMERA-RELATIVE camera position"),
        "ssao.comp: SSAOParams.cameraPos must be documented as camera-\
             relative (`ssao_cam_rel = camera_pos - render_origin`), not \
             absolute — see #2756 / REN-D10-05."
    );
    assert!(
        !shader_src.contains("xyz = camera world position"),
        "ssao.comp: the stale \"camera world position\" (absolute) wording \
             for SSAOParams.cameraPos must not come back."
    );

    let host_src = include_str!("../context/post_passes.rs");
    assert!(
        host_src.contains("let ssao_cam_rel = [")
            && host_src.contains("camera_pos[0] - render_origin.x"),
        "post_passes.rs: the SSAO dispatch must still feed a render-origin-\
             relative camera position, matching the shader's documented \
             contract."
    );
}

/// #1642 / #2756 (REN-D10-05) regression. `triangle.frag`'s soft-particle
/// depth-fade path reconstructs `sceneWorld`/`fragSceneWorld` via the
/// render-origin-RELATIVE `invViewProj`, but `cameraPos.xyz` (CameraUBO) is
/// ABSOLUTE — the two must not be differenced directly, or the result is
/// dominated by `|renderOrigin|` in large exterior worldspaces. Static
/// source check: the rebase (`camRel = cameraPos.xyz - renderOrigin.xyz`)
/// must exist and both `length()` gap terms must use `camRel`, never the
/// raw absolute `cameraPos`.
#[test]
fn triangle_frag_soft_particle_rebases_camera_before_depth_gap() {
    let src = include_str!("../../../shaders/triangle.frag");
    assert!(
        src.contains("vec3 camRel = cameraPos.xyz - renderOrigin.xyz;"),
        "triangle.frag: expected the soft-particle depth-fade path to \
             rebase the camera into render-origin-relative space \
             (`camRel = cameraPos.xyz - renderOrigin.xyz`) before \
             differencing against `sceneWorld`/`fragSceneWorld` — see \
             #1642 / #2756."
    );
    assert!(
        src.contains("length(sceneWorld - camRel)")
            && src.contains("length(fragSceneWorld - camRel)"),
        "triangle.frag: the soft-particle depth gap must difference the \
             RELATIVE `camRel`, not the absolute `cameraPos`, against \
             `sceneWorld`/`fragSceneWorld` — see #1642 / #2756."
    );
}

/// #2777 / REN-D2-01 regression. Both ReSTIR reuse depth-compatibility
/// gates compare a `packHalf2x16`-clamped history depth (65504.0 max —
/// the largest finite half-float) against the current frame's UNCLAMPED
/// f32 `worldDist`. Without clamping `worldDist` the same way on read,
/// the comparison provably fails for every pixel past ~65504 BU (both
/// this-frame and history depth exceed the clamp — reuse goes silently
/// inert exactly where distant exteriors need it). Static source check:
/// both `*DepthCompatible` comparisons must clamp `worldDist` before
/// differencing.
#[test]
fn restir_depth_compatibility_gates_clamp_world_dist_to_match_packed_history() {
    let src = include_str!("../../../shaders/triangle.frag");
    let cases = [
        (
            "temporalDepthCompatible",
            // The plane-distance form multiplies this difference by |N·V|
            // before comparing; the clamp is what this pin guards.
            "abs(rpHistoryDepth.y - min(worldDist, 65504.0))",
        ),
        (
            "spatialDepthCompatible",
            "abs(rnWorldDist - min(worldDist, 65504.0)) <= spatialDepthTolerance",
        ),
    ];
    for (name, needle) in cases {
        assert!(
            src.contains(needle),
            "triangle.frag: `{name}` must clamp `worldDist` to \
                 `min(worldDist, 65504.0)` before differencing against the \
                 packHalf2x16-clamped history depth (expected to find: \
                 `{needle}`) — see #2777 / REN-D2-01."
        );
    }
}

/// #1490 / REN2-05 regression. `screen_to_world_dir` must return the
/// direction from the CAMERA to the unprojected far-plane point, not
/// from the coordinate-space origin. `params.camera_pos` is uploaded in
/// the same render-origin-relative space as `inv_view_proj` (draw.rs
/// subtracts `render_origin` at the composite upload), so the subtraction
/// is exact. Pre-fix the missing term skewed sky/sun/cloud/haze
/// directions by up to ~1.35° (≈75% of the sun disc) and popped at
/// every 4096-unit origin snap.
#[test]
fn composite_screen_to_world_dir_subtracts_camera_pos() {
    let src = include_str!("../../../shaders/composite.frag");
    assert!(
        src.contains("normalize(world.xyz / w - params.camera_pos.xyz)"),
        "composite.frag: `screen_to_world_dir` must subtract \
             `params.camera_pos` from the unprojected far point before \
             normalizing — without it the returned direction is measured \
             from the coordinate-space origin and the sky dome swims / \
             the sun disc misaligns vs `sun_dir` (#1490 / REN2-05)."
    );
}

/// Regression for #575 / SH-1. The global `GlobalVertices` SSBO
/// is declared as `float vertexData[]` so every read implicitly
/// reinterprets the bytes as IEEE-754 float. Per the layout
/// table at the SSBO declaration in triangle.frag:
///
///   - safe float offsets: `position` (0..2), `color` (3..6),
///     `normal` (7..9), `uv` (10..11), `bone_weights` (16..19).
///   - **unsafe** offsets (require `floatBitsToUint` /
///     `unpackUnorm4x8` recovery): `bone_indices` (12..15),
///     `splat_weights_0/1` (20..21).
///
/// Pre-fix, a future RT shader author following the existing
/// `vertexData[base + N]` pattern could silently read u32 /
/// packed-u8 bit patterns as floats. This test resolves every index
/// of a raw-float vertex array to its lane and fails on a bone-index
/// (12..=15) or splat-weight (20 / 21) read that ISN'T the direct
/// argument of `floatBitsToUint(…)` / `floatBitsToInt(…)`.
///
/// #4845 — the lane is resolved, not matched: the shaders spell these
/// offsets `+ 12u` or `VERTEX_BONE_INDICES_OFFSET_FLOATS + 1u`, and the
/// old literal `+ 12]` needle matched neither, so the guard was vacuous.
/// `the_vertex_lane_scanner_recognises_the_shapes_it_exists_to_catch`
/// is its positive control.
///
/// #4018 (REN-2026-09-06-D2-03) — the source list is DISCOVERED, not
/// hardcoded. It used to be a literal array, and by the time this was filed
/// it covered three of the eight shaders that index a raw-float vertex SSBO:
/// `caustic_splat.comp` (its own private `GlobalVertices` at set 0 binding 9),
/// `volumetrics_inject.comp` (`boundaryVertexData`), and the three
/// ground-cover stages had all drifted outside it. Nothing failed when they
/// did, because the test had no completeness half — the same shape as #3829,
/// where a hardcoded shader list without one let `volumetrics_inject.comp`
/// sit outside a GPU-layout contract for 13 days and cost a CRITICAL.
///
/// The walk is two passes so a new *buffer name* is picked up as well as a new
/// reader: pass 1 collects every `float <name>[];` array declaration whose
/// name contains `ertex` (`vertexData`, `boundaryVertexData`, and whatever a
/// future skinned or instanced variant is called), pass 2 puts every file that
/// indexes one of those names under the guard.
#[test]
fn rt_hit_shaders_have_no_unsafe_vertex_data_reads() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut files = Vec::new();
    collect_shader_files(&root, &mut files);
    files.sort();

    let loaded: Vec<(String, String)> = files
        .iter()
        .map(|path| {
            let name = path
                .strip_prefix(&root)
                .expect("under shaders root")
                .to_string_lossy()
                .replace('\\', "/");
            (
                name,
                std::fs::read_to_string(path).expect("shader readable"),
            )
        })
        .collect();

    // Pass 1 — the raw-float vertex array names actually declared anywhere.
    let mut array_names: Vec<String> = Vec::new();
    for (_, src) in &loaded {
        for raw in src.lines() {
            let code = match raw.find("//") {
                Some(i) => &raw[..i],
                None => raw,
            };
            let Some(rest) = code.trim_start().strip_prefix("float ") else {
                continue;
            };
            let Some(name) = rest.split_once("[]").map(|(n, _)| n.trim()) else {
                continue;
            };
            if name.is_empty() || !name.contains("ertex") {
                continue;
            }
            if !array_names.iter().any(|n| n == name) {
                array_names.push(name.to_owned());
            }
        }
    }
    assert!(
        array_names.len() >= 2,
        "the vertex-SSBO name scan found only {array_names:?} — the extraction \
         broke, not the shaders. At minimum `vertexData` (the global bindless \
         buffer) and `boundaryVertexData` (volumetrics) are declared."
    );

    // Pass 2 — every file that indexes one of them is under the guard.
    let sources: Vec<(&str, &str)> = loaded
        .iter()
        .filter(|(_, src)| {
            array_names
                .iter()
                .any(|name| src.contains(&format!("{name}[")))
        })
        .map(|(name, src)| (name.as_str(), src.as_str()))
        .collect();
    // The floor that separates "the walk found nothing" from "nothing is
    // wrong". Deliberately NOT including `triangle.frag`: it was in the old
    // hardcoded list, but it reaches vertex data through `ray_hit.glsl`'s
    // helpers and indexes no array itself — the walk is self-correcting there,
    // since a direct read added to it later selects it automatically.
    for required in [
        "include/ray_hit.glsl",
        "include/terrain_sample.glsl",
        "caustic_splat.comp",
        // The boundary-triangle read (`rigidBoundaryNormal`) moved out of the
        // inject shader with the shared combustion transport (#6533).
        "include/combustion_transport.glsl",
    ] {
        assert!(
            sources.iter().any(|(name, _)| *name == required),
            "{required} indexes a raw-float vertex SSBO but the discovery walk \
             did not select it — the walk broke, not the shader. Selected: {:?}",
            sources.iter().map(|(n, _)| *n).collect::<Vec<_>>()
        );
    }

    // #4845 — resolve every index to its vertex lane instead of matching a
    // literal `+ 12]`: the shaders spell these lanes `+ 12u]` or through the
    // `VERTEX_*_OFFSET_FLOATS` constants, neither of which the old needle
    // could match. The recovery wrapper is checked on the text immediately
    // before the read, so a call split across lines is recognised too.
    let names: Vec<&str> = array_names.iter().map(String::as_str).collect();
    for (source_name, src) in sources {
        if let Some((lineno, lane, read)) = unsafe_vertex_lane_reads(src, &names).first() {
            panic!(
                "{source_name}:{lineno}: unsafe raw-float read of vertex lane {lane} \
                 ({}) — not an IEEE-754 float. Wrap it in `floatBitsToUint(...)` \
                 (and `unpackUnorm4x8(...)` for splat lanes) to recover the bit \
                 pattern. See #575 / SH-1.\nRead: {read}",
                if (12..=15).contains(lane) {
                    "u32 bone index"
                } else {
                    "packed 4× u8 unorm splat weight"
                },
            );
        }
    }
}

/// The per-vertex float lanes that do NOT hold an IEEE-754 float (#575):
/// bone indices (u32) and the two packed-u8 splat-weight words.
fn is_bit_pattern_vertex_lane(lane: u32) -> bool {
    use crate::shader_constants::{
        VERTEX_BONE_INDICES_OFFSET_FLOATS, VERTEX_SPLAT0_OFFSET_FLOATS,
        VERTEX_SPLAT1_OFFSET_FLOATS,
    };
    (VERTEX_BONE_INDICES_OFFSET_FLOATS..VERTEX_BONE_INDICES_OFFSET_FLOATS + 4).contains(&lane)
        || lane == VERTEX_SPLAT0_OFFSET_FLOATS
        || lane == VERTEX_SPLAT1_OFFSET_FLOATS
}

/// The constant lane offset of a vertex-array index expression: the sum of
/// its top-level `+` terms that are integer literals (with or without the
/// `u` suffix) or `VERTEX_*_OFFSET_FLOATS` constants. Runtime terms (`base`,
/// `b00`, …) are the vertex start and contribute nothing. `None` when no
/// term is constant, or when a constant term hides inside another operator
/// the scanner does not model.
fn vertex_index_lane(index: &str) -> Option<u32> {
    use crate::shader_constants::{
        VERTEX_BONE_INDICES_OFFSET_FLOATS, VERTEX_BONE_WEIGHTS_OFFSET_FLOATS,
        VERTEX_COLOR_OFFSET_FLOATS, VERTEX_NORMAL_OFFSET_FLOATS, VERTEX_SPLAT0_OFFSET_FLOATS,
        VERTEX_SPLAT1_OFFSET_FLOATS, VERTEX_TANGENT_OFFSET_FLOATS, VERTEX_UV_OFFSET_FLOATS,
    };
    let mut lane = None;
    for term in index.split('+').map(str::trim) {
        let value = match term {
            "VERTEX_COLOR_OFFSET_FLOATS" => Some(VERTEX_COLOR_OFFSET_FLOATS),
            "VERTEX_NORMAL_OFFSET_FLOATS" => Some(VERTEX_NORMAL_OFFSET_FLOATS),
            "VERTEX_UV_OFFSET_FLOATS" => Some(VERTEX_UV_OFFSET_FLOATS),
            "VERTEX_BONE_INDICES_OFFSET_FLOATS" => Some(VERTEX_BONE_INDICES_OFFSET_FLOATS),
            "VERTEX_BONE_WEIGHTS_OFFSET_FLOATS" => Some(VERTEX_BONE_WEIGHTS_OFFSET_FLOATS),
            "VERTEX_SPLAT0_OFFSET_FLOATS" => Some(VERTEX_SPLAT0_OFFSET_FLOATS),
            "VERTEX_SPLAT1_OFFSET_FLOATS" => Some(VERTEX_SPLAT1_OFFSET_FLOATS),
            "VERTEX_TANGENT_OFFSET_FLOATS" => Some(VERTEX_TANGENT_OFFSET_FLOATS),
            _ => term.trim_end_matches(['u', 'U']).parse::<u32>().ok(),
        };
        if let Some(value) = value {
            lane = Some(lane.unwrap_or(0) + value);
        }
    }
    lane
}

/// Every read of a raw-float vertex array (`names`) whose index resolves to a
/// bit-pattern lane and that is not the direct argument of a
/// `floatBitsToUint(` / `floatBitsToInt(` recovery call. Returns
/// `(1-based line, lane, read text)`. Comments are blanked first (keeping
/// line breaks), and the wrapper test looks back across whitespace and
/// newlines, so a multi-line wrapper is honoured.
fn unsafe_vertex_lane_reads(src: &str, names: &[&str]) -> Vec<(usize, u32, String)> {
    let code: String = src
        .lines()
        .map(|line| line.find("//").map_or(line, |i| &line[..i]))
        .collect::<Vec<_>>()
        .join("\n");
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut found = Vec::new();
    for name in names {
        let needle = format!("{name}[");
        let mut from = 0;
        while let Some(rel) = code[from..].find(&needle) {
            let at = from + rel;
            from = at + needle.len();
            if code[..at].chars().next_back().is_some_and(is_ident) {
                continue; // a longer identifier that merely ends in `name`
            }
            let open = at + needle.len();
            let mut depth = 1usize;
            let Some(close) = code[open..].char_indices().find_map(|(i, c)| {
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(open + i)
            }) else {
                continue;
            };
            let Some(lane) = vertex_index_lane(&code[open..close]) else {
                continue;
            };
            if !is_bit_pattern_vertex_lane(lane) {
                continue;
            }
            // #7152 — an assignment target is a write: the bit pattern has to
            // go in through `uintBitsToFloat(...)` / `intBitsToFloat(...)`, or
            // a raw float lands where readers recover integer bits.
            let after = code[close + 1..].trim_start();
            if after.starts_with('=') && !after.starts_with("==") {
                let rhs = after[1..].trim_start();
                if rhs.starts_with("uintBitsToFloat(") || rhs.starts_with("intBitsToFloat(") {
                    continue;
                }
                let line = code[..at].matches('\n').count() + 1;
                found.push((line, lane, format!("{} = <raw float write>", &code[at..=close])));
                continue;
            }
            let before = code[..at].trim_end();
            if before.ends_with("floatBitsToUint(") || before.ends_with("floatBitsToInt(") {
                continue;
            }
            let line = code[..at].matches('\n').count() + 1;
            found.push((line, lane, code[at..=close].to_owned()));
        }
    }
    found.sort();
    found
}

/// #4845 — the completeness half of the scan above: the spellings the shaders
/// actually use (`u`-suffixed literals, the `VERTEX_*_OFFSET_FLOATS`
/// constants, a recovery call split across lines) must be recognised. The
/// old literal `+ 12]` needle matched none of them.
#[test]
fn the_vertex_lane_scanner_recognises_the_shapes_it_exists_to_catch() {
    let names = ["vertexData", "inputVertexData"];
    for caught in [
        "float raw = vertexData[base + 12u];",
        "float raw = vertexData[base + 12];",
        "float raw = vertexData[base+15U];",
        "float s = vertexData[b00 + VERTEX_SPLAT0_OFFSET_FLOATS];",
        "float s = vertexData[b00 + VERTEX_SPLAT1_OFFSET_FLOATS];",
        "float i = vertexData[base + VERTEX_BONE_INDICES_OFFSET_FLOATS + 3u];",
        // Weights end at 19; one past is the first splat word.
        "float s = vertexData[base + VERTEX_BONE_WEIGHTS_OFFSET_FLOATS + 4u];",
        "float i = inputVertexData[src_base + 13u];",
        // A recovery call elsewhere on the line does not wrap THIS read.
        "uint a = floatBitsToUint(vertexData[base]) + uint(vertexData[base + 14u]);",
        // #7152 — a raw float written into a bit-pattern lane.
        "vertexData[o + VERTEX_BONE_INDICES_OFFSET_FLOATS + i] = 0.0;",
        "vertexData[o + VERTEX_SPLAT0_OFFSET_FLOATS] = packed;",
    ] {
        assert_eq!(
            unsafe_vertex_lane_reads(caught, &names).len(),
            1,
            "scanner missed an unsafe vertex-lane read: {caught}"
        );
    }

    for ignored in [
        "float w = vertexData[base + VERTEX_BONE_WEIGHTS_OFFSET_FLOATS + 3u];",
        "float n = vertexData[b00 + VERTEX_NORMAL_OFFSET_FLOATS + 2u];",
        "vec2 uv = vec2(vertexData[base + 10u], vertexData[base + 11u]);",
        "uint i = floatBitsToUint(vertexData[base + VERTEX_BONE_INDICES_OFFSET_FLOATS]);",
        "vec4 s = unpackUnorm4x8(floatBitsToUint(vertexData[b00 + 20u]));",
        "uint i = floatBitsToUint(\n        vertexData[base + 12u]);",
        "//   `uvec4 idx = uvec4(floatBitsToUint(vertexData[base + 12]), …);`",
        "// float raw = vertexData[base + 12u];",
        // A different array whose name merely ends in `vertexData`.
        "float t = mirrorvertexData[base + 12u];",
        // #7152 — writes that store the bit pattern, and a comparison.
        "vertexData[o + VERTEX_BONE_INDICES_OFFSET_FLOATS + i] = uintBitsToFloat(0u);",
        "vertexData[o + VERTEX_SPLAT1_OFFSET_FLOATS] = uintBitsToFloat(packUnorm4x8(s));",
        "vertexData[o + 13u] = intBitsToFloat(-1);",
        "bool same = floatBitsToUint(vertexData[o + 12u]) == 0u;",
    ] {
        assert!(
            unsafe_vertex_lane_reads(ignored, &names).is_empty(),
            "scanner false-positived on: {ignored}"
        );
    }
}

// ── GpuMaterial GLSL ↔ Rust field-order cross-check (#1657 / SF-D8-01) ──

/// #3983 (REN-2026-09-06-D17-01) — the specular-AA filter takes screen-space
/// derivatives, so it must be evaluated in the widest control flow its inputs
/// allow, never inside the per-light loop.
///
/// `shadowableLightRadiance` used to call `specularAaRoughness(N, roughness)`
/// itself, and all five of its call sites in `triangle.frag` sit behind
/// per-invocation-divergent predicates: the cluster loop's
/// `contribution < 0.001` continue, the ReSTIR temporal and spatial reuse
/// gates, the selected-light block, and the legacy-WRS ray-query test.
/// GLSL/SPIR-V leave `dFdx`/`dFdy` undefined there — the class #3622 fixed in
/// `parallaxDisplaceUV`. Both inputs are branch-invariant, so the call was
/// also pure waste: a 16-light cluster ran the derivative chain sixteen times
/// for sixteen identical values, forcing the quad into lockstep at each one.
///
/// Two legs, because either alone rots: the filter must be gone from the
/// per-light function, AND `triangle.frag` must actually compute it at
/// function scope. A hoist that left the call behind would pass the first.
#[test]
fn the_specular_aa_filter_is_evaluated_outside_the_per_light_loop() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let frag = include_str!("../../../shaders/triangle.frag");

    let body = glsl_fn_body(lighting, "vec3 shadowableLightRadiance(");
    // Composed at runtime so this test's own source cannot satisfy the scan.
    let filter = format!("specularAa{}", "Roughness(");
    assert!(
        !body.contains(filter.as_str()),
        "shadowableLightRadiance evaluates the specular-AA filter itself, so \
         its dFdx/dFdy run inside per-invocation-divergent control flow at \
         every call site — hoist it to uniform flow in triangle.frag and pass \
         the result in (#3983)"
    );
    // The signature, not the body: `glsl_fn_body` starts after the brace.
    assert!(
        lighting.contains("float roughness, float aaRoughness,"),
        "shadowableLightRadiance must take the filtered roughness as a \
         parameter alongside the raw one — disneyDiffuseSplit deliberately \
         uses the unfiltered value, so they cannot be collapsed (#3983)"
    );

    // The hoisted call must sit at function scope in main (4-space indent),
    // not nested inside a branch that would reintroduce the divergence.
    let hoisted = frag
        .lines()
        .find(|l| l.contains(filter.as_str()) && !l.trim_start().starts_with("//"))
        .expect("triangle.frag must compute the specular-AA roughness (#3983)");
    let indent = hoisted.len() - hoisted.trim_start().len();
    assert!(
        indent <= 8,
        "the hoisted specularAaRoughness call is indented {indent} spaces, so \
         it sits inside nested control flow — the whole point of #3983 is that \
         it runs where every lane of the quad reaches it"
    );
}

/// #7261 — helper invocations trace no main-pass rays, and nothing that could
/// see the difference follows the ray branches.
///
/// A helper lane's outputs, stores and atomics are discarded; its values reach
/// a real lane only through a quad derivative (`dFdx`/`dFdy`/`fwidth`, an
/// implicit-LOD `texture()`) or a subgroup op. So skipping its rays is free
/// exactly while every such read sits above the first ray: in `triangle.frag`
/// that is the `aaRoughness` hoist (#3983), in `water.frag` the normal-map
/// fetches. On small triangles the skipped rays were 35–43 % of the TSD patch
/// premium (`docs/engine/terrain-displacement.md` §8.3).
///
/// Legs: the gate exists and lands above the hoist; after the hoist, `main`
/// calls no derivative op and no include function whose body takes one, and
/// every implicit-LOD fetch reads a coordinate no ray produced; `water.frag`
/// funnels every RT gate through `waterRaysEnabled()` and takes no derivative
/// after its first trace.
#[test]
fn helper_lanes_trace_no_main_rays_and_no_derivative_follows() {
    use crate::source_scan::strip_glsl_comments;
    // Composed at runtime so this test's own source cannot satisfy a scan.
    let derivative_ops = [
        format!("dF{}", "dx"),
        format!("dF{}", "dy"),
        format!("fwi{}", "dth"),
        format!("sub{}", "group"),
        format!("interpolate{}", "At"),
    ];

    // Include functions whose bodies take a derivative: calling one after the
    // hoist is the same breach as writing the op inline.
    let include_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders/include");
    let mut derivative_fns: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&include_dir).expect("shaders/include must exist") {
        let path = entry.expect("readable include entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("glsl") {
            continue;
        }
        let code = strip_glsl_comments(&std::fs::read_to_string(&path).expect("readable include"));
        let mut current_fn: Option<String> = None;
        for line in code.lines() {
            let top_level = !line.starts_with(char::is_whitespace) && !line.starts_with('}');
            if top_level && line.contains('(') && !line.starts_with('#') {
                let head = &line[..line.find('(').unwrap()];
                current_fn = head.split_whitespace().last().map(str::to_owned);
            }
            if let Some(name) = &current_fn
                && derivative_ops.iter().any(|op| line.contains(op.as_str()))
                && !derivative_fns.contains(name)
            {
                derivative_fns.push(name.clone());
            }
        }
    }
    let aa = format!("specularAa{}", "Roughness");
    assert!(
        derivative_fns.contains(&aa),
        "the include scan must find {aa} (it takes dFdx(N)) — if it does not, the \
         function finder is broken and the call leg below is vacuous: {derivative_fns:?}"
    );

    let frag = strip_glsl_comments(include_str!("../../../shaders/triangle.frag"));
    let main = glsl_fn_body(&frag, "void shade_fragment(");
    let hoist = main
        .find("float aaRoughness =")
        .expect("triangle.frag must still hoist aaRoughness (#3983)");
    let after_hoist = &main[hoist + main[hoist..].find(';').unwrap() + 1..];

    for gate in [
        "bool helperLane = gl_HelperInvocation;",
        "directShadowRayEnabled = directShadowRayEnabled && !helperLane;",
        "giRayEnabled = giRayEnabled && !helperLane;",
    ] {
        let at = main
            .find(gate)
            .unwrap_or_else(|| panic!("triangle.frag lost the helper-lane gate `{gate}` (#7261)"));
        assert!(at < hoist, "`{gate}` must sit above the aaRoughness hoist (#7261)");
    }
    assert!(
        after_hoist.contains("reflectionGlassRayEnabled && !helperLane && rtLOD < RT_LOD_REFLECT"),
        "the RT reflection ray below the hoist must skip helper lanes too (#7261)"
    );
    assert!(
        after_hoist.contains("probeShare > 0.0 && reflectionGlassRayEnabled && !helperLane"),
        "RLT-IBL-004's sky-lobe occlusion ray below the hoist must skip helper lanes too (#7261)"
    );

    for op in &derivative_ops {
        assert!(
            !after_hoist.contains(op.as_str()),
            "triangle.frag main uses `{op}` after the aaRoughness hoist: helper lanes \
             trace no rays there (#7261), so a quad derivative or subgroup op would \
             read a ray-less neighbour — move it above the hoist or drop the skip"
        );
    }
    for f in &derivative_fns {
        assert!(
            !after_hoist.contains(format!("{f}(").as_str()),
            "triangle.frag main calls `{f}` (it takes a derivative) after the \
             aaRoughness hoist, where helper lanes trace no rays (#7261)"
        );
    }

    // Implicit-LOD fetches derive their LOD from the quad, so their coordinate
    // must not depend on a ray. `sampleUV` is the interpolated (parallaxed)
    // UV and `aoUV` is `gl_FragCoord.xy / screen.xy`; a new coordinate needs a
    // reviewer to confirm no ray produced it, then a row here.
    let fetch = format!("{}(", "texture");
    let mut rest = after_hoist;
    while let Some(at) = rest.find(fetch.as_str()) {
        let preceded_by_ident = rest[..at]
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let args_start = at + fetch.len();
        let args = &rest[args_start..];
        let mut depth = 1usize;
        let mut end = 0;
        for (i, c) in args.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !preceded_by_ident {
            let call = &args[..end];
            let coord = call.rsplit(',').next().unwrap().trim();
            assert!(
                ["sampleUV", "aoUV"].contains(&coord),
                "implicit-LOD texture() after the aaRoughness hoist reads `{coord}`: \
                 helper lanes trace no rays there (#7261), so confirm no ray \
                 produced it and allow it here, or use textureLod"
            );
        }
        rest = &args[end..];
    }

    let water = strip_glsl_comments(include_str!("../../../shaders/water.frag"));
    assert_eq!(
        water.matches("sceneFlags.x").count(),
        1,
        "every RT gate in water.frag must go through waterRaysEnabled(), which \
         also skips helper lanes (#7261)"
    );
    assert!(
        water.contains("return sceneFlags.x >= 0.5 && !gl_HelperInvocation;"),
        "waterRaysEnabled() must skip helper invocations (#7261)"
    );
    let water_main = glsl_fn_body(&water, "void main(");
    let first_trace = water_main
        .find("traceWaterRay(")
        .expect("water.frag main must still trace its reflection");
    for op in &derivative_ops {
        assert!(
            !water.contains(op.as_str()),
            "water.frag uses `{op}`, but its helper lanes trace no rays (#7261)"
        );
    }
    for f in &derivative_fns {
        assert!(
            !water.contains(format!("{f}(").as_str()),
            "water.frag calls `{f}` (it takes a derivative), but its helper lanes \
             trace no rays (#7261)"
        );
    }
    assert!(
        !water_main[first_trace..].contains(fetch.as_str()),
        "water.frag main takes an implicit-LOD texture() after its first ray, \
         where helper lanes trace nothing (#7261)"
    );
}

/// #3982 (REN-2026-09-06-D16-01) — the three name-diverging GLSL↔Rust mirrors
/// that had no lockstep coverage at all.
///
/// `shader_sources_declaring` finds mirrors by literal declaration string
/// (`"struct GpuInstance"`, …), so a GLSL struct that mirrors a Rust struct
/// under a *different* name is invisible to it. #3829 was that failure:
/// `GpuBoundaryInstance` ran 13 days at a 128 B stride against a 160 B
/// `GpuInstance`, green suite throughout, because it wore its own name. Its
/// fix guarded that one struct. `fa5c4191`'s commit message even records
/// seeing `FogClusterEntry` and `CombustionLightMoment` as the same shape —
/// verified in sync once, then not guarded — and `ClusterEntry`, which had
/// three GLSL copies, was not part of even that check.
///
/// `CombustionLightMoment` needs the field-ORDER leg, not just a stride: the
/// shader writes by name (`atomicAdd(combustionLightMoments[b].weighted_x, …)`)
/// while `decode_combustion_light_moment` decodes positionally by word index,
/// so a GLSL-side reorder compiles clean, stays 32 B, and silently swaps a
/// luma-weighted centroid for a radiant channel.
#[test]
fn name_diverging_glsl_rust_mirrors_stay_in_lockstep() {
    let volumetrics_comp = crate::source_scan::volumetrics_inject_glsl();
    // #5094 — GpuFogClusterEntry moved to volumetrics/fog_clusters.rs; the
    // driver file is still scanned for the rest of its mirrors.
    let volumetrics_rs = format!(
        "{}\n{}\n{}",
        include_str!("../volumetrics.rs"),
        include_str!("../volumetrics/fog_clusters.rs"),
        include_str!("../volumetrics/combustion.rs")
    );
    let compute_rs = include_str!("../compute.rs");
    let groundcover_scene = include_str!("../../../shaders/include/groundcover_scene.glsl");
    let groundcover_rs = include_str!("../groundcover.rs");
    let groundcover_models_comp = include_str!("../../../shaders/groundcover_models.comp");
    let groundcover_scatter_comp = include_str!("../../../shaders/groundcover_scatter.comp");
    let groundcover_blade_vert = include_str!("../../../shaders/groundcover_blade.vert");
    let groundcover_blade_frag = include_str!("../../../shaders/groundcover_blade.frag");
    let groundcover_models_rs = include_str!("../groundcover_models.rs");
    let groundcover_bench_rs = include_str!("../groundcover_bench.rs");
    let groundcover_bench_glsl = include_str!("../../../shaders/include/groundcover_bench.glsl");
    let groundcover_bench_bake = include_str!("../../../shaders/groundcover_bench_bake.comp");
    // #6270 — the remaining push-constant blocks.
    let shadow_filter_comp = include_str!("../../../shaders/shadow_filter.comp");
    let shadow_filter_rs = include_str!("../shadow_filter.rs");
    let svgf_atrous_comp = include_str!("../../../shaders/svgf_atrous.comp");
    let svgf_rs = include_str!("../svgf.rs");
    let presentation_frag = include_str!("../../../shaders/presentation.frag");
    let presentation_rs = include_str!("../presentation.rs");
    let skin_vertices_comp = include_str!("../../../shaders/skin_vertices.comp");
    let skin_palette_comp = include_str!("../../../shaders/skin_palette.comp");
    let skin_compute_rs = include_str!("../skin_compute.rs");
    let terrain_patch_comp = include_str!("../../../shaders/terrain_patch.comp");
    let terrain_patch_rs = include_str!("../terrain_patch.rs");

    const NO_ALIASES: &[NameAlias] = &[];
    for (label, glsl_src, glsl_decl, rust_src, rust_decl, aliases) in [
        (
            "ClusterEntry",
            CLUSTER_ENTRY_GLSL,
            "struct ClusterEntry",
            compute_rs,
            "struct ClusterEntry",
            NO_ALIASES,
        ),
        (
            "FogClusterEntry",
            volumetrics_comp,
            "struct FogClusterEntry",
            &volumetrics_rs,
            "struct GpuFogClusterEntry",
            NO_ALIASES,
        ),
        (
            "CombustionLightMoment",
            volumetrics_comp,
            "struct CombustionLightMoment",
            &volumetrics_rs,
            "struct GpuCombustionLightMoment",
            NO_ALIASES,
        ),
        // #4335 — no host writer, but the host sizes the blade buffer from the
        // Rust side's `size_of`, so the two must describe the same record.
        (
            "GroundCoverBlade",
            groundcover_scene,
            "struct GroundCoverBlade",
            groundcover_rs,
            "struct GpuGroundCoverBlade",
            NO_ALIASES,
        ),
        // #4849 — neither side pads (five vec4, no `pad*`), so the
        // field-for-field comparator applies as it does to the blade record.
        (
            "GroundCoverSpecies",
            groundcover_scene,
            "struct GroundCoverSpecies",
            groundcover_rs,
            "struct GpuGroundCoverSpecies",
            NO_ALIASES,
        ),
        // #4413 — the model tier's per-frame uploads, padded field for field
        // on both sides so this comparator can guard them.
        (
            "GcModelRecord",
            groundcover_models_comp,
            "struct GcModelRecord",
            groundcover_models_rs,
            "struct GpuGroundCoverModelRecord",
            NO_ALIASES,
        ),
        (
            "GcModelShape",
            groundcover_models_comp,
            "struct GcModelShape",
            groundcover_models_rs,
            "struct GpuGroundCoverModelShape",
            NO_ALIASES,
        ),
        // #4849 — never touched by the host, which only sizes the placement
        // slab from the mirror's `size_of`.
        (
            "GcModelPoint",
            groundcover_models_comp,
            "struct GcModelPoint",
            groundcover_models_rs,
            "struct GpuGroundCoverModelPoint",
            NO_ALIASES,
        ),
        // #4849 — the ground-cover cell / chunk records the blade scatter reads.
        // Both Rust sides spell their pads out field for field, as GLSL does.
        (
            "GroundCoverCell",
            groundcover_scene,
            "struct GroundCoverCell",
            groundcover_rs,
            "struct GpuGroundCoverCell",
            NO_ALIASES,
        ),
        // Rust calls the flag `active`; the GLSL name says what an inactive slot
        // means to the scatter. Host code reads `chunk.active` directly.
        (
            "GroundCoverChunk",
            groundcover_scene,
            "struct GroundCoverChunk",
            groundcover_rs,
            "struct GpuGroundCoverChunk",
            &[("active", "slotActive")],
        ),
        // #7152 — the terrain patch push block.
        (
            "TerrainPatchPush",
            terrain_patch_comp,
            "uniform TerrainPatchPush",
            terrain_patch_rs,
            "struct TerrainPatchPush",
            NO_ALIASES,
        ),
        // The #4052 bench's records.
        (
            "BenchCell",
            BENCH_CELL_GLSL,
            "struct BenchCell",
            groundcover_bench_rs,
            "struct GpuBenchCell",
            NO_ALIASES,
        ),
        (
            "BenchChunk",
            groundcover_bench_glsl,
            "struct BenchChunk",
            groundcover_bench_rs,
            "struct GpuBenchChunk",
            NO_ALIASES,
        ),
        // #6033 — the ground-cover push blocks. Their descriptor sets are
        // reflection-validated, the push ranges only size-pinned, so a reorder
        // or a uint<->float swap would have pushed into the wrong lane with a
        // green suite. The Rust names keep the lane's older meaning where the
        // GLSL name records what its `w` became.
        (
            "GcScatterPush",
            groundcover_scatter_comp,
            "uniform GcScatterPush",
            groundcover_rs,
            "struct ScatterPush",
            &[("render_origin", "renderOriginEnable")],
        ),
        (
            "GcBladeFragPush",
            groundcover_blade_frag,
            "uniform GcBladeFragPush",
            groundcover_rs,
            "struct BladeFragPush",
            NO_ALIASES,
        ),
        (
            "GcBladePush",
            groundcover_blade_vert,
            "uniform GcBladePush",
            groundcover_rs,
            "struct BladePush",
            &[("gust_and_timing", "gustAndCounts")],
        ),
        (
            "GcModelPush",
            groundcover_models_comp,
            "uniform GcModelPush",
            groundcover_models_rs,
            "struct ModelPush",
            NO_ALIASES,
        ),
        (
            "BenchPush",
            groundcover_bench_glsl,
            "uniform BenchPush",
            groundcover_bench_rs,
            "struct BenchPush",
            NO_ALIASES,
        ),
        (
            "BakePush",
            groundcover_bench_bake,
            "uniform BakePush",
            groundcover_bench_rs,
            "struct BakePush",
            NO_ALIASES,
        ),
        // #6270 — every other push block with a Rust struct behind it: the
        // shadow filter, the à-trous denoiser, presentation and both skinning
        // dispatches. `WaterDrawPush` is a bare 4-byte selector the host pads
        // to 16 B, so it is pinned by reflection instead
        // (`water_push_constant_blocks_stay_inside_the_declared_16_byte_range`).
        (
            "Push (shadow_filter.comp)",
            shadow_filter_comp,
            "uniform Push",
            shadow_filter_rs,
            "struct Push",
            NO_ALIASES,
        ),
        (
            "Push (svgf_atrous.comp)",
            svgf_atrous_comp,
            "uniform Push",
            svgf_rs,
            "struct AtrousPush",
            NO_ALIASES,
        ),
        (
            "FarSunProjection",
            include_str!("../../../shaders/far_sun_shadow.comp"),
            "uniform FarSunProjection",
            include_str!("../composite.rs"),
            "struct FarSunProjection",
            NO_ALIASES,
        ),
        (
            "PresentationParams",
            presentation_frag,
            "uniform PresentationParams",
            presentation_rs,
            "struct PresentationPushConstants",
            NO_ALIASES,
        ),
        (
            "PushConstants (skin_vertices.comp)",
            skin_vertices_comp,
            "uniform PushConstants",
            skin_compute_rs,
            "struct SkinPushConstants",
            NO_ALIASES,
        ),
        (
            "PushConstants (skin_palette.comp)",
            skin_palette_comp,
            "uniform PushConstants",
            skin_compute_rs,
            "struct SkinPalettePushConstants",
            NO_ALIASES,
        ),
    ] {
        assert_glsl_matches_rust(
            label,
            &parse_glsl_struct_fields_typed(glsl_src, glsl_decl),
            &parse_rust_struct_fields_typed(rust_src, rust_decl),
            aliases,
            "The GLSL struct and its Rust mirror must declare the same fields in the same order \
             with the same types — a size check cannot see a reorder or a uint<->float \
             reinterpretation (#3982).",
        );
    }

    // The stride leg, against the sizes the Rust side asserts for itself.
    assert_eq!(
        std430_struct_size(&parse_glsl_struct_fields_typed(
            volumetrics_comp,
            "struct CombustionLightMoment"
        )),
        44,
        "CombustionLightMoment must match the 11-word host ABI including the three diagonal second moments"
    );
    assert_eq!(
        std430_struct_size(&parse_glsl_struct_fields_typed(
            volumetrics_comp,
            "struct FogClusterEntry"
        )),
        16,
        "FogClusterEntry's std430 stride left 16 B — wrong density/portal \
         counts can make stale clusters live under the #3834 partial-upload \
         contract (#3982)"
    );
    assert_eq!(
        std430_struct_size(&parse_glsl_struct_fields_typed(
            groundcover_scene,
            "struct GroundCoverBlade"
        )),
        std::mem::size_of::<crate::vulkan::groundcover::GpuGroundCoverBlade>(),
        "GroundCoverBlade's std430 stride no longer matches the Rust mirror the \
         blade buffer is sized from — the scatter would write past the SSBO's \
         end (#4335)"
    );
    assert_eq!(
        std430_struct_size(&parse_glsl_struct_fields_typed(
            groundcover_scene,
            "struct GroundCoverSpecies"
        )),
        std::mem::size_of::<crate::vulkan::groundcover::GpuGroundCoverSpecies>(),
        "GroundCoverSpecies's std430 stride no longer matches the Rust mirror the \
         palette buffer is uploaded from — every species past the first would be \
         read misaligned (#4849)"
    );

    // #4849 — `GcDrawIndexed` is the one ground-cover record with no mirror of
    // its own: it is `VkDrawIndexedIndirectCommand`, an ash type. The host sizes
    // the indirect-draw buffer and strides the draw call by that type's
    // `size_of`, so this is the shader's leg — growing `GcDrawIndexed` would
    // have written past the buffer with a green suite.
    assert_eq!(
        std430_struct_size(&parse_glsl_struct_fields_typed(
            groundcover_models_comp,
            "struct GcDrawIndexed"
        )),
        std::mem::size_of::<ash::vk::DrawIndexedIndirectCommand>(),
        "GcDrawIndexed's std430 stride left `VkDrawIndexedIndirectCommand`'s size — the \
         model tier's indirect-draw buffer and its draw calls are both sized from it \
         (#4849)"
    );
    // #4956 — `GcDrawIndirect` is the blade tier's `GcDrawIndexed`: the scatter
    // writes it, and the host sizes the indirect buffer and strides
    // `cmd_draw_indirect` by `GC_DRAW_INDIRECT_STRIDE`
    // (`size_of::<vk::DrawIndirectCommand>()`). A lane added to the GLSL struct
    // would desynchronise every chunk after the first.
    assert_eq!(
        std430_struct_size(&parse_glsl_struct_fields_typed(
            groundcover_scatter_comp,
            "struct GcDrawIndirect"
        )) as u64,
        crate::vulkan::groundcover::GC_DRAW_INDIRECT_STRIDE,
        "GcDrawIndirect's std430 stride left `VkDrawIndirectCommand`'s size — the blade \
         tiers' indirect buffer and `cmd_draw_indirect` stride are both sized from it (#4956)"
    );
}

/// How each GLSL struct relates to the Rust tree. See
/// [`every_shader_struct_is_classified`].
enum MirrorClass {
    /// A Rust counterpart exists and a named test compares the two.
    Guarded(&'static str),
    /// A Rust counterpart exists, but no field-level comparison yet. Carries
    /// the specific blocker, not a shrug. Holds the two push blocks the host
    /// builds as raw bytes (#6270); also the place the next unguarded mirror
    /// goes, so classifying one never means inventing the bucket under deadline.
    MirroredPendingGuard(&'static str),
    /// No Rust counterpart — a GLSL-local working type. A byte-stride constant
    /// the host sizes a buffer from IS a counterpart, though the
    /// `declares_rust_struct` check below cannot see one: such a struct is
    /// `Guarded` by a test that pins its std430 size to the constant, or
    /// `MirroredPendingGuard` until one exists (#4849).
    ShaderLocal,
}

/// #3982 step 2 — close the *discovery* gap, so a name-diverging mirror
/// cannot appear unnoticed the way five of them already did.
///
/// The hand-written `SOURCES` tables and `shader_sources_declaring` between
/// them only ever cover structs someone thought to name. This walks every
/// `struct` declared under `crates/renderer/shaders/` and requires each one to
/// be classified — which converts "someone remembered" into "someone had to
/// decide", the only version of this guard that survives the next struct.
///
/// The buckets are load-bearing, not labels: a `Guarded` entry must name a
/// test that still exists, and a `ShaderLocal` entry must really have no Rust
/// counterpart. That second check is a heuristic — it looks for a Rust
/// declaration of `<Name>` or `Gpu<Name>`, which is the naming convention this
/// tree actually uses — so it proves the common case and not every case.
#[test]
fn every_shader_struct_is_classified() {
    use MirrorClass::*;
    const CLASSIFIED: &[(&str, MirrorClass)] = &[
        (
            "GpuInstance",
            Guarded("gpu_instance_glsl_field_order_matches_rust_struct"),
        ),
        (
            "GpuLight",
            Guarded("gpu_light_glsl_field_order_matches_rust_struct"),
        ),
        (
            "GpuMaterial",
            Guarded("gpu_material_glsl_field_order_matches_rust_struct"),
        ),
        (
            "GpuTerrainTile",
            Guarded("gpu_terrain_tile_glsl_and_rust_fields_stay_in_lockstep"),
        ),
        (
            "WaterParams",
            Guarded("gpu_water_params_rust_and_glsl_copies_stay_in_lockstep"),
        ),
        // Assembled and read inside `water.frag`; never crosses the boundary.
        ("WaveLayers", ShaderLocal),
        (
            "GpuFogVolume",
            Guarded("gpu_fog_volume_glsl_field_order_matches_rust_struct"),
        ),
        (
            "SkyAperture",
            Guarded("composite_and_volumetrics_uniforms_match_rust_field_order"),
        ),
        (
            "SkyAperturePlane",
            Guarded("sky_aperture_plane_glsl_matches_gpu_sky_aperture_plane"),
        ),
        (
            "GpuBoundaryInstance",
            Guarded("gpu_boundary_instance_stride_matches_gpu_instance"),
        ),
        (
            "ClusterEntry",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "FogClusterEntry",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "CombustionLightMoment",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // Found by this very walk, after #3982 was filed — the ground-cover
        // stratum (#4054-#4058) landed five more name-diverging mirrors, and the
        // #4052 bench two more. They were parked while the comparator lacked a
        // `vec2` / `uvec2` type row and the Rust `GpuGroundCoverCell` spelled its
        // tail `pad1: [f32; 2]` against GLSL `pad1, pad2`; #4849 closed both, so
        // every one of them is compared field for field now.
        (
            "GroundCoverCell",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GroundCoverChunk",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GroundCoverSpecies",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "BenchCell",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "BenchChunk",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // Rust holds a byte stride (`RESERVOIR_STRIDE`), not a mirrored
        // struct; the guard pins the GLSL record to it.
        (
            "Reservoir",
            Guarded("reservoir_glsl_is_scalars_at_the_host_stride"),
        ),
        // The GI walk's result, never written to a buffer.
        ("BoundedPath", ShaderLocal),
        // RadianceCacheEntry (radiance_cache.glsl) has a Rust mirror in
        // crates/renderer/src/radiance_cache.rs (quantize/hash/level); the host
        // sizes the buffer from the byte stride `CACHE_ENTRY_STRIDE` (#7893).
        (
            "RadianceCacheEntry",
            Guarded("radiance_cache_entry_glsl_is_the_host_stride"),
        ),
        // #6270 — the push-constant blocks. The walk below reads
        // `layout(push_constant) uniform <Name>` as well as `struct`: they are
        // the same CPU/GPU contract and were invisible to it.
        (
            "BakePush",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "BenchPush",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GcBladeFragPush",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GcBladePush",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GcModelPush",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GcScatterPush",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // `shadow_filter.comp` and `svgf_atrous.comp` each declare a `Push`.
        (
            "Push",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "PresentationParams",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // radiance_cache_update.comp push constant for render extent
        (
            "RenderExtentPC",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // `skin_vertices.comp` and `skin_palette.comp` each declare one.
        (
            "PushConstants",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "WaterDrawPush",
            Guarded("water_push_constant_blocks_stay_inside_the_declared_16_byte_range"),
        ),
        // Pushed as explicitly built bytes (`caustic.rs` `push_bytes`, the
        // sky-cube filter's single `f32`), not a struct cast, so there is no
        // Rust struct to compare field for field.
        (
            "CausticPush",
            MirroredPendingGuard("pushed as hand-built bytes (caustic.rs push_bytes); no Rust struct"),
        ),
        (
            "FilterParams",
            MirroredPendingGuard("pushed as one hand-built f32 (sky_cube/filter.rs); no Rust struct"),
        ),
        (
            "GroundParams",
            MirroredPendingGuard("pushed as one hand-built vec4 (sky_cube/irradiance.rs); no Rust struct"),
        ),
        (
            "LocalSimPush",
            MirroredPendingGuard(
                "pushed as hand-built bytes (volumetrics/local_grid.rs local_sim_push_bytes); \
                 no Rust struct, offsets pinned by push_constants_encode_boxes_then_counts_in_shader_order \
                 and the shader-text pin beside it",
            ),
        ),
        ("GroundCoverFactors", ShaderLocal),
        (
            "GroundCoverBlade",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // The counterpart is `VkDrawIndirectCommand` via
        // `GC_DRAW_INDIRECT_STRIDE`; the guard pins the GLSL std430 size to it
        // (#4956 — was `ShaderLocal`, which the #4849 rule above forbids).
        (
            "GcDrawIndirect",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GcModelRecord",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        (
            "GcModelShape",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // Written and read only by `groundcover_models.comp`; the host sizes the
        // placement slab from `GpuGroundCoverModelPoint`'s `size_of` (#4849).
        (
            "GcModelPoint",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // The counterpart is `VkDrawIndexedIndirectCommand`, an ash type; the
        // guard pins the GLSL std430 size to its `size_of` (#4849).
        (
            "GcDrawIndexed",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        // #4906 — `gcPickLocalRecord`'s return bundle, never stored or uploaded.
        ("GcLocalPick", ShaderLocal),
        ("ShadowFilterGuide", ShaderLocal),
        ("FarSunProjection", Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep")),
        ("TerrainSample", ShaderLocal),
        // `traceClosestCoveredHit`'s result bundle (`include/raytrace.glsl`),
        // never stored or uploaded.
        ("CoveredHit", ShaderLocal),
        // `cloud_column_coverage`'s result (`include/clouds.glsl`): a column's
        // coverage and its weather-map excess, never stored or uploaded.
        ("CloudColumn", ShaderLocal),
        // #7152 — `terrain_patch.comp`'s interpolated base-vertex bundle and
        // the displaced vertex it builds from it; neither is stored as such.
        ("BaseSample", ShaderLocal),
        ("InjectionPhase", Guarded("combustion_publication_uses_the_current_transport_pass")),
        ("CandidateParams", Guarded("candidate_shader_uses_the_moment_and_light_contracts")),
        ("PatchVertex", ShaderLocal),
        (
            "TerrainPatchPush",
            Guarded("name_diverging_glsl_rust_mirrors_stay_in_lockstep"),
        ),
        ("LocalMedium", ShaderLocal),
        ("DisneyDiffuseSplit", ShaderLocal),
        ("CombustionDifferential", ShaderLocal),
        // The shared sky dome's parameter bundle (`include/sky.glsl`). No
        // Rust mirror by construction: nothing uploads a `SkyDome`. Each
        // consumer builds one in-shader by copying out of a uniform block
        // it already owns — `composite.frag` from `CompositeParams` — so
        // the CPU/GPU contract is that block's, already guarded, and the
        // struct is purely a function-argument bundle. `sky_dome.rs`
        // guards the part that *can* silently break: that every consumer's
        // builder assigns every field, since GLSL leaves a missed one
        // uninitialised. Reclassify if a pass ever uploads one directly.
        ("SkyDome", ShaderLocal),
    ];

    // ---- the walk
    let shaders = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut declared: Vec<String> = Vec::new();
    let mut stack = vec![shaders.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("shader dir readable") {
            let path = entry.expect("shader dir entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if !matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("vert" | "frag" | "comp" | "glsl")
            ) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in src.lines() {
                if let Some(rest) = line
                    .strip_prefix("struct ")
                    .or_else(|| line.strip_prefix("layout(push_constant) uniform "))
                {
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() && !declared.contains(&name) {
                        declared.push(name);
                    }
                }
            }
        }
    }
    declared.sort();

    let mut listed: Vec<String> = CLASSIFIED.iter().map(|(n, _)| (*n).to_string()).collect();
    listed.sort();
    assert_eq!(
        declared, listed,
        "the shader tree declares {declared:?} but the classification table \
         lists {listed:?}. Every GLSL struct must be classified as Guarded, \
         MirroredPendingGuard, or ShaderLocal — an unclassified one is exactly \
         how #3829's GpuBoundaryInstance and #3982's five ground-cover mirrors \
         reached HEAD unnoticed (#3982)"
    );

    // ---- the buckets have to mean something
    let renderer_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rust_sources = String::new();
    let mut stack = vec![renderer_src];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("src dir readable") {
            let path = entry.expect("src dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && let Ok(src) = std::fs::read_to_string(&path) {
                    rust_sources.push_str(&src);
                    rust_sources.push('\n');
                }
        }
    }
    let declares_rust_struct = |name: &str| {
        rust_sources.lines().any(|raw| {
            let code = raw.trim_start();
            if code.starts_with("//") {
                return false;
            }
            let code = code.strip_prefix("pub ").unwrap_or(code);
            code.strip_prefix("struct ")
                .and_then(|rest| rest.strip_prefix(name))
                .is_some_and(|rest| rest.starts_with([' ', '{', '(', ';', '<']))
        })
    };

    for (name, class) in CLASSIFIED {
        match class {
            Guarded(test) => assert!(
                rust_sources.contains(&format!("fn {test}(")),
                "`{name}` is classified as guarded by `{test}`, but no such test \
                 exists in the renderer crate — the guard was renamed or deleted \
                 and the classification now vouches for nothing (#3982)"
            ),
            // The bucket that could become a rubber stamp, so it is the one
            // that has to carry a reason someone can act on.
            MirroredPendingGuard(blocker) => assert!(
                !blocker.is_empty(),
                "`{name}` is parked as a mirror without a guard but names no \
                 blocker — an empty reason is how this bucket turns into a \
                 place to put things (#3982)"
            ),
            ShaderLocal => assert!(
                !declares_rust_struct(name) && !declares_rust_struct(&format!("Gpu{name}")),
                "`{name}` is classified as shader-local, but the renderer crate \
                 declares a matching Rust struct — it is a mirror now and needs a \
                 lockstep guard, which is the drift this table exists to catch \
                 (#3982)"
            ),
        }
    }
}

/// #3986 (REN-2026-09-06-D2-01) — the secondary-ray coverage test must build
/// its alpha from the same chain the raster path does, and both must run the
/// same comparison table.
///
/// `getHitVertexAlpha`'s own docstring states the invariant: "secondary rays
/// must reconstruct the same barycentric value or alpha-tested leaves/grates
/// cast a different silhouette from the visible surface." `rayHitHasCoverage`
/// reproduced every step of the raster chain except the four-slot decal
/// alpha-over composite. Because that composite only ever raises alpha, the RT
/// silhouette was a strict SUBSET of the visible one — shadow, reflection,
/// refraction, GI and water rays punching through covered texels.
///
/// The second leg is the comparison table itself. It was hand-written twice
/// and had already drifted: `triangle.frag` used a rounded `0.004`
/// EQUAL/NOTEQUAL epsilon where `alphaComparePass` uses an exact `1.0/255.0`.
/// One definition now, so it cannot drift a second time.
#[test]
fn ray_and_raster_coverage_share_one_alpha_chain() {
    let ray_hit = include_str!("../../../shaders/include/ray_hit.glsl");
    let frag = include_str!("../../../shaders/triangle.frag");

    let coverage = glsl_fn_body(ray_hit, "bool rayHitHasCoverage(");
    let decals = coverage
        .find("mat.decalMap0Index")
        .expect("rayHitHasCoverage must composite the decal slots (#3986)");
    let compare = coverage
        .find("alphaComparePass(")
        .expect("rayHitHasCoverage must still run the shared comparison table");
    assert!(
        decals < compare,
        "the decal composite must run BEFORE the alpha comparison, as the \
         raster path does — after it, the test sees the un-composited alpha \
         and the silhouettes diverge exactly as before (#3986)"
    );
    assert!(
        coverage.contains("textureLod("),
        "the decal samples must use an explicit LOD — a secondary-ray hit has \
         no quad and therefore no implicit derivatives (#3986)"
    );

    // One definition of the seven-arm table. The raster path must call the
    // shared helper, and must not carry its own epsilon.
    assert!(
        frag.contains("alphaComparePass(texColor.a, aThresh, mat.alphaTestFunc)"),
        "triangle.frag must run its per-instance alpha test through \
         alphaComparePass rather than hand-writing the table (#3986)"
    );
    // The hand-written table's signature, not a bare float literal: `0.004`
    // occurs legitimately elsewhere in this shader (glass optical thickness),
    // so scanning for the epsilon would fire on unrelated code — and on this
    // fix's own explanatory comment. `aFunc ==` appears only in the copy.
    let arm = format!("a{} ==", "Func");
    assert!(
        !frag.contains(arm.as_str()),
        "triangle.frag hand-writes the alpha-comparison arms again — \
         alphaComparePass is the one definition, and the epsilon is what \
         drifted last time (#3986)"
    );
}

/// Body of a GLSL function, by brace matching from its declaration.
fn glsl_fn_body<'a>(src: &'a str, decl: &str) -> &'a str {
    let start = src
        .find(decl)
        .unwrap_or_else(|| panic!("`{decl}` must still exist"));
    let open = start
        + src[start..]
            .find('{')
            .unwrap_or_else(|| panic!("`{decl}` has no body"));
    let mut depth = 0usize;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open..open + i];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces in `{decl}`");
}

/// #3984 (REN-2026-09-06-D17-02) — every Gram-Schmidt TBN builder in the
/// shader tree must test the length of the projected tangent, not just the
/// raw one.
///
/// `T = normalize(T - dot(T, N) * N)` is `0/0` when T is parallel to N, and
/// the anisotropic-GGX branch in `shadowableLightRadiance` was the one
/// builder of four without the test — its guard proved only that the raw
/// `fragTangent` was non-zero. `N` there is the normal-mapped shading normal,
/// so a strongly-perturbing normal map can rotate it onto the authored
/// tangent; that is the same reasoning behind `perturbNormal`'s guard
/// (#2815). Because `shadowableLightRadiance` is also the ReSTIR `pHat`
/// scorer and the legacy shadow subtrahend, a NaN there reaches the reservoir
/// (spatial reuse spreads it to neighbours) and the EMA history, where the
/// `mix()` recurrence can never clear it — a spreading blot, not a speck.
///
/// Enumerated rather than spot-checked: `material_sampling.glsl`'s comment
/// keeps the list of builders, and a fifth one added without a guard is
/// exactly how the fourth got missed.
#[test]
fn every_gram_schmidt_tangent_frame_guards_the_projected_length() {
    let material_sampling = include_str!("../../../shaders/include/material_sampling.glsl");
    let ray_hit = include_str!("../../../shaders/include/ray_hit.glsl");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    for (label, src, decl) in [
        // #4016 re-point — `perturbNormal`'s body moved to
        // `perturbNormalGrad` when the explicit-gradient core was extracted;
        // `perturbNormal` is now a thin wrapper that supplies the four
        // derivatives and delegates. The guard this enumerates lives with the
        // body, so the pin follows it (the shape `d9a7e75c` used for the
        // #3282 split). `the_perturb_normal_wrapper_only_delegates` below
        // keeps the wrapper from growing a second, unguarded frame.
        (
            "perturbNormalGrad",
            material_sampling,
            "vec3 perturbNormalGrad(",
        ),
        (
            "parallaxDisplaceUV",
            material_sampling,
            "vec2 parallaxDisplaceUV(",
        ),
        (
            "getRayHitTangentFrame",
            ray_hit,
            "bool getRayHitTangentFrame(",
        ),
        (
            "shadowableLightRadiance",
            lighting,
            "vec3 shadowableLightRadiance(",
        ),
    ] {
        let body = glsl_fn_body(src, decl);
        assert!(
            body.contains("1e-8"),
            "{label} builds a tangent frame by Gram-Schmidt but carries no \
             post-projection length test — `normalize()` of the collapsed \
             projection is 0/0 (#3984 / #2815)"
        );
    }

    // The anisotropic branch specifically: the guard must sit between the
    // projection and the lobe, not merely somewhere in the function.
    let aniso = glsl_fn_body(lighting, "vec3 shadowableLightRadiance(");
    let proj = aniso
        .find("vec3 Tproj = T - dot(T, N) * N;")
        .expect("the anisotropic branch must still Gram-Schmidt the tangent");
    let lobe = aniso
        .find("distributionGGXAniso(")
        .expect("the anisotropic lobe must still be reachable");
    let guard = aniso
        .find("dot(Tproj, Tproj) >= 1e-8")
        .expect("the anisotropic branch must test the projected length (#3984)");
    assert!(
        proj < guard && guard < lobe,
        "the projected-length guard must sit between the Gram-Schmidt \
         projection and the anisotropic lobe — outside that span it does not \
         stop the NaN from reaching distributionGGXAniso (#3984)"
    );
}

/// #5199 — `perturbNormalGrad`'s Path 2 (screen-derivative TBN) normalizes
/// the raw Lengyel numerator `dPdx * dUVdy.y - dPdy * dUVdx.y` and the
/// post-projection T. "Tangent-plane by construction" only ever ruled out
/// T off the plane, never T == 0: when V is constant across the pixel quad
/// (`dUVdx.y == dUVdy.y == 0` — U-only strip mapping, or float-equal V at
/// large tiled UVs) the raw numerator is the zero vector and the first
/// `normalize()` is 0/0 → NaN into the shaded normal, the G-buffer
/// `octEncode`, RT origins, SVGF/TAA history and the bloom pyramid. A
/// non-zero raw T parallel to N still projects to zero, so the
/// post-projection guard must stay too. Both guards, in order, before the
/// frame is used — mirroring `parallaxDisplaceUV` / `getRayHitTangentFrame`.
#[test]
fn perturb_normal_grad_path2_guards_raw_and_projected_lengths() {
    let material_sampling = include_str!("../../../shaders/include/material_sampling.glsl");
    let body = glsl_fn_body(material_sampling, "vec3 perturbNormalGrad(");

    let raw = body
        .find("dot(Traw, Traw) < 1e-8")
        .expect("Path 2 must guard the raw Lengyel numerator's length (#5199)");
    let first_norm = body
        .find("vec3 T = normalize(Traw);")
        .expect("Path 2 must normalize the raw numerator only after the guard");
    let projected = body
        .find("if (dot(T, T) < 1e-8)")
        .expect("Path 2 must keep a post-projection length guard (a non-zero raw T parallel to N projects to zero)");
    assert!(
        raw < first_norm && first_norm < projected,
        "the raw-length guard must precede the first normalize() — after it the 0/0 has already happened (#5199) — and the post-projection guard must follow the projection"
    );

    // The old Path-1 comment claimed Path 2 "needs no equivalent guard";
    // that claim is what let the zero-length case ship unguarded. It must
    // not come back.
    assert!(
        !body.contains("needs no equivalent guard"),
        "the corrected #2815 comment must not re-claim that Path 2 needs no \
         guard — it carries two (#5199)"
    );
}

/// Normalize an identifier so snake_case and camelCase spellings of the
/// same field collapse to one key: strip every `_`, lowercase the rest.
/// `emissive_mult` and `emissiveMult` both → `emissivemult`.
fn normalize_ident(s: &str) -> String {
    s.chars()
        .filter(|c| *c != '_')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && !s.as_bytes()[0].is_ascii_digit()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Slice out the body between the first `{` after `decl` and its matching
/// `}`. Both `struct GpuMaterial` declarations have a flat (un-nested)
/// body, so the first `}` is the closer.
fn extract_struct_body<'a>(src: &'a str, decl: &str) -> Option<&'a str> {
    let start = src.find(decl)?;
    let open = src[start..].find('{')? + start;
    let close = src[open..].find('}')? + open;
    Some(&src[open + 1..close])
}

/// Ordered field names of a Rust `#[repr(C)]` struct (e.g.
/// `"pub struct GpuMaterial"` / `"pub struct GpuInstance"`), parsed from
/// its source file. A field line is `pub <ident>: <ty>,`; comment /
/// attribute / blank lines are skipped.
pub(super) fn parse_rust_struct_fields(src: &str, decl: &str) -> Vec<String> {
    parse_rust_struct_fields_typed(src, decl)
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

/// Ordered (type, name) pairs of a Rust `#[repr(C)]` struct — as
/// [`parse_rust_struct_fields`], but keeps the declared type instead of
/// discarding it. #2688 / SAFE-D6-01: the name-only parser can't catch a
/// `uint`<->`float` reinterpretation in the GLSL mirror that preserves
/// field order and struct size.
fn parse_rust_struct_fields_typed(src: &str, decl: &str) -> Vec<(String, String)> {
    let body =
        extract_struct_body(src, decl).unwrap_or_else(|| panic!("source must declare `{decl}`"));
    let mut out = Vec::new();
    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        let Some(colon) = line.find(':') else {
            continue;
        };
        let lhs = line[..colon].trim();
        // #5094 — `pub(crate)` fields scan too (GpuFogClusterEntry moved to a
        // submodule and its fields stayed crate-visible).
        let ident = lhs
            .strip_prefix("pub ")
            .or_else(|| lhs.strip_prefix("pub(crate) "))
            .unwrap_or(lhs)
            .trim();
        if !is_ident(ident) {
            continue;
        }
        // RHS is `<Type>,` (field decl) with an optional trailing `// ...`
        // offset comment, e.g. `pub roughness: f32, // offset 0`.
        let rhs = match line[colon + 1..].find("//") {
            Some(i) => &line[colon + 1..][..i],
            None => &line[colon + 1..],
        };
        let ty = rhs.trim().trim_end_matches(',').trim();
        out.push((ty.to_string(), ident.to_string()));
    }
    out
}

/// Ordered field names of a GLSL struct declaration (e.g.
/// `"struct GpuMaterial"` / `"struct GpuInstance"`), parsed from a GLSL
/// source file. See [`parse_glsl_member_list_typed`] for what counts as a field.
fn parse_glsl_struct_fields(src: &str, decl: &str) -> Vec<String> {
    parse_glsl_struct_fields_typed(src, decl)
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

/// Ordered (type, name) pairs of a GLSL struct declaration — as
/// [`parse_glsl_struct_fields`], but keeps the type token instead of
/// discarding it. #2688 / SAFE-D6-01: the name-only parser can't catch a
/// `uint`<->`float` reinterpretation that preserves field order and size.
fn parse_glsl_struct_fields_typed(src: &str, decl: &str) -> Vec<(String, String)> {
    let body =
        extract_struct_body(src, decl).unwrap_or_else(|| panic!("source must declare `{decl}`"));
    parse_glsl_member_list_typed(body)
}

/// Ordered (type, name) pairs of a GLSL member list: the text between a
/// block's braces. Comments are stripped and the text split on `;`, so every
/// declaration counts wherever the line breaks fall (#6683): `float a; float b;`
/// and a declaration wrapped across lines both return all their names, as does
/// `float a, b, c;`. Preprocessor lines are dropped first, because they end with
/// no `;` and would otherwise hide the declaration after them. A member's
/// `layout(...)` qualifier is read past: a push block placed after another
/// stage's needs `layout(offset = N)` on its first member.
fn parse_glsl_member_list_typed(body: &str) -> Vec<(String, String)> {
    const TYPES: &[&str] = &[
        "float", "uint", "int", "bool", "vec2", "vec3", "vec4", "mat2", "mat3", "mat4",
        // GpuInstance-only types (#2219 skinned_vertex_address + padding;
        // #3231 morph-target address/count fields). Deliberately no
        // `uvec3` — this struct's own padding avoids it (16-byte std430
        // alignment footgun, see gpu_types.rs), so a future field using
        // it would be a bug this parser should keep failing to see, not
        // silently accept.
        "uint64_t", "uvec2", "uvec4",
    ];
    let code = crate::source_scan::strip_glsl_comments(body);
    let code = code
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let mut out = Vec::new();
    for decl in code.split(';') {
        let decl = decl.trim();
        let decl = decl
            .strip_prefix("layout")
            .and_then(|qualified| qualified.split_once(')'))
            .map_or(decl, |(_, member)| member.trim_start());
        let Some((ty, rest)) = decl.split_once(char::is_whitespace) else {
            continue;
        };
        if !TYPES.contains(&ty) {
            continue;
        }
        for piece in rest.split(',') {
            let id = piece.trim();
            if is_ident(id) {
                out.push((ty.to_string(), id.to_string()));
            }
        }
    }
    out
}

/// #6683 — the parser read one declaration per line, so the second of two
/// declarations on a line was invisible to every guard built on it.
#[test]
fn glsl_member_parser_returns_every_declaration_however_it_is_laid_out() {
    let src = "struct S {\n\
        \x20   float a; float b; // trailing; comment with a semicolon\n\
        \x20   /* float hidden; */ vec4 c, d;\n\
        \x20   // uint alsoHidden;\n\
        #ifdef SOME_GATE\n\
        \x20   uint e;\n\
        #endif\n\
        \x20   uint f,\n\
        \x20        g;\n\
        };\n";
    let fields = parse_glsl_struct_fields_typed(src, "struct S");
    let expected: Vec<(String, String)> = [
        ("float", "a"),
        ("float", "b"),
        ("vec4", "c"),
        ("vec4", "d"),
        ("uint", "e"),
        ("uint", "f"),
        ("uint", "g"),
    ]
    .iter()
    .map(|(ty, name)| ((*ty).to_string(), (*name).to_string()))
    .collect();
    assert_eq!(fields, expected);
}

/// #6683 — the field-order guard has to see a swap between two declarations
/// that share a line, not only one between lines.
#[test]
#[should_panic(expected = "ORDER/NAME mismatch")]
fn field_order_fault_on_a_shared_line_fails_the_guard() {
    let rust = parse_rust_struct_fields_typed(
        "pub struct S {\n    pub a: f32,\n    pub b: f32,\n}\n",
        "pub struct S",
    );
    let glsl =
        parse_glsl_struct_fields_typed("struct S {\n    float b; float a;\n};\n", "struct S");
    assert_glsl_matches_rust("S", &glsl, &rust, &[], "injected shared-line swap");
}

/// The water record is declared in Rust and in one shared GLSL header. Keep the
/// field order and the growable std430 binding shape as one checked contract;
/// a size-only assertion cannot detect two same-sized fields being swapped.
#[test]
fn gpu_water_params_rust_and_glsl_copies_stay_in_lockstep() {
    let rust_src = include_str!("../water.rs");
    let vert_src = include_str!("../../../shaders/water.vert");
    let frag_src = include_str!("../../../shaders/water.frag");

    let rust_fields = parse_rust_struct_fields(rust_src, "pub struct GpuWaterParams");
    let glsl_fields = parse_glsl_struct_fields(WATER_PARAMS_GLSL, "struct WaterParams");
    assert_eq!(
        rust_fields.len(),
        25,
        "GpuWaterParams must remain 25 vec4 slots"
    );
    assert_eq!(
        glsl_fields, rust_fields,
        "include/water_params.glsl WaterParams field order drifted"
    );

    const SSBO_DECL: &str = "layout(std430, set = 2, binding = 1) readonly buffer WaterParamsBlock";
    for (name, src) in [("water.vert", vert_src), ("water.frag", frag_src)] {
        assert!(
            src.contains(SSBO_DECL),
            "{name} must bind water params as std430 SSBO"
        );
        assert!(
            src.contains("WaterParams params[];"),
            "{name} must use an unsized array"
        );
        assert!(
            !src.contains("params[186]"),
            "{name} retained the retired fixed cap"
        );
    }
}

/// #1657 / SF-D8-01 — cross-check the GLSL `struct GpuMaterial` field
/// ORDER against the Rust `#[repr(C)]` struct field order.
///
/// The pre-existing guards leave one leg of the GpuMaterial lockstep
/// contract unpinned: `gpu_material_field_offsets_match_shader_contract`
/// pins only the *Rust* offsets, and `gpu_material_glsl_field_names_pinned`
/// only asserts each GLSL name is *present* (`src.contains`). Neither
/// catches a within-vec4 GLSL reorder (e.g. swapping `metalness` and
/// `roughness`) that preserves the struct's pinned size — the shader would
/// then
/// read the wrong scalar on every lit surface, yet every `cargo test`
/// would pass. This is the positive-order guard the `GpuInstance`
/// contract already has (`gpu_instance_field_offsets_match_shader_contract`)
/// but `GpuMaterial` lacked.
///
/// Walks BOTH source files at compile time (`include_str!`, no glslang
/// needed), extracts each struct's declaration-order field list,
/// normalizes snake_case ↔ camelCase, and asserts the two ordered lists
/// are identical. The Rust struct stays the source of truth (its offsets
/// are pinned elsewhere); this makes the GLSL declaration track it.
///
/// Also asserts, field-by-field, that the GLSL scalar type agrees with the
/// Rust type (#2688 / SAFE-D6-01). The name/order checks above pass on a
/// `uint`<->`float` reinterpretation as long as field order and count are
/// unchanged — that flip is byte-lethal for any field read through an
/// implicit widening conversion, and every `GpuMaterial` field is a bare
/// scalar (`f32`/`u32`; see the struct definition), so this check doesn't
/// need to handle vector/matrix types.
#[test]
fn gpu_material_glsl_field_order_matches_rust_struct() {
    let rust_src = include_str!("../material.rs");
    let glsl_src = include_str!("../../../shaders/include/bindings.glsl");

    let rust_typed = parse_rust_struct_fields_typed(rust_src, "pub struct GpuMaterial");
    let glsl_typed = parse_glsl_struct_fields_typed(glsl_src, "struct GpuMaterial");

    assert!(
        rust_typed.len() > 60,
        "parsed only {} fields from the Rust `struct GpuMaterial` — parser likely broke",
        rust_typed.len()
    );
    assert!(
        glsl_typed.len() > 60,
        "parsed only {} fields from the GLSL `struct GpuMaterial` — parser likely broke",
        glsl_typed.len()
    );

    assert_glsl_matches_rust(
        "GpuMaterial",
        &glsl_typed,
        &rust_typed,
        &[],
        "The two `struct GpuMaterial` declarations (material.rs + include/bindings.glsl) must \
         stay in lockstep, field for field in the Rust `#[repr(C)]` struct's order (the offset \
         source of truth) — see #1657 / SF-D8-01. A within-vec4 reorder keeps the struct size \
         unchanged but corrupts every lit-surface read; a uint<->float reinterpretation \
         preserves order and size but corrupts the value read through the mismatched type \
         (#2688 / SAFE-D6-01).",
    );
}

/// True if a Rust field type and its GLSL mirror are the same bit pattern's
/// intended interpretation. #2688 / SAFE-D6-01 — started as the scalar types
/// `GpuMaterial` declares and grows a row whenever a mirrored struct needs one;
/// a type with no row fails the comparison loudly rather than passing.
///
/// #3684 (PERF-D4-2026-08-30-04) — extended with `GpuCamera`'s
/// fixed-size-array shapes: rustfmt always renders these with the exact
/// spacing matched here (`[f32; 4]`, `[[f32; 4]; 4]`), so this is a plain
/// string match, not a general array-type parser.
///
/// The `vec2`/`uvec2` and `u64` rows are what the ground-cover cell / chunk /
/// bench mirrors and `GpuInstance`'s address lanes need. `uvec3` / `vec3` stay
/// deliberately absent: 16-byte-aligned under std430, the #3231 footgun.
fn rust_glsl_scalar_type_matches(rust_ty: &str, glsl_ty: &str) -> bool {
    matches!(
        (rust_ty, glsl_ty),
        ("f32", "float")
            | ("u32", "uint")
            | ("i32", "int")
            | ("u64", "uint64_t")
            | ("bool", "bool")
            | ("[f32; 2]", "vec2")
            | ("[u32; 2]", "uvec2")
            | ("[f32; 4]", "vec4")
            | ("[u32; 4]", "uvec4")
            | ("[[f32; 4]; 4]", "mat4")
    )
}

/// A field the Rust and GLSL sides deliberately name differently, as
/// `(rust_name, glsl_name)`. Declared per comparison rather than loosening the
/// name check, so any OTHER name mismatch still fails loud.
type NameAlias = (&'static str, &'static str);

/// The one GLSL↔Rust field comparison every mirror guard runs. `glsl` and
/// `rust` are the `(type, name)` lists [`parse_glsl_struct_fields_typed`] and
/// [`parse_rust_struct_fields_typed`] return. Asserts, in order:
///
/// 1. neither side parsed empty — the declaration moved and this checks nothing;
/// 2. the same field COUNT;
/// 3. per field, the same NAME in the same position (`normalize_ident` folds
///    `snake_case` against `camelCase`; `aliases` records deliberate renames);
/// 4. per field, the same TYPE ([`rust_glsl_scalar_type_matches`]).
///
/// The name and type checks are separate because they catch different drift: a
/// within-vec4 reorder or a `uint`<->`float` reinterpretation each keep the
/// struct's size, so a size assertion cannot see either.
///
/// `context` is appended to every failure — the struct-specific "why this
/// corrupts" and the issue references live there, so the failure reads the same
/// as the hand-rolled loops this replaced.
///
/// Padding is compared like any other field. Both sides spell their pads out
/// field for field (#4413), so Rust `pad1: [f32; 2]` against GLSL `pad1, pad2`
/// is a real mismatch to fix on the Rust side, not something to fold away here.
fn assert_glsl_matches_rust(
    label: &str,
    glsl: &[(String, String)],
    rust: &[(String, String)],
    aliases: &[NameAlias],
    context: &str,
) {
    let names = |fields: &[(String, String)]| -> Vec<String> {
        fields.iter().map(|(_, n)| n.clone()).collect()
    };
    assert!(
        !glsl.is_empty() && !rust.is_empty(),
        "{label}: one side parsed to zero fields ({} GLSL, {} Rust) — the declaration moved or \
         was renamed, so this guard is checking nothing. {context}",
        glsl.len(),
        rust.len(),
    );
    assert_eq!(
        glsl.len(),
        rust.len(),
        "{label}: field COUNT differs — GLSL has {} {:?}, Rust has {} {:?}. {context}",
        glsl.len(),
        names(glsl),
        rust.len(),
        names(rust),
    );
    for (i, ((glsl_ty, glsl_name), (rust_ty, rust_name))) in glsl.iter().zip(rust).enumerate() {
        let aliased = aliases
            .iter()
            .any(|&(r, g)| r == rust_name.as_str() && g == glsl_name.as_str());
        assert!(
            aliased || normalize_ident(glsl_name) == normalize_ident(rust_name),
            "{label}: field #{i} ORDER/NAME mismatch — GLSL `{glsl_name}` vs Rust `{rust_name}`. \
             {context}"
        );
        assert!(
            rust_glsl_scalar_type_matches(rust_ty, glsl_ty),
            "{label}: field #{i} TYPE mismatch — Rust `{rust_name}: {rust_ty}` vs GLSL \
             `{glsl_ty} {glsl_name}`. {context}"
        );
    }
}

/// Slice the body of a top-level function declared by `fn_decl` (e.g.
/// `"fn hash_gpu_material_fields"`) out of `src` — the text between the
/// function's own opening `{` and its MATCHING closing `}`, found by
/// brace-depth counting. Unlike [`extract_struct_body`]'s "first `}`"
/// shortcut (safe only because every struct body here is flat), a
/// function body isn't guaranteed brace-free — `hash_gpu_material_fields`
/// happens to be flat today, but this doesn't assume it stays that way.
fn extract_fn_body<'a>(src: &'a str, fn_decl: &str) -> Option<&'a str> {
    let start = src.find(fn_decl)?;
    let open = src[start..].find('{')? + start;
    let mut depth = 0i32;
    for (i, b) in src[open..].bytes().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&src[open + 1..open + i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Regression for #3568 (REN-2026-08-30-D7-01), restated for #4201.
///
/// `MaterialTable::intern_by_hash` dedups solely on
/// `hash_gpu_material_fields`'s u64, so a `GpuMaterial` field the hash does
/// not cover makes two visually-different materials collapse onto one table
/// slot in release builds — first-seen wins, every later draw renders wrong.
///
/// #3568 closed that for a hand-written per-field walk by parsing the walk's
/// `mat.<field>` accesses and diffing them against the struct. #4201 replaced
/// the walk with one pass over the struct's bytes, which covers every field by
/// construction, so the parse had nothing left to find. This pins the
/// property itself instead: perturbing ANY single byte of the struct changes
/// the hash. That is strictly stronger than the field-name diff — it would
/// also catch a field that was named in a walk but hashed from the wrong
/// offset — and it cannot go vacuous, because it iterates `size_of`.
#[test]
fn hash_gpu_material_fields_covers_every_gpu_material_field() {
    use crate::vulkan::material::{hash_gpu_material_fields, GpuMaterial};

    let size = std::mem::size_of::<GpuMaterial>();
    let base = GpuMaterial::default();
    let base_hash = hash_gpu_material_fields(&base);

    let mut uncovered = Vec::new();
    for offset in 0..size {
        let mut probe = base;
        // SAFETY: `GpuMaterial` is `#[repr(C)]` with no padding (every field
        // is a 4-byte u32/f32; `gpu_material_size_is_448_bytes` pins the
        // total), so every byte is a valid part of some u32/f32 and any bit
        // pattern written there is a valid value of that field. `offset` is
        // bounded by `size_of::<GpuMaterial>()`.
        unsafe {
            let byte = (&mut probe as *mut GpuMaterial as *mut u8).add(offset);
            *byte ^= 0x5A;
        }
        if hash_gpu_material_fields(&probe) == base_hash {
            uncovered.push(offset);
        }
    }
    assert!(
        uncovered.is_empty(),
        "hash_gpu_material_fields ignores GpuMaterial byte offset(s) {uncovered:?}. \
         MaterialTable::intern_by_hash would silently collapse two materials that \
         differ only there onto one table slot in release builds (#3568 / #4201)."
    );
    // The byte-flip loop above is the whole property: a hash that drifted back to a
    // hand-kept field list (how #3568 happened) leaves some byte uncovered and fails
    // there. A search of `material.rs` for the call that hashes the byte view only
    // proxied it (#6687).
}

/// #2770 / REN-D1-03 — `MATERIAL_KIND_*` values exist in two independent
/// Rust tables: `scene_buffer::constants` (the authoritative values other
/// Rust code imports and compares against) and `shader_constants_data` (a
/// mirror `build.rs` uses to generate the GLSL `#define`s). Nothing
/// previously pinned the two tables together — the same class of
/// decoupling #2686 found for `GLASS_RAY_BUDGET`. Also asserts the
/// generated GLSL header carries the same values, closing the loop.
#[test]
fn material_kind_constants_stay_in_lockstep_across_rust_and_glsl() {
    use crate::shader_constants as rust_glsl_mirror;
    use crate::vulkan::scene_buffer as rust_authoritative;

    let pairs: &[(&str, u32, u32)] = &[
        (
            "MATERIAL_KIND_ENVMAP",
            rust_authoritative::MATERIAL_KIND_ENVMAP,
            rust_glsl_mirror::MATERIAL_KIND_ENVMAP,
        ),
        (
            "MATERIAL_KIND_SKIN_TINT",
            rust_authoritative::MATERIAL_KIND_SKIN_TINT,
            rust_glsl_mirror::MATERIAL_KIND_SKIN_TINT,
        ),
        (
            "MATERIAL_KIND_HAIR_TINT",
            rust_authoritative::MATERIAL_KIND_HAIR_TINT,
            rust_glsl_mirror::MATERIAL_KIND_HAIR_TINT,
        ),
        (
            "MATERIAL_KIND_SPARKLE_SNOW",
            rust_authoritative::MATERIAL_KIND_SPARKLE_SNOW,
            rust_glsl_mirror::MATERIAL_KIND_SPARKLE_SNOW,
        ),
        (
            "MATERIAL_KIND_MULTI_LAYER_PARALLAX",
            rust_authoritative::MATERIAL_KIND_MULTI_LAYER_PARALLAX,
            rust_glsl_mirror::MATERIAL_KIND_MULTI_LAYER_PARALLAX,
        ),
        (
            "MATERIAL_KIND_GLASS",
            rust_authoritative::MATERIAL_KIND_GLASS,
            rust_glsl_mirror::MATERIAL_KIND_GLASS,
        ),
        (
            "MATERIAL_KIND_EFFECT_SHADER",
            rust_authoritative::MATERIAL_KIND_EFFECT_SHADER,
            rust_glsl_mirror::MATERIAL_KIND_EFFECT_SHADER,
        ),
        (
            "MATERIAL_KIND_NO_LIGHTING",
            rust_authoritative::MATERIAL_KIND_NO_LIGHTING,
            rust_glsl_mirror::MATERIAL_KIND_NO_LIGHTING,
        ),
        (
            "MATERIAL_KIND_FIRE_REFRACTION",
            rust_authoritative::MATERIAL_KIND_FIRE_REFRACTION,
            rust_glsl_mirror::MATERIAL_KIND_FIRE_REFRACTION,
        ),
    ];

    let glsl_header = include_str!("../../../shaders/include/shader_constants.glsl");
    for (name, authoritative, mirror) in pairs {
        assert_eq!(
            authoritative, mirror,
            "{name}: scene_buffer::constants ({authoritative}) and \
             shader_constants_data ({mirror}) disagree — see #2770 / \
             REN-D1-03 and #2686 / SAFE-D7-01 for the same class of \
             decoupling."
        );
        assert!(
            glsl_header.contains(&format!("#define {name} {authoritative}u")),
            "shader_constants.glsl is missing or stale for `{name}` — run \
             `cargo build -p byroredux-renderer` to regenerate it."
        );
    }
}

/// #2770 / REN-D1-03 regression: material kind 11 (MultiLayerParallax)
/// must be referenced through the shared `MATERIAL_KIND_MULTI_LAYER_PARALLAX`
/// constant, not a raw `11u` literal, everywhere it gates RT classification.
/// Pins the production (non-test) sites; the four sites the issue named
/// were `predicates.rs`, `draw.rs`, the acceleration test module, and
/// `triangle.frag`.
#[test]
fn material_kind_multi_layer_parallax_has_no_raw_literal_call_sites() {
    let cases = [
        (
            "triangle.frag",
            include_str!("../../../shaders/triangle.frag"),
            "mat.materialKind == MATERIAL_KIND_MULTI_LAYER_PARALLAX",
        ),
        (
            "acceleration/predicates.rs",
            include_str!("../acceleration/predicates.rs"),
            "material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_MULTI_LAYER_PARALLAX",
        ),
        (
            "context/frame_params.rs",
            include_str!("../context/frame_params.rs"),
            "cmd.material_kind == MATERIAL_KIND_MULTI_LAYER_PARALLAX",
        ),
    ];
    for (name, src, needle) in cases {
        assert!(
            src.contains(needle),
            "{name}: expected the shared `MATERIAL_KIND_MULTI_LAYER_PARALLAX` \
             constant at the material-kind-11 gate (expected to find: \
             `{needle}`) — see #2770 / REN-D1-03."
        );
        assert!(
            !src.contains("const MATERIAL_KIND_MULTI_LAYER_PARALLAX: u32 = 11"),
            "{name}: must not reintroduce a locally hand-declared copy of \
             MATERIAL_KIND_MULTI_LAYER_PARALLAX."
        );
    }
}

/// #7524 — the CPU packs a variant's payload only for the kind whose branch in
/// `triangle.frag` reads it, so the shader names every kind it compares with.
/// Kind 0, the default lit path, is the one number left. `byroredux`'s
/// `variant_pack_gating_tests` holds the CPU side to the same rule.
#[test]
fn triangle_frag_compares_material_kinds_by_name() {
    let mut compared = 0;
    for (number, line) in include_str!("../../../shaders/triangle.frag").lines().enumerate() {
        let code = line.split("//").next().unwrap_or_default();
        for rest in code.split("materialKind").skip(1) {
            let rest = rest.trim_start();
            let Some(operand) = rest.strip_prefix("==").or_else(|| rest.strip_prefix("!=")) else {
                continue;
            };
            let operand = operand.trim_start();
            compared += 1;
            assert!(
                operand.starts_with("MATERIAL_KIND_") || operand.starts_with("0u"),
                "triangle.frag:{}: compare `materialKind` with a `MATERIAL_KIND_*` name, not `{operand}`",
                number + 1,
            );
        }
    }
    assert!(compared > 0, "triangle.frag compares no material kind: this guard reads nothing");
}

/// #2796 / REN-D16-01 regression. Bloom must run AFTER composite (reading
/// composite's assembled scene, not the pre-composite raw HDR that never
/// contained sky/GI/caustics), and composite.frag must no longer fold
/// bloom into `combined` itself — the add now happens downstream, in
/// place, via `bloom.rs::apply_to_scene`. Static source checks (no
/// glslang / Vulkan device needed):
/// - `record_post_passes` calls `record_composite_pass` before
///   `record_bloom_pass`.
/// - `composite.frag` no longer contains the old `combined += bloom *
///   BLOOM_INTENSITY` add.
/// - `bloom_apply.comp` exists and performs the expected
///   read-modify-write against `sceneImage`.
#[test]
fn bloom_dispatches_after_composite_and_applies_itself_downstream() {
    // Production text only, and only `record_post_passes` itself: the file's
    // own test module spells out both call expressions, so a call deleted from
    // the function was still "found" further down and the order held.
    let post_passes =
        crate::source_scan::production_text(include_str!("../context/post_passes.rs"));
    let record_post_passes_start = post_passes
        .find("pub(super) fn record_post_passes")
        .expect("record_post_passes must exist");
    let body = &post_passes[record_post_passes_start..];
    let body = &body[..body
        .find("\n    }\n")
        .expect("record_post_passes must close at impl indentation")];
    let composite_call = body
        .find("self.record_composite_pass(")
        .expect("record_post_passes must call record_composite_pass");
    let bloom_call = body
        .find("self.record_bloom_pass(cmd, frame)")
        .expect("record_post_passes must call record_bloom_pass");
    assert!(
        composite_call < bloom_call,
        "record_post_passes must call record_composite_pass BEFORE \
         record_bloom_pass — bloom's pyramid must read composite's own \
         assembled scene (sky + GI + caustics + direct), not the \
         pre-composite raw HDR. See #2796 / REN-D16-01."
    );

    let composite_frag = include_str!("../../../shaders/composite.frag");
    assert!(
        !composite_frag.contains("combined += bloom * BLOOM_INTENSITY"),
        "composite.frag must not fold bloom into `combined` itself any \
         more — that add now happens downstream in \
         `bloom.rs::apply_to_scene`, in place on composite's own output. \
         See #2796 / REN-D16-01."
    );

    let apply_comp = include_str!("../../../shaders/bloom_apply.comp");
    assert!(
        apply_comp.contains("imageLoad(sceneImage, coord)")
            && apply_comp.contains("texture(bloomTex, uv)")
            && apply_comp.contains("imageStore(sceneImage, coord,"),
        "bloom_apply.comp must read the scene, sample bloom, and write \
         the sum back to the same image in place."
    );

    let bloom_rs = include_str!("../bloom.rs");
    assert!(
        bloom_rs.contains("pub unsafe fn apply_to_scene("),
        "BloomPipeline must expose apply_to_scene — the compute pass that \
         adds bloom back onto composite's output."
    );
}

/// #2815 / REN-D19-04 regression. `perturbNormal`'s Path 1 (authored
/// vertex tangent) must guard the POST-Gram-Schmidt-projection tangent
/// length before normalizing it, not just the raw incoming tangent's
/// length — a T ∥ N vertex tangent passes the raw-length check but
/// projects to the zero vector, and `normalize(vec3(0))` is NaN. Static
/// source check: the projected tangent must be bound to a name, checked
/// against a small-magnitude threshold, and only normalized after that
/// check passes — mirroring the guard shape `parallaxDisplaceUV` and
/// `getRayHitTangentFrame` already use for the identical hazard.
#[test]
fn perturb_normal_guards_post_projection_tangent_length() {
    let src = include_str!("../../../shaders/include/material_sampling.glsl");
    // #4016 re-point — see `every_gram_schmidt_tangent_frame_guards_the_
    // projected_length`: the two tangent paths live in `perturbNormalGrad`
    // now, and `perturbNormal` is the implicit-derivative wrapper over it.
    let fn_start = src
        .find("vec3 perturbNormalGrad(")
        .expect("perturbNormalGrad must exist");
    // Path 1 ends where Path 2's comment begins.
    let path2_start = src[fn_start..]
        .find("// Path 2")
        .map(|i| fn_start + i)
        .expect("perturbNormalGrad must have a Path 2");
    let path1_body = &src[fn_start..path2_start];

    assert!(
        path1_body.contains("vec3 Tproj = T - dot(T, N) * N;"),
        "perturbNormalGrad Path 1: the Gram-Schmidt projection must be bound \
         to a name so it can be guarded before normalizing — see \
         #2815 / REN-D19-04."
    );
    assert!(
        path1_body.contains("if (dot(Tproj, Tproj) < 1e-8)") && path1_body.contains("return N;"),
        "perturbNormalGrad Path 1 must bail to the unperturbed geometric \
         normal when the projected tangent is near-zero (T ∥ N), before \
         ever normalizing it — see #2815 / REN-D19-04."
    );
    assert!(
        !path1_body.contains("normalize(T - dot(T, N) * N)"),
        "perturbNormalGrad Path 1 must not reintroduce the unguarded \
         normalize-of-a-possibly-zero-vector expression."
    );
}

// ── GLSL declaration discovery (#3564) ──

/// Every shader source under `crates/renderer/shaders/` that **declares**
/// `decl` (e.g. `"struct GpuInstance"`), discovered by walking the directory
/// rather than read off a hand-maintained list. Paths are returned relative to
/// the shaders directory, sorted, so they can be compared against the
/// `SOURCES` tables below verbatim.
///
/// #3564 / REN-2026-08-30-D3-02 — the GLSL-mirror lockstep guards each
/// hardcode the SET of files they check as `include_str!` literals, so a new
/// shader that declares one of these structs is born completely outside the
/// contract and every existing test stays green. That delegates the guard's
/// own correctness back to the code-review convention the guard exists to stop
/// relying on. Pairing each `SOURCES` table with this walk converts "someone
/// forgot to add the file" from silent into a named test failure.
///
/// A line counts as a declaration only if the text before any `//` comment
/// starts with `decl` followed by whitespace or `{`. That is what separates a
/// real declaration from a source comment *mentioning* the struct — the
/// near-miss already on record is `skin_vertices.comp`, whose comment names
/// `struct GpuInstance` while the file declares none (a bare `str::contains`,
/// and `extract_struct_body`'s `find`, would both count it).
fn shader_sources_declaring(decl: &str, allow_layout_prefix: bool) -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("cannot read shader dir {}: {e}", dir.display()))
        {
            let path = entry.expect("shader dir entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let is_glsl = matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("vert" | "frag" | "comp" | "glsl")
            );
            if !is_glsl {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            let declares = src.lines().any(|raw| {
                let code = match raw.find("//") {
                    Some(i) => &raw[..i],
                    None => raw,
                };
                let code = code.trim_start();
                let code = if allow_layout_prefix {
                    strip_leading_block_qualifiers(code)
                } else {
                    code
                };
                code.strip_prefix(decl)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', '{']))
            });
            if declares {
                found.push(
                    path.strip_prefix(&root)
                        .expect("under shaders root")
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    found.sort();
    found
}

/// #4028 — strip one leading `layout(set = N, binding = M)` (or any other
/// `layout(...)` qualifier) and the whitespace after it, so
/// `shader_sources_declaring`'s strict start-of-line prefix test can see a
/// declaration like `layout(set = 0, binding = 0) uniform CameraUBO {`.
/// GLSL layout qualifiers don't nest in this codebase, so the first `)`
/// closes it. Returns the input unchanged if it doesn't start with `layout(`.
fn strip_leading_layout_qualifier(code: &str) -> &str {
    let Some(rest) = code.strip_prefix("layout(") else {
        return code;
    };
    match rest.find(')') {
        Some(i) => rest[i + 1..].trim_start(),
        None => code,
    }
}

/// #6681 — every `layout(...)` and memory qualifier ahead of a block's own keyword,
/// which GLSL accepts in any order, so `shader_sources_declaring` sees
/// `readonly layout(buffer_reference) buffer X {` as `buffer X {`.
fn strip_leading_block_qualifiers(code: &str) -> &str {
    const MEMORY_QUALIFIERS: [&str; 5] =
        ["readonly", "writeonly", "restrict", "coherent", "volatile"];
    let mut rest = code;
    loop {
        let stripped = strip_leading_layout_qualifier(rest);
        let stripped = MEMORY_QUALIFIERS
            .iter()
            .find_map(|qualifier| stripped.strip_prefix(qualifier))
            .filter(|after| after.starts_with([' ', '\t']))
            .map_or(stripped, str::trim_start);
        if stripped.len() == rest.len() {
            return rest;
        }
        rest = stripped;
    }
}

/// Assert the hand-written `SOURCES` table for a GLSL-mirror lockstep test
/// covers exactly the files that actually declare `decl` (#3564).
fn assert_mirror_list_is_complete(decl: &str, sources: &[(&str, &str)], issue: &str) {
    assert_mirror_list_is_complete_impl(decl, sources, issue, false);
}

/// #4028 — variant of [`assert_mirror_list_is_complete`] for GLSL structs
/// declared as `uniform Name { ... }` behind a `layout(...)` qualifier
/// (`CameraUBO`), which the strict start-of-line prefix match can't see.
/// The default (`assert_mirror_list_is_complete`) stays strict so
/// `skin_vertices.comp`'s *comment* mentioning `struct GpuInstance` keeps
/// not matching — only callers that name a `uniform`-qualified struct opt in.
fn assert_mirror_list_is_complete_after_layout(decl: &str, sources: &[(&str, &str)], issue: &str) {
    assert_mirror_list_is_complete_impl(decl, sources, issue, true);
}

fn assert_mirror_list_is_complete_impl(
    decl: &str,
    sources: &[(&str, &str)],
    issue: &str,
    allow_layout_prefix: bool,
) {
    let mut listed: Vec<String> = sources.iter().map(|(n, _)| (*n).to_string()).collect();
    listed.sort();
    let discovered = shader_sources_declaring(decl, allow_layout_prefix);
    assert_eq!(
        discovered, listed,
        "`{decl}` mirror set drifted: crates/renderer/shaders/ declares it in {discovered:?} \
         but the lockstep test checks {listed:?}. Every declaration must be in the SOURCES \
         table — an unlisted mirror with a dropped or reordered field silently corrupts the \
         data for whichever pass reads it, with a fully green `cargo test` ({issue})."
    );
}

/// Strip a GLSL struct body down to its bare `<type> <name>;` declaration
/// lines — drop `//` line comments and blank lines, collapse internal
/// whitespace. Two struct bodies with identical stripped output declare
/// the same fields in the same order, regardless of how each copy's
/// comments describe them.
fn strip_struct_body(body: &str) -> Vec<String> {
    body.lines()
        .map(|raw| match raw.find("//") {
            Some(i) => &raw[..i],
            None => raw,
        })
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect()
}

/// #1916 / #3763 (SAFE-2026-08-30-D6-02) — the GLSL `GpuLight` must match the
/// Rust `#[repr(C)]` struct field for field, in declaration order. Drift has no
/// compile error: it feeds wrong light colour and position to every pass that
/// reads lights.
#[test]
fn gpu_light_glsl_field_order_matches_rust_struct() {
    let glsl_typed = parse_glsl_struct_fields_typed(GPU_LIGHT_GLSL, "struct GpuLight");
    let rust_typed =
        parse_rust_struct_fields_typed(include_str!("gpu_types.rs"), "pub struct GpuLight");
    assert_glsl_matches_rust(
        "GpuLight",
        &glsl_typed,
        &rust_typed,
        &[],
        "The Rust `struct GpuLight` (gpu_types.rs) and `include/gpu_light.glsl` must stay in \
         lockstep, field for field in the Rust `#[repr(C)]` struct's order — see #3763 / \
         SAFE-2026-08-30-D6-02.",
    );
}

// ── GpuInstance GLSL against Rust (#2748 / REN-D3-2026-08-12-01) ──

/// #2748 — the GLSL `GpuInstance` must match the Rust `#[repr(C)]` struct field
/// for field, in declaration order (the offset source of truth, pinned
/// separately by `gpu_instance_field_offsets_match_shader_contract`).
/// `gpu_instance_glsl_names_expected_fields` is presence-only, so it cannot see a
/// reorder.
#[test]
fn gpu_instance_glsl_field_order_matches_rust_struct() {
    let glsl_typed = parse_glsl_struct_fields_typed(GPU_INSTANCE_GLSL, "struct GpuInstance");
    let rust_typed =
        parse_rust_struct_fields_typed(include_str!("gpu_types.rs"), "pub struct GpuInstance");
    assert_glsl_matches_rust(
        "GpuInstance",
        &glsl_typed,
        &rust_typed,
        &[],
        "The Rust `struct GpuInstance` (gpu_types.rs) and `include/gpu_instance.glsl` must stay \
         in lockstep, field for field in the Rust `#[repr(C)]` struct's order — see #2748 / \
         REN-D3-2026-08-12-01.",
    );
}

/// #3231 — closes a real gap the two tests above cannot: neither checks
/// GLSL's std430 ALIGNMENT rules, only field NAME/ORDER/COUNT. A 3-
/// component vector type (`vec3`/`ivec3`/`uvec3`) is 16-byte-aligned
/// under std430 — the exact footgun `GpuInstance`'s own top-of-struct
/// doc comment warns about for `vec3` — so slipping one into a `struct
/// GpuInstance` declaration desyncs the array STRIDE the shader
/// compiler computes from the one the CPU-uploaded `#[repr(C)]` struct
/// actually uses, corrupting every instance past the first. Confirmed
/// the hard way: an earlier revision of this exact padding tail used
/// `uvec3 _reserved2`, passed both tests above (name/order/count all
/// matched), and produced a GPU device-lost hang with zero
/// validation-layer diagnostic on the very next `cargo run`. Scoped to
/// `GpuInstance` specifically (not every struct in these files) because
/// `GpuMaterial`/`GpuLight`/`GpuCamera` already forbid `vec3` entirely
/// via their own established "all scalars" convention this test can't
/// see past struct boundaries to verify generically.
#[test]
fn gpu_instance_glsl_never_uses_a_3_component_vector_type() {
    let body = extract_struct_body(GPU_INSTANCE_GLSL, "struct GpuInstance")
        .expect("include/gpu_instance.glsl must declare `struct GpuInstance`");
    // Strip `//` line comments first (as parse_glsl_member_list_typed does)
    // so an explanatory comment merely NAMING the forbidden type —
    // e.g. "NOT uvec3" — doesn't trip this as a false positive.
    let code_only: String = body
        .lines()
        .map(|line| match line.find("//") {
            Some(i) => &line[..i],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n");
    for needle in ["vec3", "ivec3", "uvec3"] {
        assert!(
            !code_only.contains(needle),
            "`struct GpuInstance` declares a `{needle}` field — 3-component vectors are \
             16-byte-aligned under std430 and will desync the array stride from the \
             tightly-packed Rust struct (#3231). Use separate scalar fields instead, matching \
             every other padding lane in this struct."
        );
    }
}

/// std430 size of a GLSL field list, honouring alignment. Shared by the
/// boundary-instance stride guard below; kept deliberately small and
/// total — an unrecognised type panics rather than silently contributing
/// zero, which would make an over-wide struct look correctly sized.
fn std430_struct_size(fields: &[(String, String)]) -> usize {
    let mut offset = 0usize;
    let mut max_align = 1usize;
    for (ty, name) in fields {
        let (size, align) = match ty.as_str() {
            "float" | "uint" | "int" | "bool" => (4, 4),
            "vec2" | "uvec2" | "uint64_t" => (8, 8),
            "vec4" | "uvec4" => (16, 16),
            "mat4" => (64, 16),
            other => panic!(
                "std430_struct_size: unhandled GLSL type `{other}` on field `{name}` — add it \
                 here rather than letting it contribute zero bytes to a stride assertion."
            ),
        };
        offset = offset.div_ceil(align) * align;
        offset += size;
        max_align = max_align.max(align);
    }
    offset.div_ceil(max_align) * max_align
}

/// #3829 — `volumetrics_inject.comp` declares `struct GpuBoundaryInstance`, a
/// deliberate prefix-mirror of `GpuInstance` bound to the very same per-frame
/// instance SSBO (binding 19, written by
/// `VolumetricsPipeline::write_boundary_geometry`). Because it carries its own
/// struct NAME, it sits outside `shared_gpu_structs_are_declared_once`, which
/// greps for the literal `struct GpuInstance` and so cannot see it. It was an
/// untracked mirror.
///
/// It went stale exactly that way: #3231 grew `GpuInstance` 128 → 160 B and
/// this mirror kept its single 16-byte `_boundaryTail`, leaving a 128-byte
/// stride reading the same buffer. Every boundary-geometry read past instance
/// index 0 was misaligned by 32 bytes per index for ~13 days, with a fully
/// green `cargo test` — silently wrong fire/smoke-vs-geometry collision
/// normals rather than a crash, since the fields feed bounds checks and a
/// normal lookup rather than a raw dereference.
///
/// The tail exists only to make the stride right, so this pins the two things
/// that actually matter: the named prefix agrees with the Rust struct
/// field-for-field, and the total std430 stride equals `size_of::<GpuInstance>()`.
#[test]
fn gpu_boundary_instance_stride_matches_gpu_instance() {
    let glsl_src = crate::source_scan::volumetrics_inject_glsl();
    let glsl = parse_glsl_struct_fields_typed(glsl_src, "struct GpuBoundaryInstance");
    let rust = parse_rust_struct_fields(include_str!("gpu_types.rs"), "pub struct GpuInstance");

    // Leg 1: the NAMED prefix must match the Rust struct field-for-field. The
    // shader recovers `model` / `boneOffset` / `vertexOffset` / `indexOffset` /
    // `vertexCount` by name, so a reorder here is as corrupting as a stride
    // mismatch and a size-only assertion cannot see it.
    let prefix: Vec<String> = glsl
        .iter()
        .map(|(_, name)| name.clone())
        .take_while(|name| !name.starts_with("_boundaryTail"))
        .collect();
    assert!(
        prefix.len() >= 13,
        "parsed only {} named GpuBoundaryInstance prefix field(s) — parser likely broke",
        prefix.len()
    );
    for (i, glsl_name) in prefix.iter().enumerate() {
        assert_eq!(
            normalize_ident(&rust[i]),
            normalize_ident(glsl_name),
            "GpuBoundaryInstance prefix field #{i} diverges from `GpuInstance`: Rust `{}` vs \
             GLSL `{glsl_name}`. Both read the same SSBO (binding 19), so the named prefix must \
             stay field-for-field identical (#3829).",
            rust[i],
        );
    }

    // Leg 2: the total stride must match, or every index past 0 is misaligned.
    let glsl_stride = std430_struct_size(&glsl);
    assert_eq!(
        glsl_stride,
        std::mem::size_of::<GpuInstance>(),
        "`GpuBoundaryInstance` (volumetrics_inject.comp) has a {glsl_stride}-byte std430 stride \
         but `GpuInstance` is {} B. They are bound to the SAME buffer, so a mismatch misaligns \
         every boundary-geometry read past instance index 0 by the difference, per index — \
         silently wrong data, no validation error (#3829). Widen the `_boundaryTail*` words to \
         cover the new fields.",
        std::mem::size_of::<GpuInstance>(),
    );
}

// ── CameraUBO: one member list, five blocks (#3684, #6682) ──

/// The one declaration of the `CameraUBO` members. It carries no block syntax,
/// because each shader binds the camera at its own set and binding.
const CAMERA_UBO_MEMBERS_GLSL: &str =
    include_str!("../../../shaders/include/camera_ubo_members.glsl");

/// Two `GpuCamera` fields are named differently on purpose: the GLSL side names
/// things by what a shader author reads at the call site, the Rust side by what
/// the CPU struct field is. Recorded here rather than loosening the check, so any
/// OTHER name mismatch still fails.
const CAMERA_NAME_ALIASES: &[NameAlias] = &[("position", "cameraPos"), ("flags", "sceneFlags")];

/// `struct GpuCamera` is declared in GLSL as the members of `uniform CameraUBO`.
/// #3684 — this block had only a `size_of` pin and a SPIR-V block-SIZE
/// reflection check, both blind to a within-size reorder (`skyTint` ↔
/// `sunDirection`, adjacent `vec4`s in a struct that is almost entirely `vec4`s)
/// or a type flip (`uvec4 renderDebug` → `vec4`, whose bits are read back through
/// a bitcast). #2688 established that type flip as byte-lethal for `GpuMaterial`.
/// So compare name, order and type against the Rust `#[repr(C)]` struct, the
/// offset source of truth.
#[test]
fn camera_ubo_members_match_gpu_camera() {
    let glsl_typed = parse_glsl_member_list_typed(CAMERA_UBO_MEMBERS_GLSL);
    let rust_typed =
        parse_rust_struct_fields_typed(include_str!("gpu_types.rs"), "pub struct GpuCamera");
    assert_glsl_matches_rust(
        "GpuCamera",
        &glsl_typed,
        &rust_typed,
        CAMERA_NAME_ALIASES,
        "`include/camera_ubo_members.glsl` must declare the Rust `struct GpuCamera` (gpu_types.rs) \
         field for field, in the `#[repr(C)]` struct's order — see #3684. A within-size type \
         reinterpretation (e.g. `uvec4` <-> `vec4`) preserves field order and struct size but \
         corrupts the value read through the mismatched type (the #2688 GpuMaterial precedent \
         for this exact class of defect).",
    );
}

/// #4957 — `groundcover_blade.vert` binds the same camera UBO under another
/// block name, `GcCameraUBO`, declaring only `GpuCamera`'s first lanes (through
/// `jitter`) with `gc`-prefixed names. Its only pin was a reflected block SIZE,
/// blind to a swap among the three same-typed `mat4` lanes (projecting blades
/// with the previous frame's matrix) or the `vec4` lanes. Compare it as a PREFIX
/// mirror: names (with `gc` dropped), order and type against the Rust struct's
/// first `len` fields.
#[test]
fn gc_camera_ubo_is_a_prefix_of_gpu_camera() {
    let rust_typed =
        parse_rust_struct_fields_typed(include_str!("gpu_types.rs"), "pub struct GpuCamera");
    let blade_src = include_str!("../../../shaders/groundcover_blade.vert");
    let gc_typed: Vec<(String, String)> =
        parse_glsl_struct_fields_typed(blade_src, "uniform GcCameraUBO {")
            .into_iter()
            .map(|(ty, name)| {
                let bare = name.strip_prefix("gc").unwrap_or_else(|| {
                    panic!("GcCameraUBO member `{name}` lost its `gc` prefix convention")
                });
                let mut chars = bare.chars();
                let first = chars.next().expect("non-empty member name");
                (ty, first.to_lowercase().chain(chars).collect())
            })
            .collect();
    assert!(
        gc_typed.last().is_some_and(|(_, n)| n == "jitter"),
        "GcCameraUBO must mirror GpuCamera up to and including `jitter` (the blades' TAA/FSR \
         jitter lane), got {gc_typed:?}"
    );
    assert!(gc_typed.len() <= rust_typed.len());
    assert_glsl_matches_rust(
        "GcCameraUBO (prefix of GpuCamera)",
        &gc_typed,
        &rust_typed[..gc_typed.len()],
        CAMERA_NAME_ALIASES,
        "groundcover_blade.vert's `GcCameraUBO` reads the scene camera UBO at set 1 binding 1 \
         and must declare GpuCamera's leading fields in the Rust struct's order with the same \
         types (#4957). A swap among viewProj / prevViewProj / invViewProj keeps the block size \
         and silently projects the blades with the wrong matrix.",
    );
}

/// #6682 — each `CameraUBO` block supplies only its set and binding and takes its
/// members from one header, so adding a field means editing that header and
/// recompiling. This pins all of it:
///
/// - the table below covers every shader that declares the block (#4028);
/// - each block's body is exactly the `#include`, so a member cannot be added to,
///   or left out of, one shader alone;
/// - the header stays members-only, so no shader needs a copy to get its own
///   binding, which is why the five copies existed;
/// - no other file declares the block's last member, which is what a pasted copy
///   under another block name would do;
/// - every camera-UBO-shaped block is this one or the `GcCameraUBO` prefix (#4957).
#[test]
fn camera_ubo_members_are_declared_once() {
    const HEADER: &str = "include/camera_ubo_members.glsl";
    const BLOCKS: &[(&str, &str)] = &[
        (
            "include/bindings.glsl",
            include_str!("../../../shaders/include/bindings.glsl"),
        ),
        (
            "triangle.vert",
            include_str!("../../../shaders/triangle.vert"),
        ),
        ("water.vert", include_str!("../../../shaders/water.vert")),
        (
            "cluster_cull.comp",
            include_str!("../../../shaders/cluster_cull.comp"),
        ),
        (
            "caustic_splat.comp",
            include_str!("../../../shaders/caustic_splat.comp"),
        ),
    ];

    assert_mirror_list_is_complete_after_layout("uniform CameraUBO {", BLOCKS, "#6682");

    let directive = format!("#include \"{HEADER}\"");
    for (name, src) in BLOCKS {
        let body = extract_struct_body(src, "uniform CameraUBO {")
            .unwrap_or_else(|| panic!("{name}: no longer declares `uniform CameraUBO {{`"));
        assert_eq!(
            crate::source_scan::strip_glsl_comments(body).trim(),
            directive,
            "{name}: the `CameraUBO` block must hold only `{directive}`. Add a member to \
             {HEADER}, which every block shares, not to one shader's block."
        );
    }

    let code = crate::source_scan::strip_glsl_comments(CAMERA_UBO_MEMBERS_GLSL);
    for forbidden in ["layout", "uniform", "{", "}", "#include"] {
        assert!(
            !code.contains(forbidden),
            "{HEADER} must stay a bare member list, but its code contains `{forbidden}`: each \
             shader's block supplies the qualifiers and braces."
        );
    }
    assert_eq!(
        shader_sources_declaring("vec4 exteriorSkyTint;", false),
        [HEADER],
        "only {HEADER} may declare the `CameraUBO` members: `#include` it instead of copying them"
    );

    let mut expected: Vec<(String, String)> = BLOCKS
        .iter()
        .map(|(n, _)| ((*n).to_string(), "CameraUBO".to_string()))
        .collect();
    expected.push(("groundcover_blade.vert".to_string(), "GcCameraUBO".to_string()));
    expected.sort();
    assert_eq!(
        camera_shaped_uniform_blocks(),
        expected,
        "a shader declares a camera-UBO-shaped uniform block (a `…CameraUBO` name or \
         `layout(set = 1, binding = 1) uniform`) that this test and \
         gc_camera_ubo_is_a_prefix_of_gpu_camera do not check: include the shared member list \
         or add it as a prefix mirror (#4957)"
    );
}

/// #4957 — `(shader path relative to shaders/, block name)` for every uniform
/// block named `…CameraUBO` or declared at `layout(set = 1, binding = 1)`,
/// sorted.
fn camera_shaped_uniform_blocks() -> Vec<(String, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("shader dir") {
            let path = entry.expect("shader dir entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if !matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("vert" | "frag" | "comp" | "glsl")
            ) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            for raw in src.lines() {
                let code = raw.find("//").map_or(raw, |i| &raw[..i]).trim();
                let at_camera_binding = code
                    .split_whitespace()
                    .collect::<String>()
                    .starts_with("layout(set=1,binding=1)uniform");
                let after = strip_leading_layout_qualifier(code);
                let Some(rest) = after.strip_prefix("uniform ") else {
                    continue;
                };
                let name = rest.split(|c: char| c.is_whitespace() || c == '{').next().unwrap_or("");
                if name.ends_with("CameraUBO") || at_camera_binding {
                    let rel = path
                        .strip_prefix(&root)
                        .expect("under shaders/")
                        .to_string_lossy()
                        .replace('\\', "/");
                    found.push((rel, name.to_string()));
                }
            }
        }
    }
    found.sort();
    found
}

/// The bounded GI path must remain material-aware. The pre-fix implementation
/// multiplied every secondary hit by `hitAlbedo / PI` and sampled another
/// cosine hemisphere, turning polished conductors into diffuse color emitters.
/// These source-level pins complement the SPIR-V compile check: they catch a
/// semantically valid shader rollback that would otherwise compile cleanly.
#[test]
fn bounded_path_uses_ggx_bsdf_transport_and_directional_environment() {
    let frag = crate::MAIN_PASS_SOURCE;
    let pbr = include_str!("../../../shaders/include/pbr.glsl");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    for needle in [
        "vec3 sampleVisibleGgxNormal(",
        "vec3 evaluatePathBsdf(",
        "bool samplePathBsdf(",
        "specularPdf = D * G1V / max(4.0 * NdotV, 1e-6);",
    ] {
        assert!(
            pbr.contains(needle),
            "bounded path PBR helper `{needle}` is missing"
        );
    }
    for needle in [
        "vec3 pathEnvironmentRadiance(",
        "vec3 pathHitRadiance(",
        "pathLuminance(lights[i].color_type.rgb * candidateBsdf)",
    ] {
        assert!(
            lighting.contains(needle),
            "bounded path lighting helper `{needle}` is missing"
        );
    }
    for needle in [
        "vec3 primaryDiffuseWeight = (1.0 - fresnelSchlickPower(",
        "pathEnvironmentRadiance(pathOrigin, pathDir)",
        "pathHitRadiance(",
        "samplePathBsdf(",
        "throughput *= bsdfWeight;",
    ] {
        assert!(
            frag.contains(needle),
            "triangle.frag bounded path no longer uses `{needle}`"
        );
    }
    assert!(
        !frag.contains("hitAlbedo * hitIrradiance * (1.0 / PI)"),
        "secondary path hits must not regress to unconditional Lambert shading"
    );
}

/// M-LIGHT RLT-GI-010 — a reference-rung material must be purely Lambertian
/// everywhere the engine shades it, or the L4 deficit measures glossy
/// transport the reference does not model (V11: `specular_strength` alone
/// leaves the GI walk's GGX lobe and every (1 − F) weight in place). Pins the
/// three sites: the light loop, the primary surface's GI throughput, and the
/// bounded path's hit evaluation and sampling.
#[test]
fn lambertian_reference_flag_reaches_light_loop_primary_weight_and_gi_walk() {
    let frag = crate::MAIN_PASS_SOURCE;
    let pbr = include_str!("../../../shaders/include/pbr.glsl");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    assert_eq!(
        crate::shader_constants::MAT_FLAG_LAMBERTIAN_REFERENCE,
        crate::vulkan::material::material_flag::LAMBERTIAN_REFERENCE
    );

    assert!(lighting.contains(
        "bool lambertianReference = (mat.materialFlags & MAT_FLAG_LAMBERTIAN_REFERENCE) != 0u;"
    ));
    assert!(lighting.contains("kD = vec3(1.0 - metalness);\n        specular = vec3(0.0);"));
    assert!(lighting.contains("(mat.materialFlags & MAT_FLAG_PBR_BSDF) != 0u && !lambertianReference"));
    // RLT-GI-011 — both pathHitRadiance evaluations go through
    // pathHitEmitterBsdf, which passes the flag once.
    assert_eq!(
        lighting
            .matches("(mat.materialFlags & MAT_FLAG_LAMBERTIAN_REFERENCE) != 0u,")
            .count(),
        1,
        "pathHitEmitterBsdf must pass the flag"
    );
    assert_eq!(lighting.matches("= pathHitEmitterBsdf(").count(), 2);
    assert!(frag.contains("primaryDiffuseWeight = vec3(1.0 - metalness);"));
    assert!(frag.contains("(hitMat.materialFlags & MAT_FLAG_LAMBERTIAN_REFERENCE) != 0u,"));
    assert!(pbr.contains("if (lambertian) return 0.0;"));
    assert!(pbr.contains(
        "return (1.0 - clamp(metalness, 0.0, 1.0)) * max(baseColor, vec3(0.0)) * (1.0 / PI);"
    ));
}

/// M-LIGHT Phase 2 (reference-lighting RLT-GI-004, RLT-GI-011, RLT-GI-012).
/// - RLT-GI-004: SSAO multiplies the untraced share only, in every ambient
///   branch; the traced-share view shows `indirect` bare.
/// - RLT-GI-011: path hits shade emitters through `pathHitEmitterBsdf`, whose
///   diffuse lobe carries the primary lobe's PI; the luminance clamp is in the
///   same units.
/// - RLT-GI-012 is deferred to the Q5 radiance cache: the isotropic-footprint
///   widening cost +3..11 ms on content, so the GI gate stays at its Phase 1b
///   form and the assertions below pin that, not the widening.
#[test]
fn phase2_gi_energy_contracts() {
    let frag = crate::MAIN_PASS_SOURCE;
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    for line in [
        "indirectLight = skyDiffuse * (1.0 - tracedDiffuseWeight) * combinedAO + indirect;",
        "indirectLight = ambient_dir * combinedAO + indirect;",
        "indirectLight = ambient * ambientAO + indirect;",
        "outColor = vec4(indirect, 1.0);",
    ] {
        assert!(frag.contains(line), "RLT-GI-004: `{line}` missing");
    }
    // #7816 — the traced weight says whether a path was traced, never what it returned: a path
    // that found only occlusion is black, and weighting by luminance gave it the whole sky.
    assert!(
        !frag.contains("tracedDiffuseWeight = pathLuminance"),
        "RLT-GI-004: the traced weight must not depend on the sample's value"
    );
    assert_eq!(
        frag.matches("tracedDiffuseWeight = 1.0;").count(),
        1,
        "RLT-GI-004: a traced path sets the weight whether or not the cache resolved it"
    );
    assert!(!frag.contains("+ indirect) * combinedAO"), "RLT-GI-004: traced share x SSAO is back");
    assert!(!frag.contains("indirect * combinedAO"), "RLT-GI-004: traced share x SSAO is back");

    assert!(lighting.contains("return diffuseLobe * PI + specularLobe;"), "RLT-GI-011");
    assert_eq!(
        crate::shader_constants::GI_SAMPLE_LUMINANCE_CLAMP,
        std::f32::consts::PI,
        "RLT-GI-011: the clamp is expressed in the hit radiance's units"
    );

    // RLT-GI-012 is closed by the Q5 radiance cache (RCG PRD, Phase 2):
    // the footprint gate (rtLOD < RT_LOD_GI) and the distance fade (giFade)
    // are removed; every eligible pixel traces and ends in a radiance-cache
    // lookup. The gate text must be gone, and the cache entry points present.
    assert!(!frag.contains("RT_LOD_GI"), "RCG-COV-002: RT_LOD_GI must be removed");
    assert!(
        !frag.contains("giTransportEligible && rtLOD < RT_LOD_GI"),
        "RCG-COV-002: footprint gate must be removed"
    );
    assert!(!frag.contains("giFade"), "RCG-COV-002: distance fade must be removed");
    assert!(
        frag.contains("radianceCacheQuery"),
        "RCG-CACHE-001: radianceCacheQuery entry point must be present"
    );
    assert!(
        frag.contains("rtCacheResolved") && frag.contains("rtCacheMisses"),
        "RCG-DBG-002: cache hit/miss telemetry must be present"
    );
}

/// Fixed-exponent Schlick weights belong on the ordinary ALU multiply path,
/// not behind GLSL.std.450 `Pow`. Glass additionally uses the scalar helper so
/// its hot path does not broadcast a dielectric F0 only to read `.r` back.
#[test]
fn schlick_fresnel_uses_multiply_chain_and_scalar_glass_path() {
    let frag = crate::MAIN_PASS_SOURCE;
    let pbr = include_str!("../../../shaders/include/pbr.glsl");
    let shadow = include_str!("../../../shaders/include/shadow_transport.glsl");

    for needle in [
        "float schlickWeight(float cosTheta)",
        "float x2 = x * x;",
        "return x2 * x2 * x;",
        "float fresnelSchlickScalar(float cosTheta, float F0)",
    ] {
        assert!(
            pbr.contains(needle),
            "optimized Fresnel helper `{needle}` is missing"
        );
    }
    assert!(
        !pbr.contains("pow(clamp(1.0 - cosTheta, 0.0, 1.0), 5.0)"),
        "Schlick must not regress to GLSL pow(x, 5)"
    );
    for needle in [
        "fresnelSchlickScalar(glassNdotV, f0Dielectric)",
        "fresnelSchlickScalarPower(",
        "fresnelSchlickScalar(cosTheta, f0)",
    ] {
        assert!(
            frag.contains(needle),
            "glass path no longer uses `{needle}`"
        );
    }
    assert!(
        shadow.contains("shadowFresnelSchlickScalar(cosTheta, f0)"),
        "glass shadow transport must use its self-contained scalar Schlick helper"
    );
    assert!(
        shadow.contains("float weight = x2 * x2 * x;"),
        "glass shadow transport must not regress to pow(x, 5)"
    );
}

#[test]
fn bethesda_lighting_response_is_masked_shadowable_and_palette_scaled() {
    let frag = include_str!("../../../shaders/triangle.frag");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let pbr = include_str!("../../../shaders/include/pbr.glsl");

    for needle in [
        "mat.lightingMaskMapIndex",
        "mat.backLightingMapIndex",
        "clamp(mat.grayscaleToPaletteScale, 0.0, 1.0)",
        "lightingMask, backLightingMap",
    ] {
        assert!(frag.contains(needle), "triangle.frag lost `{needle}`");
    }
    for needle in [
        "MAT_FLAG_SOFT_LIGHTING",
        "MAT_FLAG_RIM_LIGHTING",
        "MAT_FLAG_BACK_LIGHTING",
        "bethesdaDiffuseLightFactor",
        "bethesdaRimFactor",
        "bethesdaBackFactor",
        "fresnelSchlickPower(HdotV, F0, mat.fresnelPower)",
    ] {
        assert!(
            lighting.contains(needle),
            "canonical direct-light path lost `{needle}`"
        );
    }
    assert!(
        pbr.contains("vec3 fresnelSchlickPower(") && pbr.contains("abs(exponent - 5.0) < 1e-4"),
        "authored Fresnel power must retain the optimized neutral x^5 path"
    );
}

/// #3530 — the alpha-channel height path. `PARALLAX_ALPHA_HEIGHT_BIT` rides
/// in bit 31 of `GpuMaterial.parallaxMapIndex`, so **every** reader must mask
/// it before using the value as a bindless index: `textures[0x8000000N]` is a
/// wildly out-of-bounds descriptor read, not a cosmetic mistake. Both POM
/// implementations (the raster one in `material_sampling.glsl` and the
/// secondary-ray one in `ray_hit.glsl`) must also honour the channel, or an
/// Oblivion cave wall parallaxes correctly in the raster pass and samples a
/// normal's red channel as height in reflections.
///
/// The masking half of this contract (every bindless subscript actually
/// masks the bit off) is now [`bindless_index_bits_are_masked_at_every_textures_subscript`]
/// — a per-occurrence, whole-shader-tree scan rather than the "does this one
/// file contain the mask string anywhere" check this test used to run (#3624
/// / REN-2026-08-30-D19-04: that shape couldn't catch a new unmasked
/// subscript added to a file that already had one masked elsewhere, or a
/// new shader file entirely). What's left here is specific to the parallax
/// height *channel* semantics, not the masking mechanism.
#[test]
fn parallax_alpha_height_bit_is_honoured_by_both_marchers() {
    let sampling = include_str!("../../../shaders/include/material_sampling.glsl");
    let hit = include_str!("../../../shaders/include/ray_hit.glsl");

    // Both marchers select the channel rather than hardcoding `.r`.
    assert!(
        sampling.contains("heightInAlpha ? texel.a : texel.r"),
        "the raster POM must sample alpha when the bit is set"
    );
    assert!(
        hit.contains("heightInAlpha ? heightTexel.a : heightTexel.r"),
        "the secondary-ray POM must honour the same channel selection, or \
         reflections disagree with the raster pass"
    );
    // And no un-masked `.r` height fetch survives in either marcher.
    assert!(
        !sampling.contains("textures[nonuniformEXT(parallaxMapIdx)], currentUV).r"),
        "a raw `.r` height fetch survived in the raster POM"
    );
    assert!(
        !hit.contains("textures[nonuniformEXT(mat.parallaxMapIndex)]"),
        "the secondary-ray POM must sample the masked index, never the raw one"
    );
}

/// Both material marches walk depth below the surface, while every source of
/// their samples (authored parallax maps, the Oblivion alpha route, the
/// generated static-mesh maps) stores height with 1 at the surface. Marching
/// the raw sample left the lowest points at the surface and drew the highest
/// deepest. Every sample must go through the one conversion.
#[test]
fn parallax_marchers_convert_every_height_sample_to_depth() {
    let sampling = include_str!("../../../shaders/include/material_sampling.glsl");
    let hit = include_str!("../../../shaders/include/ray_hit.glsl");
    // Whitespace-free, so the pin survives a re-wrap.
    let squash = |source: &str| source.split_whitespace().collect::<String>();
    let (sampling, hit) = (squash(sampling), squash(hit));

    assert!(
        hit.contains("floatparallaxDepthFromHeight(floatheight){return1.0-height;}"),
        "height 1 is the surface (depth 0)"
    );

    // Entry sample, per-layer sample and secant sample, in each march.
    let raster_march = sampling
        .split_once("vec2parallaxDisplaceUV(")
        .and_then(|(_, rest)| rest.split_once("vec2terrainParallaxDisplaceUV("))
        .map(|(body, _)| body)
        .expect("the material march precedes the terrain march");
    assert_eq!(
        raster_march.matches("parallaxDepthFromHeight(sampleParallaxHeight(").count(),
        3
    );
    assert_eq!(
        raster_march.matches("sampleParallaxHeight(").count(),
        3,
        "a raster march sample bypasses the height-to-depth conversion"
    );
    let ray_march = hit
        .split_once("vec2resolveRayHitUV(")
        .and_then(|(_, rest)| rest.split_once("vec4sampleRayHitBase("))
        .map(|(body, _)| body)
        .expect("the secondary-ray march precedes the base sample");
    assert_eq!(ray_march.matches("parallaxDepthFromHeight(").count(), 3);
    assert_eq!(
        ray_march.matches("heightInAlpha?").count(),
        3,
        "a secondary-ray sample bypasses the height-to-depth conversion"
    );
    for march in [raster_march, ray_march] {
        assert!(march.contains("if(currentDepth>=surfaceDepth){break;}"));
    }
}

/// #3622 (REN-2026-08-30-D19-03) — the raster POM march used to sample its
/// height field with plain `texture()` (implicit derivatives) inside a loop
/// with a data-dependent `break`, which is undefined per the GLSL/Vulkan
/// spec: invocations in the same subgroup can be on different iterations
/// by the time any of them samples, so the hardware-computed derivative is
/// meaningless. Fix: capture one real, well-defined LOD via
/// `textureQueryLod` at the loop's entry UV (before any divergent control
/// flow), then sample every layer at that fixed LOD with `textureLod` —
/// matching `ray_hit.glsl`'s explicit-LOD discipline (which uses a literal
/// `0.0` out of necessity: secondary rays have no screen-space derivatives
/// to query in the first place).
#[test]
fn raster_pom_marcher_samples_height_at_an_explicit_lod() {
    let sampling = include_str!("../../../shaders/include/material_sampling.glsl");

    assert!(
        sampling.contains("textureQueryLod(textures[nonuniformEXT(parallaxMapIdx)], uv).x"),
        "parallaxDisplaceUV must capture the LOD once, at the entry UV, \
         before the divergent march loop"
    );
    assert!(
        sampling.contains(
            "float sampleParallaxHeight(uint idx, vec2 uv, bool heightInAlpha, float lod)"
        ),
        "sampleParallaxHeight must take an explicit lod parameter"
    );
    assert!(
        sampling.contains("textureLod(textures[nonuniformEXT(idx)], uv, lod)"),
        "sampleParallaxHeight must sample with the caller-supplied explicit \
         LOD, not implicit derivatives"
    );
    assert!(
        !sampling.contains("texture(textures[nonuniformEXT(idx)], uv)"),
        "the old implicit-derivative height fetch must not survive"
    );
    // All three march call sites (entry sample, per-layer sample, secant
    // interpolation sample) must thread the same captured `parallaxLod`
    // through — a call site left on an old signature would fail to
    // compile, but pin the exact count so a future refactor that silently
    // drops the LOD argument from one call (while still compiling, e.g. by
    // reintroducing a 3-arg overload) doesn't go unnoticed.
    assert_eq!(
        sampling.matches("heightInAlpha, parallaxLod").count(),
        3,
        "expected exactly 3 call sites (entry / per-layer / secant) to pass \
         parallaxLod through to sampleParallaxHeight"
    );
}

/// #3624 (REN-2026-08-30-D19-04) — replaces the old 3-file whitelist +
/// at-least-once substring check, which could neither catch a 4th shader
/// file reading `parallaxMapIndex`/`glossMapIndex` unmasked, nor a 4th
/// *unmasked* read added to a file that already had one masked occurrence
/// elsewhere (a `src.contains(...)` check goes green the moment ANY line
/// matches, not EVERY hazardous line).
///
/// Walks every `.frag`/`.vert`/`.comp`/`.glsl` file under
/// `crates/renderer/shaders/` and, for each line that builds a bindless
/// `textures[...]` subscript (the actual out-of-bounds-descriptor hazard —
/// `textures[0x8000000N]` — that both bits exist to prevent), requires the
/// field's mask constant to appear on that same line whenever the raw
/// `mat.<field>` struct access also appears there.
///
/// A bare mention of the raw field elsewhere — a comment, an existence
/// test (`!= 0u`), or handing it to a helper that masks internally
/// (`parallaxDisplaceUV(..., mat.parallaxMapIndex, ...)` in
/// `triangle.frag`) — is not itself a hazard and is deliberately not
/// flagged: the callee's OWN `textures[...]` line is where that read gets
/// checked, and it is, because the scan covers every file, not a fixed
/// list. This is what makes the check whole-tree instead of a whitelist
/// that goes stale the moment a new reader is added (the exact failure
/// mode this test replaces).
#[test]
fn bindless_index_bits_are_masked_at_every_textures_subscript() {
    // Generated from `shader_constants_data.rs`, not hand-copied — a value
    // flip changes both sides in lockstep.
    let constants = include_str!("../../../shaders/include/shader_constants.glsl");
    for bit in [
        "PARALLAX_ALPHA_HEIGHT_BIT",
        "NORMAL_ALPHA_SPEC_BIT",
        "TINT_ALPHA_WEIGHT_BIT",
    ] {
        assert!(
            constants.contains(&format!("#define {bit}")),
            "{bit} must be `#define`d in shader_constants.glsl"
        );
    }

    // (bindless-index field, its mask constant). Add a pair here — never
    // widen the exemptions below — when a new field gets a channel-selector
    // bit of its own.
    const GUARDED: &[(&str, &str)] = &[
        ("parallaxMapIndex", "PARALLAX_ALPHA_HEIGHT_BIT"),
        ("glossMapIndex", "NORMAL_ALPHA_SPEC_BIT"),
        ("tintMapIndex", "TINT_ALPHA_WEIGHT_BIT"),
    ];

    let shader_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut files = Vec::new();
    collect_shader_files(&shader_dir, &mut files);
    assert!(
        files.len() >= 10,
        "the shader directory walk under {} found suspiciously few files \
         ({}) — check the extension filter didn't silently break",
        shader_dir.display(),
        files.len()
    );

    let mut violations = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        for (line_no, line) in text.lines().enumerate() {
            if !line.contains("textures[") {
                continue; // not a bindless subscript site
            }
            for (field, bit) in GUARDED {
                let field_token = format!("mat.{field}");
                if line.contains(&field_token) && !line.contains(bit) {
                    violations.push(format!(
                        "{}:{}: `{field_token}` used inside a `textures[...]` \
                         subscript without `{bit}` masking — {}",
                        path.display(),
                        line_no + 1,
                        line.trim(),
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "unmasked bindless-index read(s):\n{}",
        violations.join("\n")
    );
}

fn collect_shader_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("dir entry under {}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            collect_shader_files(&path, out);
            continue;
        }
        if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("frag" | "vert" | "comp" | "glsl")
        ) {
            out.push(path);
        }
    }
}

#[test]
fn material_role_debug_view_is_semantic_and_format_agnostic() {
    let frag = include_str!("../../../shaders/triangle.frag");
    for needle in [
        "debugMode == RENDER_DEBUG_MATERIAL_ROLE",
        "MAT_FLAG_MODEL_SPACE_NORMALS",
        "mat.normalMapIndex != 0u",
        // #3530 — bit 31 of `parallaxMapIndex` is the alpha-height channel
        // selector, so every reader masks it off before testing the index.
        "(mat.parallaxMapIndex & ~PARALLAX_ALPHA_HEIGHT_BIT) != 0u",
        "mat.envMapIndex != 0u || mat.envMaskIndex != 0u",
        // #4423 — `tintMapIndex` bit 31 is the alpha-weight channel selector,
        // so the role reader masks it off before testing the index.
        "(mat.tintMapIndex & ~TINT_ALPHA_WEIGHT_BIT) != 0u",
    ] {
        assert!(frag.contains(needle), "material-role view lost `{needle}`");
    }
    for forbidden in ["skyrim", "fallout", "starfield", "oblivion"] {
        let role_branch = frag
            .split_once("} else if (viewMaterialRole) {")
            .and_then(|(_, tail)| {
                tail.split_once("} else if (viewRtLod) {")
                    .map(|(body, _)| body)
            })
            .expect("material-role debug branch must precede rtLOD");
        assert!(
            !role_branch.to_ascii_lowercase().contains(forbidden),
            "material-role view must classify translated semantics, not `{forbidden}` source formats"
        );
    }
}

/// #2819 (REN-D17-05) — `disneyDiffuseSplit`'s sheen colour must mix toward a
/// luminance-normalised base-colour tint, not raw `albedo`. Both cited
/// references (Disney 2012 `disney.brdf`'s `Ctint = baseColor / Cdlum`, and
/// knightcrawler25/GLSL-PathTracer's `GetSpecColor`) normalise by luminance
/// first so `sheenTint` transfers hue without changing sheen intensity —
/// mixing in raw albedo instead makes a dark base colour (e.g. black velvet)
/// scale the whole sheen lobe down at `sheenTint = 1.0`. No automated pixel
/// test exists for this lobe (Cornell-harness capture is the verification
/// path per the issue), so this pins the GLSL source shape the same way the
/// other PBR-lobe regressions in this file do.
#[test]
fn disney_sheen_color_uses_luminance_normalised_tint_not_raw_albedo() {
    let pbr = include_str!("../../../shaders/include/pbr.glsl");

    for needle in [
        "float sheenLuminance = dot(albedo, vec3(0.3, 0.6, 0.1));",
        "vec3 sheenTintColor = sheenLuminance > 0.0 ? albedo / sheenLuminance : vec3(1.0);",
        "vec3 sheenColor = mix(vec3(1.0), sheenTintColor, sheenTint);",
    ] {
        assert!(
            pbr.contains(needle),
            "sheen luminance-normalisation `{needle}` is missing"
        );
    }
    assert!(
        !pbr.contains("vec3 sheenColor = mix(vec3(1.0), albedo, sheenTint);"),
        "sheen colour must not regress to mixing raw (non-luminance-normalised) albedo"
    );
}

#[test]
fn unresolved_glass_keeps_tint_and_low_angle_reflections() {
    let frag = include_str!("../../../shaders/triangle.frag");

    for needle in [
        "if (fresnelScalar > 0.05)",
        "float absorptionCoverage = min(",
        "vec3 tintedTransmission = refrColor * glassTint;",
        "reflColor * reflectionCoverage",
        "+ tintedTransmission * absorptionCoverage",
    ] {
        assert!(
            frag.contains(needle),
            "unresolved glass lost `{needle}` and will read as neutral passthrough"
        );
    }
    assert!(
        !frag.contains("glassSurface = reflColor;\n            resolvedAlpha"),
        "unresolved glass must not discard authored absorption tint"
    );
}

#[test]
fn bgem_glass_optics_drive_distinct_reflection_refraction_and_overlay_lanes() {
    let frag = include_str!("../../../shaders/triangle.frag");

    for needle in [
        "mat.glassBlurScale * mat.glassBlurScaleFactor",
        "mat.glassRoughnessScratchMapIndex",
        "mat.glassRefractionScale / DEFAULT_GLASS_REFRACTION_SCALE",
        "reflColor * glassFresnelTint",
        "mat.glassDirtOverlayMapIndex",
        "resolvedAlpha * (1.0 - glassDirtAlpha)",
    ] {
        assert!(
            frag.contains(needle),
            "BGEM glass optical consumer lost `{needle}`"
        );
    }
    assert!(
        frag.contains("glassOpticalRoughness * 8.0")
            && frag.contains("0.4 + glassOpticalRoughness * 5.0"),
        "authored blur/scratch roughness must shape both reflection and refraction"
    );

    // #3459 — both neutral pivots must come from the emitted macros, never
    // from a restated copy of `Material::default()`. Same shape as the water
    // guard in `shader_constants.rs`.
    assert!(
        frag.contains("/ DEFAULT_GLASS_BLUR_SCALE"),
        "blur pivot must divide by the emitted macro"
    );
    assert!(
        !frag.contains("mat.glassBlurScaleFactor, 0.0) / 0.4"),
        "the blur pivot literal must not come back"
    );
    assert!(
        !frag.contains("mat.glassRefractionScale / 0.05"),
        "the refraction pivot literal must not come back"
    );
}

/// #2243 — Disney diffuse is /PI while sheen is not. The canonical clustered
/// path deliberately uses the legacy non-/PI Lambert convention, so it must
/// rescale the complete Disney lobe. Scaling diffuse alone makes sheen PI
/// times weaker relative to diffuse. Directional sources use this same path;
/// the former synthetic no-light sun and its duplicate lobe are gone.
#[test]
fn disney_sheen_keeps_its_relative_weight_in_canonical_direct_path() {
    let frag = include_str!("../../../shaders/triangle.frag");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    assert!(
        lighting.contains("diffuseBrdf = (dd.diffuse + dd.sheen) * PI * (1.0 - metalness);"),
        "clustered lighting must rescale diffuse and sheen together"
    );
    assert!(
        !lighting.contains("dd.diffuse * PI + dd.sheen"),
        "scaling only Disney diffuse changes sheen's relative weight by PI"
    );
    assert!(
        !frag.contains("diffuseBrdf = (dd.diffuse + dd.sheen)")
            && !frag.contains("Fallback: single directional light"),
        "triangle.frag must not reintroduce a duplicate synthetic-sun BRDF path"
    );
}

/// #3448 / REN-2026-08-27-D17-01 — `bethesdaRimFactor` resolves its exponent
/// from `rimlightPower` then `lightingEffect2`. Both lanes are `0.0` at every
/// no-value default site (`material_reference_stub`, `parse_fo4`,
/// `parse_fo76_plus`, `MaterialInfo::default`, `ImportedMaterial::default`,
/// `Material::default`), and `parse_skyrim` hard-sets `rimlightPower` to zero
/// by design — so "nothing authored" must not be allowed to fall through the
/// `clamp(exponent, FRESNEL_POWER_MIN, FRESNEL_POWER_MAX)` onto the FLOOR, which is the broadest
/// possible rim (weight 0.56 head-on at `NdotV = 0.9`) added across the whole
/// surface rather than at its silhouette. This is the same hazard #2589 fixed
/// on the sibling `grayscale_to_palette_scale` / `fresnel_power` fields.
#[test]
fn bethesda_rim_exponent_substitutes_the_format_default_not_the_clamp_floor() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let body = extract_struct_body(lighting, "float bethesdaRimFactor")
        .expect("lighting.glsl must declare bethesdaRimFactor");

    assert!(
        body.contains("float exponent = authored > 0.0 ? authored : FRESNEL_RIM_DEFAULT_EXPONENT;"),
        "bethesdaRimFactor must substitute nif.xml's declared `Lighting Effect 2` \
         default (2.0) when neither exponent lane is authored — see #3448"
    );
    assert!(
        !body.contains("float exponent = mat.rimlightPower > 0.0"),
        "bethesdaRimFactor went back to clamping the raw two-lane pick, so an \
         unauthored (0.0, 0.0) material lands on the clamp FLOOR 0.25 again — the \
         broadest rim, not a neutral one. See #3448."
    );
    // The clamp itself stays — it still bounds authored values — but it must
    // no longer be the thing that decides the no-value case.
    assert!(
        body.contains("clamp(exponent, FRESNEL_POWER_MIN, FRESNEL_POWER_MAX)"),
        "the authored-value clamp must be kept"
    );
}

/// #3574 / REN-2026-08-30-D17-01 — the per-light early-out in `triangle.frag`
/// must agree with the set of lobes evaluated below it. The #1147 Phase 2b
/// subsurface block is driven by `max(-dot(N, L), 0.0)`, non-zero only where
/// `rawNdotL < 0` — exactly the half-space on which the three Bethesda gate
/// terms are identically zero for a `MAT_FLAG_TRANSLUCENCY`-only material
/// (the flags are disjoint on real content). Without a translucency term in
/// the gate the loop `continue`d on every fragment that block could shade, so
/// the whole feature emitted zero on 100% of loaded content while `mat.dump`
/// and `viewMaterialLobe` both reported it live. Nothing else in the suite can
/// see this: both blocks are independently correct, the defect is their
/// control-flow ordering.
#[test]
fn translucency_drives_the_per_light_contribution_gate() {
    let frag = include_str!("../../../shaders/triangle.frag");

    let start = frag
        .find("float rawNdotL = dot(N, L);")
        .expect("triangle.frag must compute rawNdotL in the cluster light loop");
    let end = frag[start..]
        .find("if (contribution < 0.001) {")
        .expect("triangle.frag must early-out on the contribution gate")
        + start;
    let gate = &frag[start..end];

    assert!(
        gate.contains("MAT_FLAG_TRANSLUCENCY"),
        "the per-light contribution gate must include a translucency term, or the \
         Phase 2b subsurface block below it is unreachable — the gate `continue`s on \
         exactly the back-facing half-space that block exists to shade. See #3574."
    );
    assert!(
        gate.contains("max(-rawNdotL, 0.0)"),
        "the gate's translucency term must be driven by the same back-side `-N·L` the \
         Phase 2b block uses; a term that is zero wherever the block is non-zero \
         re-orphans it. See #3574."
    );
    assert!(
        gate.contains("sssGate) * atten;"),
        "the translucency term must actually reach `contribution` — computing it and \
         dropping it out of the `max(...)` fold is the same bug. See #3574."
    );

    // And the block it feeds must still be there, driven by that same term.
    // #4946 moved it into `shadowableLightRadiance`, whose `rawNdotL` is the
    // same `dot(N, L)` the gate folds.
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    assert!(
        lighting.contains("float backDotL = max(-rawNdotL, 0.0);"),
        "the Phase 2b subsurface block's driver moved — re-derive the gate term to match"
    );
}

/// #4946 / REN-D10-2026-09-27-01 — the #1147 Phase 2b translucency lobe is a
/// direct-light lobe, so it must be evaluated inside `shadowableLightRadiance`
/// with the Skyrim back-light lobe. Only there do ReSTIR selection, finalize
/// visibility and the legacy WRS subtraction all see it. It used to be added
/// to `Lo` in the cluster loop from `lightColor * atten`, with no visibility
/// term for any light, the sun included: foliage in a building's shadow kept
/// full sun transmission, and a lamp behind a wall lit the far side's SSS.
/// #5192 refinement: it folds into the function's TRANSMISSION half. #5249
/// refinement: that half is shadowed by its own trace, which skips the
/// receiver's instance (the shared light-side ray self-occludes inside a
/// closed body for exactly these rawNdotL < 0 lobes) — so the #4946
/// wall-bleed stays closed without zeroing the lobe on closed meshes.
#[test]
fn translucency_lobe_is_shadowed_with_the_other_direct_lobes() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let body = lighting
        .split_once("vec3 shadowableLightRadiance(")
        .expect("lighting.glsl must define shadowableLightRadiance")
        .1;
    let body = &body[..body
        .find("return brdfReflection * unshadowedRadiance;")
        .expect("shadowableLightRadiance must return brdfReflection * unshadowedRadiance")];
    let back = body
        .find("bethesdaBackFactor(mat, rawNdotL)")
        .expect("the back-light lobe must stay in shadowableLightRadiance");
    let sss = body
        .find("(mat.materialFlags & MAT_FLAG_TRANSLUCENCY) != 0u")
        .expect("the translucency lobe must be evaluated in shadowableLightRadiance (#4946)");
    assert!(back < sss, "the translucency lobe belongs beside the back-light lobe");
    assert!(
        body[sss..].contains("brdfTransmission += sssTint"),
        "the translucency lobe must fold into the transmission half, which \
         every consumer sees through the #5192 split"
    );

    let frag = include_str!("../../../shaders/triangle.frag");
    assert!(
        !frag.contains("unshadowedRadiance"),
        "triangle.frag must not rebuild an unshadowed per-light radiance; every direct \
         lobe goes through shadowableLightRadiance (#4946)"
    );
    assert!(
        !frag.contains("float thicknessShape"),
        "the translucency lobe must not be duplicated back into triangle.frag (#4946)"
    );
}

/// #3575 / REN-2026-08-30-D17-02 — both shadow-sampling arms must size the
/// soft-shadow emitter disk from `lights[i].params.y`, the canonical source
/// radius `Emitter::from_legacy_world_units` derives once at the translation
/// boundary and clamps to `[1, 32]` units. They used to re-derive it as
/// `position_radius.w * 0.025`, where `.w` is the CULL radius — uploaded as
/// `range * LEGACY_LIGHT_CULL_RANGE_MULTIPLIER` (2.0) and undone again inside
/// `pointSpotAtten`. The two formulas agree only in the unclamped middle
/// (`range * 2.0 * 0.025 == range * 0.05`): the shader had no ceiling, so a
/// 4096-unit worldspace light got a 204.8-unit disk against a canonical 32,
/// and volumetric combustion lights — the one emitter class for which someone
/// computed a real physical `(3V/4pi)^(1/3)` radius — came out up to 7.5x too
/// soft, with the old 1.5-unit floor alone already exceeding their canonical
/// value. It also let a pure cull-window tunable silently own penumbra width.
///
/// `params.y` is the same field `pointSpotAtten` reads as `sourceRadius` and
/// `traceShadowTransmittanceDetailed` receives as `emitterRadius`, so this
/// makes all three agree. The two arms are byte-identical copies, so the pin
/// checks both.
#[test]
fn soft_shadow_disk_reads_the_canonical_source_radius_not_the_cull_radius() {
    let frag = include_str!("../../../shaders/triangle.frag");

    let sites: Vec<&str> = frag
        .match_indices("float lightDiskRadius =")
        .map(|(i, _)| {
            let end = frag[i..].find(';').expect("declaration must terminate") + i;
            &frag[i..end]
        })
        .collect();
    assert_eq!(
        sites.len(),
        2,
        "expected the ReSTIR and legacy-WRS shadow arms to be the only \
         `lightDiskRadius` sites, found {}: {sites:?}",
        sites.len()
    );
    for site in &sites {
        assert!(
            site.contains("lights[i].params.y"),
            "soft-shadow disk site `{site}` must read the canonical source radius \
             `lights[i].params.y` — see #3575"
        );
        assert!(
            !site.contains("radius * 0.025"),
            "soft-shadow disk site `{site}` went back to re-deriving the emitter size \
             from the CULL radius `position_radius.w`. That is 2x the authored range \
             (LEGACY_LIGHT_CULL_RANGE_MULTIPLIER), has no 32-unit ceiling, and makes a \
             culling tunable own shadow softness. See #3575."
        );
    }
}

/// #3620 / REN-2026-08-30-D18-03 — `pathEnvironmentRadiance`'s #3162
/// irradiance-units comment justifies leaving `skyTint` out of the `1/PI`
/// conversion. Its evidence used to be a `skyColor = skyTint.rgb` "background
/// write" in `triangle.frag`, which does not exist: #3323 rewrote that line to
/// `skyColor = exteriorSkyTint.rgb`, and it was never a background write but
/// the glass window-portal escape — a branch whose own comment warns it must
/// not be generalised, so a reader chasing the citation to confirm the units
/// invariant landed in the one place the codebase calls a special case. The
/// units argument itself is sound; only the citation had rotted. Pin the
/// evidence it now points at, so the same drift is caught rather than reviewed.
#[test]
fn path_environment_radiance_cites_live_sky_tint_evidence() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let frag = include_str!("../../../shaders/triangle.frag");
    let raytrace = include_str!("../../../shaders/include/raytrace.glsl");

    assert!(
        !lighting.contains("skyTint.rgb` background write"),
        "the retired `skyColor = skyTint.rgb` background-write citation came back — \
         no such line exists at HEAD (#3620)"
    );
    assert!(
        !frag.contains("skyColor = skyTint.rgb"),
        "if triangle.frag really regained a `skyColor = skyTint.rgb` write, the #3620 \
         comment fix needs revisiting rather than this assertion relaxing"
    );

    // The radiance-space evidence the comment now cites must actually be there,
    // in both consumers.
    const MISS_BLEND: &str = "skyTint.xyz * 0.5 + sceneFlags.yzw * 0.5";
    assert!(
        frag.contains(MISS_BLEND),
        "triangle.frag must still consume skyTint directly as radiance in the RT-miss \
         blend — that is what the units comment cites (#3620)"
    );
    assert!(
        raytrace.contains(MISS_BLEND),
        "raytrace.glsl's `missCol` twin must still consume skyTint the same way (#3620)"
    );
}

/// #2244 — `sampleDalcCube` returns authored directional irradiance. A
/// bounded path that escapes the TLAS consumes environment radiance, so the
/// DALC branch needs the Lambertian irradiance-to-radiance conversion.
#[test]
fn bounded_path_converts_dalc_irradiance_to_environment_radiance() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    assert!(
        lighting.contains("return sampleDalcCube(rayDir) * (1.0 / PI);"),
        "bounded path DALC escape must convert irradiance to radiance"
    );
    assert!(
        !lighting.contains("return sampleDalcCube(rayDir);"),
        "raw DALC irradiance must not feed the path radiance term"
    );
}

/// #2472 — `sceneFlags.yzw` (XCLL cell ambient) is the DALC arm's sibling
/// irradiance source in `pathEnvironmentRadiance` and must take the same
/// `1.0 / PI` conversion in every arm — the sky-mix (exterior) arm, the
/// interior non-DALC fallback arm here, and the reflection-miss sibling in
/// `triangle.frag`. #2244 fixed only the DALC arm, leaving a Skyrim-vs-
/// FO3/FNV ~π× ambient gap on the indirect path.
#[test]
fn bounded_path_converts_scene_flags_ambient_to_environment_radiance_in_every_arm() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    // SKYAL renamed the sky-side operand: it is now `skyRadiance`, which is
    // the baked sky cubemap when present and `skyTint.xyz` when not. Both
    // are already-rendered radiance, so the invariant this pins is unchanged
    // — only `sceneFlags.yzw` (authored irradiance) needs the 1/PI.
    assert!(
        lighting.contains("mix(sceneFlags.yzw * (1.0 / PI), skyRadiance, skyWeight)"),
        "exterior sky-mix arm must convert sceneFlags.yzw to radiance before mixing \
         with the sky term"
    );
    // ...and both things `skyRadiance` can be must stay on the radiance side
    // of that conversion. A `/ PI` appearing here would double-convert the
    // sky, which is the mirror image of the #2472 bug this test exists for.
    let sky_radiance_assignment = lighting
        .split_once("vec3 skyRadiance =")
        .expect("the exterior arm still names its sky term `skyRadiance`")
        .1
        .split_once(';')
        .expect("that assignment is still terminated")
        .0;
    assert!(
        sky_radiance_assignment.contains("exteriorSkyRadianceOr(rayDir, skyTint.xyz)")
            && !sky_radiance_assignment.contains("PI"),
        "skyRadiance must be the gated cubemap sample with skyTint as its fallback, both \
         already radiance — got `{sky_radiance_assignment}`"
    );
    // #4292 — the cubemap half of `skyRadiance` now comes from the shared
    // `exteriorSkyRadianceOr` helper, so its radiance-side invariant is
    // pinned there: the raw sample, unconverted.
    let bindings = include_str!("../../../shaders/include/bindings.glsl");
    let helper_body = bindings
        .split_once("vec3 exteriorSkyRadianceOr(vec3 direction, vec3 fallback, float roughness) {")
        .expect("bindings.glsl still defines exteriorSkyRadianceOr")
        .1
        .split_once("\n}")
        .expect("exteriorSkyRadianceOr is still terminated")
        .0;
    assert!(
        helper_body.contains("textureLod(skyCube, direction, lod).rgb") && !helper_body.contains("PI"),
        "exteriorSkyRadianceOr must return the cubemap sample as radiance — got `{helper_body}`"
    );
    assert!(
        lighting.contains("return sceneFlags.yzw * (1.0 / PI) * 0.5;"),
        "interior non-DALC fallback arm must convert sceneFlags.yzw to radiance"
    );

    let frag = include_str!("../../../shaders/triangle.frag");
    assert!(
        frag.contains("sceneFlags.yzw * (1.0 / PI);"),
        "triangle.frag's reflection-miss ambientFallback must convert sceneFlags.yzw to radiance"
    );
}

/// Ambient-cube interpolation must conserve irradiance for unit normals.
///
/// Linear `abs(N)` weights sum to as much as sqrt(3), which made diagonal
/// normal-map texels visibly brighter than axis-aligned texels after interior
/// XCLL cubes were connected. Squared components form a partition of unity.
#[test]
fn directional_ambient_cube_uses_energy_conserving_squared_normal_weights() {
    let math = include_str!("../../../shaders/include/math_common.glsl");

    assert!(
        math.contains("vec3 n2 = N * N;"),
        "directional ambient cube must weight faces by squared normal components"
    );
    assert!(
        !math.contains("vec3 pw = max(N, vec3(0.0));"),
        "linear abs-normal cube weights inflate diagonal irradiance"
    );
}

/// Authored DALC/XCLL ambient replaces the legacy synthetic point-light fill.
///
/// Running both made the unshadowed fallback wash across the directional,
/// AO-modulated room lighting and visibly erase shadow contrast.
#[test]
fn triangle_frag_has_no_unshadowed_point_light_ambient_fill() {
    let frag = include_str!("../../../shaders/triangle.frag");

    assert!(
        !frag.contains("LIGHT_AMBIENT_FILL_FACTOR") && !frag.contains("lightAmbientFill"),
        "point/spot ambient fill bypasses N·L, visibility, and AO and must not return"
    );
}

/// XCLL directional colour is a physical key, distinct from XCLL/DALC
/// ambient irradiance. It must not regain a type-specific shader bypass.
#[test]
fn triangle_frag_has_no_unshadowed_xcll_directional_fill() {
    let frag = include_str!("../../../shaders/triangle.frag");
    let lighting = include_str!("../../../shaders/include/lighting.glsl");

    assert!(!frag.contains("INTERIOR_FILL_AMBIENT_FACTOR"));
    assert!(!frag.contains("lightType > 2.5"));
    assert!(!lighting.contains("lightType > 2.5"));
}

#[allow(clippy::assertions_on_constants)] // MAX_SHADED_HITS >= 2 is a const pin on the shader ceiling (RLT-GI-001)
#[test]
fn bounded_path_lights_two_diffuse_vertices_at_tiers_two_and_three() {
    use crate::shader_constants::MAX_SHADED_HITS;
    use crate::vulkan::scene_buffer::ray_budget::AdaptiveRayBudget;

    // M-LIGHT RLT-GI-001 — the floor the existing ceiling pin above cannot
    // see: dropping tier 2 to one shaded hit, or lowering tier 3 and
    // MAX_SHADED_HITS together to one, passed every other test. Raster mode
    // must evaluate light at two or more diffuse vertices at tiers 2 and 3,
    // so ROADMAP's stale "1 in raster mode" cannot become true again.
    assert!(MAX_SHADED_HITS >= 2, "the shader ceiling must allow two lit vertices");
    for tier in [2, 3] {
        let budget = AdaptiveRayBudget::settings_for_tier(tier);
        assert!(
            budget.max_shaded_hits >= 2,
            "tier {tier} lights {} path vertices; RLT-GI-001 requires >= 2",
            budget.max_shaded_hits
        );
        assert!(
            budget.max_path_segments >= 2,
            "tier {tier} allows {} path segments; two lit vertices need >= 2",
            budget.max_path_segments
        );
    }
    let frag = crate::MAIN_PASS_SOURCE;
    let bounces = frag
        .split("const int MAX_DIFFUSE_BOUNCES = ")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .and_then(|value| value.trim().parse::<u32>().ok())
        .expect("triangle.frag declares MAX_DIFFUSE_BOUNCES");
    assert!(bounces >= 2, "MAX_DIFFUSE_BOUNCES = {bounces}; RLT-GI-001 requires >= 2");
}

/// Quality work may change the estimator, but the accepted #2161 cost point is
/// still a six-segment path with two diffuse events. Specular/glass transport
/// fits inside the same segment ceiling and must not silently expand the
/// worst-case ray-query budget.
#[test]
fn bounded_path_preserves_the_accepted_segment_and_diffuse_budgets() {
    use crate::shader_constants::{MAX_PATH_SEGMENTS, MAX_SHADED_HITS};
    use crate::vulkan::scene_buffer::ray_budget::AdaptiveRayBudget;

    // #3879 — assert the CPU/GPU *relationship*, not the shader's source
    // text. The old form (`frag.contains("const int MAX_PATH_SEGMENTS = 6;")`)
    // never named `settings_for_tier`, so raising a tier-3 value was a
    // silent no-op: the shader clamped the upload back down to its own
    // literal and this test stayed green because the shader had not changed.
    let top = AdaptiveRayBudget::settings_for_tier(3);
    assert_eq!(
        top.max_path_segments, MAX_PATH_SEGMENTS,
        "the tier-3 segment budget must equal the shader-side ceiling it is \
         clamped against, or raising one silently does nothing"
    );
    assert_eq!(
        top.max_shaded_hits, MAX_SHADED_HITS,
        "the tier-3 shaded-hit budget must equal the shader-side ceiling"
    );

    // The structural shape of the bounded loop still matters: both the hard
    // compile-time ceiling and the adaptive runtime limit must be enforced,
    // and no uploaded value may exceed the ceiling.
    let frag = crate::MAIN_PASS_SOURCE;
    assert!(
        frag.contains("const int MAX_DIFFUSE_BOUNCES = 2;"),
        "the accepted two-diffuse-event color-bleed path must remain enabled"
    );
    assert!(
        frag.contains("for (int segment = 0; segment < int(MAX_PATH_SEGMENTS); ++segment)")
            && frag.contains("if (segment >= pathSegmentLimit) break;"),
        "bounded path must enforce both the hard and adaptive segment ceilings"
    );
    assert!(
        frag.contains("if (shadedHits < min(int(MAX_SHADED_HITS), shadedHitLimit))"),
        "glossy chains must not expand the accepted local-light shadow-query ceiling"
    );

    // Every tier must fit under the ceiling, not just tier 3.
    for tier in 0..=3 {
        let s = AdaptiveRayBudget::settings_for_tier(tier);
        assert!(
            s.max_path_segments <= MAX_PATH_SEGMENTS && s.max_shaded_hits <= MAX_SHADED_HITS,
            "tier {tier} exceeds a shader-side ceiling and would be clamped"
        );
    }
}

/// #2810 (REN-D17-08) — the #1250 isotropic-degeneracy contract, checked
/// numerically rather than by string mirror.
///
/// `distributionGGXAniso` documents that it "reduces exactly to
/// `distributionGGX` when ax == ay". That is the property which lets the
/// anisotropic lobe be the single NDF for both cases, so every legacy
/// isotropic material keeps its exact pre-#1250 appearance. The reduction
/// is not free algebra — it holds only because H is a unit vector in
/// tangent space (`HdotX² + HdotY² + NdotH² = 1`), which lets
///
///   `HdotX²/a² + HdotY²/a² + NdotH²`  collapse to  `(1 + NdotH²(a²-1))/a²`
///
/// i.e. the isotropic `denom` scaled by `1/a²`, whose square then cancels
/// against the `ax·ay = a²` prefactor. A future edit that drops the `ax*ay`
/// prefactor, or squares `ax`/`ay` one time too many/few, breaks the
/// identity while still compiling and still looking plausible — and this
/// lobe has no CPU producer (`anisotropic` is reachable only through
/// `mat.set`, see #2514), so nothing would catch it by eyeball either.
///
/// Ports both GLSL bodies verbatim so a divergence in either is caught.
#[test]
fn anisotropic_ggx_reduces_to_the_isotropic_ndf_at_zero_anisotropy() {
    const PI: f64 = std::f64::consts::PI;
    const FRAC_PI_4: f64 = std::f64::consts::FRAC_PI_4;

    // Verbatim ports of `include/pbr.glsl`.
    fn distribution_ggx(n_dot_h: f64, roughness: f64) -> f64 {
        let a = roughness * roughness;
        let a2 = a * a;
        let denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
        a2 / (PI * denom * denom)
    }
    fn distribution_ggx_aniso(n_dot_h: f64, h_dot_x: f64, h_dot_y: f64, ax: f64, ay: f64) -> f64 {
        let ax2 = ax * ax;
        let ay2 = ay * ay;
        let denom = h_dot_x * h_dot_x / ax2 + h_dot_y * h_dot_y / ay2 + n_dot_h * n_dot_h;
        1.0 / (PI * ax * ay * denom * denom)
    }
    fn derive_ax_ay(roughness: f64, anisotropic: f64) -> (f64, f64) {
        let alpha = roughness * roughness;
        let aniso = anisotropic.clamp(0.0, 1.0);
        let aspect = (1.0 - aniso * 0.9).sqrt();
        (
            (0.025f64 * 0.025).max(alpha / aspect),
            (0.025f64 * 0.025).max(alpha * aspect),
        )
    }

    // Sweep roughness above the `0.025² in α-units` floor so `deriveAxAy`
    // returns the unclamped `alpha` and the identity is exercised rather
    // than the floor. roughness ≥ 0.025 ⇒ alpha = roughness² ≥ 0.025².
    for &roughness in &[0.025, 0.05, 0.1, 0.25, 0.5, 0.75, 1.0] {
        let (ax, ay) = derive_ax_ay(roughness, 0.0);
        assert!(
            (ax - ay).abs() < 1e-15,
            "anisotropic=0 must give ax == ay (roughness {roughness}): {ax} vs {ay}"
        );

        // Sample unit half-vectors in tangent space: the identity depends
        // on `HdotX² + HdotY² + NdotH² == 1`.
        for &n_dot_h in &[0.05, 0.2, 0.5, 0.8, 0.95, 1.0] {
            let tangential = (1.0f64 - n_dot_h * n_dot_h).max(0.0).sqrt();
            for &phi in &[0.0, 0.3, FRAC_PI_4, 1.2, PI / 2.0] {
                let h_dot_x = tangential * phi.cos();
                let h_dot_y = tangential * phi.sin();

                let iso = distribution_ggx(n_dot_h, roughness);
                let aniso = distribution_ggx_aniso(n_dot_h, h_dot_x, h_dot_y, ax, ay);
                let rel = (aniso - iso).abs() / iso.max(1e-300);
                assert!(
                    rel < 1e-9,
                    "anisotropic NDF must reduce to the isotropic NDF at anisotropic=0 \
                     (roughness {roughness}, NdotH {n_dot_h}, phi {phi}): \
                     iso {iso}, aniso {aniso}, rel err {rel}"
                );
            }
        }
    }

    // The ported bodies must stay in lockstep with the GLSL they mirror.
    let pbr = include_str!("../../../shaders/include/pbr.glsl");
    assert!(
        pbr.contains("return 1.0 / (PI * ax * ay * denom * denom);"),
        "distributionGGXAniso's `ax*ay` prefactor is what cancels the `1/a²` in the \
         collapsed denominator — dropping it silently breaks the #1250 reduction"
    );
    assert!(
        pbr.contains("float denom = HdotX * HdotX / ax2 + HdotY * HdotY / ay2 + NdotH * NdotH;"),
        "distributionGGXAniso's denominator drifted from the form the reduction assumes"
    );
    assert!(
        pbr.contains("return a2 / (PI * denom * denom);"),
        "distributionGGX (isotropic) drifted; the degeneracy target changed"
    );
}

/// #2810 (REN-D17-08) — the #1254 anisotropic clamp.
///
/// `deriveAxAy` clamps `anisotropic` to [0, 1] before `sqrt(1 - 0.9·a)`.
/// Without it an authored value > 1.0 (defense-in-depth against a future
/// BGSM v9+ / Starfield `.mat` importer that forwards unclamped data)
/// makes the radicand negative → `ax`/`ay` NaN → `distributionGGXAniso`
/// NaN → black/undefined fragment. Negative inputs shrink `ax` below the
/// intended floor. Pinned both numerically and at the source, since the
/// guard is one line that a cleanup pass could plausibly delete.
#[test]
fn derive_ax_ay_clamps_anisotropic_against_nan_and_floor_escape() {
    let pbr = include_str!("../../../shaders/include/pbr.glsl");

    assert!(
        pbr.contains("float aniso = clamp(anisotropic, 0.0, 1.0);")
            && pbr.contains("float aspect = sqrt(1.0 - aniso * 0.9);"),
        "deriveAxAy must clamp `anisotropic` to [0,1] BEFORE the sqrt (#1254) — an \
         authored value > 1 otherwise makes the radicand negative and NaNs the lobe"
    );
    assert!(
        !pbr.contains("sqrt(1.0 - anisotropic * 0.9)"),
        "the sqrt must consume the clamped `aniso`, never the raw `anisotropic` (#1254)"
    );
    // The α-units floor is the other half of the contract — it mirrors
    // `specularAaRoughness`'s effective roughness ≥ 0.025 (see #2471 and
    // the #1250 closeout, which deferred the "drop to 0.001" suggestion).
    assert!(
        pbr.contains("ax = max(0.025 * 0.025, alpha / aspect);")
            && pbr.contains("ay = max(0.025 * 0.025, alpha * aspect);"),
        "deriveAxAy's 0.025² α-units floor must survive — it preserves the \
         BSLightingShader gloss-cap behaviour (#1250 closeout / #2471)"
    );

    // #2806 — the specular-AA filter must cap the ADDED kernel term, not
    // only the sum. Filament's `normalFiltering()` computes
    // `kernelRoughness = min(2.0 * variance, threshold)` and saturates
    // afterwards; this shader clamped the sum alone, so a single
    // high-frequency-normal fragment (foliage cutout, chain-link, fine
    // grating) could drive an authored-polished surface to roughness = 1.0
    // in one step and carry that into the anisotropic lobe via `deriveAxAy`.
    assert!(
        pbr.contains("min(2.0 * variance, SPECULAR_AA_THRESHOLD)"),
        "specularAaRoughness must cap the kernel term before adding it \
         (Filament `normalFiltering()`); clamping only the sum lets one \
         aliasing fragment saturate roughness to 1.0 (#2806)"
    );
    assert!(
        pbr.contains("#define SPECULAR_AA_VARIANCE")
            && pbr.contains("#define SPECULAR_AA_THRESHOLD"),
        "both specular-AA coefficients must be named and citable — every \
         neighbouring constant in this file is, and the bare literals were \
         indistinguishable from arbitrary ones (#2806)"
    );
    assert!(
        !pbr.contains("0.25 * (dot(dNdx, dNdx)"),
        "the variance coefficient must go through SPECULAR_AA_VARIANCE, not \
         a re-inlined literal (#2806)"
    );

    // Numeric: the capped filter must be monotonic in variance, must leave
    // a smooth surface smooth at zero variance, and must NOT reach the GGX
    // ceiling from the kernel alone however badly the normal aliases.
    fn filtered_roughness(roughness: f64, variance_sum: f64) -> f64 {
        const VARIANCE: f64 = 0.25;
        const THRESHOLD: f64 = 0.2;
        let kernel = (2.0 * VARIANCE * variance_sum).min(THRESHOLD);
        let alpha2 = (roughness * roughness).powi(2);
        (alpha2 + kernel).clamp(0.025f64.powi(4), 1.0).sqrt().sqrt()
    }
    let polished = 0.05;
    assert!(
        (filtered_roughness(polished, 0.0) - polished).abs() < 1e-6,
        "zero normal variance must return the authored roughness untouched"
    );
    let mut previous = filtered_roughness(polished, 0.0);
    for &variance_sum in &[0.01, 0.1, 1.0, 10.0, 1.0e6] {
        let filtered = filtered_roughness(polished, variance_sum);
        assert!(
            filtered >= previous,
            "filtered roughness must be monotonic in normal variance"
        );
        assert!(
            filtered < 0.9,
            "the kernel cap must keep an authored-polished surface off the \
             GGX ceiling however badly its normal aliases; variance_sum \
             {variance_sum} gave {filtered} (#2806)"
        );
        previous = filtered;
    }

    // Numeric: out-of-range inputs must stay finite and ordered.
    fn derive_ax_ay(roughness: f64, anisotropic: f64) -> (f64, f64) {
        let alpha = roughness * roughness;
        let aniso = anisotropic.clamp(0.0, 1.0);
        let aspect = (1.0 - aniso * 0.9).sqrt();
        (
            (0.025f64 * 0.025).max(alpha / aspect),
            (0.025f64 * 0.025).max(alpha * aspect),
        )
    }
    for &anisotropic in &[-5.0, -1.0, -0.001, 0.0, 0.5, 1.0, 1.001, 2.0, 1e6] {
        let (ax, ay) = derive_ax_ay(0.5, anisotropic);
        assert!(
            ax.is_finite() && ay.is_finite(),
            "anisotropic {anisotropic} produced a non-finite lobe: ax {ax}, ay {ay}"
        );
        assert!(
            ax >= 0.025 * 0.025 && ay >= 0.025 * 0.025,
            "anisotropic {anisotropic} escaped the α-units floor: ax {ax}, ay {ay}"
        );
        // `aspect ≤ 1` for every clamped input, so the tangent axis is
        // never the narrower of the two.
        assert!(
            ax >= ay - 1e-15,
            "ax must remain the stretched axis for anisotropic {anisotropic}: {ax} < {ay}"
        );
    }
}

/// The Rust field list and the GLSL field list must declare the same
/// members in the same order. Catches the case the size pin cannot: a
/// same-width reorder (swapping `layer_normal_index` and
/// `layer_specular_index`) keeps the struct 96 B while every tile samples
/// its normal maps as specular and vice versa.
#[test]
fn gpu_terrain_tile_glsl_and_rust_fields_stay_in_lockstep() {
    // #7152 — the struct moved to `terrain_tile.glsl`, which `bindings.glsl`
    // and `terrain_patch.comp` both include.
    const TERRAIN_TILE_GLSL: &str = include_str!("../../../shaders/include/terrain_tile.glsl");
    const GPU_TYPES_RS: &str = include_str!("gpu_types.rs");

    // #3564 — terrain_tile.glsl is the only declaration today; pin that so a
    // second mirror cannot appear outside this comparison.
    assert_mirror_list_is_complete(
        "struct GpuTerrainTile",
        &[("include/terrain_tile.glsl", TERRAIN_TILE_GLSL)],
        "#2463 / #3564",
    );

    let glsl = strip_struct_body(
        extract_struct_body(TERRAIN_TILE_GLSL, "struct GpuTerrainTile")
            .expect("include/terrain_tile.glsl must declare `struct GpuTerrainTile`"),
    );
    let glsl_fields: Vec<String> = glsl
        .iter()
        .filter_map(|line| {
            // `uint layerDiffuseIndex[8];` → `layerdiffuseindex`
            let name = line.split_whitespace().nth(1)?;
            let name = name.split('[').next()?.trim_end_matches(';');
            Some(name.to_ascii_lowercase().replace('_', ""))
        })
        .collect();

    let rust_fields: Vec<String> =
        parse_rust_struct_fields(GPU_TYPES_RS, "pub struct GpuTerrainTile")
            .iter()
            .map(|f| f.to_ascii_lowercase().replace('_', ""))
            .collect();

    assert_eq!(
        rust_fields.len(),
        22,
        "GpuTerrainTile gained or lost a Rust field ({rust_fields:?}) — update the \
         GLSL mirror in include/terrain_tile.glsl, the 240 B size pin, and the offset \
         pin above together (#2463). It was 3 fields / 96 B until #4057 added \
         §12.5's terrain receiver, 9 / 160 B until #4903 added the base \
         affinity lane, 13 / 176 B until #6195 added the height handles, \
         14 / 208 B until #6197 added the parallax settings, 18 / 224 B until \
         TSD-4.3 added the four patch-geometry lanes."
    );
    assert_eq!(
        glsl_fields, rust_fields,
        "GpuTerrainTile GLSL/Rust field lists diverged (GLSL {glsl_fields:?} vs Rust \
         {rust_fields:?}). The SSBO is sized and memcpy'd with the RUST stride while \
         the shader indexes with the GLSL one, so drift here corrupts terrain splat \
         texture indices on every exterior cell with nothing failing (#2463)."
    );
}

/// Regression for #2916 (REN-D2-01) — every secondary-ray terminus must
/// derive its surface colour through `rayHitAlbedo` (`texel × mat.diffuse*`,
/// plus the decal/tint/inner-layer/dark/detail roles composed since #3902),
/// never through `GpuInstance.avgAlbedo*`.
///
/// `avg_albedo_*` stopped being the material tint at #1628 (`93add433`):
/// `draw.rs` now uploads `draw_cmd.avg_albedo * handle_avg_rgb(texture)`,
/// i.e. `diffuse_color × the diffuse texture's MEAN texel`. The IOR
/// refraction terminus in `triangle.frag` still multiplied its own
/// `textureLod` sample by that value, so the texture entered the product
/// twice and everything seen through refractive glass rendered ~2–5× too
/// dark relative to the same surface seen directly or in a mirror.
///
/// This is pinned as a source assertion rather than a numeric one because
/// the failure is invisible to every runtime harness available: the
/// `--cornell` reference scene is untextured, and `handle_avg_rgb` returns
/// `None` for untextured handles, which collapses the double-multiply to
/// identity on exactly that content.
#[test]
fn refraction_terminus_tints_through_ray_hit_albedo_not_instance_avg_albedo() {
    let src = include_str!("../../../shaders/triangle.frag");

    assert!(
        src.contains("vec3 tColor = rayHitAlbedo(tMat, tUV, tAlbedo, refrMip, dbgFlags);"),
        "the IOR refraction terminus must tint its texel sample with the hit \
         material's own diffuse colour via rayHitAlbedo, the same helper \
         traceReflection / the GI bounce / traceWaterRay / \
         traceShadowTransmittance all use (#2916)"
    );

    // The prohibition is the load-bearing half: avgAlbedo may still be
    // *mentioned* in commentary, but no executable read of the field may
    // remain in this shader. `caustic_splat.comp` is the field's remaining
    // legitimate consumer (set 0, not migrated) and is out of scope here.
    let executable: String = src
        .lines()
        .map(str::trim_start)
        .filter(|l| !l.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !executable.contains("avgAlbedo"),
        "triangle.frag must not read GpuInstance.avgAlbedo* — since #1628 the \
         field is `diffuse_color × texel-mean`, so multiplying a sampled texel \
         by it counts the texture twice (#2916)"
    );
}

// ── CPU→GPU light-boundary sibling pairs (#3575 / #3232 bug class) ──
//
// `GpuLight` carries three quantities that each have a near-identical
// sibling on the CPU side, and every recurrence of this bug class so far was
// a consumer or producer reaching for the wrong half: #3575 sized the
// soft-shadow disk off the 2x-inflated cull radius instead of the canonical
// source radius, and #3232 rotated a placed NIF light's position by its
// REFR rotation but not its direction. Both presented as visual artifacts
// someone happened to notice, months apart.
//
// `soft_shadow_disk_reads_the_canonical_source_radius_not_the_cull_radius`
// above pins #3575's two sites in `triangle.frag`. The tests below pin the
// class rather than the site: no shader anywhere may fabricate an emitter
// size from `position_radius.w`, and no shader may recover the authored
// influence range from it except through the one shared multiplier the
// upload used. The producer half of the position/direction pair is pinned
// CPU-side by `spawn_nif_lights_rotates_direction_by_reference_rotation`
// (`byroredux/src/cell_loader/nif_light_spawn_gate_tests.rs`).

/// Every GLSL source that reads `GpuLight`. Kept as one list so a new
/// light consumer has a single place to be added to, and so the two pins
/// below cannot silently cover three files while a fourth drifts.
const LIGHT_CONSUMER_SOURCES: &[(&str, &str)] = &[
    (
        "include/lighting.glsl",
        include_str!("../../../shaders/include/lighting.glsl"),
    ),
    (
        "triangle.frag",
        include_str!("../../../shaders/triangle.frag"),
    ),
    (
        "cluster_cull.comp",
        include_str!("../../../shaders/cluster_cull.comp"),
    ),
    (
        "caustic_splat.comp",
        include_str!("../../../shaders/caustic_splat.comp"),
    ),
    (
        "volumetrics_inject.comp",
        include_str!("../../../shaders/volumetrics_inject.comp"),
    ),
    (
        "include/volumetrics_bindings.glsl",
        include_str!("../../../shaders/include/volumetrics_bindings.glsl"),
    ),
    (
        "include/combustion_sources.glsl",
        include_str!("../../../shaders/include/combustion_sources.glsl"),
    ),
    (
        "include/combustion_transport.glsl",
        include_str!("../../../shaders/include/combustion_transport.glsl"),
    ),
];

/// Executable (non-comment) lines of a GLSL source. The prohibitions below
/// are about code, not about commentary explaining why the code is shaped
/// the way it is — the #3575 comment block quotes the forbidden expression
/// verbatim.
fn executable_glsl_lines(src: &str) -> Vec<&str> {
    src.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("//") && !line.starts_with("*"))
        .collect()
}

/// #3575 generalized — `position_radius.w` is the CULL radius
/// (`range x LEGACY_LIGHT_CULL_RANGE_MULTIPLIER`). The emitter's physical
/// size is `params.y`, derived once CPU-side by
/// `Emitter::from_legacy_world_units` as `(range * 0.05).clamp(1.0, 32.0)`
/// and by the procedural emitters as a real physical radius. Scaling `.w`
/// by a small constant reproduces `params.y` only in the unclamped middle;
/// it has no ceiling, disagrees at the floor, and makes a pure culling
/// tunable own shadow softness.
///
/// #3575 fixed the two `triangle.frag` sites and pinned them there. This
/// pins the *class* across every light consumer, so the next shader to want
/// "how big is this lamp" cannot reintroduce the derivation in a file the
/// original pin never looked at.
#[test]
fn no_shader_fabricates_an_emitter_size_from_the_cull_radius() {
    // `.w * k` for a small `k`, in either operand order, however the source
    // spells the read (`lights[i].position_radius.w`, a `radius` local, or
    // an unpacked `Lrad`).
    for (name, src) in LIGHT_CONSUMER_SOURCES {
        for line in executable_glsl_lines(src) {
            for needle in [
                "radius * 0.0",
                "radius * 0.1",
                "0.025 * radius",
                "position_radius.w * 0.",
                "0. * position_radius.w",
            ] {
                assert!(
                    !line.contains(needle),
                    "{name}: `{}` scales the CULL radius down to fabricate an \
                     emitter size. The canonical source radius is \
                     `lights[i].params.y` — see #3575 and the sibling-pair \
                     table on `GpuLight`.",
                    line.trim()
                );
            }
        }
    }
}

/// The authored influence range is the canonical CPU value; the cull radius
/// is what crosses the boundary, because four shaders need it as the
/// cull-window edge. Any shader wanting the authored range back must
/// therefore divide `position_radius.w` by the *same* multiplier
/// `gpu_light_from_emitter` multiplied by.
///
/// Before this pin, four sites spelled that recovery as a bare `0.5`, and
/// one of them (`pointSpotAtten`'s legacy arm) sourced it from
/// `dofParams.z` — a runtime *debug* tunable — so the bench knob for
/// REND-#1451 was the only thing in the tree that knew the upload geometry.
/// Dropping `LEGACY_LIGHT_CULL_RANGE_MULTIPLIER` to 1.5 CPU-side would have
/// left every shader normalizing against the old 2.0 geometry with nothing
/// failing.
#[test]
fn authored_light_range_is_recovered_through_the_shared_cull_multiplier() {
    let glsl_multiplier = crate::shader_constants::LEGACY_LIGHT_CULL_RANGE_MULTIPLIER;
    assert_eq!(
        glsl_multiplier,
        byroredux_core::lighting::LEGACY_LIGHT_CULL_RANGE_MULTIPLIER,
        "the renderer's GLSL-emitted multiplier must be the core constant \
         `gpu_light_from_emitter` uploads with"
    );

    // Both attenuation implementations — `pointSpotAtten` (surface) and
    // `froxelLightAtten` (volumetrics) — recover the authored range twice
    // each: once per attenuation model arm.
    for (name, src, expected_sites) in [
        (
            "include/lighting.glsl",
            include_str!("../../../shaders/include/lighting.glsl"),
            2usize,
        ),
        (
            "volumetrics_inject.comp",
            crate::source_scan::volumetrics_inject_glsl(),
            2usize,
        ),
    ] {
        let executable = executable_glsl_lines(src);
        let sites = executable
            .iter()
            .filter(|line| line.contains("R / LEGACY_LIGHT_CULL_RANGE_MULTIPLIER"))
            .count()
            + executable
                .iter()
                .filter(|line| line.contains("1.0 / LEGACY_LIGHT_CULL_RANGE_MULTIPLIER"))
                .count();
        assert_eq!(
            sites, expected_sites,
            "{name}: expected {expected_sites} recoveries of the authored range \
             through LEGACY_LIGHT_CULL_RANGE_MULTIPLIER, found {sites}. A new \
             attenuation arm must derive it the same way, not re-spell `0.5`."
        );

        for line in &executable {
            let recovers_range = line.contains("authoredRange") || line.contains("kneeFrac");
            assert!(
                !(recovers_range && line.contains("* 0.5")),
                "{name}: `{}` recovers the authored influence range with a bare \
                 `0.5` instead of `/ LEGACY_LIGHT_CULL_RANGE_MULTIPLIER`. That \
                 literal is only correct while the multiplier is exactly 2.0.",
                line.trim()
            );
        }
    }
}

/// Both GPU attenuation arms and the CPU reference
/// (`Emitter::distance_attenuation`, documented as "CPU reference for the
/// distance law implemented by surface and froxel shaders") must agree on
/// what the authored range is when a light's luminous surface is larger
/// than its influence range: `range.max(source_radius)`.
///
/// The inverse-square arms always folded `sourceRadius` in; the legacy
/// arms did not, so the one quantity three implementations were supposed
/// to share had two definitions. Procedural emitters — the ones with a
/// real physical `source_radius` rather than a range-derived one — are
/// exactly the class where the two diverge.
#[test]
fn both_attenuation_arms_clamp_the_authored_range_to_the_source_radius() {
    for (name, src, function) in [
        (
            "include/lighting.glsl",
            include_str!("../../../shaders/include/lighting.glsl"),
            "float pointSpotAtten(",
        ),
        (
            "volumetrics_inject.comp",
            crate::source_scan::volumetrics_inject_glsl(),
            "float froxelLightAtten(",
        ),
    ] {
        let start = src
            .find(function)
            .unwrap_or_else(|| panic!("{name}: no longer declares `{function}`"));
        let body = &src[start..];
        let end = body
            .find("\n}\n")
            .unwrap_or_else(|| panic!("{name}: `{function}` body did not terminate"));
        let body = &body[..end];

        let folds = executable_glsl_lines(body)
            .iter()
            .filter(|line| {
                (line.contains("authoredRange") || line.contains("knee ="))
                    && line.contains("sourceRadius")
            })
            .count();
        assert_eq!(
            folds, 2,
            "{name}: `{function}` must fold `sourceRadius` into the authored \
             range in BOTH model arms, matching \
             `Emitter::distance_attenuation`'s `range.max(source_radius)`; \
             found {folds} of 2."
        );
    }
}

/// #3742 (TD2-2026-08-30-02) — `BLUE_NOISE_RANKS` (the shared 8×8
/// void-and-cluster rank table `composite.frag`'s `preResolveDither` and
/// `volumetrics_inject.comp`'s `blueNoiseRank` both sample) must be
/// declared in exactly one place — `include/blue_noise.glsl` — and both
/// consumers must `#include` it rather than re-declaring their own copy.
/// A re-declaration is exactly the failure mode this consolidation
/// closes: two copies that silently diverge produce correlated banding
/// that looks like a denoiser bug, not a constants bug.
#[test]
fn blue_noise_ranks_is_declared_exactly_once() {
    let header = include_str!("../../../shaders/include/blue_noise.glsl");
    let composite = include_str!("../../../shaders/composite.frag");
    let volumetrics = crate::source_scan::volumetrics_inject_glsl();

    assert!(
        header.contains("const uint BLUE_NOISE_RANKS[64]"),
        "include/blue_noise.glsl must declare BLUE_NOISE_RANKS"
    );
    assert!(
        header.contains("float blueNoiseRankAt(ivec2 pixel)")
            && header.contains("BLUE_NOISE_RANKS.length()"),
        "include/blue_noise.glsl must own the tile indexing and normalisation (#4379)"
    );
    for (name, src) in [
        ("composite.frag", composite),
        ("volumetrics_inject.comp", volumetrics),
    ] {
        assert!(
            !src.contains("const uint BLUE_NOISE_RANKS[64]"),
            "{name} re-declares BLUE_NOISE_RANKS instead of #include-ing \
             include/blue_noise.glsl — the two copies can silently diverge (#3742)"
        );
        assert!(
            src.contains("#include \"include/blue_noise.glsl\""),
            "{name} must #include \"include/blue_noise.glsl\" to reach BLUE_NOISE_RANKS"
        );
        // #4379 — consumers choose a pixel and call the helper; indexing the
        // table themselves is how the `& 7` / `* 8` / `/ 64.0` copies started.
        assert!(
            !src.contains("BLUE_NOISE_RANKS["),
            "{name} indexes BLUE_NOISE_RANKS directly instead of calling blueNoiseRankAt"
        );
    }
}

/// #4348 — the ground-cover candidate-point sequence is defined once, in
/// `include/groundcover_candidate.glsl`, and both the production scatter and
/// the §11.1 bench that times it include that copy instead of re-typing it.
#[test]
fn groundcover_candidate_sequence_is_declared_exactly_once() {
    let shared = include_str!("../../../shaders/include/groundcover_candidate.glsl");
    let scatter = include_str!("../../../shaders/groundcover_scatter.comp");
    let bench = include_str!("../../../shaders/include/groundcover_bench.glsl");
    // The R2 lattice's first plastic-constant coefficient identifies a copy.
    const R2_A1: &str = "0.7548776662466927";

    assert!(
        shared.contains("vec2 byroGcCandidate(uint index, uint seed)") && shared.contains(R2_A1),
        "include/groundcover_candidate.glsl must define byroGcCandidate"
    );
    for (name, src) in [
        ("groundcover_scatter.comp", scatter),
        ("include/groundcover_bench.glsl", bench),
    ] {
        assert!(
            src.contains("#include \"include/groundcover_candidate.glsl\"")
                && src.contains("byroGcCandidate("),
            "{name} must draw its candidates from the shared sequence"
        );
        assert!(
            !src.contains(R2_A1),
            "{name} carries its own copy of the R2 candidate sequence"
        );
    }
}

// ── EXAL ground-cover terrain sampling (#4052) ──────────────────────

/// The literal-offset guard above has a blind spot, and this closes it.
///
/// `rt_hit_shaders_have_no_unsafe_vertex_data_reads` scans for the *literal*
/// offsets `+ 20]` / `+ 21]`. `terrain_sample.glsl` reads those lanes through
/// the generated named constants instead, which is better style and completely
/// invisible to that scan — so a future edit could drop the
/// `unpackUnorm4x8(floatBitsToUint(...))` recovery and the guard would pass.
///
/// Splat lanes are 4× u8 unorm. Read as floats they are NaN or denormal
/// garbage, which reaches the density field as a silently wrong affinity term
/// rather than as a crash.
#[test]
fn named_splat_offset_reads_keep_their_unorm_recovery() {
    let sources = [
        (
            "terrain_sample.glsl",
            include_str!("../../../shaders/include/terrain_sample.glsl"),
        ),
        (
            "triangle.frag",
            include_str!("../../../shaders/triangle.frag"),
        ),
        (
            "groundcover_bench_bake.comp",
            include_str!("../../../shaders/groundcover_bench_bake.comp"),
        ),
    ];
    for (name, src) in sources {
        for (lineno, line) in src.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with("///") {
                continue;
            }
            let reads_named_splat = line.contains("VERTEX_SPLAT0_OFFSET_FLOATS")
                || line.contains("VERTEX_SPLAT1_OFFSET_FLOATS");
            if reads_named_splat && line.contains("vertexData[") {
                assert!(
                    line.contains("unpackUnorm4x8") && line.contains("floatBitsToUint"),
                    "{name}:{}: reads a splat lane by named offset without the \
                     unorm recovery. Splat lanes are 4x u8 unorm, not floats — \
                     `unpackUnorm4x8(floatBitsToUint(vertexData[base + N]))`. \
                     See #575 / SH-1 and #4052.\nLine: {}",
                    lineno + 1,
                    line.trim()
                );
            }
        }
    }
}

/// The terrain grid reaches GLSL from `byroredux_core::math::coord` through
/// `build.rs`. This pins that the checked-in generated header actually carries
/// the current Rust values — the file is committed, so a stale copy survives
/// until something rebuilds, and a stale `LAND_GRID_VERTS` would make the
/// sampler index a different row.
#[test]
fn terrain_grid_constants_reach_glsl_unchanged() {
    let header = include_str!("../../../shaders/include/shader_constants.glsl");
    assert!(
        header.contains(&format!(
            "#define LAND_GRID_VERTS {}u",
            byroredux_core::math::coord::LAND_GRID_VERTS
        )),
        "LAND_GRID_VERTS drifted between core and the generated GLSL header"
    );
    assert!(
        header.contains(&format!(
            "#define LAND_VERTEX_SPACING {:?}",
            byroredux_core::math::coord::LAND_VERTEX_SPACING
        )),
        "LAND_VERTEX_SPACING drifted between core and the generated GLSL header"
    );
    assert!(
        header.contains(&format!(
            "#define EXTERIOR_CELL_UNITS {:?}",
            byroredux_core::math::coord::EXTERIOR_CELL_UNITS
        )),
        "EXTERIOR_CELL_UNITS drifted between core and the generated GLSL header"
    );
}

/// `byroSampleTerrain` inverts the mapping `cell_loader/terrain.rs` used to
/// build the vertices. Getting the **row sign** wrong samples a mirrored row
/// and produces terrain that looks plausible and is wrong, so it is worth a
/// real round-trip rather than only a source scan.
///
/// The forward mapping below is a deliberate test-local transcription of
/// `terrain.rs`'s documented formula:
///
/// ```text
/// bx = origin_x + col * SPACING   -> world X
/// by = origin_y + row * SPACING   -> world -Z   (Z-up -> Y-up flip)
/// ```
///
/// It exists only to validate the inverse, and is not a second production
/// definition of anything.
#[test]
fn terrain_sample_grid_mapping_inverts_the_terrain_builder() {
    use byroredux_core::math::coord::{LAND_GRID_VERTS, LAND_VERTEX_SPACING};

    // Forward: (grid cell, row, col) -> Y-up world XZ, per terrain.rs.
    let forward = |gx: i32, gy: i32, row: usize, col: usize| -> (f32, f32) {
        let origin_x = gx as f32 * byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
        let origin_y = gy as f32 * byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
        let bx = origin_x + col as f32 * LAND_VERTEX_SPACING;
        let by = origin_y + row as f32 * LAND_VERTEX_SPACING;
        (bx, -by) // zup_to_yup: x stays x, y becomes -z
    };
    // Inverse: exactly the two expressions in terrain_sample.glsl.
    let inverse = |origin_xz: (f32, f32), world_xz: (f32, f32)| -> (f32, f32) {
        let fc = (world_xz.0 - origin_xz.0) / LAND_VERTEX_SPACING;
        let fr = (origin_xz.1 - world_xz.1) / LAND_VERTEX_SPACING;
        (fr, fc)
    };

    for (gx, gy) in [(0, 0), (3, 7), (-2, 5), (-11, -4)] {
        let origin_xz = forward(gx, gy, 0, 0);
        for row in [0usize, 1, 16, LAND_GRID_VERTS - 1] {
            for col in [0usize, 1, 16, LAND_GRID_VERTS - 1] {
                let world_xz = forward(gx, gy, row, col);
                let (fr, fc) = inverse(origin_xz, world_xz);
                assert!(
                    (fr - row as f32).abs() < 1e-3,
                    "cell ({gx},{gy}) vertex (row {row}, col {col}): inverse \
                     recovered row {fr}, not {row}. A sign error here samples a \
                     mirrored row."
                );
                assert!(
                    (fc - col as f32).abs() < 1e-3,
                    "cell ({gx},{gy}) vertex (row {row}, col {col}): inverse \
                     recovered col {fc}, not {col}"
                );
            }
        }
    }
}

/// The GLSL must keep using the expressions the round-trip above validated.
/// The sign on the row term is the whole point — `worldXZ.y - cellOriginXZ.y`
/// would compile, run, and mirror the terrain.
#[test]
fn terrain_sampler_keeps_the_validated_grid_expressions() {
    let src = include_str!("../../../shaders/include/terrain_sample.glsl");
    assert!(
        src.contains("float fc = (worldXZ.x - cellOriginXZ.x) / LAND_VERTEX_SPACING;"),
        "column expression changed — re-validate against \
         terrain_sample_grid_mapping_inverts_the_terrain_builder"
    );
    assert!(
        src.contains("float fr = (cellOriginXZ.y - worldXZ.y) / LAND_VERTEX_SPACING;"),
        "row expression changed. The subtraction order is load-bearing: the \
         Z-up -> Y-up flip negates the row axis, so `worldXZ.y - cellOriginXZ.y` \
         silently mirrors every sampled row."
    );
    // Out-of-cell queries must be rejected, not clamped onto the boundary row.
    assert!(
        src.contains("return s;") && src.contains("s.valid = false;"),
        "the out-of-cell early-out disappeared; a clamped sample returns a \
         confident wrong answer for a point in the neighbouring cell"
    );
}

/// Path B must reproduce path A's arithmetic, or the bench compares two
/// different answers and calls the difference a cost.
///
/// Two things are pinned. The inverse mapping has to be the same expression
/// (same row sign — see the guard above), and the fetch has to be at texel
/// *centres*: `(idx + 0.5) / LAND_GRID_VERTS`. Dropping the half-texel biases
/// every sample by half a vertex spacing — 64 units — which still looks like
/// terrain and would show up only as path B being mysteriously "different".
#[test]
fn baked_sampler_matches_path_a_arithmetic() {
    let src = include_str!("../../../shaders/include/terrain_sample.glsl");
    let baked = src
        .split_once("TerrainSample byroSampleTerrainBaked(")
        .expect("terrain_sample.glsl must still define the path-B sampler (#4052)")
        .1;
    assert!(
        baked.contains("float fc = (worldXZ.x - cellOriginXZ.x) / LAND_VERTEX_SPACING;")
            && baked.contains("float fr = (cellOriginXZ.y - worldXZ.y) / LAND_VERTEX_SPACING;"),
        "the baked sampler must invert the grid with the same expressions path A \
         uses, or the two paths sample different points and the bench measures \
         nothing comparable"
    );
    assert!(
        baked.contains("vec2 uv = (vec2(fc, fr) + 0.5) / float(LAND_GRID_VERTS);"),
        "the baked fetch must land on texel centres. `(idx + 0.5) / \
         LAND_GRID_VERTS` is what makes a LINEAR fetch reproduce path A's \
         bilinear blend exactly; without the half-texel every sample is \
         biased by half a vertex spacing"
    );
    assert!(
        baked.contains("s.valid = false;"),
        "the baked sampler must reject out-of-cell queries like path A does. A \
         clamping path B would also read as cheaper, since the reject branch \
         is the one place the two paths can diverge in control flow"
    );
}

/// The bake writes vertex (row, col) into texel (col, row), and
/// `byroSampleTerrainBaked` reads it back as `uv = (fc, fr)` — column on x,
/// row on y. Transposing either half samples the terrain's mirror image
/// across its diagonal, which on real heightmaps is plausible terrain.
#[test]
fn bake_texel_indexing_matches_the_baked_fetch() {
    let bake = include_str!("../../../shaders/groundcover_bench_bake.comp");
    assert!(
        bake.contains("ivec3 texel = ivec3(int(col), int(row), int(layer));"),
        "the bake must write vertex (row, col) to texel (col, row); \
         `byroSampleTerrainBaked` reads column on x and row on y (#4052)"
    );
    assert!(
        bake.contains(
            "uint base = (cells[layer].vertexOffset + row * LAND_GRID_VERTS + col) \
             * VERTEX_STRIDE_FLOATS;"
        ),
        "the bake must index the vertex SSBO with terrain.rs's row-major \
         `row * LAND_GRID_VERTS + col`, offset by the covering instance's \
         vertex_offset"
    );
}

/// Both bench consumers share `include/groundcover_bench.glsl`'s candidate
/// generator. If either ever grew its own copy, the scatter and raster halves
/// would sample different points and the two `ns_sample` columns would stop
/// being comparable — which is the one comparison §4's store-vs-resample
/// trade is decided on.
#[test]
fn both_bench_consumers_share_one_candidate_generator() {
    let common = include_str!("../../../shaders/include/groundcover_bench.glsl");
    assert!(
        common.contains("vec2 benchCandidateWorld(BenchChunk chunk, uint index)"),
        "the shared header must still own the candidate-point generator"
    );
    for (name, src) in [
        (
            "groundcover_bench.comp",
            include_str!("../../../shaders/groundcover_bench.comp"),
        ),
        (
            "groundcover_bench.vert",
            include_str!("../../../shaders/groundcover_bench.vert"),
        ),
    ] {
        assert!(
            src.contains("#include \"include/groundcover_bench.glsl\""),
            "{name} must include the shared bench header rather than restating it"
        );
        assert!(
            src.contains("benchCandidateWorld("),
            "{name} must draw its sample points from the shared generator"
        );
        assert!(
            !src.contains("const float A1"),
            "{name} looks like it grew its own copy of the R2 lattice constants"
        );
    }
}

/// The sink is what stops an optimiser deleting the loads the bench exists to
/// time. It works only because `sinkScale` is a push constant — unknown at
/// compile time — rather than a literal the compiler can fold through.
#[test]
fn the_bench_sink_stays_unfoldable() {
    for (name, src) in [
        (
            "groundcover_bench.comp",
            include_str!("../../../shaders/groundcover_bench.comp"),
        ),
        (
            "groundcover_bench.vert",
            include_str!("../../../shaders/groundcover_bench.vert"),
        ),
    ] {
        assert!(
            src.contains("pc.sinkScale"),
            "{name} must route its accumulated sample through the push-constant \
             sink, or the sampling it is timing can be optimised away entirely"
        );
    }
    let vert = include_str!("../../../shaders/groundcover_bench.vert");
    assert!(
        vert.contains("gl_Position = vec4(sink, sink, 0.5, 1.0);"),
        "the raster half's blades must collapse onto one clip position: that is \
         what makes every triangle zero-area, so the fragment stage does no work \
         and the bracket measures the vertex stage"
    );
}

/// #3989 — `shader-pipeline.md` is the authoritative GPU-layout doc, and the
/// audit skill's own instruction is to trust it rather than re-derive. Two of
/// its rows described **live** lanes as free, which is how an author takes a
/// slot that already carries per-frame state and breaks it with no test
/// failure.
///
/// This is the third instance of that class in this struct family (#1928's
/// `VolumetricsParams.render_origin.w`, #2750's `GpuCamera.dof_params.zw`), so
/// the pin is on the doc text rather than on the code the doc describes: the
/// code was always right.
#[test]
fn shader_pipeline_doc_does_not_advertise_live_lanes_as_free() {
    const DOC: &str = include_str!("../../../../../docs/engine/shader-pipeline.md");

    // `GpuCamera.render_debug.w` — written by `pack_weather_surface`
    // (`context/assemble_camera_and_lights.rs`), decoded by `triangle.frag`.
    let render_debug = DOC
        .lines()
        .find(|line| line.contains("| `render_debug` |"))
        .expect("shader-pipeline.md must still document GpuCamera.render_debug");
    assert!(
        !render_debug.contains("w reserved"),
        "render_debug.w is not reserved — it carries the packed weather surface \
         (#3989): {render_debug}"
    );
    assert!(
        render_debug.contains("weather") && render_debug.contains("Not a free slot"),
        "the render_debug row must name its live consumer and carry the same \
         \"not a free slot\" warning the render_origin row above it already \
         does: {render_debug}"
    );

    // `GpuCamera.exterior_sky_tint.w` — the sky-cubemap ready flag written in
    // `context/assemble_camera_and_lights.rs` and checked before every
    // `skyCube` read (#4299).
    let sky_tint = DOC
        .lines()
        .find(|line| line.contains("| `exterior_sky_tint` |"))
        .expect("shader-pipeline.md must still document GpuCamera.exterior_sky_tint");
    assert!(
        !sky_tint.contains("w reserved"),
        "exterior_sky_tint.w is not reserved — it is the sky-cubemap ready \
         flag (#4299): {sky_tint}"
    );
    assert!(
        sky_tint.contains("sky-cubemap ready flag") && sky_tint.contains("Not a free slot"),
        "the exterior_sky_tint row must name the ready flag and carry the \
         \"not a free slot\" warning: {sky_tint}"
    );
    let writer = include_str!("../context/assemble_camera_and_lights.rs");
    assert!(
        writer.contains("if self.post.sky_cube.is_some() {"),
        "the ready flag the doc row describes must still be derived from the \
         sky-cube pipeline's existence"
    );

    // `material_flags` bit 10 — `material_flag::BGSM_AUTHORED`, host-side only.
    // Searched from the `material_flags` table on: the `GpuInstance` flag table
    // above it has a bit-10 row of its own (#6318).
    let material_flags = DOC
        .find("**`material_flags`**")
        .map(|start| &DOC[start..])
        .expect("shader-pipeline.md must still have the material_flags table");
    let bit10 = material_flags
        .lines()
        .find(|line| line.starts_with("| 10 |"))
        .expect("shader-pipeline.md must still document material_flags bit 10");
    assert!(
        !bit10.contains("unused") && !bit10.contains("reserved"),
        "material_flags bit 10 is BGSM_AUTHORED, not free (#3989): {bit10}"
    );
    assert!(
        bit10.contains("BGSM_AUTHORED"),
        "the bit-10 row must name the flag that occupies it: {bit10}"
    );

    // The two facts the doc rows assert, checked against the code they describe
    // — so a future flag move breaks this test rather than the doc silently.
    assert_eq!(
        crate::vulkan::material::material_flag::BGSM_AUTHORED,
        1 << 10
    );
    assert!(
        include_str!("../../../src/shader_constants_data.rs")
            .contains("`material_flag::BGSM_AUTHORED` (Rust-side bit 10) is"),
        "the \"intentionally NOT emitted\" note the doc row cites must still exist"
    );
}

/// #4019 (REN-2026-09-06-D2-04) — `shader-pipeline.md`'s Set-0/Set-1
/// descriptor table must not credit the two private-layout passes with global
/// bindings they cannot see.
///
/// `CausticPipeline` and the volumetrics pipelines each build their
/// `VkPipelineLayout` from a single descriptor set layout — their own private
/// `set = 0` — so neither the bindless Set 0 nor the scene Set 1 is reachable
/// from them. The table nonetheless listed `caustic`/`caustic_splat` under
/// Set-0 bindings 0-1 and Set-1 bindings 0, 1, 2 and 4, and `volumetrics`
/// under Set-0 binding 0 and Set-1 bindings 1 and 2 — while the page's own
/// prose three paragraphs later said volumetrics "neither binds any Set-1
/// resource above".
///
/// This is the table every audit is told to prefer over re-deriving descriptor
/// facts from source, and the one that answers "which pipelines must be
/// re-bound when Set 1 changes". Reading it the other way — that
/// `caustic_splat`'s instance reads are covered by the Set-1 lockstep guards —
/// is the mistake that produced #3829; they are a separate private mirror.
#[test]
fn the_descriptor_table_does_not_credit_private_layout_passes_with_global_sets() {
    const DOC: &str = include_str!("../../../../../docs/engine/shader-pipeline.md");
    const CAUSTIC_SRC: &str = include_str!("../caustic.rs");
    // #2256 split the volumetrics construction path into `volumetrics/init.rs`,
    // taking both `set_layouts` sites with it. Scanned as one string with the
    // parent so this pin does not care which side of that seam the pipeline
    // layout is built on — the property is "one set layout per pipeline
    // layout", not "in this file".
    const VOLUMETRICS_SRC: &str = include_str!("../volumetrics.rs");
    const VOLUMETRICS_INIT_SRC: &str = include_str!("../volumetrics/init.rs");
    let volumetrics_all = format!("{VOLUMETRICS_SRC}{VOLUMETRICS_INIT_SRC}");

    // Ground truth: one set layout per pipeline layout. Needle composed at
    // runtime so this test's own text cannot satisfy the scan.
    let single_set = format!("set_layouts(std::slice::from_ref{}", "(");
    for (name, src) in [
        ("caustic.rs", CAUSTIC_SRC),
        ("volumetrics.rs + volumetrics/init.rs", &volumetrics_all[..]),
    ] {
        assert!(
            src.contains(&single_set),
            "{name} no longer builds its pipeline layout from a single set \
             layout — if it now binds a global set, the descriptor table in \
             shader-pipeline.md must gain those rows back rather than this \
             test being deleted (#4019)"
        );
    }

    // The Set-0 / Set-1 block runs from the table header to the first `| 2 |`
    // row (set 2 is water's own, and legitimately private).
    let table_start = DOC
        .find("| Set | Binding | Type | Resource | Used by |")
        .expect("shader-pipeline.md has a descriptor-set table");
    let table_end = table_start
        + DOC[table_start..]
            .find("\n| 2 | 0 |")
            .expect("the table reaches set 2");
    let global_rows = &DOC[table_start..table_end];

    for pass in ["caustic", "volumetrics"] {
        let offenders: Vec<&str> = global_rows
            .lines()
            .filter(|line| line.starts_with("| 0 |") || line.starts_with("| 1 |"))
            .filter(|line| {
                // Only the trailing "Used by" cell names pipelines; the
                // Resource cell legitimately mentions e.g. "caustic
                // accumulator".
                line.rsplit('|')
                    .nth(1)
                    .is_some_and(|used_by| used_by.contains(pass))
            })
            .collect();
        assert!(
            offenders.is_empty(),
            "shader-pipeline.md credits `{pass}` with a Set-0/Set-1 binding, but \
             its pipeline layout has one set — its own private `set = 0`. \
             Offending row(s):\n{}",
            offenders.join("\n")
        );
    }
}

/// #4016 (REN-2026-09-06-D19-01) — every LAND TX01 splat sampler uses explicit
/// gradients, because every one of them sits under a per-fragment `continue`.
///
/// The three loops (diffuse, specular, normal) each skip layers with
/// `if (w <= 0.0) continue`, and `w` is an interpolated per-fragment splat
/// weight — so at a splat boundary one lane of a quad reaches the sampler on
/// iteration k while its neighbour has already continued. Implicit derivatives
/// are spec-undefined there: the class #3622 converted `parallaxDisplaceUV`
/// away from, and that `ray_hit.glsl`'s `resolveRayHitUV` has always avoided.
///
/// Pins the shape rather than the count: a fourth splat loop added later with
/// a plain `texture()` fails this.
#[test]
fn every_terrain_splat_sampler_uses_explicit_gradients() {
    const FRAG: &str = include_str!("../../../shaders/triangle.frag");

    // The gradients must be captured once, OUTSIDE any splat loop.
    for capture in [
        "vec2 splatUVdx = dFdx(sampleUV);",
        "vec3 splatPosdx = dFdx(fragWorldPosRel);",
    ] {
        assert!(
            FRAG.contains(capture),
            "triangle.frag no longer captures `{capture}` — the splat loops \
             need gradients from quad-uniform flow (#4016)"
        );
    }

    // Walk each `for` loop that reads a terrain splat weight and require every
    // sampler inside it to be an explicit-gradient form.
    let lines: Vec<&str> = FRAG.lines().collect();
    let mut checked = 0usize;
    for (start, line) in lines.iter().enumerate() {
        if !line.contains("for (uint i = 0u; i < TERRAIN_SPLAT_LAYERS; ++i)") {
            continue;
        }
        let body: Vec<&str> = lines[start..]
            .iter()
            .take_while(|l| !l.trim_start().starts_with("}\n"))
            .take(20)
            .copied()
            .collect();
        let body_text = body.join("\n");
        if !body_text.contains(
            "terrainSplat[i / TERRAIN_SPLAT_LANES_PER_WORD][i % TERRAIN_SPLAT_LANES_PER_WORD]",
        ) {
            continue;
        }
        checked += 1;
        for l in &body {
            let code = l.split("//").next().unwrap_or("");
            let implicit = code.contains("= texture(")
                || code.contains("texture(\n")
                || (code.contains("perturbNormal(") && !code.contains("perturbNormalGrad("));
            assert!(
                !implicit,
                "triangle.frag:{}: a terrain-splat loop samples with an \
                 implicit-derivative form under a per-fragment `continue`. Use \
                 `textureGrad` / `perturbNormalGrad` with the gradients captured \
                 before the loop (#4016).\nLine: {}",
                start + 1,
                code.trim()
            );
        }
    }
    // #4907 — the diffuse loop moved into the shared
    // `byroTerrainSplatAlbedo` helper (bindings.glsl), so two textual loops
    // remain here (specular, normal); the helper's own fetch must keep the
    // explicit-gradient discipline for the third.
    assert_eq!(
        checked, 2,
        "expected the two remaining LAND TX01 splat loops (specular, normal); \
         found {checked} — the scan broke, or a loop was added/removed without \
         updating this pin"
    );
    let bindings = include_str!("../../../shaders/include/terrain_tile.glsl");
    let helper = bindings
        .split("vec3 byroTerrainSplatAlbedo(")
        .nth(1)
        .expect("the shared splat chain lives in terrain_tile.glsl")
        .split("\n}")
        .next()
        .expect("helper body terminates");
    assert!(
        helper.contains("textureGrad(") && !helper.contains("= texture("),
        "the shared chain's layer fetch sits under per-fragment `continue`s \
         (#4016) — it must use explicit gradients"
    );
}

/// #4017 (REN-2026-09-06-D2-02) — `GI_VISIBLE_LIGHT_CAP` has a live consumer.
///
/// The constant was promoted into `shader_constants_data.rs` on the strength
/// of `giHitIrradiance`'s copy, but that function had had no caller since
/// `f8efde63` (2026-07-29). Retuning the constant changed nothing on screen
/// while the number that actually ran sat in `triangle.frag` as a bare `2u`.
/// #3880's gate cannot catch that: it matches *declarations*, and a literal
/// inlined into an expression is invisible to it by construction.
#[test]
fn the_gi_visible_light_cap_is_wired_to_the_live_path_budget() {
    const FRAG: &str = crate::MAIN_PASS_SOURCE;
    const LIGHTING: &str = include_str!("../../../shaders/include/lighting.glsl");
    const RAYTRACE: &str = include_str!("../../../shaders/include/raytrace.glsl");

    // Needle composed at runtime — this test names the function it forbids.
    //
    // Comments are stripped before the scan. The three sites #4017 corrected
    // explain *why* the function is gone and necessarily name it; that prose
    // is the record and must stay legal. What must not come back is a
    // reference in code — a call, or a prototype for a function with no
    // caller, which is the state this closed.
    let dead = format!("giHit{}", "Irradiance");
    for (name, src) in [
        ("lighting.glsl", LIGHTING),
        ("triangle.frag", FRAG),
        ("include/raytrace.glsl", RAYTRACE),
    ] {
        let offender = src.lines().enumerate().find(|(_, raw)| {
            let code = match raw.find("//") {
                Some(i) => &raw[..i],
                None => raw,
            };
            code.contains(&dead)
        });
        assert!(
            offender.is_none(),
            "{name}:{} references `{dead}` in code, which #4017 deleted as \
             unreachable. If it is being reinstated it needs a caller — and \
             `GI_VISIBLE_LIGHT_CAP` then has two consumers again, which is the \
             state #3880 removed.\nLine: {}",
            offender.expect("checked").0 + 1,
            offender.expect("checked").1.trim()
        );
    }

    assert!(
        FRAG.contains("shadedHits == 0 ? GI_VISIBLE_LIGHT_CAP : 1u"),
        "triangle.frag's `visibleLightLimit` no longer reads \
         `GI_VISIBLE_LIGHT_CAP`. That call site is the only live consumer of the \
         constant; inlining the value back makes retuning it in \
         shader_constants_data.rs a silent no-op (#4017)"
    );
}

/// #4016 — the implicit-derivative wrapper must stay a pure delegation.
///
/// Two pins above (`every_gram_schmidt_tangent_frame_guards_the_projected_length`
/// and `perturb_normal_guards_post_projection_tangent_length`) follow the TBN
/// guards into `perturbNormalGrad`, where the body now lives. That is only
/// sound while `perturbNormal` contains no tangent-frame construction of its
/// own — a second, unguarded frame grown in the wrapper would be invisible to
/// both of them, which is precisely the hole a rename can open.
#[test]
fn the_perturb_normal_wrapper_only_delegates() {
    let src = include_str!("../../../shaders/include/material_sampling.glsl");
    let body = glsl_fn_body(src, "vec3 perturbNormal(vec3 N, vec3 worldPos");

    assert!(
        body.contains("return perturbNormalGrad("),
        "perturbNormal must delegate to the guarded explicit-gradient core \
         rather than carry a body of its own (#4016)"
    );
    for forbidden in [
        "mat3(",
        "dot(T, N)",
        "cross(N,",
        "textureGrad(",
        "= texture(",
    ] {
        assert!(
            !body.contains(forbidden),
            "perturbNormal grew `{forbidden}` — it is the delegation wrapper, \
             and the TBN guards two other tests enumerate live in \
             `perturbNormalGrad`. A frame built here is guarded by nothing \
             (#4016 / #2815 / #3984)"
        );
    }
}

// ---- #3308 depth-convention parity ----

/// The GLSL depth convention must come from the engine's constant, and from
/// nowhere else.
///
/// `ACTIVE_DEPTH_MAPPING` (core) drives the projection, the depth clear and
/// every pipeline's compare state; `build.rs` generates `BYRO_REVERSED_Z` /
/// `BYRO_DEPTH_CLEAR` from it into `include/shader_constants.glsl`, which is
/// what `include/depth_convention.glsl`'s predicates read.
///
/// **What this test does and does not guard.** The header-vs-constant
/// comparison below cannot fail while generation is wired, because the build
/// script regenerates the header before this crate compiles and `include_str!`
/// therefore always reads a fresh one. That is the point: a hand-maintained
/// GLSL copy could drift, a generated one cannot, and drift made impossible
/// beats drift detected. The assertion stays as the executable statement of
/// which value the shaders are entitled to see.
///
/// What it does catch is the two ways that wiring can be cut: a
/// `DEPTH_CLEAR_VALUE` that stops deriving from the mapping, and a
/// `depth_convention.glsl` that grows private `#define`s again instead of
/// including the generated header. Either restores the drift this issue
/// removed, and the consequence is not subtle — under reversed-Z with a stale
/// `BYRO_REVERSED_Z == 0`, `depthIsBackground` answers "background" for every
/// surface and "surface" for the sky, so composite swaps sky and geometry
/// shading across the whole image.
///
/// Stale *SPIR-V* after a flip is the remaining hazard, and it belongs to
/// `scripts/check-shader-artifacts.sh`, which recompiles every shader and
/// compares bytes.
#[test]
fn the_shader_depth_convention_matches_the_engine_constant() {
    use byroredux_core::ecs::components::camera::{DepthMapping, ACTIVE_DEPTH_MAPPING};

    let generated = include_str!("../../../shaders/include/shader_constants.glsl");
    let expected = match ACTIVE_DEPTH_MAPPING {
        DepthMapping::Conventional => "#define BYRO_REVERSED_Z 0",
        DepthMapping::Reversed => "#define BYRO_REVERSED_Z 1",
    };
    assert!(
        generated.contains(expected),
        "ACTIVE_DEPTH_MAPPING is {ACTIVE_DEPTH_MAPPING:?}, so the generated \
         include/shader_constants.glsl must contain `{expected}` — if it does \
         not, build.rs has stopped deriving it from the mapping"
    );

    // The clear value the shaders test against is the one the renderer writes.
    let expected_clear = match ACTIVE_DEPTH_MAPPING {
        DepthMapping::Conventional => "#define BYRO_DEPTH_CLEAR 1.0",
        DepthMapping::Reversed => "#define BYRO_DEPTH_CLEAR 0.0",
    };
    assert!(
        generated.contains(expected_clear),
        "the generated GLSL clear constant must be `{expected_clear}` to match \
         DEPTH_CLEAR_VALUE = {}",
        crate::vulkan::pipeline::DEPTH_CLEAR_VALUE
    );
    assert_eq!(
        crate::vulkan::pipeline::DEPTH_CLEAR_VALUE,
        ACTIVE_DEPTH_MAPPING.clear_value()
    );

    // ...and the predicates are defined against those two, not against
    // literals of their own.
    let convention = include_str!("../../../shaders/include/depth_convention.glsl");
    assert!(convention.contains(r#"#include "include/shader_constants.glsl""#));
    assert!(!convention.contains("#define BYRO_REVERSED_Z"));
    assert!(!convention.contains("#define BYRO_DEPTH_CLEAR"));
    for predicate in [
        "bool depthIsBackground(float z)",
        "bool depthIsSurface(float z)",
        "bool depthIsBackgroundEps(float z, float eps)",
    ] {
        assert!(convention.contains(predicate), "missing {predicate}");
    }
}

/// No shader may test a depth sample against a raw end-of-range literal.
///
/// The #3308 conversion's whole cost was that this convention was restated in
/// six places across three shaders, each of which had to be found by reading.
/// `include/depth_convention.glsl` is now the single place that knows which
/// way the buffer runs; a re-introduced `depth < 1.0` (or `>= 0.999`) would be
/// correct today and silently wrong the moment the mapping flips — exactly the
/// class of latent breakage this issue existed to remove.
///
/// The scan flags a **bare** identifier ending in `…epth` (so `depth`,
/// `sampleDepth`, `candidateDepth`, `referenceDepth` — but not a struct member
/// like `mat.softFalloffDepth`, which is a material distance, not a buffer
/// sample) compared against a **complete** range-endpoint literal (`1.0`,
/// `0.0`, `0.999`, `0.001` — not `1.0e-3`, which is how `opticalDepth`, an
/// extinction integral rather than a depth sample, is compared). Both
/// qualifiers are load-bearing: dropping either turns this into three false
/// positives on shaders that have nothing to do with the depth buffer.
///
/// `the_depth_literal_scanner_recognises_the_shapes_it_exists_to_catch` is the
/// completeness half — it holds the matcher to the forms actually removed
/// here, so a scan narrowed until it passes vacuously fails there instead.
#[test]
fn no_shader_tests_depth_against_a_raw_range_literal() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut files = Vec::new();
    collect_shader_files(&dir, &mut files);
    assert!(
        files.len() > 20,
        "expected the full shader tree, got {}",
        files.len()
    );

    let convention = dir.join("include").join("depth_convention.glsl");
    let mut offenders = Vec::new();

    for path in &files {
        // The convention header is the one file allowed to name the range.
        if *path == convention {
            continue;
        }
        let src = std::fs::read_to_string(path).expect("read shader");
        for (lineno, raw) in src.lines().enumerate() {
            if raw_depth_range_test(raw) {
                offenders.push(format!(
                    "{}:{}: {}",
                    path.file_name().unwrap().to_string_lossy(),
                    lineno + 1,
                    raw.trim()
                ));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "these compare a depth sample against a raw range literal instead of \
         using include/depth_convention.glsl's depthIsSurface / \
         depthIsBackground / depthIsBackgroundEps — they would silently invert \
         under reversed-Z (#3308):\n  {}",
        offenders.join("\n  ")
    );
}

/// True when a line of GLSL compares a bare `…epth` identifier against a
/// complete depth-range endpoint literal. See
/// `no_shader_tests_depth_against_a_raw_range_literal` for the rule.
fn raw_depth_range_test(raw: &str) -> bool {
    // Comments describe the convention; only code is scanned.
    let line = match raw.find("//") {
        Some(i) => &raw[..i],
        None => raw,
    };

    let bytes = line.as_bytes();
    let mut from = 0usize;
    while let Some(rel) = line[from..].find("epth") {
        let at = from + rel;
        from = at + 4;

        // Bare identifier only: a member access names a material/push field,
        // not a depth-buffer sample.
        let ident_start = line[..at]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map_or(0, |i| i + 1);
        if ident_start > 0 && bytes[ident_start - 1] == b'.' {
            continue;
        }
        // ...and the identifier must *end* at "epth", not merely contain it.
        let rest = &line[at + 4..];
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
            continue;
        }

        let rest = rest.trim_start();
        // Longest operator first so "<=" is not read as "<".
        let Some(op) = ["<=", ">=", "==", "!=", "<", ">"]
            .into_iter()
            .find(|o| rest.starts_with(o))
        else {
            continue;
        };
        let value = rest[op.len()..].trim_start();

        // A complete numeric token — `1.0e-3` is an extinction threshold, not
        // an end of the normalised depth range.
        let end = value
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(value.len());
        let (number, tail) = value.split_at(end);
        if tail.starts_with(['e', 'E', 'f', 'F']) {
            continue;
        }
        if matches!(number, "1.0" | "0.0" | "0.999" | "0.001") {
            return true;
        }
    }
    false
}

/// The completeness half of the scan above: every form actually removed by
/// #3308 must still be recognised, and the two shapes deliberately excluded
/// must still be ignored.
///
/// Without this, narrowing `raw_depth_range_test` until the tree is clean
/// would look like a passing suite.
#[test]
fn the_depth_literal_scanner_recognises_the_shapes_it_exists_to_catch() {
    // The six real sites this issue converted, as they read before the fix.
    for caught in [
        "    bool has_surface = depth < 1.0;",
        "    bool referenceIsSurface = referenceDepth < 1.0;",
        "    bool candidateIsSurface = candidateDepth < 1.0;",
        "    if (depth >= 0.999) {",
        "        if (sampleDepth >= 0.999) continue;",
        "    if (depth < 1.0) {",
        // ...and the reversed-Z spellings, so a half-converted flip is caught too.
        "    bool has_surface = depth > 0.0;",
        "    if (depth <= 0.001) {",
    ] {
        assert!(
            raw_depth_range_test(caught),
            "scanner missed a raw depth-range test: {caught}"
        );
    }

    // The three shapes that are not depth-buffer background tests.
    for ignored in [
        "        float sourceIntegral = opticalDepth < 1.0e-3",
        "    float escapeProbability = opticalDepth > 1.0e-4",
        "            && mat.softFalloffDepth > 0.0) {",
        // A comment describing the old convention stays legal — the corrected
        // prose explaining *why* the literals are gone is the record.
        "//   For sky pixels (depth == 1.0, exterior only):",
        // Reading a sample is not testing one.
        "    float depth = texelFetch(depthTex, px, 0).r;",
    ] {
        assert!(
            !raw_depth_range_test(ignored),
            "scanner false-positived on: {ignored}"
        );
    }
}

/// A depth *decode* is the other half of the convention, and the easier half
/// to miss.
///
/// Reconstructing a world position through `inv_view_proj` needs to know
/// nothing about the mapping — the inverse matrix already carries it, which is
/// why `composite.frag`, `ssao.comp` and `caustic_splat.comp` all reconstruct
/// positions without touching `include/depth_convention.glsl`. Recovering a
/// *linear eye distance* from a raw sample is different: it inverts the
/// encoding directly, so it has to flip with it.
///
/// `composite.frag`'s `linearViewDepth` was exactly that — an inlined
/// `n*f / (f - z*(f-n))`, correct today and silently wrong under reversed-Z,
/// feeding the froxel bilateral's depth-compatibility test and the height-fog
/// term. #3308 moved it behind a plane-taking `depthLinearize`; #4831 then
/// found the planes it was handed were the cell's authored FOG near/far, not
/// the projection's, and replaced it with `depthViewSpace`, which decodes
/// from `inv_view_proj` alone (`1 / (invViewProj * ndc).w`) and so needs
/// neither the planes nor the mapping.
///
/// The scan below is the general form: no shader may divide by a
/// `farPlane - <depth> * (...)` denominator of its own, and no shader may
/// resurrect a decode that takes near/far as arguments.
#[test]
fn every_depth_linearisation_goes_through_the_convention_header() {
    let convention = include_str!("../../../shaders/include/depth_convention.glsl");
    assert!(
        convention.contains("float depthViewSpace(mat4 invViewProj, vec2 ndcXY, float z)"),
        "depth_convention.glsl lost its matrix-only depth decode (#4831)"
    );
    assert!(
        convention.contains("(invViewProj * vec4(ndcXY, z, 1.0)).w"),
        "depthViewSpace must read the perspective divisor out of the inverse \
         view-projection — that is what makes it plane- and mapping-free (#4831)"
    );

    let composite = include_str!("../../../shaders/composite.frag");
    let linear_view_depth = extract_fn_body(composite, "float linearViewDepth(")
        .expect("composite.frag lost linearViewDepth");
    assert!(
        linear_view_depth
            .contains("depthViewSpace(params.inv_view_proj, uv * 2.0 - 1.0, deviceDepth)"),
        "composite's linearViewDepth must delegate to the convention header, decoding \
         through inv_view_proj (#4831); got `{linear_view_depth}`"
    );

    // No shader may re-inline a conventional linearisation, and none may call
    // the retired plane-taking decode. Both needles are composed at runtime so
    // this test's own source cannot match them.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut files = Vec::new();
    collect_shader_files(&dir, &mut files);
    let inlined = format!("{}{}", "farPlane - ", "deviceDepth");
    let plane_taking = format!("{}{}", "depthLinear", "ize(");
    let mut offenders = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(path).expect("read shader");
        if src.contains(&inlined) || src.contains(&plane_taking) {
            offenders.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    assert!(
        offenders.is_empty(),
        "these inline a conventional depth linearisation or call the retired \
         plane-taking decode instead of depthViewSpace (#3308 / #4831): {offenders:?}"
    );
}

/// #4831 — the two depth decodes that fed a near/far pair into an
/// `n / (1 - z*(1 - n/f))` inverse were handed the cell's authored FOG range
/// (`CameraUBO.screen.zw`, `CompositeParams.fog_params.xy`) rather than the
/// projection's planes, which no UBO carries. The decode is now matrix-only;
/// pin that neither site can quietly grow a fog-lane dependency back.
///
/// Each assertion is bounded to the region it guards — the comment blocks
/// above those regions name the very lanes that used to be misused, so a
/// whole-file `contains` would be satisfied (or tripped) by prose.
#[test]
fn depth_decode_sites_read_no_fog_lanes() {
    let composite = include_str!("../../../shaders/composite.frag");
    let linear_view_depth = extract_fn_body(composite, "float linearViewDepth(")
        .expect("composite.frag lost linearViewDepth");
    assert!(
        !linear_view_depth.contains("fog_params"),
        "composite's linearViewDepth reads a fog lane again (#4831): `{linear_view_depth}`"
    );
    let bilateral = extract_fn_body(composite, "float froxelColumnDepthWeight(")
        .expect("composite.frag lost froxelColumnDepthWeight");
    assert!(
        bilateral.contains("linearViewDepth(candidateUv, candidateDepth)")
            && !bilateral.contains("fog_params"),
        "the froxel bilateral must decode the candidate column at ITS OWN pixel \
         through linearViewDepth and read no fog lane (#4831): `{bilateral}`"
    );

    let caustic = include_str!("../../../shaders/caustic_splat.comp");
    let gate = caustic
        .split_once("float receiverZ = texelFetch(depthTex, hitPixel, 0).r;")
        .expect("caustic_splat.comp lost the #4545 landing-pixel depth gate")
        .1
        .split_once("const float OCCLUSION_EPS")
        .expect("caustic_splat.comp lost OCCLUSION_EPS")
        .0;
    assert!(
        gate.contains("depthViewSpace(invViewProj, pixelNdc(hitPixel), receiverZ)")
            && gate.contains("float dHit = clip.w;"),
        "the caustic gate must decode the receiver through invViewProj and take the \
         hit's depth from the clip.w it was projected with (#4831): `{gate}`"
    );
    for lane in ["screen.z", "screen.w", "nearPlane", "farPlane"] {
        assert!(
            !code_lines(gate).contains(lane),
            "the caustic occlusion gate reads `{lane}` again — `screen.zw` are the \
             cell's FOG near/far, not the projection planes (#4831)"
        );
    }
}

/// `src` with every `//` comment removed, so a scan for an identifier cannot
/// be satisfied or tripped by the prose explaining why it is gone.
fn code_lines(src: &str) -> String {
    src.lines()
        .map(|l| l.split_once("//").map_or(l, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The camera the depth-decode mirrors project through: the engine's real
/// content-scale camera (near 5 BU, far `DEFAULT_RENDER_DISTANCE`), so the
/// planes under test are the production ones and not a fixture's.
struct DepthFixture {
    view_proj: byroredux_core::math::Mat4,
    inv_view_proj: byroredux_core::math::Mat4,
    mapping: byroredux_core::ecs::components::DepthMapping,
    eye: byroredux_core::math::Vec3,
    forward: byroredux_core::math::Vec3,
    right: byroredux_core::math::Vec3,
    up: byroredux_core::math::Vec3,
}

impl DepthFixture {
    fn new(mapping: byroredux_core::ecs::components::DepthMapping) -> Self {
        use byroredux_core::ecs::components::Camera;
        use byroredux_core::math::Vec3;
        let camera = Camera::for_content_scale(true);
        let eye = Vec3::new(1234.0, 210.0, -880.0);
        let forward = Vec3::new(0.3, -0.05, -1.0).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward).normalize();
        let view =
            byroredux_core::math::camera::rh::view::look_at_mat4(eye, eye + forward, Vec3::Y);
        let view_proj = camera.projection_matrix_with(mapping) * view;
        Self {
            view_proj,
            inv_view_proj: view_proj.inverse(),
            mapping,
            eye,
            forward,
            right,
            up,
        }
    }

    /// World point `depth` units along the camera's forward axis, offset
    /// laterally by `(dx, dy)` — an off-axis pixel, so the depth is NOT the
    /// euclidean distance and a decode that returned that would be caught.
    fn point_at(&self, depth: f32, dx: f32, dy: f32) -> byroredux_core::math::Vec3 {
        self.eye + self.forward * depth + self.right * dx + self.up * dy
    }

    /// What the depth attachment holds for `p` and the NDC xy it lands on.
    fn encode(&self, p: byroredux_core::math::Vec3) -> ([f32; 2], f32, f32) {
        let clip = self.view_proj * p.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        ([ndc.x, ndc.y], ndc.z, clip.w)
    }

    /// `depthViewSpace` — the ONLY input the decode is given is
    /// `inv_view_proj`, exactly what `CameraUBO.invViewProj` /
    /// `CompositeParams.inv_view_proj` carry.
    fn shader_view_depth(&self, ndc_xy: [f32; 2], z: f32) -> f32 {
        let w = (self.inv_view_proj * byroredux_core::math::Vec4::new(ndc_xy[0], ndc_xy[1], z, 1.0)).w;
        1.0 / w.abs().max(1.0e-9)
    }

    /// `depthIsInFront`.
    fn in_front(&self, a: f32, b: f32) -> bool {
        if self.mapping.is_reversed() {
            a > b
        } else {
            a < b
        }
    }
}

/// The retired decode: `n / (1 - z*(1 - n/f))` fed the cell's fog range as if
/// it were the projection's planes (conventional mapping only — that is all it
/// ever handled correctly).
fn retired_fog_plane_depth(z: f32, fog_near: f32, fog_far: f32) -> f32 {
    let n = fog_near.max(1.0e-4);
    let f = fog_far.max(n + 1.0);
    n / (1.0 - z * (1.0 - n / f)).max(1.0e-6)
}

fn both_mappings() -> [byroredux_core::ecs::components::DepthMapping; 2] {
    use byroredux_core::ecs::components::DepthMapping;
    [DepthMapping::Conventional, DepthMapping::Reversed]
}

/// #4831 — `depthViewSpace` recovers the true view-space depth from the
/// inverse view-projection alone, under either mapping, at off-axis pixels,
/// across the range the caustic gate and the froxel bilateral care about.
#[test]
fn depth_view_space_decodes_true_depth_from_inv_view_proj_alone() {
    for mapping in both_mappings() {
        let fx = DepthFixture::new(mapping);
        for depth in [10.0_f32, 50.0, 300.0, 1000.0, 6000.0] {
            for (dx, dy) in [(0.0, 0.0), (0.4, -0.2), (-0.5, 0.3)] {
                let p = fx.point_at(depth, dx * depth, dy * depth);
                let (ndc_xy, z, clip_w) = fx.encode(p);
                // The hit's depth is the clip.w it was projected with.
                assert!(
                    (clip_w - depth).abs() <= depth * 1.0e-4,
                    "{mapping:?}: clip.w must be the view depth, got {clip_w} for {depth}"
                );
                let decoded = fx.shader_view_depth(ndc_xy, z);
                assert!(
                    (decoded - depth).abs() <= depth * 2.0e-3,
                    "{mapping:?}: decoded {decoded} for true view depth {depth} at \
                     offset ({dx}, {dy})"
                );
            }
        }
    }
}

/// #4588 / #4831 — the caustic occlusion gate, mirrored through the inputs the
/// shader really receives. The pre-#4831 pin encoded and decoded with the same
/// true planes, so it passed no matter what `caustic_splat.comp` bound; this one
/// decodes the pixel from `inv_view_proj` and takes the hit's depth from
/// `clip.w`, as the shader does, and reads `OCCLUSION_EPS` out of the shader so
/// the mirror cannot drift from it.
#[test]
fn caustic_occlusion_gate_holds_its_tolerance_at_every_distance() {
    let shader = include_str!("../../../shaders/caustic_splat.comp");
    let eps: f32 = shader
        .split_once("const float OCCLUSION_EPS = ")
        .expect("caustic_splat.comp lost OCCLUSION_EPS")
        .1
        .split_once(';')
        .expect("OCCLUSION_EPS is unterminated")
        .0
        .trim()
        .parse()
        .expect("OCCLUSION_EPS is a float literal");
    assert!(
        (eps - 0.03).abs() < 1.0e-6,
        "the gate's documented tolerance is 3 % of the hit distance; if it was retuned \
         on purpose, update this test's fixtures with it"
    );

    for mapping in both_mappings() {
        let fx = DepthFixture::new(mapping);
        // Receiver hit `d_hit` away; a nearer occluder on the same pixel ray.
        let rejects = |d_hit: f32, occluder_fraction: f32| -> bool {
            let hit = fx.point_at(d_hit, 0.25 * d_hit, -0.1 * d_hit);
            let (ndc_xy, z_hit, d_hit_w) = fx.encode(hit);
            // The occluder is nearer along the SAME pixel ray, and owns the
            // depth sample there.
            let to_hit = hit - fx.eye;
            let occluder = fx.eye + to_hit * (1.0 - occluder_fraction);
            let (_, z_pixel, _) = fx.encode(occluder);
            let d_pixel = fx.shader_view_depth(ndc_xy, z_pixel);
            fx.in_front(z_pixel, z_hit) && d_pixel < d_hit_w * (1.0 - eps)
        };
        for d_hit in [50.0_f32, 300.0, 1000.0] {
            assert!(
                rejects(d_hit, 0.15),
                "{mapping:?}: a 15 % occluder must be rejected at {d_hit} BU"
            );
            assert!(
                rejects(d_hit, 0.05),
                "{mapping:?}: a 5 % occluder is past the 3 % band and must be rejected \
                 at {d_hit} BU"
            );
            assert!(
                !rejects(d_hit, 0.01),
                "{mapping:?}: a 1 % depth difference is rasterization quantization and \
                 must not be rejected at {d_hit} BU"
            );
            assert!(
                !rejects(d_hit, 0.0),
                "{mapping:?}: the receiver itself must not reject at {d_hit} BU"
            );
        }
    }

    // Fixture sanity — the retired decode, fed the audit's fog pairs, misses the
    // 15 % occluder the real one catches. If this stops holding, this test lost
    // its point (the old "NDC slop" sanity in #4588 played the same role).
    let fx = DepthFixture::new(byroredux_core::ecs::components::DepthMapping::Conventional);
    for (fog_near, fog_far, d_hit) in [(1500.0, 9000.0, 300.0), (100.0, 2000.0, 1000.0)] {
        let hit = fx.point_at(d_hit, 0.0, 0.0);
        let (_, z_hit, _) = fx.encode(hit);
        let occluder = fx.point_at(d_hit * 0.85, 0.0, 0.0);
        let (_, z_pixel, _) = fx.encode(occluder);
        let old_hit = retired_fog_plane_depth(z_hit, fog_near, fog_far);
        let old_pixel = retired_fog_plane_depth(z_pixel, fog_near, fog_far);
        assert!(
            old_hit * (1.0 - eps) <= old_pixel,
            "fixture sanity: fog ({fog_near}, {fog_far}) at {d_hit} BU must have hidden a \
             15 % occluder from the retired decode"
        );
    }
}

/// #4831 — composite's froxel bilateral (`froxelColumnDepthWeight`) exists to
/// stop in-scatter bleeding across a depth edge (the doorway leak). With the
/// decode reading fog lanes it never fired when fog near was ~0. Mirror its
/// weight through the real decode: a 2x depth step must reject, a same-surface
/// neighbour must not.
#[test]
fn froxel_bilateral_rejects_a_doorway_depth_step() {
    let shader = include_str!("../../../shaders/composite.frag");
    let body = extract_fn_body(shader, "float froxelColumnDepthWeight(")
        .expect("composite.frag lost froxelColumnDepthWeight");
    assert!(
        body.contains("float tolerance = max(2.0, referenceDistance * 0.01);")
            && body.contains("1.0 - smoothstep(tolerance, tolerance * 4.0,"),
        "the bilateral's tolerance changed; retune this mirror with it: `{body}`"
    );
    let smoothstep = |lo: f32, hi: f32, x: f32| {
        let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let weight = |reference: f32, candidate: f32| {
        let tolerance = (0.01 * reference).max(2.0);
        1.0 - smoothstep(tolerance, tolerance * 4.0, (candidate - reference).abs())
    };

    for mapping in both_mappings() {
        let fx = DepthFixture::new(mapping);
        let decode_at = |depth: f32, dx: f32| {
            let p = fx.point_at(depth, dx, 0.0);
            let (ndc_xy, z, _) = fx.encode(p);
            fx.shader_view_depth(ndc_xy, z)
        };
        for reference in [50.0_f32, 300.0, 1000.0, 5000.0] {
            let same = weight(reference, decode_at(reference, 0.05 * reference));
            let doorway = weight(reference, decode_at(reference * 2.0, 0.0));
            assert!(
                same > 0.99,
                "{mapping:?}: a same-depth neighbour must keep full weight at {reference} BU, got {same}"
            );
            assert!(
                doorway < 1.0e-3,
                "{mapping:?}: a 2x depth step must be rejected at {reference} BU, got {doorway}"
            );
        }
    }
}

/// #4832 — the window portal's escape ray must leave the pane on the far side
/// FROM THE VIEWER. `V` points at the camera, so a ray with `dot(dir, V) < 0`
/// heads away from it — through the glass to the outside — and one with
/// `dot(dir, V) > 0` heads back into the room.
///
/// The pre-fix pair was `windowFacing = dot(-V, N)` gating `throughDir = -N`.
/// The gate passes only when `N` points away from the camera, which makes `-N`
/// point at it: `dot(-N, V) == windowFacing > 0.1`. Every fragment the gate
/// admitted fired into the room and every normally-oriented pane (`N` toward
/// the camera) was refused, so no interior window ever transmitted the sky.
/// This mirrors the corrected orientation (`N_bias` is `N` flipped toward the
/// viewer) over both authored normal signs and both camera sides, and the
/// source pin below ties the shader to it.
#[test]
fn window_portal_ray_leaves_the_pane_away_from_the_viewer() {
    use byroredux_core::math::Vec3;
    let v = Vec3::new(0.3, 0.1, 0.9).normalize(); // toward the camera
    for n in [
        Vec3::new(0.0, 0.0, 1.0),  // normal facing the camera
        Vec3::new(0.0, 0.0, -1.0), // authored inverted: facing away
        Vec3::new(0.6, 0.0, 0.8).normalize(),
        Vec3::new(-0.6, 0.0, -0.8).normalize(),
    ] {
        // Shader: `N_bias = dot(N, V) < 0.0 ? -N : N;`
        let n_bias = if n.dot(v) < 0.0 { -n } else { n };
        let window_facing = n_bias.dot(v);
        let through_dir = -n_bias;
        assert!(
            window_facing > 0.1,
            "a pane seen at this angle must pass the grazing gate for either normal sign: \
             n = {n:?}, facing = {window_facing}"
        );
        assert!(
            through_dir.dot(v) < -0.1,
            "the portal ray must point away from the camera for n = {n:?}, got \
             dot(dir, V) = {}",
            through_dir.dot(v)
        );

        // The retired pair, for the record: whenever its gate admitted a
        // fragment, its ray pointed back at the camera.
        let old_facing = (-v).dot(n);
        if old_facing > 0.1 {
            assert!(
                (-n).dot(v) > 0.1,
                "fixture sanity: the retired `-N` ray must have pointed toward the camera \
                 whenever its gate passed (n = {n:?})"
            );
        }
    }
}

/// Source pin for the orientation above, bounded to the portal block (from its
/// `if` to the IOR path's first declaration) and comment-stripped: the block's
/// own prose names `dot(-V, N)` and `-N` to explain what was wrong, so a raw
/// `contains` would be tripped by the explanation.
#[test]
fn window_portal_orients_gate_ray_and_sky_sample_from_the_viewer() {
    let frag = include_str!("../../../shaders/triangle.frag");
    assert!(frag.contains("if (isWindow && reflectionGlassRayEnabled && !viewRestirRaw) {"));
    let block = frag
        .split_once("if (isWindow && reflectionGlassRayEnabled && !viewRestirRaw) {")
        .expect("triangle.frag lost the window-portal block")
        .1
        .split_once("float glassFresnel = 0.0;")
        .expect("triangle.frag lost the declaration that follows the portal block")
        .0;
    let code = code_lines(block);

    for required in [
        "float windowFacing = dot(N_bias, V);",
        "vec3 throughDir = -N_bias;",
        "if (windowFacing > 0.1) {",
        "offsetRayOriginForDirection(\n                fragWorldPos, N_bias, throughDir)",
        "windowOrigin,\n                0.0,\n                throughDir,",
        // #4950 — the sky the pane transmits is sampled along the camera ray.
        // Thin clear glass does not bend the view; `throughDir` is the pane
        // normal, constant across a flat pane, so sampling it painted one
        // view-independent texel (the sun disc, on a pane facing the sun).
        "exteriorSkyRadianceOr(-V, exteriorSkyTint.rgb)",
    ] {
        assert!(
            code.contains(required),
            "the window portal lost `{required}` (#4832 / #4950) — gate and ray derive \
             from the viewer-facing N_bias / throughDir, the sky sample from -V:\n{code}"
        );
    }
    for banned in [
        "dot(-V, N)",
        "= -N;",
        "exteriorSkyRadianceOr(-N",
        "exteriorSkyRadianceOr(throughDir",
    ] {
        assert!(
            !code.contains(banned),
            "the window portal regained `{banned}` — that is the authored-normal-sign \
             orientation #4832 removed:\n{code}"
        );
    }
}

/// #3927 — the lit palette branch must sample the LUT's V axis with the
/// authored scalar, not pin it to a constant.
///
/// `grayscaleToPaletteScale` is the palette ROW into a 2D atlas whose U axis
/// is the greyscale ramp — not a lerp weight. Measured on vanilla FO4
/// (`Fallout4 - Materials.ba2`, 287 LUT-bearing BGSMs): `bricks01grad01.dds`
/// is 32x128 with 107 distinct texel rows and is referenced at 9 distinct
/// scales; `hittechmetalpanel_01lgrad.dds` is 32x128 with all 128 rows
/// distinct at 11 scales; `stationwagon01lgrad.dds` takes 25. Along U the
/// colour ramps, down V the palette changes outright. A fixed `v = 0.5`
/// collapsed every material sharing an atlas onto row 64.
///
/// This is a render-visible change that `cargo test` cannot see the output
/// of, so this test pins the *contract* — that the scalar reaches the V
/// coordinate and no `mix()` survives in the branch — while the visual half
/// stays a screenshot/RenderDoc job on FO4 brick geometry.
///
/// The `MATERIAL_KIND_EFFECT_SHADER` branch above deliberately keeps its own
/// `v = 0.5` (#890 Stage 2c, reasoned about Skyrim's semantically-1D 64x64 FX
/// atlases) and is not covered here.
#[test]
fn lit_palette_branch_indexes_the_lut_row_by_the_authored_scale() {
    let frag = include_str!("../../../shaders/triangle.frag");

    // The lit branch is the second `greyscaleLutIndex != 0u` guard; the first
    // belongs to the effect-shader path, which keeps v = 0.5 on purpose.
    let guard = "mat.greyscaleLutIndex != 0u";
    let first = frag.find(guard).expect("effect palette branch");
    let lit_start = frag[first + guard.len()..]
        .find(guard)
        .map(|i| first + guard.len() + i)
        .expect("lit palette branch");
    let lit_end = frag[lit_start..]
        .find("\n    }")
        .map(|i| lit_start + i)
        .expect("end of the lit palette branch");
    let branch = &frag[lit_start..lit_end];

    assert!(
        branch.contains("clamp(mat.grayscaleToPaletteScale, 0.0, 1.0))")
            && branch.contains("vec2(gsIndex,"),
        "the lit palette branch must sample at vec2(gsIndex, <authored scale>) \
         — the scalar is the atlas ROW (#3927). Branch text:\n{branch}"
    );
    assert!(
        !branch.contains("0.5)"),
        "the lit palette branch must not pin V to a constant row; that made \
         every material sharing an atlas render the same colour (#3927)"
    );
    assert!(
        !branch.contains("mix("),
        "the palette remap is a REPLACE, not a lerp — the mix() was what a \
         blend-weight reading of grayscaleToPaletteScale required (#3927 \
         corrects #2443's premise). Branch text:\n{branch}"
    );
}

/// #4422 / REN-3-2026-09-20-01 regression. The detail combine's
/// encoded-space arithmetic is the exact expression the 2026-09-16 HIGH
/// darkening lived in: pre-#4422 the shader multiplied the (then-sRGB-view)
/// sample by a flat `× 2.0`, linearising it first and rendering every
/// FaceGeom head at ≈11% albedo. #4422's pins cover the CPU legs
/// (`GpuMaterial.detail_neutral`, the raw-UNORM view, the packer, the size
/// growth) — until now nothing pinned the GLSL combine itself, so a
/// shader-side revert to the old multiply passed the whole suite. This
/// pins the branch in BOTH consumers that share the arithmetic: the
/// primary raster path (triangle.frag) and the secondary-ray helper
/// (ray_hit.glsl, whose comment declares lockstep with triangle.frag).
#[test]
fn detail_combine_divides_by_the_producer_neutral_in_both_raster_and_ray_paths() {
    let cases = [
        (
            "triangle.frag",
            include_str!("../../../shaders/triangle.frag"),
            "albedo *= detailSample / max(mat.detailNeutral, 1e-4);",
            "sampleUV * 2.0",
        ),
        (
            "include/ray_hit.glsl",
            include_str!("../../../shaders/include/ray_hit.glsl"),
            "rgb *= detailSample / max(mat.detailNeutral, 1e-4);",
            "uv * 2.0",
        ),
    ];
    for (name, src, divide, uv_scale) in cases {
        let anchor = "if (mat.detailMapIndex != 0u && (dbgFlags & DBG_BYPASS_DETAIL) == 0u) {";
        let branch_start = src
            .find(anchor)
            .unwrap_or_else(|| panic!("{name}: detail branch must keep its DBG_BYPASS_DETAIL gate"));
        let branch_end = src[branch_start..]
            .find("\n    }\n")
            .map(|i| branch_start + i)
            .unwrap_or_else(|| panic!("{name}: detail branch must close"));
        let branch = &src[branch_start..branch_end];

        assert!(
            branch.contains(divide),
            "{name}: the detail combine must divide the raw-UNORM sample by \
             the producer-declared neutral (expected `{divide}`) — the \
             encoded-space combine is the #4422 fix, and the divide-by-\
             `max(…, 1e-4)` floor is what keeps a zero neutral from \
             dividing by 0"
        );
        assert!(
            !branch.contains("detailSample *"),
            "{name}: the detail sample must not be MULTIPLIED back into the \
             albedo — `detailSample * 2.0` is exactly the pre-#4422 combine \
             that darkened FaceGeom heads to ≈11% albedo (REN-3-2026-09-20-01)"
        );
        assert!(
            branch.contains(uv_scale),
            "{name}: the detail sample must keep its 2× UV scale \
             (`{uv_scale}`, the Gamebryo high-frequency-overlay convention) \
             — the forbidden `× 2.0` is on the SAMPLE, never on the UVs"
        );
    }
}

/// #4423 / REN-3-2026-09-20-01 regression. The tint multiply is the other
/// half of the 2026-09-16 HIGH class: vanilla tint maps ship BC1, so an
/// unguarded `tintSample.a` read the format default 1.0 and the weighted
/// mix collapsed Skyrim skin to 1/5..1/200 of its diffuse. The fix gates
/// the block on TWO conditions — a real tint index AND the packer's
/// TINT_ALPHA_WEIGHT_BIT marker — and masks the bit off the sampled
/// handle. The CPU legs are pinned packer-side; this pins the GLSL gate in
/// both consumers (triangle.frag primary path, ray_hit.glsl secondary-ray
/// helper), tightly enough that dropping either condition, re-widening
/// `&&` to `||`, or sampling the unmasked handle all fail.
#[test]
fn tint_multiply_is_gated_on_both_the_index_and_the_alpha_weight_bit() {
    // Exact two-line header, shared verbatim by both consumers.
    let gate = "if ((mat.tintMapIndex & ~TINT_ALPHA_WEIGHT_BIT) != 0u\n        \
                && (mat.tintMapIndex & TINT_ALPHA_WEIGHT_BIT) != 0u) {";
    let cases = [
        (
            "triangle.frag",
            include_str!("../../../shaders/triangle.frag"),
            "albedo = mix(albedo, albedo * tintSample.rgb, tintSample.a);",
        ),
        (
            "include/ray_hit.glsl",
            include_str!("../../../shaders/include/ray_hit.glsl"),
            "rgb = mix(rgb, rgb * tintSample.rgb, tintSample.a);",
        ),
    ];
    for (name, src, weighted_mix) in cases {
        let branch_start = src
            .find(gate)
            .unwrap_or_else(|| {
                panic!(
                    "{name}: the tint block must open with the exact two-condition \
                     gate — one condition alone re-opens #4423 (a BC1 tint's `.a` \
                     reads the format default 1.0 and the mix collapses skin)"
                )
            });
        let branch_end = src[branch_start..]
            .find("\n    }\n")
            .map(|i| branch_start + i)
            .unwrap_or_else(|| panic!("{name}: tint branch must close"));
        let branch = &src[branch_start..branch_end];

        assert!(
            branch.contains("textures[nonuniformEXT(mat.tintMapIndex & ~TINT_ALPHA_WEIGHT_BIT)]"),
            "{name}: the sampled handle must mask TINT_ALPHA_WEIGHT_BIT off \
             the tint index — the bit is a packer marker, not an SSBO slot"
        );
        assert!(
            branch.contains(weighted_mix),
            "{name}: the tint role is a weighted mix toward the tinted \
             albedo (expected `{weighted_mix}`)"
        );
        assert!(
            !src.contains("if (mat.tintMapIndex != 0u)"),
            "{name}: the pre-#4423 single-condition tint gate must not come \
             back — an alpha-less tint texture has no authored weight"
        );
    }
}

/// #6349 — `byte_view`'s doc says no byte view in this crate is hand-rolled bar `hash_indirect_slice`.
/// The per-file pin above only reads `descriptors.rs`; `create_device_local_buffer` carried a second
/// copy of the cast unseen. Count the production `from_raw_parts` crate-wide: `byte_view` itself and
/// the one ash-typed exemption, nothing else.
#[test]
fn only_byte_view_and_the_ash_exemption_hand_roll_from_raw_parts() {
    fn walk(dir: &std::path::Path, hits: &mut Vec<(String, usize)>) {
        for entry in std::fs::read_dir(dir).expect("renderer src readable").flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
            if path.is_dir() {
                if !name.contains("tests") {
                    walk(&path, hits);
                }
            } else if name.ends_with(".rs") && !name.contains("tests") {
                let text = std::fs::read_to_string(&path).expect("renderer source readable");
                let count = crate::source_scan::production_text_or_whole(&text)
                    .match_indices("slice::from_raw_parts(")
                    .count();
                if count > 0 {
                    hits.push((path.display().to_string(), count));
                }
            }
        }
    }
    let mut hits = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
    hits.sort();
    let total: usize = hits.iter().map(|(_, count)| count).sum();
    assert_eq!(
        total, 2,
        "production `from_raw_parts` must be `byte_view` plus `hash_indirect_slice` only (#6349); \
         route a new byte view through `crate::vulkan::buffer::byte_view`: {hits:#?}"
    );
}

/// #4521 / REN-3-2026-09-20-02 regression. #4445 declared `byte_view` the
/// single place byte views come from, yet four sibling dirty-gate hash
/// views in `descriptors.rs` still hand-rolled `slice::from_raw_parts`.
/// Three now route through the bounded helper (`hash_instance_slice`,
/// `hash_previous_model_slice`, `hash_light_slice`); the ash-typed
/// `hash_indirect_slice` is the one documented exemption — foreign
/// Vulkan-type `NoUninit` impls stay the single audited entry in
/// `buffer.rs` instead of accreting per call site. This pins the file's
/// production code to exactly that shape, and pins `byte_view`'s doc to
/// still name the exemption so the "single place" claim stays true.
#[test]
fn descriptors_hash_views_route_through_byte_view_except_the_ash_type() {
    let src = include_str!("descriptors.rs");
    // Production half only, in case a `#[cfg(test)]` module ever grows
    // here (there is none today).
    // descriptors.rs has no test module today: the tolerant cut keeps the
    // whole file as production until one appears.
    let production = crate::source_scan::production_text_or_whole(src);

    assert_eq!(
        production.match_indices("from_raw_parts").count(),
        1,
        "descriptors.rs must hand-roll exactly one byte view — the documented \
         `hash_indirect_slice` exemption (#4521). Route every new byte view \
         through `crate::vulkan::buffer::byte_view` so the NoUninit bound \
         carries the no-uninitialised-bytes argument."
    );

    // The single hand-rolled view must live inside the exempted function.
    let exempt = production
        .find("fn hash_indirect_slice")
        .expect("the exempted ash-typed hash view must exist");
    assert!(
        !production[..exempt].contains("from_raw_parts"),
        "a hand-rolled from_raw_parts appeared outside the documented \
         `hash_indirect_slice` exemption (#4521)"
    );

    // The three convertible views ride the type-bounded helper.
    for (what, call) in [
        ("instances", "byte_view(instances)"),
        ("previous models", "byte_view(models)"),
        ("lights", "byte_view(lights)"),
    ] {
        assert!(
            production
                .contains(&format!("hasher.write(crate::vulkan::buffer::{call})")),
            "the {what} dirty-gate hash must take its bytes from \
             `crate::vulkan::buffer::{call}` (#4521) — a hand-rolled \
             from_raw_parts there re-opens the #4445 singularity"
        );
    }

    // byte_view's doc claim must still document the exemption — the doc
    // and the code above drift or fail together.
    let buffer = include_str!("../buffer.rs");
    assert!(
        buffer.contains("hash_indirect_slice"),
        "byte_view's 'single place' doc must name the hash_indirect_slice \
         exemption (#4521); it is the only sanctioned hand-rolled view"
    );
}

/// #4523 — the `dark` texture role is live on shipped content (the
/// full-corpus census found 8 Oblivion meshes setting the slot), so its
/// combine is no longer dead code: a plain multiplicative modulation
/// whose neutral is white (1.0). Pinned like the detail/tint combines
/// (#4422/#4423): the gate, the sample, and the bare multiply must stay
/// in lockstep across the raster and ray paths — a "fix" that mixes,
/// divides, or scales the sample changes shipped Oblivion shading with
/// no other guard noticing.
#[test]
fn dark_combine_is_the_pinned_bare_multiply_in_both_paths() {
    let cases = [
        (
            "triangle.frag",
            include_str!("../../../shaders/triangle.frag"),
            "vec3 darkSample = texture(",
            "albedo *= darkSample;",
        ),
        (
            "include/ray_hit.glsl",
            include_str!("../../../shaders/include/ray_hit.glsl"),
            "vec3 darkSample = textureLod(",
            "rgb *= darkSample;",
        ),
    ];
    for (name, src, sample, multiply) in cases {
        let anchor = "if (mat.darkMapIndex != 0u) {";
        let branch_start = src
            .find(anchor)
            .unwrap_or_else(|| panic!("{name}: dark branch must keep its index gate"));
        let branch_end = src[branch_start..]
            .find("\n    }\n")
            .map(|i| branch_start + i)
            .unwrap_or_else(|| panic!("{name}: dark branch must close"));
        let branch = &src[branch_start..branch_end];

        assert!(
            branch.contains(sample),
            "{name}: the dark map must be sampled inside the gated branch \
             (expected `{sample}`)"
        );
        assert!(
            branch.contains(multiply),
            "{name}: the dark combine must stay the bare multiplicative \
             modulation (expected `{multiply}`) — white is the role's \
             neutral, and the #4523 census shows shipped Oblivion meshes \
             depend on exactly this combine"
        );
    }
}

/// #4951 / REN-D2-2026-09-27-03 — `interleavedGradientNoise` must wrap its
/// frame term before the multiply. `cameraPos.w` runs to 2^24, and the f32
/// `fragCoord + frameCount * 5.588238` then loses the pixel coordinate's low
/// bits: after ~1 M frames the rough-glass scatter collapsed to 32 distinct
/// values, with 81 % of vertically adjacent pixels equal.
#[test]
fn interleaved_gradient_noise_keeps_its_resolution_over_a_session() {
    let math = include_str!("../../../shaders/include/math_common.glsl");
    let body = math
        .split_once("float interleavedGradientNoise(vec2 fragCoord, float frameCount) {")
        .expect("math_common.glsl must define interleavedGradientNoise")
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    let code = code_lines(body);
    assert!(
        code.contains("float frame = mod(frameCount, 64.0);")
            && code.contains("fragCoord + frame * vec2(5.588238, 5.588238)")
            && !code.contains("frameCount * vec2"),
        "IGN must multiply the 64-wrapped frame, never the raw frame count (#4951):\n{code}"
    );

    // f32 mirror of the GLSL, evaluated as the shader does (every op in f32).
    fn ign(x: f32, y: f32, frame_count: f32, wrap: bool) -> f32 {
        let frame = if wrap {
            frame_count - 64.0 * (frame_count / 64.0).floor()
        } else {
            frame_count
        };
        let (px, py) = (x + frame * 5.588238, y + frame * 5.588238);
        let inner = (px * 0.06711056 + py * 0.00583715).fract();
        (52.982_918_f32 * inner).fract()
    }
    fn distinct_and_vertical_equal(frame_count: f32, wrap: bool) -> (usize, f32) {
        let mut values = Vec::new();
        let mut equal = 0usize;
        for y in 0..256 {
            for x in 0..256 {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let v = ign(fx, fy, frame_count, wrap);
                values.push(v.to_bits());
                if v == ign(fx, fy + 1.0, frame_count, wrap) {
                    equal += 1;
                }
            }
        }
        values.sort_unstable();
        values.dedup();
        (values.len(), equal as f32 / 65536.0)
    }

    let early = distinct_and_vertical_equal(37.0, true);
    for frames in [1_000_037.0f32, 3_000_037.0, 16_777_000.0] {
        let wrapped = distinct_and_vertical_equal(frames, true);
        assert!(
            wrapped.0 >= early.0 / 2 && wrapped.1 < 0.05,
            "wrapped IGN at frame {frames} must keep frame-37 resolution: \
             {wrapped:?} vs {early:?}"
        );
    }
    // Fixture sanity: the unwrapped form really did degrade (the defect).
    let (distinct, vertical_equal) = distinct_and_vertical_equal(1_000_037.0, false);
    assert!(
        distinct <= 64 && vertical_equal > 0.5,
        "fixture sanity: the unwrapped product must collapse by ~1 M frames \
         ({distinct} distinct, {vertical_equal} vertical-equal)"
    );
}

/// #4955 / REN-D3-2026-09-27-04 — render-layer and fog-shape discriminants
/// come from the generated `RENDER_LAYER_*` / `FOG_VOLUME_SHAPE_*` constants
/// (derived from core's `RenderLayer` / `FogShape`), never hand-typed. #4846
/// converted only the sites it named; the literals left behind would keep
/// every test green while reordering either enum silently broke
/// architectural-glass classification, decal blending and the froxel shape
/// dispatch.
#[test]
fn layer_and_fog_shape_discriminants_are_never_hand_typed() {
    let sources = [
        ("triangle.frag", include_str!("../../../shaders/triangle.frag")),
        ("volumetrics_inject.comp", crate::source_scan::volumetrics_inject_glsl()),
        ("volumetrics.rs", include_str!("../volumetrics.rs")),
        ("context/draw.rs", include_str!("../context/draw.rs")),
        ("context/frame_params.rs", include_str!("../context/frame_params.rs")),
    ];
    for (name, src) in sources {
        let code = code_lines(src);
        for line in code.lines() {
            let compact: String = line.split_whitespace().collect();
            for subject in ["renderLayer", "layer"] {
                for op in ["==", "!="] {
                    let needle = format!("{subject}{op}");
                    let mut rest = compact.as_str();
                    while let Some(at) = rest.find(&needle) {
                        let after = &rest[at + needle.len()..];
                        let is_word_start = at == 0
                            || !rest[..at]
                                .chars()
                                .last()
                                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
                        assert!(
                            !(is_word_start && after.starts_with(|c: char| c.is_ascii_digit())),
                            "{name}: render layer compared against a literal — use \
                             RENDER_LAYER_* (#4955): {line}"
                        );
                        rest = after;
                    }
                }
            }
            for shape in ["center_shape.w", "center_shape[3]"] {
                for op in ['<', '>'] {
                    assert!(
                        !compact.contains(&format!("{shape}{op}")),
                        "{name}: fog shape classified by a threshold — compare against \
                         FOG_VOLUME_SHAPE_* exactly (#4955): {line}"
                    );
                }
            }
            // `shape > 2.5`-style dispatch on the local copy of the shape lane.
            for op in ['<', '>'] {
                let needle = format!("(shape{op}");
                if let Some(at) = compact.find(&needle) {
                    let after = &compact[at + needle.len()..];
                    let number: String =
                        after.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                    assert!(
                        !number.ends_with(".5"),
                        "{name}: fog shape classified by a threshold (#4955): {line}"
                    );
                }
            }
        }
    }
    // The dispatch must name each generated id it routes on.
    let inject = crate::source_scan::volumetrics_inject_glsl();
    for id in ["FOG_VOLUME_SHAPE_CONE", "FOG_VOLUME_SHAPE_BOX", "FOG_VOLUME_SHAPE_SPHERE"] {
        assert!(
            inject.contains(&format!("shape == float({id})")),
            "volumetrics_inject.comp's shape dispatch must compare against {id} (#4955)"
        );
    }
}

/// #4973 — `dielectricF0FromIor` floors η at vacuum. `((1-η)/(1+η))²` is
/// symmetric under η ↔ 1/η, so the old `1e-3` floor still mapped an unset
/// `ior = 0` to mirror-class F0; and no shader may re-clamp an IOR below 1.
#[test]
fn dielectric_ior_floor_is_vacuum_everywhere() {
    fn f0(eta: f32) -> f32 {
        let r = (1.0 - eta) / (1.0 + eta);
        r * r
    }
    assert!(f0(1e-3) > 0.99, "an epsilon floor does not prevent mirror F0");
    assert_eq!(f0(1.0), 0.0);

    let pbr = include_str!("../../../shaders/include/pbr.glsl");
    let helper = pbr
        .split("float dielectricF0FromIor(float eta) {")
        .nth(1)
        .expect("dielectricF0FromIor")
        .split('}')
        .next()
        .unwrap();
    assert!(helper.contains("float e = max(eta, 1.0);"));

    let sources = [
        ("pbr.glsl", pbr),
        ("triangle.frag", include_str!("../../../shaders/triangle.frag")),
        (
            "shadow_transport.glsl",
            include_str!("../../../shaders/include/shadow_transport.glsl"),
        ),
        ("water.frag", include_str!("../../../shaders/water.frag")),
    ];
    for (name, src) in sources {
        for sub_vacuum in ["ior, 1e-3)", "ior, 1.001)", "eta, 1e-3)"] {
            assert!(
                !src.contains(sub_vacuum),
                "{name} floors an IOR below vacuum (`{sub_vacuum}`)"
            );
        }
    }
}

/// #4979 — every main-pass fragment shader writing attachment 0 takes part in
/// the structured debug views: it implements the view or recedes to the flat
/// non-participant grey. Water and procedural blades used to write lit HDR
/// colour into raw oracles. Walks the shader directory so a new `.frag` must
/// be classified here.
#[test]
fn main_pass_fragment_shaders_honour_structured_debug_views() {
    // Post passes consume the views; the two ground-cover harness shaders are
    // a never-rasterised bench and the Phase 1 distribution debug view.
    const NOT_MAIN_PASS: &[&str] = &[
        "composite.frag",
        "presentation.frag",
        "ui.frag",
        "groundcover_bench.frag",
        "groundcover_debug.frag",
    ];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut main_pass = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        if name.ends_with(".frag") && !NOT_MAIN_PASS.contains(&name.as_str()) {
            main_pass.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    main_pass.sort();
    let names: Vec<&str> = main_pass.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["groundcover_blade.frag", "triangle.frag", "water.frag"],
        "classify the new fragment shader for #4979"
    );

    let view = include_str!("../../../shaders/include/render_debug_view.glsl");
    let predicate = view
        .split("bool renderDebugSurfaceRecedes(uint mode) {")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    for kept in [
        "RENDER_DEBUG_FINAL",
        "RENDER_DEBUG_LEGACY_FLAGS",
        "RENDER_DEBUG_COMPOSITE_TERM",
        "RENDER_DEBUG_VOLUMETRIC_TERM",
        "RENDER_DEBUG_VOLUMETRIC_RADIANCE",
    ] {
        assert!(predicate.contains(&format!("mode != {kept}")), "{kept}");
    }

    for (name, src) in &main_pass {
        if name == "triangle.frag" {
            // Implements the views itself and recedes under the water ones.
            assert!(src.contains("bool viewWaterDebug = debugMode == RENDER_DEBUG_WATER_TERM"));
            continue;
        }
        assert!(
            src.contains("#include \"include/render_debug_view.glsl\""),
            "{name} must include the shared participation rule"
        );
        let recede = src
            .find("if (renderDebugSurfaceRecedes(renderDebug.x)) {")
            .unwrap_or_else(|| panic!("{name} must recede under views it does not own"));
        let branch = &src[recede..];
        let branch = &branch[..branch.find("\n    }").unwrap()];
        assert!(
            branch.contains("outColor = vec4(RENDER_DEBUG_NON_PARTICIPANT_GREY, 1.0);"),
            "{name}"
        );
        // Its own views must be tested before the recede rule claims them.
        for (own_at, _) in src.match_indices("if (renderDebug.x == RENDER_DEBUG_") {
            assert!(own_at < recede, "{name}: own view tested after the recede rule");
        }
    }
}

#[test]
fn traced_mirror_material_debug_uses_the_production_reflection_reach() {
    let triangle = include_str!("../../../shaders/triangle.frag");
    assert!(triangle.contains("mirrorDir, RT_REFLECTION_MAX_DIST, fragInstanceIndex, hit)"));
    assert!(triangle.contains("R, RT_REFLECTION_MAX_DIST,"));
}

#[test]
fn sky_probe_occlusion_and_gi_share_the_sky_escape_reach() {
    let triangle = crate::MAIN_PASS_SOURCE;
    assert!(triangle.contains("RT_SKY_ESCAPE_MAX_DIST, VISIBILITY_MASK_ALL_OPAQUE"));
    assert!(triangle.contains("pathOrigin, 0.0, pathDir, RT_SKY_ESCAPE_MAX_DIST)"));
}

/// #5018 (REN-D10-2026-09-29-01) — the direct-light visibility ray must
/// orient its origin toward the LIGHT, not the viewer. The #4946
/// translucency back lobes are non-zero only when the light is behind the
/// surface, so a viewer-side origin starts the ray inside the fragment's
/// own triangle; `traceShadowTransmittanceDetailed` (tMin 0.0,
/// VISIBILITY_MASK_ALL_OPAQUE) commits that self-hit and zeroes the lobe.
/// Both finalize sites (ReSTIR + the compiled-out legacy WRS arm) must use
/// the direction-aware offset.
#[test]
fn direct_shadow_rays_orient_their_origin_toward_the_light() {
    let triangle = include_str!("../../../shaders/triangle.frag");
    assert!(
        !triangle.contains("shadowOffsetNormal"),
        "the viewer-side shadowOffsetNormal origin is back — it self-shadows \
         the #4946 translucency back lobes (#5018)"
    );
    let sites = triangle
        .matches("offsetRayOriginForDirection(\n                        fragWorldPos, geometricNormal, L)")
        .count()
        + triangle
            .matches("offsetRayOriginForDirection(\n                fragWorldPos, geometricNormal, L)")
            .count();
    assert_eq!(
        sites, 2,
        "both direct-light finalize sites (ReSTIR + legacy WRS) must build \
         the ray origin with the direction-aware offset"
    );
    // The helper itself must keep its flip-to-exit-side contract.
    let origin = include_str!("../../../shaders/include/ray_origin.glsl");
    assert!(
        origin.contains("vec3 offsetRayOriginForDirection(vec3 p, vec3 n, vec3 direction)")
            && origin.contains("dot(n, direction) >= 0.0 ? n : -n"),
        "offsetRayOriginForDirection must flip the normal to the ray's exit side"
    );
}

/// #5022 — since #4942 `dofParams.w` carries a 0/1/2 history mode, not a
/// binary `camera_static` flag. Layout tests cannot see a semantic change to
/// an existing lane, so pin the lane text in the `CameraUBO` member list: a
/// reader keyed on `== 1.0` would silently miss the scene-static parked state.
#[test]
fn camera_ubo_members_describe_dof_w_as_the_history_mode() {
    let line = CAMERA_UBO_MEMBERS_GLSL
        .lines()
        .find(|l| l.contains("vec4 dofParams;"))
        .expect("include/camera_ubo_members.glsl: no `vec4 dofParams;` member");
    assert!(
        line.contains("w = history mode (0 moving, 1 parked, 2 parked + scene-static"),
        "dofParams.w comment must describe the #4942 history mode: {line}"
    );
    // #5532 — mode 3 (#5369) must be described too; the prefix match above stays
    // green when it is missing.
    assert!(
        line.contains("3 parked + rig-geometry-static under flicker"),
        "dofParams.w comment must describe history mode 3 (#5369): {line}"
    );
}

/// #6735 - the blade tier's grass colour composes exactly like the terrain's ordered mix and like
/// `byroGcAffinity`: the BTXT base first, then one ordered mix per splat lane in lane order, indexed through
/// the same vec4-pair split, with lanes that name no coloured record dropping out (not pulling toward black).
/// And `byroGcLayerGrassColour` maps lane `i` to the host's `layer_grass_colour{i}`, which
/// `byroredux/src/render/groundcover.rs` fills from `cover_density_inputs`'s `layer_grass_colour[i]`.
#[test]
fn groundcover_grass_colour_composes_in_splat_lane_order() {
    let vert = include_str!("../../../shaders/groundcover_blade.vert");
    let flat_of = |name: &str| -> String {
        let body = vert
            .split(name)
            .nth(1)
            .unwrap_or_else(|| panic!("{name} must stay in groundcover_blade.vert"))
            .split("\n}")
            .next()
            .expect("function body terminates");
        body.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let colour = flat_of("vec4 byroGcGrassColour(");
    assert!(
        colour.contains("c.baseGrassColour.a > 0.5 ? vec4(c.baseGrassColour.rgb, 1.0) : vec4(0.0)"),
        "the walk must start from the BTXT base's colour, known-mass 1: {colour}"
    );
    assert!(
        colour.contains("for (uint i = 0u; i < TERRAIN_SPLAT_LAYERS; ++i)")
            && colour.matches("acc = acc * (1.0 - w) +").count() == 1,
        "one ordered mix per splat lane over TERRAIN_SPLAT_LAYERS, as the terrain shades: {colour}"
    );
    assert!(
        colour.contains("? splat0[i] : splat1[i - TERRAIN_SPLAT_LANES_PER_WORD]"),
        "the weights are indexed through the same vec4-pair split as byroGcAffinity (#5177): {colour}"
    );
    assert!(
        colour.contains("lane.a > 0.5 ? vec4(lane.rgb * w, w) : vec4(0.0)"),
        "an unknown lane drops out; it must not pull the colour toward black: {colour}"
    );
    assert!(
        colour.contains("acc.a > 1.0e-3 ? vec4(acc.rgb / acc.a, 1.0) : vec4(0.0)"),
        "rgb is the mean over the known mass, a = 1 only when any mass was known: {colour}"
    );

    // Lane i of the shader is lane i of the host record, for every lane.
    let lanes = flat_of("vec4 byroGcLayerGrassColour(");
    for i in 0..7 {
        assert!(
            lanes.contains(&format!("case {i}u: return c.layerGrassColour{i};")),
            "lane {i} must read layerGrassColour{i}: {lanes}"
        );
    }
    assert!(lanes.contains("default: return c.layerGrassColour7;"));
    let host = include_str!("../../../../../byroredux/src/render/groundcover.rs");
    for i in 0..8 {
        assert!(
            host.contains(&format!("layer_grass_colour{i}: cell.layer_grass_colour[{i}],")),
            "the host must fill the GPU cell's lane {i} from the record's lane {i}"
        );
    }
}

/// #6735 - the stateless local gust exists twice (`groundcover::local_gust` in core, read by the SpeedTree
/// sway, and `byroGcLocalGust` in `include/groundcover_wind.glsl`, read by blades and model plants) and
/// "must stay in step". There is no CPU run of the GLSL, so this compares what a one-sided edit would
/// change: every numeric literal of the three functions as a multiset, and the order in which the gust
/// constants are used. It does not prove the control flow equal (the two were read line by line when this
/// was written); it catches a changed hash constant, offset, salt multiplier or shift, and a constant swapped
/// for a neighbour.
#[test]
fn local_gust_rust_and_glsl_mirrors_use_the_same_numbers_in_the_same_order() {
    let rust_src = include_str!("../../../../core/src/ecs/components/groundcover.rs");
    let glsl_src = include_str!("../../../shaders/include/groundcover_wind.glsl");

    fn body<'a>(src: &'a str, signature: &str) -> &'a str {
        let at = src.find(signature).unwrap_or_else(|| panic!("{signature} must exist"));
        let rest = &src[at..];
        // The function ends at the first closing brace in column 0; the signature (its parameter
        // types carry digits, like `[f32; 2]`) is not part of the body that is compared.
        let rest = &rest[..rest.find("\n}").expect("function body terminates") + 2];
        &rest[rest.find('{').expect("function body opens")..]
    }
    let rust = [
        body(rust_src, "fn gust_mix("),
        body(rust_src, "fn gust_unit("),
        body(rust_src, "pub fn local_gust("),
    ]
    .join("\n");
    let glsl = [
        body(glsl_src, "uint byroGcGustMix("),
        body(glsl_src, "float byroGcGustUnit("),
        body(glsl_src, "float byroGcLocalGust("),
    ]
    .join("\n");

    let strip_comments = |src: &str| -> String {
        src.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n")
    };
    // Spelling differences between the languages that are not value differences.
    let rust = strip_comments(&rust).replace("std::f32::consts::PI", "3.14159265358979").replace(".powi(2)", "");
    let glsl = strip_comments(&glsl);

    // Numeric literals: hex (with `_`, `u`) and decimals, normalised; Rust array indices dropped.
    fn literals(src: &str, rust: bool) -> Vec<String> {
        let mut src = src.to_string();
        if rust {
            // `cell[0]`, `q[1]`, ...
            let mut out = String::new();
            let bytes = src.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'['
                    && let Some(end) = src[i..].find(']')
                        && src[i + 1..i + end].chars().all(|c| c.is_ascii_digit()) {
                            i += end + 1;
                            continue;
                        }
                out.push(bytes[i] as char);
                i += 1;
            }
            src = out;
        }
        let chars: Vec<char> = src.chars().collect();
        let mut found = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let prev_ident = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
            if c.is_ascii_digit() && !prev_ident {
                let start = i;
                i += 1;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || (chars[i] == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())))
                {
                    i += 1;
                }
                let raw: String = chars[start..i].iter().filter(|c| **c != '_').collect::<String>().to_lowercase();
                let raw = raw.trim_end_matches(['u', 'f', 'i']).to_string();
                let value = if let Some(hex) = raw.strip_prefix("0x") {
                    u64::from_str_radix(hex.trim_end_matches('u'), 16).map(|v| format!("{v}")).unwrap_or(raw.clone())
                } else if raw.contains('.') {
                    raw.parse::<f64>().map(|v| format!("{v}")).unwrap_or(raw.clone())
                } else {
                    raw.clone()
                };
                found.push(value);
            } else {
                i += 1;
            }
        }
        found.sort();
        found
    }
    assert_eq!(
        literals(&rust, true),
        literals(&glsl, false),
        "the Rust and GLSL gust bodies carry different numeric literals - a one-sided edit"
    );

    // The gust constants, in order of first use per function. Rust `WIND_GUST_X` <-> GLSL `GROUNDCOVER_GUST_X`;
    // the advection scale is `WIND_ADVECTION_SCALE` <-> `GROUNDCOVER_WIND_ADVECTION_SCALE`.
    fn constants(src: &str) -> Vec<String> {
        let mut out = Vec::new();
        for token in src.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            let name = token
                .strip_prefix("GROUNDCOVER_GUST_")
                .map(|rest| format!("GUST_{rest}"))
                .or_else(|| token.strip_prefix("WIND_GUST_").map(|rest| format!("GUST_{rest}")))
                .or_else(|| token.strip_prefix("GROUNDCOVER_WIND_ADVECTION_SCALE").map(|_| "ADVECTION_SCALE".to_string()))
                .or_else(|| (token == "WIND_ADVECTION_SCALE").then(|| "ADVECTION_SCALE".to_string()));
            if let Some(name) = name {
                out.push(name);
            }
        }
        // Rust divides `u` and `across` by the cell size in two statements, GLSL divides a `vec2`
        // once: a repeat of the same constant back to back is the same use.
        out.dedup();
        out
    }
    assert_eq!(constants(&rust), constants(&glsl), "the gust constants are used in a different order");
    assert!(!constants(&rust).is_empty(), "the constant scan found nothing - the prefixes drifted");
}

/// #4903 — the density field's affinity factor composes the BTXT base first
/// and mixes each splat lane over it in the terrain diffuse loop's order
/// (`a = base; a = mix(a, aff[i], w[i])`), exactly like `triangle.frag`'s
/// splat blend. The pre-#4903 form normalised by painted weight and
/// substituted a fabricated 0.15 for the unpainted base, so 30% dirt over
/// tundra read as *pure* dirt (0.15) while the terrain showed 70% tundra,
/// and `LSnow01` bases grew 7.5x their authored grass.
#[test]
fn groundcover_affinity_composes_the_base_in_diffuse_loop_order() {
    let density = include_str!("../../../shaders/include/groundcover_density.glsl");
    let body = density
        .split("float byroGcAffinity(")
        .nth(1)
        .expect("byroGcAffinity must stay in groundcover_density.glsl")
        .split("\n}")
        .next()
        .expect("function body terminates");
    // The composition: base first, then one ordered mix per lane in lane
    // order. #5173 — that walk is a `for` loop over `TERRAIN_SPLAT_LAYERS`
    // (the unrolled 8-mix form kept running on 8 lanes if the splat constant
    // grew, while `byroTerrainSplatAlbedo` followed it), so pin the loop
    // shape rather than a count of 8.
    assert!(
        body.contains("float a = baseAffinity;"),
        "byroGcAffinity must start from the base lane's authored affinity (#4903)"
    );
    assert!(
        body.contains("for (uint i = 0u; i < TERRAIN_SPLAT_LAYERS; ++i)")
            && body.matches("a = mix(a,").count() == 1,
        "byroGcAffinity must walk all TERRAIN_SPLAT_LAYERS lanes in order, one \
         ordered mix per lane (#4903, #5173 loop form)"
    );
    // The affinities must be indexed exactly like the weights — the same
    // vec4-pair split at TERRAIN_SPLAT_LANES_PER_WORD — so a lane bump moves
    // both chains together and a crossed pairing cannot come back (#5177).
    // Matched whitespace-insensitively so formatting cannot defeat the pin.
    let flat: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("? splat0[i] : splat1[i - TERRAIN_SPLAT_LANES_PER_WORD]")
            && flat.contains("? affinity0[i] : affinity1[i - TERRAIN_SPLAT_LANES_PER_WORD]"),
        "byroGcAffinity must index the affinities through the same lane loop \
         as the weights (#5177 pairing, #5173 loop form)"
    );
    // Both fabrications stay dead: no renormalisation by painted weight, no
    // default-affinity substitution for the unpainted base.
    assert!(
        !body.contains("/ total"),
        "byroGcAffinity must not renormalise by painted weight — the terrain's \
         own blend is an ordered mix over independent alphas (#4903)"
    );
    assert!(
        !body.contains("GROUNDCOVER_DEFAULT_AFFINITY"),
        "the unpainted base has a real LTEX and a real affinity; the fabricated \
         default substitution is gone (#4903)"
    );

    // The host-side half of the pin: the audit's counterexample. 30% dirt
    // (affinity 0.15) over a tundra base (affinity 0.9) must read 0.675 —
    // the ordered-mix value the terrain shows — not the renormalised 0.15.
    let compose = |base: f32, lanes: &[(f32, f32)]| {
        let mut a = base;
        for (w, aff) in lanes {
            a = a + (aff - a) * w; // mix(a, aff, w)
        }
        a.clamp(0.0, 1.0)
    };
    assert!((compose(0.9, &[(0.3, 0.15)]) - 0.675).abs() < 1e-6);
    assert_eq!(compose(0.02, &[]), 0.02, "an unpainted vertex reads the base");
}

/// #4907 — the blade's ground-colour coupling must compose the same colour
/// the terrain shows: the BTXT base under the shared ordered-mix helper
/// (`byroTerrainSplatAlbedo`), not a renormalised average of the ATXT
/// overlays. The pre-#4907 form read a 0.05 overlay as 100% of the ground
/// colour wherever the base carried the visible 95%, with a discontinuity
/// where paint thinned to nothing.
#[test]
fn blade_ground_colour_uses_the_shared_terrain_splat_chain() {
    let bindings = include_str!("../../../shaders/include/terrain_tile.glsl");
    let helper = bindings
        .split("vec3 byroTerrainSplatAlbedo(")
        .nth(1)
        .expect("byroTerrainSplatAlbedo must stay in terrain_tile.glsl")
        .split("\n}")
        .next()
        .expect("helper body terminates");
    assert!(
        helper.contains("vec3 albedo = baseRGB;"),
        "the chain starts from the BTXT base colour"
    );
    assert!(
        helper.contains("for (uint i = 0u; i < TERRAIN_SPLAT_LAYERS; ++i)")
            && helper.matches("albedo = mix(albedo,").count() == 1,
        "the helper walks all TERRAIN_SPLAT_LAYERS lanes in order, mixing each \
         over the running base — one ordered mix per layer, not a weighted sum"
    );
    assert!(
        !helper.contains("weightSum"),
        "the shared chain never renormalises by painted weight (#4907)"
    );

    let triangle = include_str!("../../../shaders/triangle.frag");
    // `terrainSplatActive` gates two blocks (the tile fetch and the colour
    // blend); the colour blend is the one that must shade through the
    // shared helper.
    let blends_through_helper = triangle
        .split("if (terrainSplatActive) {")
        .skip(1)
        .any(|branch| branch.contains("byroTerrainSplatAlbedo("));
    assert!(
        blends_through_helper,
        "the terrain branch must shade through the same helper — two copies \
         of the mix chain are how the blade drifted from the terrain (#4907)"
    );

    let blade = include_str!("../../../shaders/groundcover_blade.frag");
    let coupling = blade
        .split("if (vTerrainTileSlot != GROUNDCOVER_NO_TERRAIN_TILE) {")
        .nth(1)
        .expect("blade.frag keeps its ground-colour coupling block")
        // Up to the closing of the outer if: enough span for both arms.
        .split("\n    }")
        .next()
        .expect("coupling block terminates");
    let base_arm = coupling
        .split("} else {")
        .next()
        .expect("the base-resolved arm comes first");
    assert!(
        base_arm.contains("groundTile.baseDiffuseIndex != 0u")
            && base_arm.contains("byroTerrainSplatAlbedo("),
        "the base-resolved arm must blend base + overlays through the shared \
         helper (#4907)"
    );
    assert!(
        !base_arm.contains("/ weightSum"),
        "no renormalised average on the base-resolved path — the terrain's \
         own blend is an ordered mix over the base (#4907)"
    );

    // #5174 — when the terrain tile table is full, the cell record still
    // supplies the BTXT base the terrain draws, so its blades match the ground.
    let no_tile_arm = blade
        .split("} else if (vTerrainBaseIndex != 0u) {")
        .nth(1)
        .expect("blade.frag couples tile-less cells to their BTXT base (#5174)")
        .split("\n    }")
        .next()
        .expect("no-tile arm terminates");
    assert!(
        no_tile_arm.contains("textures[nonuniformEXT(vTerrainBaseIndex)]")
            && no_tile_arm.contains("rootGroundAlbedo = groundAlbedo;"),
        "the no-tile arm samples the cell's base and hands it to the shared \
         ground-colour step (#5174)"
    );
    // The one place the ground's colour reaches the blade: coupling-weighted
    // chroma at a single neutral brightness, so every arm above feeds the same
    // blend and lighting alone decides how bright the blade reads.
    assert!(
        blade.contains("if (haveGrassColour || haveRootGround) {")
            && blade.contains("byroLinearToOklab(rootGroundAlbedo),")
            && blade.contains("GROUNDCOVER_FLOOR_COLOUR_ROOT_SHARE")
            && blade.contains("clamp(sp.tipColour.a, 0.0, 1.0)")
            && blade.contains("byroOklabToLinearInGamut(")
            && blade.contains("GROUNDCOVER_NEUTRAL_LUMA"),
        "blade.frag must mix the floor texture's colour into the listed grass \
         colour and blend its chroma by the species coupling at \
         GROUNDCOVER_NEUTRAL_LUMA (EXAL §12.3)"
    );
    let blade_vert = include_str!("../../../shaders/groundcover_blade.vert");
    assert!(
        blade_vert.contains("vTerrainBaseIndex = ground.valid ? cell.baseDiffuseIndex : 0u;"),
        "the vertex stage forwards the cell's base handle, zeroed off-terrain (#5174)"
    );
}

/// #5191 — the front lobes must carry the geometric-horizon clamp:
/// post-#5018's direction-aware ray origin, a positive N·L with
/// Ng·L <= 0 on open or two-sided geometry reaches the light instead
/// of self-hitting, so `shadowableLightRadiance` clamps its front
/// lobes (diffuse core, specular, rim) on `step(0, dot(NG, L))`. The
/// back lobes (wrap excess, back-light, translucency) stay unclamped —
/// they are #5018's reason for the light-side origin; their closed-
/// mesh self-occlusion is #5192's separate decision. All four call
/// sites must pass the CURRENT fragment's geometric normal so the
/// #1369 bit-exactness invariant (unshadowed accumulation cancels
/// against the shadowed subtraction) holds.
#[test]
fn shadowable_light_radiance_horizon_clamps_its_front_lobes() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let body = glsl_fn_body(lighting, "vec3 shadowableLightRadiance(");

    let sig = lighting
        .find("uint i, vec3 N, vec3 NG, vec3 V, float NdotV")
        .expect("the signature must carry the geometric normal NG (#5191)");
    let clamp = body
        .find("float horizon = step(0.0, gNdotL);")
        .expect("the body must derive the horizon term from dot(NG, L) (#5191)");
    let spec = body
        .find("specular * specStrength * specColor * NdotL * horizon")
        .expect("the specular lobe must carry the clamp (#5191)");
    let rim = body
        .find("bethesdaRimFactor(mat, NdotV, NdotL * horizon)")
        .expect("the rim lobe must carry the clamp (#5191)");
    assert!(
        clamp < spec && spec < rim,
        "the horizon term must precede the lobes it clamps (#5191)"
    );
    let _ = sig;
    assert!(
        body.contains("bethesdaDiffuseLightFactor(mat, lightingMask, rawNdotL, horizon)"),
        "the diffuse front core must carry the clamp via the factor fn (#5191)"
    );
    assert!(
        !body.contains("horizon = 1.0"),
        "the shared BRDF must never see a neutralised horizon"
    );

    // Every triangle.frag call site passes the current fragment's
    // geometric normal — a stale or reprojected normal would break the
    // #1369 cancel invariant between the accumulate and subtract arms.
    let tri = include_str!("../../../shaders/triangle.frag");
        assert_eq!(
            tri.matches(", N, geometricNormal, V, NdotV, F0, albedo,").count(),
            4,
            "all four call sites (pass-1 accumulate, temporal reuse, spatial \
             reuse, legacy subtract) must pass geometricNormal (#5191 / #1369)"
        );
}

/// #5192 (REN-D10-2026-10-03-02) — the per-lobe visibility split.
///
/// The transmission-class lobes (soft-light wrap excess, back-light,
/// translucency — non-zero only where rawNdotL < 0) model light arriving
/// THROUGH the surface. Post-#5018's light-side ray origin starts the
/// shared shadow ray just inside a closed mesh and the far wall commits as
/// opaque, so one traced visibility for the whole BRDF zeroed exactly
/// these lobes inside shadowFade (and `mix(1, V, shadowFade)` handed them
/// back unshadowed past it — the authored soft terminator blinked on at
/// 12 000 BU). The resolution: `shadowableLightRadiance` splits its result
/// into reflection (return) + transmission (`transmissionRadiance` out),
/// and every visibility consumer shades only the reflection half with the
/// traced term — the transmission half stays unshadowed, the convention
/// the reference content authored those lobes under. This pins the split
/// at the source: the half-space gate, which accumulator each lobe feeds,
/// and the finalize's two-term estimate.
#[test]
fn shadowable_light_radiance_splits_transmission_lobes_from_traced_visibility() {
    let lighting = include_str!("../../../shaders/include/lighting.glsl");
    let body = glsl_fn_body(lighting, "vec3 shadowableLightRadiance(");

    // The out param is the split's shipping lane.
    assert!(
        lighting[..lighting.find("vec3 shadowableLightRadiance(").unwrap() + 600]
            .contains("out vec3 transmissionRadiance)"),
        "the signature must expose the transmission half (#5192)"
    );

    // The half-space gate: transmission is exactly the rawNdotL < 0 part.
    let back_side = body
        .find("float backSide = rawNdotL < 0.0 ? 1.0 : 0.0;")
        .expect("the split needs the back-side half-space gate (#5192)");
    let split = body
        .find("vec3 diffuseTransmission = diffuseFactor * backSide;")
        .expect("the wrap excess must be routed through the gate (#5192)");
    assert!(
        back_side < split,
        "the gate must be derived before the split uses it (#5192)"
    );

    // Front lobes feed brdfReflection (still horizon-clamped per #5191);
    // the back lobes feed brdfTransmission.
    assert!(
        body.contains("vec3 brdfReflection = diffuseBrdf * (diffuseFactor - diffuseTransmission)"),
        "the reflection half must exclude the gated transmission (#5192)"
    );
    assert!(
        body.contains("brdfTransmission += albedo * max(backLightingMap"),
        "the back-light lobe must feed the transmission half (#5192)"
    );
    assert!(
        body.contains("brdfTransmission += sssTint"),
        "the translucency lobe must feed the transmission half (#5192)"
    );
    assert!(
        body.contains("transmissionRadiance = brdfTransmission * unshadowedRadiance;")
            && body.contains("return brdfReflection * unshadowedRadiance;"),
        "both halves must leave scaled by the same unshadowed radiance (#5192)"
    );

    // triangle.frag — every call site takes the out param, the unshadowed
    // quantities recombine the halves, and the finalize shades only the
    // reflection half with the traced visibility.
    let tri = include_str!("../../../shaders/triangle.frag");
    for out_param in [
        "transmissionLobe",
        "rpTransmission",
        "rnTransmission",
        "legacyTransmissionLobe",
    ] {
        assert!(
            tri.contains(out_param),
            "a shadowableLightRadiance call site lost its `{out_param}` out \
             param — the split must reach every consumer (#5192)"
        );
    }
    assert!(
        tri.contains("vec3 fullRadiance = shadowableRadiance + transmissionLobe;"),
        "pass-1's unshadowed accumulation (Lo, restirUnshadowedSum, pHat) \
         must use the recombined FULL radiance (#5192)"
    );
    // The finalize's ASSIGNMENT (not the earlier `vec3 frameContribution =
    // vec3(0.0);` declaration) — anchor on the visibility product itself.
    let visibility_pos = tri
        .find("rad * restirW * visibility")
        .expect("the finalize must shade the reflection half by visibility (#5192)");
    let finalize = &tri[visibility_pos..visibility_pos + 400];
    assert!(
        finalize.contains("+ restirSelectedTransmission * restirW * transmissionVisibility;"),
        "the finalize must shade the transmission half by its OWN visibility, \
         not the shared one and not none (#5192/#5249)"
    );
    // #5249 — that visibility is a trace which skips the receiver's own
    // instance: the shared light-side ray self-occludes inside a closed
    // body for exactly the rawNdotL < 0 lobes (#5192's zero), while the
    // unshadowed interlude re-opened #4946's wall-bleed for every light.
    let skip_pos = tri
        .find("traceLightTransmittanceSkippingInstance(")
        .expect("the finalize must trace the transmission half's own visibility (#5249)");
    let skip_call = &tri[skip_pos..skip_pos + 400];
    assert!(
        skip_call.contains("fragInstanceIndex"),
        "the skip trace must pass the fragment's own instance (#5249)"
    );
    assert!(
        skip_pos < visibility_pos,
        "the skip trace is computed before the finalize assignment that uses it (#5249)"
    );
    let transport = include_str!("../../../shaders/include/shadow_transport.glsl");
    let skip_body = transport
        .find("vec3 traceShadowTransmittanceSkippingInstance(")
        .expect("shadow_transport.glsl must define the own-instance skip trace (#5249)");
    let skip_body = &transport[skip_body..];
    assert!(
        skip_body.contains("rayQueryGetIntersectionInstanceCustomIndexEXT")
            && skip_body.contains("advanceShadowRayPastHit"),
        "the skip trace must walk past own hits, not zero on them (#5249) — \
         zeroing is the #5192 self-occlusion this exists to avoid"
    );
    // The selection registers must be wired at all three selection sites,
    // or the finalize reads a stale zero transmission for reused picks.
    // (4 matches = the zero-init declaration + the three sites.)
    assert_eq!(
        tri.matches("restirSelectedTransmission = ").count(),
        4,
        "all three selection sites (streaming, temporal reuse, spatial \
         reuse) must set the transmission companion register (#5192)"
    );
}

/// #6317 — Rust holds no mirror of the reservoir record, only the byte stride
/// `RESERVOIR_STRIDE`, and `reservoir_stride_matches_shader` asserts that against
/// a literal. This is the leg that ties the GLSL record to the host: every field
/// a 4-byte scalar (no std430 vector alignment) and the whole struct exactly
/// `RESERVOIR_STRIDE`.
#[test]
fn reservoir_glsl_is_scalars_at_the_host_stride() {
    let fields = parse_glsl_struct_fields_typed(RESERVOIR_GLSL, "struct Reservoir");
    assert!(
        fields.len() >= 8,
        "parsed only {} Reservoir field(s) — parser likely broke",
        fields.len()
    );
    for (ty, field) in &fields {
        assert!(
            matches!(ty.as_str(), "uint" | "float" | "int"),
            "Reservoir.{field} is `{ty}`: the host sizes the buffer as packed 4-byte \
             scalars, so a vector would change the std430 stride"
        );
    }
    assert_eq!(
        fields.len() as u64 * 4,
        crate::vulkan::restir::RESERVOIR_STRIDE,
        "the GLSL `struct Reservoir` must be exactly RESERVOIR_STRIDE bytes"
    );
}

/// #7893 — the radiance cache's `entries[]` is indexed by the shaders at the std430 size of
/// `struct RadianceCacheEntry`, and the host sizes the buffer as `CACHE_ENTRIES_OFFSET + count ×
/// CACHE_ENTRY_STRIDE`. Two shaders declare the struct: the include (the main pass and the update
/// pass) and the resolve pass, which declares the buffer itself and keeps its own copy. A record
/// wider than the stride runs the last entries past the end of the buffer, and one narrower leaves
/// the passes striding the same buffer differently; nothing else checks either, since the set-2
/// layout is not reflected. The record was 48 B against a 64 B stride (and the design's 64 B) until
/// both copies gained a spare `uvec4`.
#[test]
fn radiance_cache_entry_glsl_is_the_host_stride() {
    let stride = crate::vulkan::radiance_cache::CACHE_ENTRY_STRIDE;
    let copies = [
        ("include/radiance_cache.glsl", include_str!("../../../shaders/include/radiance_cache.glsl")),
        ("radiance_cache_resolve.comp", include_str!("../../../shaders/radiance_cache_resolve.comp")),
    ];
    let mut first: Option<Vec<(String, String)>> = None;
    for (name, src) in copies {
        let fields = parse_glsl_struct_fields_typed(src, "struct RadianceCacheEntry");
        assert!(
            fields.len() >= 6,
            "parsed only {} RadianceCacheEntry field(s) in {name} — parser likely broke",
            fields.len()
        );
        let size = std430_struct_size(&fields) as u64;
        assert_eq!(
            size, stride,
            "`struct RadianceCacheEntry` in {name} is {size} B under std430 but the host strides the cache buffer at \
             {stride} B per entry (#7893)"
        );
        match &first {
            None => first = Some(fields),
            Some(want) => assert_eq!(&fields, want, "{name} declares the entry differently from the include"),
        }
    }
}

/// #8085 — both shader copies declare `RadianceCacheBuffer` as six header words
/// (`cacheEntryCount`, `cacheFrame`, `cacheLevelCount`, `cacheStaleFrames`,
/// `cacheOccupancy`, `cacheEvictions`) followed by `entries[]`. The host
/// mirrors that three ways: `CACHE_HEADER_WORDS = 6` with `write_header`'s
/// positional `[u32; 6]` (field order only in a comment),
/// `CACHE_ENTRIES_OFFSET = (6 * 4).next_multiple_of(16)`, and
/// `CACHE_OCCUPANCY_OFFSET = 4 * 4` = 16 used by the telemetry readback.
/// Nothing parses the header block, so adding or reordering a word in a
/// shader shifts `entries[]` and the occupancy/eviction offsets without any
/// test or validation error catching it (the set-2 layout is not reflected).
/// Pin the header layout in both shader copies.
#[test]
fn radiance_cache_header_glsl_is_the_host_layout() {
    let copies = [
        ("include/radiance_cache.glsl", include_str!("../../../shaders/include/radiance_cache.glsl")),
        ("radiance_cache_resolve.comp", include_str!("../../../shaders/radiance_cache_resolve.comp")),
    ];
    let mut first: Option<Vec<(String, String)>> = None;
    for (name, src) in copies {
        let body = extract_struct_body(src, "buffer RadianceCacheBuffer")
            .unwrap_or_else(|| panic!("source must declare `buffer RadianceCacheBuffer` in {name}"));
        let fields = parse_glsl_member_list_typed(body);
        assert!(
            fields.len() == 6,
            "parsed only {} RadianceCacheBuffer field(s) in {name} — parser likely broke or header changed",
            fields.len()
        );
        let expected: Vec<(String, String)> = [
            ("uint".to_string(), "cacheEntryCount".to_string()),   // word 0
            ("uint".to_string(), "cacheFrame".to_string()),        // word 1
            ("uint".to_string(), "cacheLevelCount".to_string()),   // word 2
            ("uint".to_string(), "cacheStaleFrames".to_string()),  // word 3
            ("uint".to_string(), "cacheOccupancy".to_string()),    // word 4
            ("uint".to_string(), "cacheEvictions".to_string()),    // word 5
        ]
        .to_vec();
        assert_eq!(
            fields, expected,
            "RadianceCacheBuffer header fields in {name} are {fields:?} — expected {expected:?} in order"
        );
        // `cacheOccupancy` is word 4 (0-based index 3), so its byte offset is 4*4 = 16,
        // which must match CACHE_OCCUPANCY_OFFSET.
        assert_eq!(
            crate::vulkan::radiance_cache::CACHE_OCCUPANCY_OFFSET,
            4 * 4,
            "CACHE_OCCUPANCY_OFFSET must be 4*4=16 to match cacheOccupancy at word 4"
        );
        match &first {
            None => first = Some(fields),
            Some(want) => assert_eq!(&fields, want, "{name} declares the header differently from the include"),
        }
    }
}

/// M39 (A11) — a partly resident streamed texture's view starts at chain level
/// `first_resident`, so an absolute LOD counted from the full chain (the
/// roughness·8 reflection blur, the refraction mip floor, the glass blurs)
/// reads that many levels too coarse unless it goes through `residentLod`.
/// Every explicit-LOD sample of the 2D bindless array — `textureLod` or
/// `texelFetch` on `textures[…]`, in *every* shader source (#6932: the scan
/// read only `ray_hit.glsl` and `triangle.frag`) — samples LOD 0 (the finest
/// resident level is the intended one), a LOD made view-relative by
/// `residentLod`, or a reviewed LOD in [`REVIEWED_EXPLICIT_LODS`].
#[test]
fn explicit_bindless_lods_are_view_relative_under_streaming() {
    /// Explicit LODs reviewed as correct under streaming without `residentLod`,
    /// by (shader, LOD expression), with the reason. A new site is not added
    /// here without the same review.
    const REVIEWED_EXPLICIT_LODS: &[(&str, &str, &str)] = &[
        (
            "include/sky.glsl",
            "cloud_layer_lod(base_lod, tile_scale, texture_index)",
            "built from `textureSize(textures[i], 0)`, the view's own level 0: already view-relative",
        ),
        (
            "water.frag",
            "log2(max(texels, 1.0))",
            "the caustic gather's footprint in texels of `textureSize(textures[i], 0)`: view-relative",
        ),
        (
            "include/material_sampling.glsl",
            "lod",
            "the parallax height LOD comes from `textureQueryLod`, which is view-relative",
        ),
        (
            "include/clouds.glsl",
            "12.0",
            "past every mip chain: clamps to the 1x1 mean whatever the view's first level",
        ),
    ];

    let bindings = crate::source_scan::strip_glsl_comments(include_str!(
        "../../../shaders/include/bindings.glsl"
    ));
    assert!(
        bindings
            .contains("layout(std430, set = 0, binding = 2) readonly buffer TextureFirstLevels")
            && bindings.contains("float residentLod(uint handle, float chainLod)"),
        "bindings.glsl must declare the first-level table and `residentLod`"
    );

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut files = Vec::new();
    let mut dirs = vec![root.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("the shader directory") {
            let path = entry.expect("a shader directory entry").path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                matches!(e, "glsl" | "frag" | "vert" | "comp" | "rgen" | "rchit" | "rahit" | "rmiss" | "geom")
            }) {
                files.push(path);
            }
        }
    }
    files.sort();
    assert!(files.len() > 20, "found only {} shader sources under {}", files.len(), root.display());

    let (mut corrected, mut reviewed_seen, mut scanned) = (0, Vec::new(), 0);
    for path in &files {
        let name = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let src = crate::source_scan::strip_glsl_comments(&std::fs::read_to_string(path).unwrap());
        for function in ["textureLod(", "texelFetch("] {
            let mut rest = src.as_str();
            while let Some(start) = rest.find(function) {
                let call = &rest[start + function.len()..];
                // The argument list up to the matching close paren, and the last
                // top-level argument in it (the LOD).
                let (mut depth, mut end, mut last_arg) = (1usize, 0usize, 0usize);
                for (i, c) in call.char_indices() {
                    match c {
                        '(' | '[' => depth += 1,
                        ')' | ']' => {
                            depth -= 1;
                            if depth == 0 {
                                end = i;
                                break;
                            }
                        }
                        ',' if depth == 1 => last_arg = i + 1,
                        _ => {}
                    }
                }
                assert!(end > 0, "{name}: unbalanced {function} call");
                let args = &call[..end];
                rest = &call[end..];
                if !args.trim_start().starts_with("textures[") {
                    continue;
                }
                scanned += 1;
                let lod = args[last_arg..].split_whitespace().collect::<Vec<_>>().join(" ");
                if lod == "0.0" || lod == "0" {
                    continue;
                }
                if lod.starts_with("residentLod(") {
                    corrected += 1;
                    continue;
                }
                assert!(
                    REVIEWED_EXPLICIT_LODS.iter().any(|(file, reviewed, _)| *file == name && *reviewed == lod),
                    "{name}: `{function}{}` samples the streamed 2D array at an explicit LOD that is \
                     neither 0 nor `residentLod(handle, lod)`: counted from the full chain it reads \
                     too coarse under streaming (M39 A11). Wrap it, or review it into \
                     REVIEWED_EXPLICIT_LODS with the reason it is view-relative",
                    args.split_whitespace().collect::<Vec<_>>().join(" ")
                );
                reviewed_seen.push((name.clone(), lod));
            }
        }
    }
    // Each entry is one reviewed call site. It matches on (file, LOD text), so a bare name such as
    // `lod` would otherwise also pass a second, unreviewed call in the same file that happens to
    // spell its LOD the same way (INC2-3): exactly one match each.
    for (file, lod, _) in REVIEWED_EXPLICIT_LODS {
        let sites = reviewed_seen.iter().filter(|(seen_file, seen_lod)| seen_file == file && seen_lod == lod).count();
        assert!(sites != 0, "REVIEWED_EXPLICIT_LODS names `{lod}` in {file}, which the scan no longer finds: drop the stale entry");
        assert_eq!(
            sites, 1,
            "`{lod}` in {file} now matches {sites} explicit-LOD samples; only one was reviewed. Review the new one and give it \
             its own entry (rename its LOD if the text collides)"
        );
    }
    // sampleRayHitBase + six rayHitAlbedo/rayHitEmission roles + three glass
    // blurs: a scan that finds fewer has stopped reading the code.
    assert!(
        corrected >= 10,
        "found only {corrected} corrected explicit-LOD samples"
    );
    assert!(scanned > corrected + REVIEWED_EXPLICIT_LODS.len(), "the LOD-0 samples were read too");
}

/// Every GLSL source under `shaders/`, as (relative path, code without comments).
fn all_shader_code() -> Vec<(String, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("shader dir") {
            let path = entry.expect("shader dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("vert" | "frag" | "comp" | "glsl")
            ) {
                let name = path.strip_prefix(&root).expect("under root");
                let src = std::fs::read_to_string(&path).expect("shader source");
                let code = byroredux_core::source_scan::strip_comments(&src);
                found.push((name.to_string_lossy().replace('\\', "/"), code));
            }
        }
    }
    found.sort();
    found
}

/// SMM-OPA-002 — every coverage test takes its alpha through
/// `include/coverage_alpha.glsl`, between the BC1 pin and the material alpha,
/// as the visible surface does. A new shader that runs the alpha comparison
/// fails here until it is listed with its own order check.
#[test]
fn every_coverage_reader_uses_the_opacity_source() {
    let sources = all_shader_code();
    let readers: Vec<&str> = sources
        .iter()
        .filter(|(name, code)| {
            name != "include/alpha_compare.glsl" && code.contains("alphaComparePass(")
        })
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        readers,
        ["include/ray_hit.glsl", "triangle.frag", "volumetrics_inject.comp"],
        "the set of shaders that run an alpha comparison changed: a coverage \
         reader must take its alpha through coverage_alpha.glsl (SMM-OPA-002)"
    );

    let code = |name: &str| {
        let found = sources.iter().find(|(n, _)| n == name);
        found.map(|(_, c)| c.as_str()).expect("listed shader")
    };
    // (shader, enclosing function, BC1 pin, coverage source, material alpha)
    for (file, function, pin, source, material_alpha) in [
        (
            "triangle.frag",
            "void shade_fragment()",
            "texColor.a = 1.0;",
            "texColor.a = coverageAlphaGrad(",
            "texColor.a *= mat.materialAlpha",
        ),
        (
            "include/ray_hit.glsl",
            "bool rayHitHasCoverage(",
            "alpha = 1.0;",
            "alpha = coverageAlphaLod(mat.opacityMapIndex, alpha, uv);",
            "alpha *= mat.materialAlpha",
        ),
        (
            "volumetrics_inject.comp",
            "bool sunHitIsSolid(",
            "alpha = 1.0;",
            "alpha = coverageAlphaLod(",
            "alpha *= materialWordFloat(materialId, MATERIAL_ALPHA_WORD)",
        ),
    ] {
        let body = glsl_fn_body(code(file), function);
        let at = |needle: &str| {
            body.find(needle)
                .unwrap_or_else(|| panic!("{file}: `{function}` must contain `{needle}`"))
        };
        let (pin, source, scaled, compare) =
            (at(pin), at(source), at(material_alpha), at("alphaComparePass("));
        assert!(
            pin < source && source < scaled && scaled < compare,
            "{file}: coverage order must be BC1 pin, opacity source, material alpha, comparison"
        );
    }
    // The word the volumetrics trace reads is the opacity lane.
    assert!(code("volumetrics_inject.comp")
        .contains("materialId * GPU_MATERIAL_STRIDE_WORDS + MATERIAL_OPACITY_MAP_WORD"));
    // Glass shadow attenuation reads the carried sample, so it takes the source too.
    assert!(glsl_fn_body(code("include/ray_hit.glsl"), "bool rayHitHasCoverage(")
        .contains("baseSample.a = alpha;"));
}

/// SMM-GPU-002 — the opacity branch runs only for a bound map: an unbound lane
/// (0) returns the base alpha before any sample, and the carried ray sample is
/// rewritten under the same gate.
#[test]
fn opacity_branches_are_gated_on_a_bound_map() {
    let sources = all_shader_code();
    let code = |name: &str| {
        let found = sources.iter().find(|(n, _)| n == name);
        found.map(|(_, c)| c.as_str()).expect("listed shader")
    };
    for function in ["float coverageAlphaGrad(", "float coverageAlphaLod("] {
        let body = glsl_fn_body(code("include/coverage_alpha.glsl"), function);
        let gate = body.find("if (opacityMap == 0u) return baseAlpha;").expect("gate");
        assert!(gate < body.find("texture").expect("sample"), "{function}");
    }
    let rays = glsl_fn_body(code("include/ray_hit.glsl"), "bool rayHitHasCoverage(");
    let gate = rays.find("if (mat.opacityMapIndex != 0u) {").expect("gate");
    assert!(gate < rays.find("baseSample.a = alpha;").expect("rewrite"));
    // Nothing else samples the lane.
    for (name, text) in &sources {
        assert!(
            !text.contains("textures[nonuniformEXT(mat.opacityMapIndex)]"),
            "{name} samples the opacity lane outside coverage_alpha.glsl"
        );
    }
}

/// SMM-GPU-002 — each roughness and metalness map is sampled only when bound,
/// and nothing samples a lane outside `include/material_pbr.glsl`.
#[test]
fn pbr_map_branches_are_gated_on_a_bound_map() {
    let sources = all_shader_code();
    let include = sources
        .iter()
        .find(|(name, _)| name == "include/material_pbr.glsl")
        .map(|(_, code)| code.as_str())
        .expect("material_pbr.glsl");
    for function in ["void applyMaterialPbrMaps(", "void applyRayHitPbrMaps("] {
        let body = glsl_fn_body(include, function);
        for lane in ["mat.roughnessMapIndex", "mat.metalnessMapIndex"] {
            let gate = body
                .find(&format!("if ({lane} != 0u) {{"))
                .unwrap_or_else(|| panic!("{function} has no gate on {lane}"));
            let sample = body
                .find(&format!("textures[nonuniformEXT({lane})]"))
                .unwrap_or_else(|| panic!("{function} does not sample {lane}"));
            assert!(gate < sample, "{function} samples {lane} before its gate");
        }
        assert_eq!(body.matches("textures[").count(), 2, "{function}");
    }
    for (name, text) in &sources {
        for lane in ["mat.roughnessMapIndex)]", "mat.metalnessMapIndex)]"] {
            assert!(
                name == "include/material_pbr.glsl" || !text.contains(lane),
                "{name} samples a material PBR lane outside material_pbr.glsl"
            );
        }
    }
}

/// SMM-PBR-001/002/004 — the visible surface and every traced hit that shades
/// with roughness or metalness take the maps first, and the legacy per-texel
/// changes leave a mapped value alone. A new shader that reads either field of
/// a material fails here until it is listed.
#[test]
fn every_pbr_reader_takes_the_maps() {
    let sources = all_shader_code();
    let readers: Vec<&str> = sources
        .iter()
        .filter(|(name, code)| {
            // `sky_prefilter.comp`'s is a push-constant of its own.
            name != "sky_prefilter.comp"
                && (code.contains(".roughness") || code.contains(".metalness"))
        })
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        readers,
        [
            "include/lighting.glsl",
            "include/material_pbr.glsl",
            "include/path_walk.glsl",
            "triangle.frag"
        ]
    );
    let code = |name: &str| {
        let found = sources.iter().find(|(n, _)| n == name);
        found.map(|(_, c)| c.as_str()).expect("listed shader")
    };
    let frag = code("triangle.frag");
    let at = |needle: &str| frag.find(needle).unwrap_or_else(|| panic!("{needle:?}"));
    // The visible surface: after the scalars, before the gloss mask and weather.
    let visible = at("applyMaterialPbrMaps(mat, sampleUV, roughness, metalness);");
    assert!(at("float roughness = mat.roughness;") < visible);
    assert!(visible < at("if (mat.glossMapIndex != 0u) {"));
    assert!(visible < at("if (weatherWetFilm > 0.0 || weatherSnow > 0.0) {"));
    assert!(frag.contains("} else if (mat.roughnessMapIndex == 0u) {"), "SMM-PBR-001 gloss");
    assert!(frag.contains("&& mat.multiLayerEnvmapStrength > 0.3 && mat.metalnessMapIndex == 0u"));
    // The path loop: its copy of the hit's record is patched before either
    // consumer, the emitter shading (lighting.glsl) and the bounce sample.
    let walk = code("include/path_walk.glsl");
    let at = |needle: &str| walk.find(needle).unwrap_or_else(|| panic!("{needle:?}"));
    let traced = at("applyRayHitPbrMaps(hitMat, hitUV);");
    assert!(at("hitInst, hitMat, hitUV, hitBase, blocked);") < traced);
    assert!(traced < at("hitDirect = pathHitRadiance("));
    assert!(traced < at("hitAlbedo, hitMat.metalness, hitMat.roughness, hitMat.ior,"));
    assert_eq!(walk.matches("pathHitRadiance(").count(), 1);
    for (name, text) in &sources {
        assert!(
            name == "include/path_walk.glsl"
                || name == "include/lighting.glsl"
                || !text.contains("pathHitRadiance("),
            "{name} shades a path hit without taking the maps"
        );
    }
}

/// RCG-CACHE-002 / RCG-UPD-004 — the update pass sees and shades what the main pass does: both
/// run the walk in include/path_walk.glsl, neither keeps a hit shader of its own, and both key
/// the cache on the walk's first shaded surface.
#[test]
fn the_radiance_cache_update_pass_runs_the_main_pass_walk() {
    let sources = all_shader_code();
    let code = |name: &str| {
        let found = sources.iter().find(|(n, _)| n == name);
        found.map(|(_, c)| c.as_str()).expect("listed shader")
    };
    for file in ["triangle.frag", "radiance_cache_update.comp"] {
        let text = code(file);
        assert!(text.contains("#include \"include/path_walk.glsl\""), "{file}");
        assert_eq!(text.matches("traceBoundedPath(").count(), 1, "{file} walks one path");
        assert!(!text.contains("pathHitRadiance("), "{file} shades path hits of its own");
    }
    let walk = code("include/path_walk.glsl");
    for needle in [
        "rayHitHasCoverage(",
        "applyRayHitPbrMaps(hitMat, hitUV);",
        "hitMat.materialKind == MATERIAL_KIND_GLASS",
        "rayHitEmission(",
        "pathHitRadiance(",
    ] {
        assert!(walk.contains(needle), "the walk lost `{needle}`");
    }
    assert!(code("triangle.frag").contains("radianceCacheQuery(path.surfacePos"));
    assert!(code("radiance_cache_update.comp").contains("radianceCacheUpdateHit(path.surfacePos"));
}

/// #8100 — the update's three stores are not atomic together, so it claims the slot
/// for one voxel before them and the resolve pass releases the claim. Without the
/// release, a slot would stay with its first voxel until the cache is recreated.
#[test]
fn the_radiance_cache_update_claims_a_slot_and_resolve_releases_it() {
    let include = include_str!("../../../shaders/include/radiance_cache.glsl");
    let claim = include
        .find("atomicCompSwap(radianceCache.entries[slot].pad1, 0u, fullKey)")
        .expect("the update no longer claims the slot");
    let store = include
        .find("radianceCache.entries[slot].radiance = radiance;")
        .expect("the update no longer stores the sample");
    assert!(claim < store, "the claim must precede the stores");
    let resolve = include_str!("../../../shaders/radiance_cache_resolve.comp");
    assert!(resolve.contains("radianceCache.entries[slot].pad1 = 0u;"));
}

/// #7767 — a ray treats a lit blended surface as stopping its coverage's share,
/// not all of it: visibility walks multiply the rest through, the path tracer
/// accepts the hit with that probability, and the single-surface rays stop at
/// half. A rule that blocked at any covered texel gave faint webs and stains
/// solid shadows and solid reflections.
#[test]
fn a_ray_takes_a_lit_blend_by_its_coverage() {
    let sources = all_shader_code();
    let code = |name: &str| {
        let found = sources.iter().find(|(n, _)| n == name);
        found.map(|(_, c)| c.as_str()).expect("listed shader")
    };
    for (file, function) in [
        ("include/ray_hit.glsl", "bool rayHitHasCoverage("),
        ("volumetrics_inject.comp", "bool sunHitIsSolid("),
    ] {
        let body = glsl_fn_body(code(file), function);
        assert!(body.contains("blocked = clamp(alpha, 0.0, 1.0);"), "{file}");
        for kind in ["MATERIAL_KIND_GLASS", "MATERIAL_KIND_EFFECT_SHADER", "MATERIAL_KIND_FIRE_REFRACTION"] {
            assert!(body.contains(kind), "{file}: {kind} keeps its own rule");
        }
    }
    let walk = glsl_fn_body(code("include/shadow_transport.glsl"), "vec3 traceShadowTransmittanceDetailed(");
    assert!(walk.contains("transmission *= 1.0 - blocked;"), "the surface walk passes the rest through");
    let sun = glsl_fn_body(code("volumetrics_inject.comp"), "float sunRayVisibilityAlphaAware(");
    assert!(sun.contains("visibility *= 1.0 - blocked;"), "the froxel sun walk passes the rest through");
    assert!(code("include/path_walk.glsl").contains(".x >= blocked)) {"), "the path tracer accepts by coverage");
    for file in ["include/raytrace.glsl", "water.frag"] {
        assert!(code(file).contains("rayHitStopsSharpRay(blocked)"), "{file}");
    }
}

/// #7767 / SMM-OPA-003 — a lit blended surface blends by the coverage chain's
/// value (texture or opacity-map alpha × material alpha × vertex alpha). Glass
/// is the one kind that replaces it. A rule that took the material's alpha
/// alone drew stains, webs, brows and face scars as solid sheets.
#[test]
fn a_lit_blend_takes_its_alpha_from_the_coverage_chain() {
    let sources = all_shader_code();
    let frag = sources
        .iter()
        .find(|(name, _)| name == "triangle.frag")
        .map(|(_, code)| code.as_str())
        .expect("triangle.frag");
    let initial = "float finalAlpha = texColor.a;";
    let start = frag.find(initial).expect("final alpha") + initial.len();
    let end = start
        + frag[start..]
            .find("float auxiliaryAlpha")
            .expect("the colour output");
    let composite = &frag[start..end];
    assert_eq!(
        composite.matches("finalAlpha =").count(),
        1,
        "only glass may replace the final alpha"
    );
    assert!(composite.contains("finalAlpha = clamp(glassFresnel"));
    for operator in ["finalAlpha *=", "finalAlpha +=", "finalAlpha -="] {
        assert!(!composite.contains(operator), "{operator} rescales coverage");
    }
}

/// SMM-AO-001 (#7423) — screen-space and material occlusion meet in one
/// function, which takes the lower value and floors the result. Every ambient
/// term that samples SSAO goes through it, the material value reaches nothing
/// else, and the three special-path ambient additions are not darkened.
#[test]
fn material_occlusion_combines_with_ssao_in_one_place() {
    let sources = all_shader_code();
    let code = |name: &str| {
        let found = sources.iter().find(|(n, _)| n == name);
        found.map(|(_, c)| c.as_str()).expect("listed shader")
    };
    let include = code("include/material_occlusion.glsl");
    assert!(glsl_fn_body(include, "float ambientOcclusionTerm(")
        .contains("return max(min(screenSpace, material), floorValue);"));
    let frag = code("triangle.frag");
    // The declaration and the two combines; no other expression reads it.
    assert_eq!(
        frag.matches("materialOcclusion").count() - frag.matches("materialOcclusionValue(").count(),
        3,
        "material occlusion is read outside ambientOcclusionTerm"
    );
    // The two SSAO consumers (probe share, diffuse) combine; the third sample
    // is the raw value the DBG_VIZ_AO view shows.
    assert_eq!(frag.matches("ambientOcclusionTerm(").count(), 2);
    assert_eq!(frag.matches("texture(aoTexture, aoUV).r").count(), 3);
    assert!(frag.contains("float ao = max(texture(aoTexture, aoUV).r, 0.20);"));
    // The four listed terms keep reading the combined values.
    for term in [
        "pow(NdotV + envAO,",
        "skyDiffuse * (1.0 - tracedDiffuseWeight) * combinedAO + indirect;",
        "indirectLight = ambient_dir * combinedAO + indirect;",
        "float ambientAO = max(combinedAO, AMBIENT_AO_FLOOR);",
    ] {
        assert!(frag.contains(term), "{term:?}");
    }
    // The glass rim ambient stays undarkened.
    assert!(frag.contains("directLight += rimAmbient * rimFactor * 0.15;"));
}

/// SMM-GPU-002 — the occlusion map is sampled only when bound, and nothing
/// samples its lane outside `include/material_occlusion.glsl`.
#[test]
fn occlusion_map_branch_is_gated_on_a_bound_map() {
    let sources = all_shader_code();
    let include = sources
        .iter()
        .find(|(name, _)| name == "include/material_occlusion.glsl")
        .map(|(_, code)| code.as_str())
        .expect("material_occlusion.glsl");
    let body = glsl_fn_body(include, "float materialOcclusionValue(");
    let gate = body.find("if (mat.occlusionMapIndex == 0u) {").expect("gate");
    let sample = body
        .find("textures[nonuniformEXT(mat.occlusionMapIndex)]")
        .expect("sample");
    assert!(gate < sample);
    for (name, text) in &sources {
        assert!(
            name == "include/material_occlusion.glsl"
                || !text.contains("mat.occlusionMapIndex"),
            "{name} reads the occlusion lane outside material_occlusion.glsl"
        );
    }
}
