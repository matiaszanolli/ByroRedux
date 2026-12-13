//! Unit tests for `GpuMaterial` / `MaterialTable` — dedup hashing, the
//! `std430` layout pin, preset construction, and material-table interning.
//! Extracted from `material.rs` (#2257) to keep the production code from
//! carrying its own ~900-line test module inline, mirroring the
//! `texture_registry.rs` / `texture_registry_tests.rs` split already
//! established in this directory.

/// #2515 — `Material::alpha` reaches `GpuMaterial.material_alpha` and is
/// hashed by `hash_gpu_material_fields`, so it is part of the dedup
/// identity `MaterialTable::intern_by_hash` keys on. The Cornell
/// harness's `glass()` doc comment used to call the value "currently
/// unconsumed downstream", which is true only of `taa.comp` /
/// `composite.frag`; read as "inert" it invites a future edit that
/// silently splits or merges material-table slots. Pin the fact.
#[test]
fn material_alpha_participates_in_the_dedup_hash() {
    let mut a = GpuMaterial {
        material_alpha: 1.0,
        ..Default::default()
    };
    let opaque = super::hash_gpu_material_fields(&a);
    a.material_alpha = 0.25; // the Cornell glass() probe value
    let glassy = super::hash_gpu_material_fields(&a);
    assert_ne!(
        opaque, glassy,
        "material_alpha must change the dedup hash — two otherwise \
         identical materials differing only in alpha have to occupy \
         distinct MaterialTable slots"
    );
}

use super::*;

/// Pin the std430 layout. Any growth must be intentional and
/// matched by the shader-side `struct GpuMaterial` declaration in
/// lockstep — same contract as `GpuInstance`.
///
/// Was 272 B until #804 / R1-N4 dropped `avg_albedo_r/g/b` (12 B,
/// no shader read `mat.avgAlbedo*` — caustic_splat.comp + the
/// triangle.frag GI miss path both sample from the per-instance
/// `GpuInstance.avgAlbedo*` copy instead).
///
/// Grew 260 → 280 under #1147 / FO4-D6-003 Phase 2b (+20 B for
/// `translucency_subsurface_r/g/b` + `translucency_transmissive_scale`
/// + `translucency_turbulence`), then 280 → 284 under #1248 (+4 B
///   for `ior`, the per-material refractive index that drives
///   Schlick F0 derivation), then 284 → 296 under #1249 (+12 B for
///   the Disney diffuse lobe — `subsurface` + `sheen` + `sheen_tint`),
///   then 296 → 300 under #1250 (+4 B for `anisotropic`, the GGX
///   ax/ay aspect ratio driver), then 300 → 348 for the twelve common
///   supplemental texture roles, then 348 → 364 under #2221 (+16 B for
///   `shader_color_r/g/b` + `shader_float`, captured for the animated
///   BSShaderProperty color/float sinks but not yet sampled by any
///   shader — same deferred-lane precedent as the three unsampled
///   texture roles), then 364 → 396 for the BGEM v21+ glass optical
///   scalars and two dedicated overlay-map handles, then 396 → 432 for
///   seven Bethesda lighting-response scalars and two translated mask
///   handles, then 432 → 428 when #3909 dropped the unsampled
///   `texture_index`, then 428 → 432 under #4422 (+4 B for
///   `detail_neutral`, the producer-declared detail-combine neutral),
///   then 432 → 436 under #7421 (+4 B for `opacity_map_index`), then
///   436 → 444 under #7422 (+8 B for `roughness_map_index` and
///   `metalness_map_index`), then 444 → 448 under #7423 (+4 B for
///   `occlusion_map_index`).
///   Test name includes
///   the size so a future size
///   shift updates it in lockstep with the assertion.
#[test]
fn gpu_material_size_is_448_bytes() {
    assert_eq!(std::mem::size_of::<GpuMaterial>(), 448);
}

/// `#[repr(C)]` puts no implicit padding between f32/u32 fields,
/// but verify the alignment matches std430 (16 B for vec4).
#[test]
fn gpu_material_alignment_is_4_bytes() {
    // Underlying field alignment is 4 (largest scalar). std430
    // vec4 alignment of 16 comes from the buffer-stride rule, not
    // from the struct declaration itself.
    assert_eq!(std::mem::align_of::<GpuMaterial>(), 4);
}

/// #2712 — pin which supplemental role lanes are actually sampled.
///
/// Three of the sixteen (`lightingMapIndex`, `flowMapIndex`,
/// `wrinkleMapIndex`) are produced, uploaded and hashed but read by no
/// shader — a deliberate deferral that previously lived only in a one-off
/// audit report and had already failed to propagate to a sibling report.
/// This pins it in both directions: a lane silently going dead fails here,
/// and so does implementing one of the three without removing its
/// "captured, not yet shaded" note.
///
/// #3910 (REN-2026-09-05-D7-03) rewrote the guard. Two defects:
///
/// 1. **It covered 9 of the 13 sampled lanes.** The four newest — both
///    glass-optics lanes and the lighting-mask / back-lighting masks — were
///    listed nowhere, so exactly the lanes most likely to move were the
///    least protected. The lane set is now DERIVED from
///    `material::supplemental_texture_slot` and asserted exhaustive against
///    its `COUNT`, so lane 17 cannot reopen the same gap: adding a slot
///    fails this test until it is classified.
/// 2. **It matched bare identifiers.** `water.frag` declares a *local*
///    `uint flowMapIndex` read from its own `WaterParams` SSBO push data,
///    which has nothing to do with `GpuMaterial.flowMapIndex`. A
///    `src.contains("flowMapIndex")` scan across `shaders/` therefore
///    reports flow as sampled when it is not. The needle is now the struct
///    access `mat.<name>`, which is the only way a supplemental lane can
///    actually be read.
///
/// The scan covers every GLSL source that can reach `GpuMaterial`, not just
/// `triangle.frag`: the struct lives in `include/bindings.glsl`, and any
/// `#include`d helper (`include/lighting.glsl` already reads other material
/// fields this way) can sample a lane without `triangle.frag` naming it.
#[cfg(test)]
mod supplemental_lane_guard {
    /// Every GLSL source that could sample a `GpuMaterial` lane. Excludes
    /// `include/bindings.glsl` itself — that is the declaration, not a read.
    pub(super) const GLSL_SOURCES: &[(&str, &str)] = &[
        ("triangle.frag", include_str!("../../shaders/triangle.frag")),
        ("water.frag", include_str!("../../shaders/water.frag")),
        ("triangle.vert", include_str!("../../shaders/triangle.vert")),
        (
            "groundcover_blade.frag",
            include_str!("../../shaders/groundcover_blade.frag"),
        ),
        (
            "volumetrics_inject.comp",
            include_str!("../../shaders/volumetrics_inject.comp"),
        ),
        (
            "include/volumetrics_bindings.glsl",
            include_str!("../../shaders/include/volumetrics_bindings.glsl"),
        ),
        (
            "include/combustion_sources.glsl",
            include_str!("../../shaders/include/combustion_sources.glsl"),
        ),
        (
            "include/combustion_transport.glsl",
            include_str!("../../shaders/include/combustion_transport.glsl"),
        ),
        (
            "include/lighting.glsl",
            include_str!("../../shaders/include/lighting.glsl"),
        ),
        (
            "include/material_occlusion.glsl",
            include_str!("../../shaders/include/material_occlusion.glsl"),
        ),
        (
            "include/ray_hit.glsl",
            include_str!("../../shaders/include/ray_hit.glsl"),
        ),
        (
            "include/path_walk.glsl",
            include_str!("../../shaders/include/path_walk.glsl"),
        ),
        (
            "include/material_sampling.glsl",
            include_str!("../../shaders/include/material_sampling.glsl"),
        ),
    ];

    /// `(slot constant, GLSL field name, sampled?)` for every supplemental
    /// lane. The slot names are checked against the authoritative
    /// `supplemental_texture_slot` module below, so this table cannot fall
    /// behind it — the failure mode #3910 filed.
    const LANES: &[(&str, &str, bool)] = &[
        ("TINT", "tintMapIndex", true),
        ("INNER_LAYER", "innerLayerMapIndex", true),
        ("SPECULAR", "specularMapIndex", true),
        // Unsampled: lighting-map semantics are undecided for an RT-lit frame.
        ("LIGHTING", "lightingMapIndex", false),
        // Unsampled: needs a settled UV-advection convention.
        ("FLOW", "flowMapIndex", false),
        // Unsampled: needs per-expression weights the animation path does not
        // deliver yet.
        ("WRINKLE", "wrinkleMapIndex", false),
        ("REFLECTANCE", "reflectanceMapIndex", true),
        ("EMITTANCE_GRADIENT", "emittanceGradientMapIndex", true),
        ("DECAL_0", "decalMap0Index", true),
        ("DECAL_1", "decalMap1Index", true),
        ("DECAL_2", "decalMap2Index", true),
        ("DECAL_3", "decalMap3Index", true),
        (
            "GLASS_ROUGHNESS_SCRATCH",
            "glassRoughnessScratchMapIndex",
            true,
        ),
        ("GLASS_DIRT_OVERLAY", "glassDirtOverlayMapIndex", true),
        ("LIGHTING_MASK", "lightingMaskMapIndex", true),
        ("BACK_LIGHTING", "backLightingMapIndex", true),
        ("OPACITY", "opacityMapIndex", true),
        ("ROUGHNESS", "roughnessMapIndex", true),
        ("METALNESS", "metalnessMapIndex", true),
        ("OCCLUSION", "occlusionMapIndex", true),
    ];

    /// The slot constants declared by `material::supplemental_texture_slot`,
    /// in declaration order, excluding `COUNT`.
    fn declared_slots() -> Vec<String> {
        const MATERIAL_RS: &str = include_str!("material.rs");
        let start = MATERIAL_RS
            .find("pub mod supplemental_texture_slot {")
            .expect("the supplemental slot module must still exist");
        let block = &MATERIAL_RS[start..];
        let end = block.find("\n}\n").expect("the slot module must be closed");
        block[..end]
            .lines()
            .filter_map(|line| {
                let decl = line.trim().strip_prefix("pub const ")?;
                let (name, _) = decl.split_once(": usize =")?;
                (name != "COUNT").then(|| name.to_owned())
            })
            .collect()
    }

    /// Whether any GLSL source reads `mat.<field>`.
    fn sampling_sites(field: &str) -> Vec<&'static str> {
        let needle = format!("mat.{field}");
        GLSL_SOURCES
            .iter()
            .filter(|(_, src)| src.contains(&needle))
            .map(|(name, _)| *name)
            .collect()
    }

    /// The gap #3910 filed: the guard's list must be exhaustive against the
    /// supplemental set, not hand-maintained. Adding a slot without
    /// classifying it here fails immediately.
    #[test]
    fn the_lane_table_is_exhaustive_against_the_slot_module() {
        let declared = declared_slots();
        assert_eq!(
            declared.len(),
            crate::vulkan::material::supplemental_texture_slot::COUNT,
            "the slot module's named lanes and COUNT must stay in lockstep",
        );
        let listed: Vec<&str> = LANES.iter().map(|(slot, _, _)| *slot).collect();
        assert_eq!(
            listed, declared,
            "LANES must name every supplemental slot, in slot order. A new lane \
             that is not classified sampled/unsampled here is exactly how #2712's \
             guard silently fell to 9-of-13 coverage (#3910)",
        );
    }

    #[test]
    fn every_supplemental_lane_matches_its_declared_sampling_state() {
        for (slot, field, sampled) in LANES {
            let sites = sampling_sites(field);
            if *sampled {
                assert!(
                    !sites.is_empty(),
                    "slot::{slot} (`mat.{field}`) is a wired supplemental role, but \
                     no shader reads it any more — the lane is now produced, \
                     uploaded and hashed for nothing (#2712 / #3910)"
                );
            } else {
                assert!(
                    sites.is_empty(),
                    "slot::{slot} (`mat.{field}`) is now sampled by {sites:?} — good, \
                     but the deferral notes on GpuMaterial and in \
                     include/bindings.glsl say it is not. Remove them together with \
                     this lane's `false` (#2712 / #3910)"
                );
            }
        }
    }

    /// The needle must be the struct access, never the bare identifier.
    /// `water.frag` declares a local `uint flowMapIndex` from its own
    /// `WaterParams` push data; a bare-identifier scan reports
    /// `GpuMaterial.flowMapIndex` as sampled on the strength of a shader that
    /// never touches the material table. Pin the collision so nobody
    /// "simplifies" the needle back (#3910).
    #[test]
    fn the_bare_identifier_scan_would_have_been_wrong_about_flow() {
        let water = GLSL_SOURCES
            .iter()
            .find(|(name, _)| *name == "water.frag")
            .expect("water.frag must still be scanned")
            .1;
        assert!(
            water.contains("flowMapIndex"),
            "fixture precondition: water.frag still declares its own local \
             flowMapIndex — if it stopped, this test documents a collision that \
             no longer exists and can go (#3910)"
        );
        assert!(
            !water.contains("mat.flowMapIndex"),
            "water.frag must not read the GpuMaterial flow lane — its own \
             flowMapIndex comes from the WaterParams SSBO (#3910)"
        );
    }

    /// #3908 (REN-2026-09-05-D6-01) — the seven canonical `Material` fields
    /// whose docs claimed "captured, not yet shaded" long after the
    /// 2026-08-25 GPU follow-up wired them. Pin both halves: the shader still
    /// reads each one, and the canonical docs no longer say otherwise.
    #[test]
    fn the_2284_shading_scalars_are_shaded_and_their_docs_say_so() {
        for field in [
            "lightingEffect1",
            "lightingEffect2",
            "subsurfaceRolloff",
            "rimlightPower",
            "backlightPower",
            "fresnelPower",
            "grayscaleToPaletteScale",
        ] {
            assert!(
                !sampling_sites(field).is_empty(),
                "`mat.{field}` is documented as shaded but no GLSL source reads \
                 it — either the consumer was removed or the canonical doc in \
                 core's Material needs its deferral note back (#3908)"
            );
        }

        const CORE_MATERIAL_RS: &str = include_str!("../../../core/src/ecs/components/material.rs");
        // Scoped past this file's own quoting of the phrase — the needle is
        // reproduced verbatim in the doc comments that record the fix.
        for stale in [
            "Landed here (captured, not yet shaded)",
            "Captured here, not yet shaded",
        ] {
            assert!(
                !CORE_MATERIAL_RS.contains(stale),
                "core's Material still tells a reader that a shaded field is \
                 unshaded: {stale:?}. That hides real progress and invites \
                 redundant re-plumbing (#3908)"
            );
        }
    }

    /// #7408 — the same two halves for the Skyrim shader-type fields #5961 shaded: the eye-envmap centres and scale
    /// and the multi-layer-parallax refraction scale are read by a shader, and the import boundary's doc
    /// (`apply_shader_type_data`) no longer calls them packed but unshaded.
    #[test]
    fn the_eye_envmap_and_mlp_refraction_fields_are_shaded_and_the_import_doc_says_so() {
        for field in ["eyeCubemapScale", "eyeLeftCenterX", "eyeRightCenterX", "multiLayerRefractionScale"] {
            assert!(!sampling_sites(field).is_empty(), "`mat.{field}` is no longer read by any GLSL source (#5961)");
        }
        const SHADER_DATA_RS: &str = include_str!("../../../nif/src/import/material/shader_data.rs");
        assert!(
            !SHADER_DATA_RS.contains("shaded (#5961)"),
            "the import boundary's doc still says EyeEnvmap / refraction_scale are unshaded (#7408)"
        );
    }
}

/// Regression guard for `GpuMaterial` GLSL field names —
/// REN-D14-NEW-02 (audit 2026-05-09). The offset pin
/// (`gpu_material_field_offsets_match_shader_contract`) and the
/// size pin (`gpu_material_size_is_448_bytes`) catch byte-level
/// drift, but neither catches a GLSL-side field rename: the
/// shader still reads from the same offset, the value still
/// arrives in the right register, but the field's MEANING in
/// the source no longer matches the Rust struct. A future
/// reader chasing a "what does `mat.foo` mean?" question hits a
/// dead end.
///
/// This test asserts that every documented GLSL field name on
/// the shader-side `struct GpuMaterial` declaration in
/// `include/bindings.glsl` is present in the file. Renaming the
/// Rust field is fine; renaming the GLSL field fails this test
/// and forces an audit of every reader downstream. (The struct
/// was lifted out of `triangle.frag` into the shared
/// `include/bindings.glsl` under #1583/#1590 — `triangle.frag`
/// now `#include`s it.)
#[test]
fn gpu_material_glsl_field_names_pinned() {
    let src = include_str!("../../shaders/include/bindings.glsl");
    // Authoritative list — every named field declared inside
    // `struct GpuMaterial { ... };` in `include/bindings.glsl`.
    // Update both sites together when renaming a field on the
    // GLSL side; the Rust-side rename + this list keep the
    // contract bidirectional. The trailing `;` in the needle
    // disambiguates field declarations from incidental uses of
    // the same identifier in comments / other structs.
    for name in &[
        "roughness;",
        "metalness;",
        "emissiveMult;",
        "materialFlags;",
        "emissiveR,",
        "emissiveG,",
        "emissiveB,",
        "specularStrength;",
        "specularR,",
        "specularG,",
        "specularB,",
        "alphaThreshold;",
        // #3909 — `textureIndex,` used to lead this group; removed as an
        // unsampled lane, so the needle goes with it.
        "normalMapIndex,",
        "darkMapIndex,",
        "glowMapIndex;",
        "detailMapIndex,",
        "glossMapIndex,",
        "parallaxMapIndex,",
        "envMapIndex;",
        "envMaskIndex,",
        "alphaTestFunc,",
        "materialKind;",
        "materialAlpha;",
        "parallaxHeightScale,",
        "parallaxMaxPasses,",
        "uvOffsetU,",
        "uvOffsetV;",
        "uvScaleU,",
        "uvScaleV,",
        "diffuseR,",
        "diffuseG;",
        "diffuseB,",
        "ambientR,",
        "ambientG,",
        "ambientB;",
        "skinTintA,",
        "skinTintR,",
        "skinTintG,",
        "skinTintB;",
        "hairTintR,",
        "hairTintG,",
        "hairTintB,",
        "multiLayerEnvmapStrength;",
        "eyeLeftCenterX,",
        "eyeLeftCenterY,",
        "eyeLeftCenterZ,",
        "eyeCubemapScale;",
        "eyeRightCenterX,",
        "eyeRightCenterY,",
        "eyeRightCenterZ,",
        "multiLayerInnerThickness;",
        "multiLayerRefractionScale,",
        "multiLayerInnerScaleU,",
        "multiLayerInnerScaleV,",
        "sparkleR;",
        "sparkleG,",
        "sparkleB,",
        "sparkleIntensity,",
        "falloffStartAngle;",
        "falloffStopAngle,",
        "falloffStartOpacity,",
        "falloffStopOpacity,",
        "softFalloffDepth;",
        "greyscaleLutIndex;",
        // #1147 Phase 2b — BGSM translucency suite
        "translucencySubsurfaceR,",
        "translucencySubsurfaceG,",
        "translucencySubsurfaceB;",
        "translucencyTransmissiveScale;",
        "translucencyTurbulence;",
        // #1248 — per-material refractive index for Schlick F0
        "ior;",
        // #1249 — Disney diffuse lobe (subsurface + sheen + sheenTint)
        "subsurface;",
        "sheen;",
        "sheenTint;",
        // #1250 — anisotropic GGX ax/ay driver
        "anisotropic;",
        // Common supplemental semantic texture roles
        "tintMapIndex;",
        "innerLayerMapIndex;",
        "specularMapIndex;",
        "lightingMapIndex;",
        "flowMapIndex;",
        "wrinkleMapIndex;",
        "reflectanceMapIndex;",
        "emittanceGradientMapIndex;",
        "decalMap0Index;",
        "decalMap1Index;",
        "decalMap2Index;",
        "decalMap3Index;",
        // #2221 — animated BSShaderProperty color/float, unsampled
        "shaderColorR,",
        "shaderColorG,",
        "shaderColorB;",
        "shaderFloat;",
        "glassFresnelR,",
        "glassFresnelG,",
        "glassFresnelB;",
        "glassRefractionScale;",
        "glassBlurScale;",
        "glassBlurScaleFactor;",
        "glassRoughnessScratchMapIndex;",
        "glassDirtOverlayMapIndex;",
        "lightingEffect1;",
        "lightingEffect2;",
        "subsurfaceRolloff;",
        "rimlightPower;",
        "backlightPower;",
        "fresnelPower;",
        "grayscaleToPaletteScale;",
        "lightingMaskMapIndex;",
        "backLightingMapIndex;",
        "detailNeutral;",
        "opacityMapIndex;",
    ] {
        assert!(
            src.contains(name),
            "include/bindings.glsl: expected GpuMaterial GLSL field needle `{}` not found. \
             If you renamed a field, update both the GLSL source and this list.",
            name
        );
    }
}

/// Regression guard for the GpuMaterial Shader Struct Sync (#806).
/// The size pin (`gpu_material_size_is_448_bytes`) catches additions
/// or removals; this catches reorderings within the record that the
/// size pin alone would miss — e.g. swapping
/// `normal_map_index` and `dark_map_index` within vec4 #4 would
/// preserve total size but produce wrong shader reads.
///
/// Mirrors the `gpu_instance_field_offsets_match_shader_contract`
/// pattern (`scene_buffer/gpu_instance_layout_tests.rs`). The shader-side
/// `struct GpuMaterial` declaration in
/// `crates/renderer/shaders/include/bindings.glsl` (lifted out of
/// `triangle.frag` under #1583/#1590 — it now `#include`s it) is the
/// source of truth for these offsets — every named field on the
/// Rust side gets an explicit `offset_of!` assertion against the
/// vec4 group its shader-side counterpart sits in. The GLSL field
/// ORDER is cross-checked against this struct by
/// `gpu_material_glsl_field_order_matches_rust_struct` (#1657).
#[test]
fn gpu_material_field_offsets_match_shader_contract() {
    use std::mem::offset_of;

    // ── PBR scalars (vec4 #1, offsets 0-12) ────────────────────
    assert_eq!(offset_of!(GpuMaterial, roughness), 0);
    assert_eq!(offset_of!(GpuMaterial, metalness), 4);
    assert_eq!(offset_of!(GpuMaterial, emissive_mult), 8);
    assert_eq!(offset_of!(GpuMaterial, material_flags), 12);

    // ── Emissive RGB + specular_strength (vec4 #2, offsets 16-28)
    assert_eq!(offset_of!(GpuMaterial, emissive_r), 16);
    assert_eq!(offset_of!(GpuMaterial, emissive_g), 20);
    assert_eq!(offset_of!(GpuMaterial, emissive_b), 24);
    assert_eq!(offset_of!(GpuMaterial, specular_strength), 28);

    // ── Specular RGB + alpha_threshold (vec4 #3, offsets 32-44) ─
    assert_eq!(offset_of!(GpuMaterial, specular_r), 32);
    assert_eq!(offset_of!(GpuMaterial, specular_g), 36);
    assert_eq!(offset_of!(GpuMaterial, specular_b), 40);
    assert_eq!(offset_of!(GpuMaterial, alpha_threshold), 44);

    // ── Texture indices group A (offsets 48-56) ────────────────
    // #3909 — `texture_index` was removed from the head of this group; it
    // was sampled by no shader and split the dedup key. Everything from
    // here down shifted 4 B toward zero.
    assert_eq!(offset_of!(GpuMaterial, normal_map_index), 48);
    assert_eq!(offset_of!(GpuMaterial, dark_map_index), 52);
    assert_eq!(offset_of!(GpuMaterial, glow_map_index), 56);

    // ── Texture indices group B (vec4 #5, offsets 60-72) ───────
    assert_eq!(offset_of!(GpuMaterial, detail_map_index), 60);
    assert_eq!(offset_of!(GpuMaterial, gloss_map_index), 64);
    assert_eq!(offset_of!(GpuMaterial, parallax_map_index), 68);
    assert_eq!(offset_of!(GpuMaterial, env_map_index), 72);

    // ── env_mask + alpha_test_func + material_kind + alpha
    //    (vec4 #6, offsets 76-88) ───────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, env_mask_index), 76);
    assert_eq!(offset_of!(GpuMaterial, alpha_test_func), 80);
    assert_eq!(offset_of!(GpuMaterial, material_kind), 84);
    assert_eq!(offset_of!(GpuMaterial, material_alpha), 88);

    // ── Parallax POM + UV offset (vec4 #7, offsets 92-104) ─────
    assert_eq!(offset_of!(GpuMaterial, parallax_height_scale), 92);
    assert_eq!(offset_of!(GpuMaterial, parallax_max_passes), 96);
    assert_eq!(offset_of!(GpuMaterial, uv_offset_u), 100);
    assert_eq!(offset_of!(GpuMaterial, uv_offset_v), 104);

    // ── UV scale + diffuse RG (vec4 #8, offsets 108-120) ───────
    assert_eq!(offset_of!(GpuMaterial, uv_scale_u), 108);
    assert_eq!(offset_of!(GpuMaterial, uv_scale_v), 112);
    assert_eq!(offset_of!(GpuMaterial, diffuse_r), 116);
    assert_eq!(offset_of!(GpuMaterial, diffuse_g), 120);

    // ── diffuse_b + ambient RGB (vec4 #9, offsets 124-136) ─────
    assert_eq!(offset_of!(GpuMaterial, diffuse_b), 124);
    assert_eq!(offset_of!(GpuMaterial, ambient_r), 128);
    assert_eq!(offset_of!(GpuMaterial, ambient_g), 132);
    assert_eq!(offset_of!(GpuMaterial, ambient_b), 136);

    // (#804 / R1-N4 dropped `avg_albedo_r/g/b` — what would have
    // been vec4 #10 at offsets 144-152 is gone; subsequent fields
    // shift down by 12 bytes from their pre-#804 positions.)

    // ── skin_tint A/R/G/B (offsets 140-152) ────────────────────
    assert_eq!(offset_of!(GpuMaterial, skin_tint_a), 140);
    assert_eq!(offset_of!(GpuMaterial, skin_tint_r), 144);
    assert_eq!(offset_of!(GpuMaterial, skin_tint_g), 148);
    assert_eq!(offset_of!(GpuMaterial, skin_tint_b), 152);

    // ── hair_tint RGB + multi_layer_envmap_strength
    //    (offsets 156-168) ─────────────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, hair_tint_r), 156);
    assert_eq!(offset_of!(GpuMaterial, hair_tint_g), 160);
    assert_eq!(offset_of!(GpuMaterial, hair_tint_b), 164);
    assert_eq!(offset_of!(GpuMaterial, multi_layer_envmap_strength), 168);

    // ── eye_left RGB + eye_cubemap_scale (offsets 172-184) ─────
    assert_eq!(offset_of!(GpuMaterial, eye_left_center_x), 172);
    assert_eq!(offset_of!(GpuMaterial, eye_left_center_y), 176);
    assert_eq!(offset_of!(GpuMaterial, eye_left_center_z), 180);
    assert_eq!(offset_of!(GpuMaterial, eye_cubemap_scale), 184);

    // ── eye_right RGB + multi_layer_inner_thickness
    //    (offsets 188-200) ─────────────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, eye_right_center_x), 188);
    assert_eq!(offset_of!(GpuMaterial, eye_right_center_y), 192);
    assert_eq!(offset_of!(GpuMaterial, eye_right_center_z), 196);
    assert_eq!(offset_of!(GpuMaterial, multi_layer_inner_thickness), 200);

    // ── refraction_scale + multi_layer_inner_scale UV + sparkle_r
    //    (offsets 204-216) ─────────────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, multi_layer_refraction_scale), 204);
    assert_eq!(offset_of!(GpuMaterial, multi_layer_inner_scale_u), 208);
    assert_eq!(offset_of!(GpuMaterial, multi_layer_inner_scale_v), 212);
    assert_eq!(offset_of!(GpuMaterial, sparkle_r), 216);

    // ── sparkle GB + sparkle_intensity + falloff_start
    //    (offsets 220-232) ─────────────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, sparkle_g), 220);
    assert_eq!(offset_of!(GpuMaterial, sparkle_b), 224);
    assert_eq!(offset_of!(GpuMaterial, sparkle_intensity), 228);
    assert_eq!(offset_of!(GpuMaterial, falloff_start_angle), 232);

    // ── falloff_stop + opacities + soft_falloff_depth
    //    (offsets 236-248) ─────────────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, falloff_stop_angle), 236);
    assert_eq!(offset_of!(GpuMaterial, falloff_start_opacity), 240);
    assert_eq!(offset_of!(GpuMaterial, falloff_stop_opacity), 244);
    assert_eq!(offset_of!(GpuMaterial, soft_falloff_depth), 248);

    // ── greyscale palette LUT bindless handle, #890 Stage 2c
    //    (offset 252) ─────────────────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, greyscale_lut_index), 252);

    // ── BGSM translucency parameter suite, #1147 Phase 2b
    //    (offsets 256-276) ─────────────────────────────────────
    assert_eq!(offset_of!(GpuMaterial, translucency_subsurface_r), 256);
    assert_eq!(offset_of!(GpuMaterial, translucency_subsurface_g), 260);
    assert_eq!(offset_of!(GpuMaterial, translucency_subsurface_b), 264);
    assert_eq!(
        offset_of!(GpuMaterial, translucency_transmissive_scale),
        268
    );
    assert_eq!(offset_of!(GpuMaterial, translucency_turbulence), 272);

    // ── PBR IOR (#1248, offset 276) ──────────────────────────
    assert_eq!(offset_of!(GpuMaterial, ior), 276);

    // ── Disney diffuse lobe (#1249, offsets 280-288) ──────────
    assert_eq!(offset_of!(GpuMaterial, subsurface), 280);
    assert_eq!(offset_of!(GpuMaterial, sheen), 284);
    assert_eq!(offset_of!(GpuMaterial, sheen_tint), 288);

    // ── Anisotropic GGX (#1250, offset 292) ───────────────────
    assert_eq!(offset_of!(GpuMaterial, anisotropic), 292);
    assert_eq!(offset_of!(GpuMaterial, tint_map_index), 296);
    assert_eq!(offset_of!(GpuMaterial, inner_layer_map_index), 300);
    assert_eq!(offset_of!(GpuMaterial, specular_map_index), 304);
    assert_eq!(offset_of!(GpuMaterial, lighting_map_index), 308);
    assert_eq!(offset_of!(GpuMaterial, flow_map_index), 312);
    assert_eq!(offset_of!(GpuMaterial, wrinkle_map_index), 316);
    assert_eq!(offset_of!(GpuMaterial, reflectance_map_index), 320);
    assert_eq!(offset_of!(GpuMaterial, emittance_gradient_map_index), 324);
    assert_eq!(offset_of!(GpuMaterial, decal_map_0_index), 328);
    assert_eq!(offset_of!(GpuMaterial, decal_map_1_index), 332);
    assert_eq!(offset_of!(GpuMaterial, decal_map_2_index), 336);
    assert_eq!(offset_of!(GpuMaterial, decal_map_3_index), 340);

    // ── Animated BSShaderProperty color/scalar (#2221, offsets 344-356)
    assert_eq!(offset_of!(GpuMaterial, shader_color_r), 344);
    assert_eq!(offset_of!(GpuMaterial, shader_color_g), 348);
    assert_eq!(offset_of!(GpuMaterial, shader_color_b), 352);
    assert_eq!(offset_of!(GpuMaterial, shader_float), 356);
    assert_eq!(offset_of!(GpuMaterial, glass_fresnel_r), 360);
    assert_eq!(offset_of!(GpuMaterial, glass_fresnel_g), 364);
    assert_eq!(offset_of!(GpuMaterial, glass_fresnel_b), 368);
    assert_eq!(offset_of!(GpuMaterial, glass_refraction_scale), 372);
    assert_eq!(offset_of!(GpuMaterial, glass_blur_scale), 376);
    assert_eq!(offset_of!(GpuMaterial, glass_blur_scale_factor), 380);
    assert_eq!(
        offset_of!(GpuMaterial, glass_roughness_scratch_map_index),
        384
    );
    assert_eq!(offset_of!(GpuMaterial, glass_dirt_overlay_map_index), 388);
    assert_eq!(offset_of!(GpuMaterial, lighting_effect_1), 392);
    assert_eq!(offset_of!(GpuMaterial, lighting_effect_2), 396);
    assert_eq!(offset_of!(GpuMaterial, subsurface_rolloff), 400);
    assert_eq!(offset_of!(GpuMaterial, rimlight_power), 404);
    assert_eq!(offset_of!(GpuMaterial, backlight_power), 408);
    assert_eq!(offset_of!(GpuMaterial, fresnel_power), 412);
    assert_eq!(offset_of!(GpuMaterial, grayscale_to_palette_scale), 416);
    assert_eq!(offset_of!(GpuMaterial, lighting_mask_map_index), 420);
    assert_eq!(offset_of!(GpuMaterial, back_lighting_map_index), 424);
    assert_eq!(offset_of!(GpuMaterial, detail_neutral), 428);
    assert_eq!(offset_of!(GpuMaterial, opacity_map_index), 432);
    assert_eq!(offset_of!(GpuMaterial, roughness_map_index), 436);
    assert_eq!(offset_of!(GpuMaterial, metalness_map_index), 440);
    assert_eq!(offset_of!(GpuMaterial, occlusion_map_index), 444);
}

/// SMM-PBR-001 (#7422) — a roughness map obeys the floor the CPU resolve puts
/// on the scalar.
#[test]
fn the_shader_roughness_floor_is_the_resolve_floor() {
    assert_eq!(
        crate::shader_constants::MATERIAL_MIN_ROUGHNESS,
        byroredux_core::ecs::components::material::PbrMaterial::MIN_ROUGHNESS
    );
}

#[test]
fn default_is_neutral_lit_material() {
    let m = GpuMaterial::default();
    assert_eq!(m.roughness, 0.5);
    assert_eq!(m.metalness, 0.0);
    assert_eq!(m.material_kind, 0);
    assert_eq!(m.material_alpha, 1.0);
    assert_eq!(m.diffuse_r, 1.0);
    assert_eq!(m.uv_scale_u, 1.0);
    assert_eq!(m.parallax_max_passes, 4.0);
    // Identity falloff pass-through.
    assert_eq!(m.falloff_start_angle, 1.0);
    assert_eq!(m.falloff_start_opacity, 1.0);
}

/// #807 — `MaterialTable::new()` reserves slot 0 for the neutral
/// `GpuMaterial::default()` so `material_id == 0` is always a
/// safe-to-read fallback rather than aliasing whichever user
/// material happened to intern first.
#[test]
fn new_seeds_neutral_default_at_slot_zero() {
    let table = MaterialTable::new();
    assert_eq!(table.len(), 1, "slot 0 must be pre-seeded");
    // GpuMaterial has byte-PartialEq but no Debug, so use assert!.
    assert!(
        table.materials()[0] == GpuMaterial::default(),
        "slot 0 must hold the neutral-lit default"
    );
    // No user-driven intern calls yet — telemetry stays honest.
    assert_eq!(table.interned_count(), 0);
}

/// #1032 / REN-D14-NEW-01 — `unique_user_count` excludes the
/// seeded slot 0 so `ctx.scratch` reports actual user-distinct
/// material counts. Pin the contract on the four shapes that
/// matter:
///   * fresh table (no user interns) → 0
///   * one user material → 1 (not 2)
///   * default-only interns (dedup to slot 0) → 0
///   * post-clear → 0
#[test]
fn unique_user_count_excludes_seeded_slot() {
    let mut table = MaterialTable::new();
    assert_eq!(
        table.unique_user_count(),
        0,
        "fresh table has only the seeded neutral; zero user materials"
    );
    assert_eq!(table.len(), 1, "sanity: len() still counts the seeded slot");

    let user = GpuMaterial {
        roughness: 0.7,
        ..Default::default()
    };
    table.intern(user);
    assert_eq!(
        table.unique_user_count(),
        1,
        "one user material — pre-fix `ctx.scratch` reported 2 here"
    );
    assert_eq!(table.len(), 2, "sanity: len() = seeded + 1 user");

    // Interning the default GpuMaterial dedups to slot 0 — it
    // bumps `interned_count` but NOT the user count.
    let mut bare_default_table = MaterialTable::new();
    let _ = bare_default_table.intern(GpuMaterial::default());
    let _ = bare_default_table.intern(GpuMaterial::default());
    assert_eq!(
        bare_default_table.unique_user_count(),
        0,
        "default-only interns dedup to slot 0 — zero distinct user materials"
    );

    table.clear();
    assert_eq!(
        table.unique_user_count(),
        0,
        "clear re-seeds slot 0 only — user count drops to zero"
    );
}

/// #807 — `clear()` re-seeds slot 0 so the per-frame contract
/// (id 0 == neutral default) holds at frame start, not just at
/// engine boot.
#[test]
fn clear_re_seeds_neutral_default() {
    let mut table = MaterialTable::new();
    let user = GpuMaterial {
        roughness: 0.7,
        ..Default::default()
    };
    table.intern(user); // slot 1
    assert_eq!(table.len(), 2);

    table.clear();
    assert_eq!(table.len(), 1, "clear must leave slot 0 seeded");
    assert!(
        table.materials()[0] == GpuMaterial::default(),
        "clear must re-seed the neutral-lit default at slot 0"
    );
    assert_eq!(table.interned_count(), 0);
}

#[test]
fn identical_materials_dedup_to_same_id() {
    let mut table = MaterialTable::new();
    let mat = GpuMaterial::default();
    let id_a = table.intern(mat);
    let id_b = table.intern(mat);
    assert_eq!(id_a, id_b);
    // Slot 0 (neutral default) absorbs both interns — the table
    // already had 1 entry seeded, so len stays at 1. #807.
    assert_eq!(id_a, 0, "default GpuMaterial must dedup to slot 0");
    assert_eq!(table.len(), 1);
}

#[test]
fn distinct_materials_get_distinct_ids() {
    let mut table = MaterialTable::new();
    let a = GpuMaterial::default();
    let b = GpuMaterial {
        roughness: 0.7,
        ..Default::default()
    };

    let id_a = table.intern(a);
    let id_b = table.intern(b);
    assert_ne!(id_a, id_b);
    // `a` dedupes to the seeded slot 0; `b` is distinct → slot 1.
    // Total len = 2 (seeded neutral + one user material). #807.
    assert_eq!(id_a, 0);
    assert_eq!(id_b, 1);
    assert_eq!(table.len(), 2);

    // Repeats still dedup to the original id.
    let a2 = GpuMaterial {
        roughness: 0.5, // same as default
        ..Default::default()
    };
    assert_eq!(table.intern(a2), id_a);
    assert_eq!(table.intern(b), id_b);
    assert_eq!(table.len(), 2);
}

/// Two materials differing in a single texture index (e.g.
/// different normal map on otherwise-identical material) must NOT
/// dedup — they're genuinely distinct on the GPU. Pin this
/// because a buggy hash that drops bits could collapse them and
/// silently swap textures across draws.
///
/// #3909 — this used to vary `texture_index`, which was the one texture
/// lane on this struct that NO shader sampled (the diffuse handle lives on
/// `GpuInstance` by design). It has been removed, so the fixture varies
/// `normal_map_index` instead: a lane that is both hashed and genuinely
/// read, which is what makes the "must not dedup" claim meaningful.
#[test]
fn normal_map_index_difference_is_distinct() {
    let mut table = MaterialTable::new();
    let mut a = GpuMaterial::default();
    let mut b = GpuMaterial::default();
    a.normal_map_index = 7;
    b.normal_map_index = 8;
    assert_ne!(table.intern(a), table.intern(b));
    // Slot 0 = seeded neutral, slot 1 = `a`, slot 2 = `b`. #807.
    assert_eq!(table.len(), 3);
}

/// #890 Stage 2c — two `BSEffectShaderProperty` materials that
/// differ ONLY in their `greyscale_lut_index` MUST dedup to
/// distinct slots. Pre-Stage-2c the field at offset 256 was
/// `_pad_falloff`, intentionally excluded from
/// `hash_gpu_material_fields` (and therefore from
/// `MaterialTable::intern`'s reverse index) because it was always
/// 0.0. Now that the slot carries a real bindless handle, the
/// hash MUST include it — otherwise two fire-effect meshes
/// referencing different palette LUTs (e.g.
/// `GradFireExplosion.dds` vs `GradPlasmaCold.dds`) would collapse
/// to the same `material_id` and the second mesh would sample
/// the wrong LUT.
#[test]
fn greyscale_lut_index_difference_is_distinct() {
    let mut table = MaterialTable::new();
    let mut a = GpuMaterial::default();
    let mut b = GpuMaterial::default();
    a.material_kind = 101; // MATERIAL_KIND_EFFECT_SHADER
    a.material_flags = material_flag::EFFECT_PALETTE_COLOR;
    a.greyscale_lut_index = 42;
    b.material_kind = 101;
    b.material_flags = material_flag::EFFECT_PALETTE_COLOR;
    b.greyscale_lut_index = 43;
    let id_a = table.intern(a);
    let id_b = table.intern(b);
    assert_ne!(
        id_a, id_b,
        "different greyscale_lut_index must NOT dedup — pre-Stage-2c the offset-256 \
         slot was excluded from hash_gpu_material_fields"
    );
    // Sanity: the hash function itself must produce different
    // outputs so the reverse-index lookup splits them.
    assert_ne!(
        hash_gpu_material_fields(&a),
        hash_gpu_material_fields(&b),
        "hash_gpu_material_fields must include greyscale_lut_index"
    );
}

/// Float-bit equality check — two materials whose only difference
/// is a fractional roughness must distinguish, even at very small
/// epsilons. Byte-level eq + hash via `to_bits` semantics.
#[test]
fn small_float_difference_is_distinct() {
    let mut table = MaterialTable::new();
    let mut a = GpuMaterial::default();
    let mut b = GpuMaterial::default();
    a.roughness = 0.500_001;
    b.roughness = 0.500_002;
    assert_ne!(table.intern(a), table.intern(b));
}

#[test]
fn clear_resets_table_but_keeps_capacity() {
    let mut table = MaterialTable::new();
    // Loop interns 10 materials. i=0 hits the seeded neutral slot;
    // i=1..9 each push a fresh slot. Total len = 1 (neutral) + 9
    // (user) = 10. #807.
    for i in 0..10 {
        let m = GpuMaterial {
            normal_map_index: i,
            ..Default::default()
        };
        table.intern(m);
    }
    assert_eq!(table.len(), 10);
    let cap_before = table.materials.capacity();
    table.clear();
    // Post-clear the seeded neutral default is re-pushed (#807),
    // so `len()` is 1 — not 0. The underlying allocation
    // capacity stays at the pre-clear size.
    assert_eq!(table.len(), 1);
    assert!(
        table.materials()[0] == GpuMaterial::default(),
        "post-clear slot 0 must hold the seeded neutral default"
    );
    assert!(table.materials.capacity() >= cap_before);
}

/// #780 / PERF-N1 — `interned_count` ticks on every `intern` call
/// (hits AND misses) so the dedup ratio `len / interned_count` is
/// computable from telemetry. `clear` resets it in lockstep with
/// the materials Vec so the per-frame snapshot is honest.
///
/// Post-#807: `intern(GpuMaterial::default())` is now a HIT on the
/// seeded slot 0 (not a miss as it was pre-fix). `interned_count`
/// still ticks because the producer-side `intern` call rate is
/// unchanged — only the dedup hit/miss accounting shifts.
#[test]
fn interned_count_increments_on_hit_and_miss() {
    let mut table = MaterialTable::new();
    assert_eq!(table.interned_count(), 0);
    // Seed counts as a slot but NOT a producer intern (#807).
    assert_eq!(table.len(), 1);

    let a = GpuMaterial::default();
    let b = GpuMaterial {
        roughness: 0.7,
        ..Default::default()
    };

    table.intern(a); // hit on seeded slot 0
    assert_eq!(table.interned_count(), 1);
    assert_eq!(table.len(), 1);

    table.intern(a); // hit again — count still ticks
    assert_eq!(table.interned_count(), 2);
    assert_eq!(table.len(), 1);

    table.intern(b); // miss → push slot 1
    assert_eq!(table.interned_count(), 3);
    assert_eq!(table.len(), 2);

    // 5 more hits on b — only `interned_count` moves.
    for _ in 0..5 {
        table.intern(b);
    }
    assert_eq!(table.interned_count(), 8);
    assert_eq!(table.len(), 2);

    // Tweaking a fresh local must not retroactively count against
    // the original — byte-equal to default still hits slot 0.
    let a2 = GpuMaterial {
        roughness: 0.5, // same as default
        ..Default::default()
    };
    table.intern(a2);
    assert_eq!(table.interned_count(), 9);
    assert_eq!(table.len(), 2);

    table.clear();
    assert_eq!(table.interned_count(), 0);
    // Post-clear the seeded neutral persists (#807).
    assert_eq!(table.len(), 1);
}

#[test]
fn materials_slice_matches_insertion_order() {
    let mut table = MaterialTable::new();
    let mut mats = [GpuMaterial::default(); 3];
    mats[0].normal_map_index = 100;
    mats[1].normal_map_index = 200;
    mats[2].normal_map_index = 300;
    for m in &mats {
        table.intern(*m);
    }
    let slice = table.materials();
    // Slot 0 is the seeded neutral default (#807); user materials
    // start at slot 1 in insertion order.
    assert_eq!(slice.len(), 4);
    assert!(slice[0] == GpuMaterial::default(), "slot 0 = neutral");
    assert_eq!(slice[1].normal_map_index, 100);
    assert_eq!(slice[2].normal_map_index, 200);
    assert_eq!(slice[3].normal_map_index, 300);
}

/// #797 / SAFE-22 + #807 — over-cap interns return id `0` and
/// share the neutral-default material's record (slot 0 is reserved
/// for the neutral default per #807, which makes the over-cap
/// fallback semantically clean: "use the neutral material" rather
/// than "alias whichever user material happened to intern first").
/// Without this cap a DrawCommand carrying the over-cap id would
/// index past the MaterialBuffer SSBO end on the GPU
/// (implementation-defined OOB read).
///
/// Builds a fresh table, fills it to `MAX_MATERIALS` distinct
/// entries (each varying by `normal_map_index`), then asserts:
///   1. The first `intern` of `normal_map_index = 0` HITS the seeded
///      neutral slot (id 0), and `intern` of `normal_map_index = i`
///      for `i >= 1` pushes a distinct slot at id `i` — total
///      table grows to exactly `MAX_MATERIALS` slots.
///   2. The next over-cap intern returns id `0` (the neutral).
///   3. The reverse-lookup map's count also stays bounded.
///   4. A subsequent intern of an already-interned material
///      still returns its original id — the cap doesn't poison
///      the dedup map.
#[test]
fn intern_overflow_returns_material_zero() {
    let mut table = MaterialTable::new();
    // Fill the table to exactly `MAX_MATERIALS` distinct entries.
    // `normal_map_index` is part of the byte-Hash dedup so each
    // increment produces a fresh GpuMaterial. Lucky alignment:
    // `normal_map_index = i` lands at slot `i` because the seeded
    // neutral has `normal_map_index = 0`, and `intern` of i=0 hits
    // it. Subsequent i=1..MAX_MATERIALS-1 each push a fresh slot.
    for i in 0..MAX_MATERIALS as u32 {
        let m = GpuMaterial {
            normal_map_index: i,
            ..Default::default()
        };
        let id = table.intern(m);
        assert_eq!(id, i, "in-cap intern must return sequential ids");
    }
    assert_eq!(table.len(), MAX_MATERIALS);

    // Over-cap intern: distinct material, but no slot to land in.
    let overflow = GpuMaterial {
        normal_map_index: MAX_MATERIALS as u32,
        ..Default::default()
    };
    let overflow_id = table.intern(overflow);
    assert_eq!(
        overflow_id, 0,
        "over-cap intern must return id 0 (sentinel) so the GPU \
         read at materials[id] stays within bounds"
    );

    // Table count must not grow past the cap.
    assert_eq!(
        table.len(),
        MAX_MATERIALS,
        "over-cap intern must NOT push to materials Vec"
    );

    // Subsequent over-cap interns also fold to id 0 — the warn
    // is `Once`-gated so the second call is silent.
    let overflow2 = GpuMaterial {
        normal_map_index: MAX_MATERIALS as u32 + 1,
        ..Default::default()
    };
    assert_eq!(table.intern(overflow2), 0);
    assert_eq!(table.len(), MAX_MATERIALS);

    // Already-interned materials still resolve to their original
    // id — the cap path doesn't poison the dedup map.
    let existing = GpuMaterial {
        normal_map_index: 42, // interned at id 42 in the loop above
        ..Default::default()
    };
    assert_eq!(
        table.intern(existing),
        42,
        "in-cap dedup hit must still return the original id even \
         after the cap has been reached"
    );
}

/// `clear()` releases the `Once`-guard implicitly by replacing
/// the table; verify the next overflow on a freshly-cleared
/// table still routes to id 0 (the *behaviour*, not the warn,
/// is what matters per-frame).
#[test]
fn intern_overflow_persists_across_clear() {
    let mut table = MaterialTable::new();
    for i in 0..MAX_MATERIALS as u32 {
        let m = GpuMaterial {
            normal_map_index: i,
            ..Default::default()
        };
        table.intern(m);
    }
    let overflow = GpuMaterial {
        normal_map_index: u32::MAX,
        ..Default::default()
    };
    assert_eq!(table.intern(overflow), 0);

    table.clear();
    // After clear the seeded neutral default re-occupies slot 0
    // (#807). A user intern of a material distinct from neutral
    // pushes at slot 1 — NOT slot 0, since slot 0 is reserved.
    let first = GpuMaterial {
        normal_map_index: 1,
        ..Default::default()
    };
    assert_eq!(table.intern(first), 1);
    assert_eq!(table.len(), 2);

    // Interning the neutral default itself dedupes to slot 0.
    assert_eq!(table.intern(GpuMaterial::default()), 0);
}

/// #3911 (REN-2026-09-05-D7-04), SIBLING half — the *second* place a
/// supplemental role can be transposed.
///
/// `static_meshes.rs` fills `DrawCommand::supplemental_texture_indices` from
/// the role set, and `every_supplemental_texture_slot_carries_its_own_role_once`
/// now pins that correspondence. But the array is then projected onto named
/// `GpuMaterial` fields by `DrawCommand::to_gpu_material`, and *that* mapping
/// had no correspondence pin either — `tint_map_index:
/// self.supplemental_texture_indices[slot::INNER_LAYER]` would compile, upload,
/// hash and render, just with the wrong map in the wrong lane.
///
/// Same derived shape as the CPU-side pin: the expected field name comes from
/// the slot constant (`GLASS_DIRT_OVERLAY` → `glass_dirt_overlay_map_index`),
/// so a new lane is covered the moment it is declared rather than when someone
/// remembers to extend a list.
#[cfg(test)]
mod supplemental_projection_pin {
    // #4217 — `DrawCommand` and its impl moved to `context/types.rs`.
    // Both needles this scan slices between (`to_gpu_material` and
    // `material_hash`'s doc) travelled together, so only the path moved.
    const CONTEXT_MOD_RS: &str = include_str!("context/types.rs");

    /// The `GpuMaterial` field a supplemental slot must be projected onto.
    /// `DECAL_2` → `decal_map_2_index` is the one irregular shape; everything
    /// else is `<slot lowercased>_map_index`.
    fn expected_material_field(slot: &str) -> String {
        match slot.strip_prefix("DECAL_") {
            Some(n) => format!("decal_map_{n}_index"),
            None => format!("{}_map_index", slot.to_lowercase()),
        }
    }

    /// `(GpuMaterial field, slot constant)` for every supplemental projection
    /// inside `to_gpu_material`, tolerating rustfmt's line wrapping.
    fn projections() -> Vec<(String, String)> {
        let start = CONTEXT_MOD_RS
            .find("pub fn to_gpu_material(&self) -> GpuMaterial {")
            .expect("to_gpu_material must still exist");
        let body = &CONTEXT_MOD_RS[start..];
        let end = body
            .find("\n    /// Hash of the material-relevant DrawCommand fields")
            .expect("to_gpu_material's following sibling must still exist");
        // Collapse wrapping so `field: self.supplemental_texture_indices\n
        // [slot::NAME]` reads the same as the single-line form.
        let flat = body[..end].split_whitespace().collect::<Vec<_>>().join(" ");
        let flat = flat.replace(
            "supplemental_texture_indices [",
            "supplemental_texture_indices[",
        );

        const NEEDLE: &str = "self.supplemental_texture_indices[slot::";
        let mut out = Vec::new();
        let mut rest = flat.as_str();
        let mut consumed = 0usize;
        while let Some(at) = rest[consumed..].find(NEEDLE) {
            let abs = consumed + at;
            let slot = rest[abs + NEEDLE.len()..]
                .split(']')
                .next()
                .expect("a projection must close its slot index")
                .to_owned();
            // Walk back over `: ` to the field name.
            let head = rest[..abs].trim_end();
            let head = head
                .strip_suffix(':')
                .expect("a supplemental projection must be a `field: self...` initializer");
            let field = head
                .rsplit([' ', ','])
                .next()
                .expect("a field name must precede the colon")
                .to_owned();
            out.push((field, slot));
            consumed = abs + NEEDLE.len();
            rest = &flat;
        }
        out
    }

    #[test]
    fn every_supplemental_slot_projects_onto_its_own_gpu_material_field() {
        let projections = projections();
        assert_eq!(
            projections.len(),
            crate::vulkan::material::supplemental_texture_slot::COUNT,
            "to_gpu_material must project every supplemental slot exactly once — \
             a missing projection leaves that lane at the GpuMaterial default and \
             is invisible to the CPU-side write pin (#3911)",
        );
        for (field, slot) in &projections {
            let expected = expected_material_field(slot);
            assert_eq!(
                field, &expected,
                "to_gpu_material projects slot::{slot} onto `{field}`, but its role \
                 field is `{expected}`. Two lanes swapping here keeps every arity \
                 and CPU-side pin green while sampling the wrong map for the wrong \
                 purpose (#3911)",
            );
        }
    }
}

/// #3868 — three `triangle.frag` comment blocks narrated R1 Phase 6 as
/// still pending four months after it closed, telling a reader that a
/// redundant per-instance copy of every per-material value existed and was
/// "byte-equal for now". It never did after 2026-05-01 — and the same
/// block pointed at `GpuInstance::default()` for the UV/alpha identity
/// defaults, which live on `GpuMaterial`.
///
/// Prose is what rots, so pin the fact the prose now asserts instead: the
/// per-material lanes are gone from `GpuInstance` on both sides of the
/// shader contract, and no GLSL source reads one off an instance. A
/// reintroduced instance-side copy — the actual hazard, since it would
/// silently shadow `materials[]` — fails here.
#[cfg(test)]
mod r1_phase6_retirement_pin {
    /// Per-material values R1 Phase 6 removed from `GpuInstance`, as the
    /// `(GLSL field, Rust field)` pair each was named by. Not exhaustive
    /// over `GpuMaterial` — these are the ones that were duplicated.
    const RETIRED: &[(&str, &str)] = &[
        ("roughness", "roughness"),
        ("metalness", "metalness"),
        ("emissiveMult", "emissive_mult"),
        ("emissiveR", "emissive_r"),
        ("alphaThreshold", "alpha_threshold"),
        ("materialAlpha", "material_alpha"),
        ("uvOffsetU", "uv_offset_u"),
        ("uvScaleU", "uv_scale_u"),
    ];

    #[test]
    fn no_glsl_source_reads_a_per_material_lane_off_an_instance() {
        // Assembled at run time so this file's own text is never the match.
        let prefix = format!("{}.", "inst");
        for (name, source) in super::supplemental_lane_guard::GLSL_SOURCES {
            for (glsl_field, _) in RETIRED {
                let needle = format!("{prefix}{glsl_field}");
                assert!(
                    !source.contains(needle.as_str()),
                    "{name} reads `{needle}` — R1 Phase 6 deleted the per-instance \
                     copies on 2026-05-01, so this either resurrects a shadow of \
                     `materials[inst.materialId]` or the struct grew a lane the \
                     material table already owns (#3868)",
                );
            }
        }
    }

    #[test]
    fn gpu_instance_declares_none_of_the_retired_lanes() {
        const GPU_TYPES_RS: &str = include_str!("scene_buffer/gpu_types.rs");
        const GPU_INSTANCE_GLSL: &str = include_str!("../../shaders/include/gpu_instance.glsl");

        let start = GPU_TYPES_RS
            .find("pub struct GpuInstance {")
            .expect("GpuInstance must still be declared in scene_buffer/gpu_types.rs");
        let body = &GPU_TYPES_RS[start..];
        let body = &body[..body.find("\n}").expect("the struct body must close")];

        let glsl_start = GPU_INSTANCE_GLSL
            .find("struct GpuInstance")
            .expect("gpu_instance.glsl must still declare GpuInstance");
        let glsl_body = &GPU_INSTANCE_GLSL[glsl_start..];
        let glsl_body = &glsl_body[..glsl_body.find("\n}").expect("the GLSL struct must close")];

        for (glsl_field, rust_field) in RETIRED {
            let decl = format!("{} {}:", "pub", rust_field);
            assert!(
                !body.contains(decl.as_str()),
                "`GpuInstance` declares `{rust_field}` — R1 Phase 6 moved it to \
                 `GpuMaterial` (#3868)",
            );
            assert!(
                !glsl_body.contains(glsl_field),
                "gpu_instance.glsl's `GpuInstance` declares `{glsl_field}` — R1 Phase 6 \
                 moved it to `GpuMaterial`, and the two sides must stay in lockstep \
                 (#3868)",
            );
        }

        // The scan itself must be load-bearing: a field that *is* still on
        // the struct proves the extraction found a real body, not an empty one.
        assert!(
            body.contains("material_id") && glsl_body.contains("materialId"),
            "the GpuInstance extraction found no `materialId` — the scan broke, \
             not the struct",
        );
    }
}

/// #3846 (and #1755 before it, and #1321 before that) — `bindings.glsl`'s
/// header is the one place that states the Rust↔GLSL `GpuMaterial` lockstep
/// contract, and its job is to tell a contributor which test to update when
/// they add a field. It has now been wrong three times, each time one size
/// bump behind: 260 → 300 (#1321/#1755), then 396 → 432 (#3846), and the
/// named test was a dead grep on two of those occasions.
///
/// Hand-maintaining a number in a comment that exists to prevent drift is
/// self-defeating, so assert it instead. Both the size and the *test name*
/// the comment cites are checked, because the name is the half that actually
/// misdirects: a reader who greps it and finds nothing has no way to know
/// whether the pin moved or never existed.
#[cfg(test)]
mod bindings_glsl_contract_pin {
    use super::GpuMaterial;

    const BINDINGS_GLSL: &str = include_str!("../../shaders/include/bindings.glsl");
    const MATERIAL_TESTS_RS: &str = include_str!("material_tests.rs");

    /// The first run of ASCII digits after `anchor`.
    fn digits_after(anchor: &str) -> usize {
        let rest = BINDINGS_GLSL
            .split_once(anchor)
            .unwrap_or_else(|| {
                panic!(
                    "include/bindings.glsl must still carry the anchor {anchor:?} — it is \
                     the Rust↔GLSL lockstep contract. Re-point this pin rather than \
                     deleting it (#3846)."
                )
            })
            .1;
        let start = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or_else(|| panic!("no number follows {anchor:?}"));
        let rest = &rest[start..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end].parse().expect("a run of ASCII digits parses")
    }

    #[test]
    fn bindings_glsl_states_the_real_struct_size() {
        let live = std::mem::size_of::<GpuMaterial>();

        assert_eq!(
            digits_after("Mirrors the Rust `GpuMaterial` ("),
            live,
            "include/bindings.glsl's header states a GpuMaterial size that no longer \
             matches the Rust struct (#3846)",
        );
        assert_eq!(
            digits_after("the size of this struct ("),
            live,
            "include/bindings.glsl's Shader Struct Sync note states a GpuMaterial size \
             that no longer matches the Rust struct (#3846)",
        );
    }

    #[test]
    fn the_pin_test_bindings_glsl_names_actually_exists() {
        let rest = BINDINGS_GLSL
            .split_once("is pinned by\n// `")
            .expect(
                "the Shader Struct Sync note must still name the pinning test — that name \
                 is what a contributor greps for after adding a field (#3846)",
            )
            .1;
        let named = &rest[..rest.find('`').expect("the test name must be backticked")];

        // Assembled at run time: the definition, not a mention. Two of the
        // three recurrences named a test that had never existed, so a scan
        // that a mere mention could satisfy would pass on the broken case.
        let decl = format!("{} {named}(", "fn");
        assert!(
            MATERIAL_TESTS_RS.contains(decl.as_str()),
            "include/bindings.glsl points the struct-sync invariant at `{named}`, which is \
             not defined in material_tests.rs. This is the exact failure #1755 and #3846 \
             were filed for: a contributor adds a field, greps the named test, finds \
             nothing, and has no pin to update.",
        );

        // ...and that test must be the one that actually checks the size.
        let body = MATERIAL_TESTS_RS
            .split_once(decl.as_str())
            .expect("just asserted present")
            .1;
        let body = &body[..body.find("\n}").unwrap_or(body.len())];
        assert!(
            body.contains("size_of::<GpuMaterial>()"),
            "`{named}` exists but does not assert `size_of::<GpuMaterial>()` — the comment \
             would point at a test that cannot catch the drift it warns about (#3846)",
        );
    }
}

/// #4114 — the fourth sweep of a stale `GpuMaterial` size (#3240/#3414,
/// #3846, #3909's leftovers) found it in sixteen files, two of them the
/// audit skills that exist to catch it. Every earlier fix corrected the
/// sites it was shown; this scans for the claim instead.
///
/// Three rules, all against `size_of::<GpuMaterial>()`:
///
/// 1. Every `gpu_material_size_is_<N>_bytes` token in the tree names the
///    live size. The test name is the half that misdirects a reader.
/// 2. A line that mentions `GpuMaterial` and states a size (`N B`,
///    `N-byte`, `N bytes`) states the live one — unless the number is the
///    "from" side of a history arrow (`396 → 432`) or the line is dated
///    history (`at R1`).
/// 3. The anchored statements that name the size without naming the type
///    on the same line (the struct's own doc, its trailing offset comment,
///    the layout doc's heading and table total, the memory-budget row).
///
/// Rule 4 (#4522) extends rule 2 to size prose that names no `Gpu*` type
/// on the claim line at all: a bare `N bytes` inside the `///` doc block
/// of an item that names `GpuMaterial` (the doc of
/// `hash_gpu_material_fields` carried a stale "428 bytes" a line below
/// "`FxHasher::write` … for these", invisible to rule 2).
///
/// Scope is live source, engine docs, the audit skills and the top-level
/// status docs. `docs/audits/`, `HISTORY.md` and `.claude/issues/` are
/// dated records and are not scanned.
///
/// #5203 widened the guard from `GpuMaterial` alone to every `Gpu*`
/// struct with a size-pin test: `GpuLight`, `GpuTerrainTile`,
/// `GpuInstance`, `GpuCamera`. The 2026-10 window produced two such
/// size drifts (#4903 terrain 160 → 176 B, #5055 light 80 → 64 B) and
/// both left stale prose behind in more places than the code moved.
#[cfg(test)]
mod gpu_material_size_claims {
    use super::GpuMaterial;
    use std::path::{Path, PathBuf};

    /// Every size-pinned `Gpu*` record with its live size. The pin test
    /// names map onto these via `<snake_name>_is_<N>_bytes` (rule 1).
    fn pinned_sizes() -> Vec<(&'static str, usize)> {
        use crate::vulkan::scene_buffer::{GpuCamera, GpuInstance, GpuLight, GpuTerrainTile};
        vec![
            ("GpuMaterial", std::mem::size_of::<GpuMaterial>()),
            ("GpuLight", std::mem::size_of::<GpuLight>()),
            ("GpuTerrainTile", std::mem::size_of::<GpuTerrainTile>()),
            ("GpuInstance", std::mem::size_of::<GpuInstance>()),
            ("GpuCamera", std::mem::size_of::<GpuCamera>()),
        ]
    }

    /// Rule-1 prefixes: the pin-test family each type spells its size pin
    /// as — `gpu_material_size_is_448_bytes` but `gpu_light_is_64_bytes`
    /// for everyone else — mapped to the live size the digits must state.
    fn pinned_prefixes() -> Vec<(String, usize)> {
        pinned_sizes()
            .into_iter()
            .map(|(name, size)| {
                let snake = name.strip_prefix("Gpu").unwrap_or(name).to_ascii_lowercase();
                let prefix = if name == "GpuMaterial" {
                    format!("gpu_{snake}_size_is")
                } else {
                    format!("gpu_{snake}_is")
                };
                (prefix, size)
            })
            .collect()
    }

    /// Rule 2's plausibility window: a claim counts only when it lands
    /// within ~0.55×…1.9× of the anchored type's live size. Real size
    /// drift is incremental — every one in history (80→64 light, 160→176
    /// terrain, 112/128→160 instance, 336/352→368 camera, the material
    /// 260–432 chain) sits inside the window — while sub-component prose
    /// on a line that names the struct ("three `mat4` (192 B) plus eleven
    /// vec4 (176 B)") sits outside it and must not read as a whole-struct
    /// claim.
    fn within_drift_window(value: usize, live: usize) -> bool {
        let (value, live) = (value as f64, live as f64);
        (0.55..=1.9).contains(&(value / live))
    }

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry
                .expect("size-claim guard: unreadable dir entry")
                .path();
            if path.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !matches!(name, "target" | ".git" | "audits" | "issues") {
                    collect(&path, out);
                }
                continue;
            }
            let ext = path.extension().and_then(|e| e.to_str());
            if matches!(ext, Some("rs" | "md" | "glsl" | "vert" | "frag" | "comp")) {
                out.push(path);
            }
        }
    }

    fn scanned_files() -> Vec<PathBuf> {
        let root = workspace_root();
        let mut files = Vec::new();
        for dir in [
            "crates",
            "byroredux",
            "tools",
            "docs/engine",
            ".claude/commands",
        ] {
            collect(&root.join(dir), &mut files);
        }
        for top in ["README.md", "ROADMAP.md", "CLAUDE.md"] {
            files.push(root.join(top));
        }
        files
    }

    /// Every `(value, end_index)` of a run of digits in `line`.
    fn numbers(line: &str) -> Vec<(usize, usize, usize)> {
        let bytes = line.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if let Ok(value) = line[start..i].parse() {
                    out.push((value, start, i));
                }
            } else {
                i += 1;
            }
        }
        out
    }

    /// Dated narrative. Mirrors #4042's `HISTORIC_MARKERS`: a line that
    /// tells the story of an old size is not a claim about the current one.
    /// `then-`/`grown` cover "didn't touch GpuCamera's then-336 B layout
    /// (since grown to …)" prose; `, 2026-` covers explicitly date-stamped
    /// arrows in the status docs ("`GpuInstance` 400 → 112 B, 2026-05-01").
    const HISTORIC_MARKERS: &[&str] = &[
        " at R1",
        "was ",
        "grew",
        "grown",
        "then-",
        "before",
        "used to",
        "Closed (",
        ", 2026-",
    ];

    /// Every `Gpu*` type name on `line`, as `(start, name)`.
    fn gpu_types(line: &str) -> Vec<(usize, &str)> {
        line.match_indices("Gpu")
            .filter_map(|(start, _)| {
                let rest = &line[start..];
                let len = rest
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(rest.len());
                let name = &rest[..len];
                let prev = line[..start].chars().last();
                (name.len() > 3
                    && name.as_bytes()[3].is_ascii_uppercase()
                    && !prev.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then_some((start, name))
            })
            .collect()
    }

    /// Whether `rest` (the text after a number) starts with a history arrow.
    fn starts_with_arrow(rest: &str) -> bool {
        let rest = rest.trim_start_matches(['*', ' ', 'B']);
        rest.starts_with('→') || rest.starts_with("->")
    }

    /// The sizes a line asserts as the current size of a pinned `Gpu*`
    /// type (rule 2), as `(type name, claimed bytes)` pairs.
    ///
    /// A number counts when it carries a size unit and the nearest `Gpu*`
    /// type on the line is one of the size-pinned types (so a claim glued
    /// to a non-pinned `Gpu*` neighbour is not read as a pinned size), and
    /// it is not the "from" side of a history arrow anywhere on the line —
    /// which also excuses the last element of one chain that a later
    /// `432 → 428` continues.
    fn current_size_claims(line: &str) -> Vec<(&'static str, usize)> {
        let pinned = pinned_sizes();
        let types = gpu_types(line);
        if !types
            .iter()
            .any(|&(_, name)| pinned.iter().any(|&(p, _)| p == name))
        {
            return Vec::new();
        }
        let nearest_pinned = |start: usize| -> Option<&'static str> {
            types
                .iter()
                .min_by_key(|&&(pos, _)| pos.abs_diff(start))
                .map(|&(_, name)| name)
                .and_then(|name| {
                    pinned
                        .iter()
                        .find(|&&(p, _)| p == name)
                        .map(|(p, _)| *p)
                })
        };
        // "300 bytes at R1, 432 bytes today" is history and a current claim
        // on one line; the `today` size is read even past the markers.
        if HISTORIC_MARKERS.iter().any(|m| line.contains(m)) {
            return numbers(line)
                .into_iter()
                .filter_map(|(value, _, end)| {
                    let after = &line[end..];
                    (after.starts_with(" bytes today") || after.starts_with(" B today"))
                        .then_some(value)
                })
                .filter_map(|value| nearest_pinned(0).map(|name| (name, value)))
                .collect();
        }
        let all = numbers(line);
        let from_sides: Vec<usize> = all
            .iter()
            .filter(|&&(_, _, end)| starts_with_arrow(&line[end..]))
            .map(|&(value, _, _)| value)
            .collect();
        all.iter()
            .filter_map(|&(value, start, end)| {
                // Part of an identifier, a `#1234` reference, a
                // `0x`/decimal/thousands literal, or a parenthesised
                // sub-component ("(352 B + 16 B …)"): not a whole-struct
                // claim.
                let glued = line[..start].chars().last().is_some_and(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '_' | '#' | '.' | ',' | '(')
                });
                let after = line[end..].trim_start_matches('*');
                let unit = (after.starts_with(" B")
                    && !after[2..].starts_with(|c: char| c.is_ascii_alphanumeric()))
                    || after.starts_with("-byte")
                    || after.starts_with(" bytes");
                (!glued && unit && !from_sides.contains(&value))
                    .then(|| nearest_pinned(start).map(|name| (name, value)))
                    .flatten()
            })
            .filter(|&(name, value)| {
                pinned_sizes()
                    .iter()
                    .find(|&&(p, _)| p == name)
                    .is_some_and(|&(_, live)| within_drift_window(value, live))
            })
            .collect()
    }

    /// Plausible pinned-record size band for rule 4. A bare
    /// `N bytes` claim inside the doc of an item typed by a pinned
    /// `Gpu*` struct is
    /// only treated as a size claim when N lands in this band, so
    /// unrelated byte prose near the symbol ("16 bytes at a time" —
    /// FxHasher's chunk width) stays out; compounds like "4-byte u32"
    /// never carry a standalone " bytes"/" B" unit and are excluded by
    /// the unit test itself. The 48 B floor admits every stale size in
    /// history (smallest: `GpuLight`'s retired 80) while keeping lane /
    /// chunk prose out; the ceiling guards against unrelated large byte
    /// counts. If a record ever outgrows the band this
    /// assert fires — widen it rather than let the rule go silent.
    const BARE_CLAIM_BAND: (usize, usize) = (48, 4096);

    /// Rule 4 (#4522): bare `N bytes` / `N B` claims inside the `///` doc
    /// block of an item that names a size-pinned `Gpu*` type, returning
    /// `(1-based line, value, anchored type)` triples. The item is the
    /// first non-blank line after the block, attributes (`#[repr(C)]`,
    /// `#[derive…]`) skipped, so the struct's own multi-attribute
    /// declaration still attaches its doc. The anchor is the first
    /// pinned type named on the item line.
    ///
    /// Exclusions, tuned against the live tree so only genuine size
    /// prose flags:
    /// - lines carrying a [`HISTORIC_MARKERS`] phrase (rule 2's
    ///   semantics), and
    /// - lines containing a history arrow: the struct's size-history
    ///   block chains `272 B → 260 B → …` across lines and a chain's
    ///   "to" side can land on the *next* line, so no per-line reading
    ///   of an arrow-bearing line is trustworthy;
    /// - numbers glued into identifiers, `#issue` references, thousands
    ///   separators or a parenthesised sub-component breakdown, and
    ///   values outside [`BARE_CLAIM_BAND`].
    fn bare_doc_block_claims(text: &str) -> Vec<(usize, usize, &'static str)> {
        let pinned = pinned_sizes();
        let live = std::mem::size_of::<GpuMaterial>();
        assert!(
            live >= BARE_CLAIM_BAND.0 && live <= BARE_CLAIM_BAND.1,
            "GpuMaterial ({live} B) left the bare-claim band {BARE_CLAIM_BAND:?} — \
             widen BARE_CLAIM_BAND or rule 4 silently stops guarding doc prose (#4522)"
        );
        let lines: Vec<&str> = text.lines().collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            if !lines[i].trim_start().starts_with("///") {
                i += 1;
                continue;
            }
            let block = i;
            while i < lines.len() && lines[i].trim_start().starts_with("///") {
                i += 1;
            }
            let mut item = i;
            while item < lines.len() && lines[item].trim().is_empty() {
                item += 1;
            }
            while item < lines.len() && lines[item].trim_start().starts_with("#[") {
                item += 1;
            }
            let Some(anchor) = lines
                .get(item)
                .and_then(|line| {
                    pinned
                        .iter()
                        .find(|(name, _)| line.contains(name))
                        .map(|(name, _)| *name)
                })
            else {
                continue;
            };
            for (line_no, line) in lines[block..i].iter().enumerate() {
                let line_no = block + line_no;
                if HISTORIC_MARKERS.iter().any(|m| line.contains(m))
                    || line.contains('→')
                    || line.contains("->")
                {
                    continue;
                }
                for (value, start, end) in numbers(line) {
                    let glued = line[..start].chars().last().is_some_and(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, '_' | '#' | '.' | ',' | '(')
                    });
                    let after = line[end..].trim_start_matches('*');
                    let unit = (after.starts_with(" B")
                        && !after[2..].starts_with(|c: char| c.is_ascii_alphanumeric()))
                        || after.starts_with(" bytes");
                    let in_band = value >= BARE_CLAIM_BAND.0 && value <= BARE_CLAIM_BAND.1;
                    let anchor_live = pinned
                        .iter()
                        .find(|&&(name, _)| name == anchor)
                        .map(|&(_, size)| size)
                        .unwrap_or(usize::MAX);
                    if !glued && unit && in_band && within_drift_window(value, anchor_live) {
                        out.push((line_no + 1, value, anchor));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn no_file_states_a_stale_gpu_material_size() {
        let pinned = pinned_sizes();
        let live_for = |name: &str| {
            pinned
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, size)| *size)
                .unwrap_or(0)
        };
        let prefixes = pinned_prefixes();
        let mut stale = Vec::new();
        for path in scanned_files() {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            // This module quotes stale sizes on purpose, to test the scanner.
            let text = match text.split_once(concat!("mod gpu_material_size", "_claims {")) {
                Some((head, _)) => head.to_string(),
                None => text,
            };
            // Rule 4 (#4522) — bare byte claims in the doc block of an item
            // typed by a size-pinned `Gpu*`; block-structured, so it runs
            // once per Rust file before the per-line rules below.
            if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                for (line_no, value, anchor) in bare_doc_block_claims(&text) {
                    if value != live_for(anchor) {
                        let line = text.lines().nth(line_no - 1).unwrap_or("").trim();
                        stale.push(format!(
                            "{}:{}: [{} ≠ {} B] {}",
                            path.display(),
                            line_no,
                            anchor,
                            live_for(anchor),
                            line
                        ));
                    }
                }
            }
            for (idx, line) in text.lines().enumerate() {
                // Rule 1.
                let dated = HISTORIC_MARKERS.iter().any(|m| line.contains(m));
                for (prefix, live) in &prefixes {
                    for (pos, _) in line.match_indices(prefix.as_str()).filter(|_| !dated) {
                        let rest = &line[pos + prefix.len()..];
                        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                        if rest[digits.len()..].starts_with("_bytes")
                            && digits.parse::<usize>().ok() != Some(*live)
                        {
                            stale.push(format!("{}:{}: {}", path.display(), idx + 1, line.trim()));
                        }
                    }
                }
                // Rule 2.
                if current_size_claims(line)
                    .iter()
                    .any(|&(name, n)| n != live_for(name))
                {
                    stale.push(format!("{}:{}: {}", path.display(), idx + 1, line.trim()));
                }
            }
        }
        assert!(
            stale.is_empty(),
            "these lines state a size other than the live one for a pinned Gpu* \
             struct ({:?}) — correct them, or phrase history as `old → new`:\n{}",
            pinned,
            stale.join("\n")
        );
    }

    /// Size statements the claim scanner cannot read, pinned by anchor: a
    /// size in parentheses after the type (the scanner reads `(N B` as a
    /// sub-component) or a table row that names the buffer, not the struct
    /// (#7271: both `GpuCamera` rows sat at 368 B after it grew to 384 B).
    #[test]
    fn anchored_size_statements_match_the_struct() {
        let material = ("GpuMaterial", std::mem::size_of::<GpuMaterial>());
        let camera = ("GpuCamera", std::mem::size_of::<crate::vulkan::scene_buffer::GpuCamera>());
        let root = workspace_root();
        let anchors: [(&str, &str, (&str, usize)); 7] = [
            (
                "crates/renderer/src/vulkan/material.rs",
                "/// std430 GPU-side material record. **",
                material,
            ),
            (
                "crates/renderer/src/vulkan/material.rs",
                "occlusion_map_index: u32,",
                material,
            ),
            ("docs/engine/shader-pipeline.md", "### `GpuMaterial` — ", material),
            // The total sits on the last row's anchor (occlusion map, #7423).
            ("docs/engine/shader-pipeline.md", "Occlusion map → total **", material),
            (
                "docs/engine/memory-budget.md",
                "| Material SSBO | `MAX_MATERIALS` = 16 384 | 16 384 | ",
                material,
            ),
            ("docs/engine/shader-pipeline.md", "| 1 | 1 | `UNIFORM_BUFFER` | `GpuCamera` (", camera),
            ("docs/engine/memory-budget.md", "| Camera UBO | — | 1 | ", camera),
        ];
        for (file, anchor, (name, live)) in anchors {
            let text = std::fs::read_to_string(root.join(file))
                .unwrap_or_else(|e| panic!("read {file}: {e}"));
            let rest = text
                .split_once(anchor)
                .unwrap_or_else(|| panic!("{file} no longer carries {anchor:?}; re-point this pin"))
                .1;
            let line = rest.lines().next().unwrap_or("");
            // The last number on the anchored line is the stated size:
            // `// offset 424 → total 428` carries an offset first.
            let stated = if anchor.starts_with("occlusion_map_index") {
                numbers(line).last().map(|n| n.0)
            } else {
                numbers(line).first().map(|n| n.0)
            };
            assert_eq!(
                stated,
                Some(live),
                "{file}: {anchor:?} states a {name} size other than {live} B (#4114, #7271): {line}"
            );
        }
    }

    /// The scanner itself: history reads as history, a current claim does
    /// not, and identifiers or issue numbers are not sizes. Since #5203
    /// the claims are `(type, size)` pairs — a `GpuCamera` size on a
    /// line that also names `GpuMaterial` belongs to the camera.
    #[test]
    fn the_claim_scanner_separates_history_from_current_sizes() {
        assert_eq!(
            current_size_claims("the 432-byte `GpuMaterial` layout"),
            vec![("GpuMaterial", 432)]
        );
        assert_eq!(
            current_size_claims("`GpuMaterial` — 428 bytes, SSBO"),
            vec![("GpuMaterial", 428)]
        );
        assert_eq!(
            current_size_claims("**`GpuMaterial` size is pinned at 432 B** by"),
            vec![("GpuMaterial", 432)]
        );
        assert_eq!(
            current_size_claims("`GpuMaterial` 396 → 432 → 428 B (#3909)"),
            vec![("GpuMaterial", 428)]
        );
        assert_eq!(
            current_size_claims("`GpuMaterial` 348→432 B (glass), then 432→428 B (#3909)"),
            vec![("GpuMaterial", 428)]
        );
        assert!(current_size_claims("`GpuMaterial` was 300 bytes at R1").is_empty());
        assert_eq!(
            current_size_claims("`GpuMaterial` was 300 bytes at R1 (432 bytes today,"),
            vec![("GpuMaterial", 432)]
        );
        assert_eq!(
            current_size_claims("the 368-byte `GpuCamera` and `GpuMaterial` tests"),
            vec![("GpuCamera", 368)]
        );
        assert!(current_size_claims("`GpuMaterial` (#3909) x432 B_ok").is_empty());
        assert!(current_size_claims("no type here: 432 B").is_empty());
        // A non-pinned neighbour stays out of scope.
        assert!(current_size_claims("`GpuSelectedRayProbe` 48 B").is_empty());
    }

    /// The rule-4 scanner itself (#4522): a bare byte claim under the doc
    /// of a size-pinned-typed item is a size claim even when the claim
    /// line names no type; unrelated byte prose, history arrows, dated
    /// history and attribute-separated items behave as documented.
    #[test]
    fn doc_block_bare_byte_claims_near_gpu_material_items_are_scanned() {
        let item = "pub(super) fn hash_gpu_material_fields(mat: &GpuMaterial) -> u64 {";

        // The #4522 shape: the stale size sits on its own line, no type.
        let stale = format!("/// ~27 steps for these\n///    428 bytes, and building.\n{item}");
        assert_eq!(bare_doc_block_claims(&stale), vec![(2, 428, "GpuMaterial")]);

        // The corrected doc states the live size; extraction still sees it
        // (the != live comparison happens in the tree scan, not here).
        let live = format!("/// ~27 steps for these\n///    432 bytes, and building.\n{item}");
        assert_eq!(bare_doc_block_claims(&live), vec![(2, 432, "GpuMaterial")]);

        // A ` B` spelling is a claim too.
        let b_unit = format!("/// total 431 B\n{item}");
        assert_eq!(bare_doc_block_claims(&b_unit), vec![(1, 431, "GpuMaterial")]);

        // #5203: docs of items typed by any *other* pinned struct are in
        // scope too, anchored to that struct.
        let light = "///    80 B total.\npub fn hash_fields(l: &GpuLight)";
        assert_eq!(bare_doc_block_claims(light), vec![(1, 80, "GpuLight")]);

        // Unrelated byte prose near the symbol: FxHasher's chunk width
        // sits below the band; a field-width "4-byte" compound has no
        // standalone unit.
        let chunk = format!("/// 16 bytes at a time on two streams.\n{item}");
        assert!(bare_doc_block_claims(&chunk).is_empty());
        let field = format!("/// every field is a 4-byte u32 or f32.\n{item}");
        assert!(bare_doc_block_claims(&field).is_empty());

        // History reads as history: arrows on the line (including the
        // struct doc's cross-line chains) and dated markers.
        let arrowed = "/// 272 B → 260 B (#804 dropped a lane)\npub struct GpuMaterial {";
        assert!(bare_doc_block_claims(arrowed).is_empty());
        let chain = "/// 272 B → 260 B\n/// → 296 B (#1249)\npub struct GpuMaterial {";
        assert!(bare_doc_block_claims(chain).is_empty());
        let dated = format!("/// was 300 bytes at R1\n{item}");
        assert!(bare_doc_block_claims(&dated).is_empty());

        // Attributes between doc and item do not detach the block
        // (the struct's own declaration carries two).
        let attrs = "#[repr(C)]\n#[derive(Clone, Copy)]\npub struct GpuMaterial {";
        let attached = format!("/// record is 431 bytes.\n{attrs}");
        assert_eq!(bare_doc_block_claims(&attached), vec![(1, 431, "GpuMaterial")]);
    }
}

/// #3922 — the model-space-normal texel must cross the source→renderer
/// basis before the instance rotation.
///
/// The `_msn` texel is authored in the Gamebryo Z-up basis (green = up,
/// blue = a signed horizontal), the same basis the vertex import flips
/// with `zup_point_to_yup` `(x, y, z) → (x, z, −y)`. `inst.model` is
/// renderer Y-up and cannot supply that flip. Pre-fix, the sampled normal
/// was rotated into world space un-flipped, so every Skyrim FaceGen face
/// and MSN armor piece was lit from a normal essentially uncorrelated
/// with its own surface (measured +0.137/+0.078/+0.307 mean cosine on
/// the vanilla male/khajiit/argonian heads; +0.885/+0.864/+0.691 with
/// the flip — `byroredux/examples/msn_basis_probe.rs`, which reproduces
/// the audit's numbers and extends the measurement to FO4's
/// reconstructed-Z facecustomization class: +0.41/+0.48 flipped vs
/// −0.42/−0.53 identity). This pins the flip's presence, its position
/// AFTER the reconstruction arm (the arm produces the pre-flip slot
/// value), and the reconstruction arm's own slot contract.
#[cfg(test)]
mod msn_basis_pin {
    const SRC: &str = include_str!("../../shaders/triangle.frag");

    #[test]
    fn msn_texel_is_flipped_to_the_renderer_basis_before_the_posed_rotation() {
        let branch = SRC
            .find("MAT_FLAG_MODEL_SPACE_NORMALS) != 0u")
            .expect("triangle.frag lost its model-space-normal branch");
        let flip = SRC
            .find("mn.z = -mn.z;")
            .expect("triangle.frag lost the #3922 source-basis flip");
        let rotation = SRC
            .find("vec3 worldMn = fragNormalTransform * mn;")
            .expect("triangle.frag lost the MSN posed normal transform");
        assert!(
            branch < flip && flip < rotation,
            "the #3922 flip must sit inside the MSN branch, after decode \
             and before the posed rotation"
        );
        assert_eq!(
            SRC.match_indices("mn.z = -mn.z;").count(),
            1,
            "exactly one source-basis flip — a second would double-negate"
        );
    }

    #[test]
    fn msn_reconstruction_stays_in_the_blue_slot_with_positive_sqrt() {
        let reconstruction = SRC
            .find("mn.z = sqrt(max(0.0, 1.0 - dot(mn.xy, mn.xy)));")
            .expect("triangle.frag lost the no-authored-Z reconstruction");
        let flip = SRC
            .find("mn.z = -mn.z;")
            .expect("flip pinned by the sibling test");
        assert!(
            reconstruction < flip,
            "the reconstruction arm feeds the flip — it must run first \
             (its output is the pre-flip slot value)"
        );
    }
}

/// #6352 — the ReSTIR `Reservoir` is not a `Gpu*` record, so `gpu_material_size_claims` cannot see it.
/// #6250 grew it 32 → 36 B and left "32 B/reservoir" in a shader header, a shader comment, an assert
/// message and the audit skill. The live stride is `RESERVOIR_STRIDE`; a line that talks about a
/// reservoir must not state the old figure as current.
#[cfg(test)]
mod reservoir_size_claims {
    use crate::vulkan::restir::RESERVOIR_STRIDE;
    use std::path::{Path, PathBuf};

    /// Dated narrative, as in the `Gpu*` guard, plus "until" ("32 B until #6250 added …").
    const HISTORIC_MARKERS: &[&str] = &["was ", "grew", "grown", "then-", "before", "used to", "until", "from 32", "Closed ("];

    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !matches!(name, "target" | ".git" | "audits" | "issues") {
                    collect(&path, out);
                }
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("rs" | "md" | "glsl" | "vert" | "frag" | "comp")
            ) {
                out.push(path);
            }
        }
    }

    /// Whether `line` states a 32-byte size (`32 B`, `32-byte`, `32 byte`, `32B`).
    fn states_32_bytes(line: &str) -> bool {
        let bytes = line.as_bytes();
        line.match_indices("32").any(|(at, _)| {
            let before_ok = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
            let rest = line[at + 2..].trim_start_matches([' ', '-']);
            before_ok && (rest.starts_with("byte") || (rest.starts_with('B') && !rest[1..].starts_with(|c: char| c.is_ascii_alphanumeric())))
        })
    }

    #[test]
    fn prose_states_the_live_reservoir_stride() {
        assert_eq!(RESERVOIR_STRIDE, 36, "update the prose this guard protects, then this figure");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        for dir in ["crates", "byroredux", "tools", "docs/engine", ".claude/commands"] {
            collect(&root.join(dir), &mut files);
        }
        let mut stale = Vec::new();
        for path in files {
            // This file's own needles are not claims.
            if path.ends_with("vulkan/material_tests.rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            for (index, line) in text.lines().enumerate() {
                if line.to_ascii_lowercase().contains("reservoir")
                    && states_32_bytes(line)
                    && !HISTORIC_MARKERS.iter().any(|marker| line.contains(marker))
                {
                    stale.push(format!("{}:{}: {}", path.display(), index + 1, line.trim()));
                }
            }
        }
        assert!(stale.is_empty(), "stale 32-byte reservoir claims (live stride is {RESERVOIR_STRIDE}):\n{}", stale.join("\n"));
    }
}

/// VLM-SH-009 — `volumetrics_inject.comp` reads `GpuMaterial` as flat words through the generated
/// `*_WORD` constants, which are literals (the build script cannot see this struct). Each must still be
/// the host struct's own offset, so moving a field there fails here rather than reading the wrong word.
#[test]
fn gpu_material_word_constants_match_the_host_struct() {
    use crate::shader_constants::*;
    use std::mem::{offset_of, size_of};
    let word = |bytes: usize| (bytes / 4) as u32;
    assert_eq!(GPU_MATERIAL_STRIDE_WORDS, word(size_of::<GpuMaterial>()));
    assert_eq!(MATERIAL_FLAGS_WORD, word(offset_of!(GpuMaterial, material_flags)));
    assert_eq!(MATERIAL_ALPHA_THRESHOLD_WORD, word(offset_of!(GpuMaterial, alpha_threshold)));
    assert_eq!(MATERIAL_ALPHA_TEST_FUNC_WORD, word(offset_of!(GpuMaterial, alpha_test_func)));
    assert_eq!(MATERIAL_KIND_WORD, word(offset_of!(GpuMaterial, material_kind)));
    assert_eq!(MATERIAL_OPACITY_MAP_WORD, word(offset_of!(GpuMaterial, opacity_map_index)));
    assert_eq!(MATERIAL_ALPHA_WORD, word(offset_of!(GpuMaterial, material_alpha)));
    assert_eq!(MATERIAL_UV_OFFSET_WORD, word(offset_of!(GpuMaterial, uv_offset_u)));
    assert_eq!(MATERIAL_UV_OFFSET_WORD + 1, word(offset_of!(GpuMaterial, uv_offset_v)));
    assert_eq!(MATERIAL_UV_SCALE_WORD, word(offset_of!(GpuMaterial, uv_scale_u)));
    assert_eq!(MATERIAL_UV_SCALE_WORD + 1, word(offset_of!(GpuMaterial, uv_scale_v)));
}
