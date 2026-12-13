//! Core material translation — the single base-material boundary that lowers an
//! [`ImportedMaterial`] to the canonical [`Material`] ECS component.

use crate::material_translate::{
    constants::{material_optical_scalar},
    provenance::MaterialTranslateProvenance,
    ResolvedPaths,
};
use crate::helpers;
use byroredux_core::ecs::components::material::{EffectFalloff, Material};
use byroredux_nif::import::PbrSource;
use byroredux_nif::import::ImportedMaterial;

/// Translate a source-normalized [`ImportedMaterial`] + caller-resolved
/// paths into the
/// canonical [`Material`] component.
///
/// Resolution performed here (the "single source of truth"):
///   - all material scalars / colors / flags copied across;
///   - `effect_shader_flags` packed as the union of the BSEffectShader
///     SLSF bits ([`crate::material_flags::pack_effect_shader_flags`]), the
///     BGSM v>2 PBR/translucency/model-space-normals bits
///     ([`crate::material_flags::pack_imported_material_flags`]), any
///     `extra_material_flags` the caller supplies (the cell loader's
///     daylight-backdrop shell bit; `0` for loose-NIF loads),
///     and the `_msn`-name classifier (#4548): a normal slot whose
///     resolved path ends `_msn.dds` sets `MODEL_SPACE_NORMALS` here at
///     the boundary — Bethesda's FaceGen pipeline swaps the generated
///     head's normal texture to the per-NPC `_msn` without touching the
///     shared skin material's authored bool, so the texture *name* is
///     authoritative where the BGSM bit is stale;
///   - PBR scalars resolved: for NIF-imported content the keyword
///     classifier already ran at import time (`classify_legacy_pbr` in the
///     NIF mesh extractors) and populated `source.metalness_override/
///     roughness_override` as `Some(…)`, so [`Material::resolve_pbr`] here
///     only clamps. BGSM content also arrives pre-classified as `Some`.
///     **BGEM and the Starfield material-reference stubs do not**: BGEM
///     leaves the overrides unset (`merge_bgem_arm`'s NaN sentinels), and
///     a Starfield stub does too **only when its `.mat` misses the CDB**
///     (or no CDB is loaded) — #5197 stamps a CDB hit's unset overrides
///     with `PbrMaterial::NO_SIGNAL_NEUTRAL` in `apply_cdb_material`
///     (#2707's stub case), so the classifier arm is a live path for BGEM
///     and CDB misses but never for a CDB hit — exactly the correction
///     #4284 applied to `resolve_pbr`'s own doc.
///     Either way every material exits with explicit `(metalness,
///     roughness)` scalars; no render-time fallback.
///     `feedback_format_translation.md` Stage 1.
///     (Structure: classify-at-import + clamp-at-translate. See #1346.)
///   - glass classified once, alpha-aware
///     ([`crate::helpers::classify_glass_into_material_with_provenance`]), after the PBR
///     resolve so the forced glass roughness wins.
///
/// Lower an [`ImportedMaterial`] to the canonical [`Material`] (see
/// [`translate_material_with_provenance`]). Spawn sites that also run the
/// post-attachment resolvers should call the provenance variant instead, so
/// deliberate classifier states can exempt themselves from those passes.
pub(crate) fn translate_material(
    source: &ImportedMaterial,
    mesh_name: Option<&str>,
    paths: ResolvedPaths,
    extra_material_flags: u32,
) -> Material {
    translate_material_with_provenance(source, mesh_name, paths, extra_material_flags).0
}

/// [`translate_material`] plus the decisions that only become load-bearing
/// after the material is attached (see [`MaterialTranslateProvenance`]).
pub(crate) fn translate_material_with_provenance(
    source: &ImportedMaterial,
    mesh_name: Option<&str>,
    paths: ResolvedPaths,
    extra_material_flags: u32,
) -> (Material, MaterialTranslateProvenance) {
    let ResolvedPaths {
        textures,
        material_path,
        source_base_color,
        texture_set_flags,
    } = paths;
    let texture_path = textures.base_color.clone();
    // #4229 / FNV-D2-02 — an overlay-resolved base-color path that
    // actually differs from the un-overlaid path the PBR classifier ran
    // against at NIF-import time. Only meaningful for the keyword-classified
    // legacy path (`!bgsm_pbr_scalars_authored`) — BGSM-authored scalars are
    // an explicit external-file signal, not a keyword classification, and
    // are never re-derived here. The provenance flag distinguishes the NIF
    // keyword classifier from other producers that set deliberate overrides.
    // SMM-PBR-005 — nor is a database Map or Constant the classifier's.
    let database_authored =
        |decided: Option<PbrSource>| decided.is_some_and(PbrSource::is_database_authored);
    let overlay_changed_base_color =
        source_base_color.is_some() && source_base_color != texture_path;
    let recomputed_pbr = if overlay_changed_base_color
        && !source.bgsm_pbr_scalars_authored
        && source.pbr_classified_at_import
    {
        Some(
            byroredux_core::ecs::components::material::classify_pbr_keyword(
                byroredux_core::ecs::components::material::PbrClassifierInputs {
                    texture_path: texture_path.as_deref(),
                    glossiness: source.glossiness,
                    env_map_scale: source.env_map_scale,
                    has_normal_map: textures.normal.is_some(),
                    specular_color: source.specular_color,
                    specular_authored: source.specular_authored,
                    has_gloss_map: textures.smooth_spec.is_some(),
                    // Match the import-time gate and the shader's per-texel weighting (#6816).
                    has_env_mask: source.material_kind == 0 && textures.environment_mask.is_some(),
                },
            ),
        )
    } else {
        None
    };
    // #4548 — Bethesda's FaceGen pipeline swaps a generated head's normal
    // slot to the per-NPC `<formid>_msn.dds` WITHOUT propagating the
    // material's model-space-normals bool (verified: FO4 facegeom NIFs
    // bind `FaceCustomization/.../<id>_msn.dds` in the normal slot while
    // `basehumanskinhead.bgsm` authors the bool false). The `_msn`
    // suffix IS the convention — Skyrim's `_msn` maps carry both — so a
    // normal slot named `_msn` declares a model-space map at this
    // canonical boundary, exactly where every spawn path resolves its
    // effective textures.
    let normal_names_a_model_space_map = textures
        .normal
        .as_deref()
        .is_some_and(|path| path.to_ascii_lowercase().ends_with("_msn.dds"));
    let msn_name_flag = if normal_names_a_model_space_map {
        byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS
    } else {
        0
    };
    let mut material = Material {
        water_shader_flags: source.water_shader_flags,
        is_water_shader: source.is_water_shader,
        emissive_color: source.emissive_color,
        emissive_mult: source.emissive_mult,
        emissive_source: source.emissive_source,
        specular_color: source.specular_color,
        // #2573 — forwarded so `resolve_pbr`'s classifier backstop below
        // can distinguish a genuinely authored specular color from the
        // unauthored `[1.0; 3]` struct default instead of assuming "never
        // authored".
        specular_authored: source.specular_authored,
        specular_strength: source.specular_strength,
        diffuse_color: source.diffuse_color,
        ambient_color: source.ambient_color,
        glossiness: source.glossiness,
        uv_offset: source.uv_offset,
        uv_scale: source.uv_scale,
        alpha: source.mat_alpha,
        env_map_scale: source.env_map_scale,
        normal_map: textures.normal,
        texture_path: texture_path.clone(),
        material_path,
        glow_map: textures.emissive,
        detail_map: textures.detail,
        // #4422 — producer-declared detail-combine neutral, forwarded
        // verbatim; the shader divides by it.
        detail_neutral: source.detail_neutral,
        gloss_map: textures.smooth_spec,
        dark_map: textures.dark,
        vertex_color_mode: source.vertex_color_mode,
        alpha_test: source.alpha_test,
        alpha_threshold: source.alpha_threshold,
        alpha_test_func: source.alpha_test_func,
        material_kind: source.material_kind,
        // #4256 — the authored discriminator, forwarded before the glass
        // classifier below may reassign `material_kind`.
        source_shader_type: source.shader_type,
        // HAIR-CLS-001 — decided here once, from the authored signals and the
        // effective base-colour path.
        hair: source.hair_class(texture_path.as_deref()),
        wireframe: source.wireframe,
        flat_shading: source.flat_shading,
        z_test: source.z_test,
        z_write: source.z_write,
        z_function: source.z_function,
        // #4282 — FO4+/FO76+ wetness/luminance envelopes cross here,
        // capture-only (no GpuMaterial consumer yet).
        wetness: source.wetness,
        luminance: source.luminance,
        shader_type_fields: if source.shader_type_fields.is_empty() {
            None
        } else {
            Some(Box::new(source.shader_type_fields.clone()))
        },
        // #620 / #451 — BSEffectShaderProperty falloff cone (Skyrim+) OR
        // BSShaderNoLightingProperty falloff cone (FO3/FNV sibling).
        // BSShaderNoLighting fills `soft_falloff_depth = 0.0` (no
        // soft-depth field on that block).
        effect_falloff: source
            .effect_shader
            .as_ref()
            .map(|es| EffectFalloff {
                start_angle: es.falloff_start_angle,
                stop_angle: es.falloff_stop_angle,
                start_opacity: es.falloff_start_opacity,
                stop_opacity: es.falloff_stop_opacity,
                soft_falloff_depth: es.soft_falloff_depth,
            })
            .or_else(|| {
                source.no_lighting_falloff.as_ref().map(|nl| EffectFalloff {
                    start_angle: nl.start_angle,
                    stop_angle: nl.stop_angle,
                    start_opacity: nl.start_opacity,
                    stop_opacity: nl.stop_opacity,
                    soft_falloff_depth: 0.0,
                })
            }),
        // #890 Stage 2 / #1077 Phase 2a — union of the BSEffect SLSF
        // bits, the BGSM v>2 bits, the caller's extra bits (REFR
        // overlay model-space-normals on the cell path), and the
        // `_msn`-name classifier (#4548). All four contributors target
        // the same `material_flag::*` layout so a single OR yields the
        // word `GpuMaterial.material_flags` consumes.
        effect_shader_flags: crate::material_flags::pack_effect_shader_flags(
            source.effect_shader.as_ref(),
        ) | crate::material_flags::pack_imported_material_flags(source)
            | extra_material_flags
            | msn_name_flag
            | if texture_set_flags & 0x1 != 0 {
                byroredux_renderer::vulkan::material::material_flag::TEXSET_NO_SPECULAR
            } else {
                0
            },
        // #1147 Phase 2b — BGSM v>=8 translucency suite; only meaningful
        // when `pack_imported_material_flags` set MAT_FLAG_BGSM_TRANSLUCENCY.
        translucency_subsurface_color: source.translucency_subsurface_color,
        translucency_transmissive_scale: source.translucency_transmissive_scale,
        translucency_turbulence: source.translucency_turbulence,
        // #2284 (MAT-D1-NEW-04) — Skyrim+/FO4 BSLightingShaderProperty
        // shading scalars. Captured, not yet shaded (no GpuMaterial /
        // triangle.frag consumer) — see the field docs on `Material`.
        lighting_effect_1: source.lighting_effect_1,
        lighting_effect_2: source.lighting_effect_2,
        subsurface_rolloff: source.subsurface_rolloff,
        rimlight_power: source.rimlight_power,
        backlight_power: source.backlight_power,
        fresnel_power: source.fresnel_power,
        // #890 Stage 2c — BSEffectShaderProperty greyscale LUT path;
        // resolved to a bindless handle at draw-build time.
        greyscale_texture: textures.greyscale_lut,
        // #2443 (MAT-D3-01) — the LUT's strength modulator. Captured by both
        // producers (inline BSVER>=130 shader block, BGSM/BGEM merge) but
        // dropped here until now, because no canonical field existed to copy
        // into — the palette *LUT* crossed the boundary while its *scale* did
        // not. Captured, not yet shaded (see the field doc on `Material`).
        grayscale_to_palette_scale: source.grayscale_to_palette_scale,
        // Canonical PBR — seed authored BGSM/BGEM scalars
        // (`merge_external_material`) or a NaN sentinel for legacy
        // inline-shader content; `resolve_pbr` below fills any sentinel
        // from the keyword classifier and clamps to the renderer ranges.
        //
        // #4229 / FNV-D2-02 — `recomputed_pbr` overrides the stale
        // NIF-import-time classification when a REFR texture-slot overlay
        // actually swapped the base-color texture (see above); `None` in
        // every other case, so behavior is byte-identical to before this
        // fix whenever no overlay divergence exists.
        metalness: recomputed_pbr
            .as_ref()
            .filter(|_| !database_authored(source.metalness_source))
            .map(|p| p.metalness)
            .or(source.metalness_override)
            .unwrap_or(f32::NAN),
        roughness: recomputed_pbr
            .as_ref()
            .filter(|_| !database_authored(source.roughness_source))
            .map(|p| p.roughness)
            .or(source.roughness_override)
            .unwrap_or(f32::NAN),
        // Generic dielectric for ordinary materials; fire-refraction uses
        // this discriminated scalar as its authored distortion strength.
        // Glass promotion below replaces the ordinary value with the shared
        // glass IOR while preserving source texture overlays.
        ior: material_optical_scalar(source.material_kind, source.refraction_strength),
        glass_fresnel_color: source.glass_fresnel_color,
        glass_refraction_scale: source.glass_refraction_scale,
        glass_blur_scale: source.glass_blur_scale,
        glass_blur_scale_factor: source.glass_blur_scale_factor,
        // #2514 — Disney-BSDF-only parameters with no source-format
        // equivalent (no BGSM/BGEM/inline-NIF field maps to them); zero
        // matches `Material::default()`'s Burley/isotropic-only fallback.
        // Reachable only via `mat.set` (Cornell harness).
        subsurface: 0.0,
        sheen: 0.0,
        sheen_tint: 0.0,
        // #3613 — `anisotropic` is the one exception to the line above, and
        // the distinction matters to anyone deciding whether to wire it. The
        // source formats DO carry an anisotropy ENABLE bit:
        // `BgsmFile::aniso_lighting` is parsed (`crates/bgsm/src/bgsm.rs`),
        // and both `skyrim_slsf2::ANISOTROPIC_LIGHTING` and
        // `fo4_slsf2::ANISOTROPIC_LIGHTING` are defined
        // (`crates/nif/src/shader_flags.rs`). What no format supplies is the
        // STRENGTH scalar this field wants, so zero here is the no-guessing
        // policy, not an absence of source data. `aniso_lighting` is already
        // listed in `asset_provider/material/merge.rs`'s inventory of BGSM fields
        // that decode but have no `ImportedMaterial` sink.
        //
        // Consequence for audits: the Disney anisotropic lobe
        // (`distributionGGXAniso` / `deriveAxAy` in `include/pbr.glsl`, the
        // `mat.anisotropic > 0.0` branch in `include/lighting.glsl`) and its
        // #1250 / #1254 regression guards are green but cover no shipping
        // content — they execute only in the Cornell harness.
        //
        // If the lobe is ever driven from content, the enable bit MUST be read
        // through the `TextureSlotLayout` gate `dedicated_shader.rs` already
        // uses for the sibling SLSF2 bits: bit 21 (`0x0020_0000`) is
        // `Alpha_Decal` on FO3/FNV, an equality `shader_flags.rs` asserts
        // deliberately, so an ungated read would turn every FNV decal into an
        // anisotropic surface.
        anisotropic: 0.0,
        // #2571 (OBL-D5-01) — see `translate_texture_clamp_mode` and the
        // field docs on `Material`.
        texture_clamp_mode: crate::material_translate::clamp_mode::translate_texture_clamp_mode(source),
        parallax_height_in_alpha: source.parallax_height_in_alpha,
        src_blend_mode: source.src_blend_mode,
        dst_blend_mode: source.dst_blend_mode,
        // #3073 (NIFAL-D1) — resolved once here instead of at each spawn
        // site (`scene/nif_loader.rs`, `cell_loader/spawn/mesh_instance.rs`
        // used to each carry their own `.unwrap_or(0.04)` /
        // `.unwrap_or(4.0)` reading straight off `ImportedMaterial`).
        parallax_height_scale: source
            .parallax_height_scale
            .unwrap_or(byroredux_core::ecs::components::material::DEFAULT_PARALLAX_HEIGHT_SCALE),
        parallax_max_passes: source
            .parallax_max_passes
            .unwrap_or(byroredux_core::ecs::components::material::DEFAULT_PARALLAX_MAX_PASSES),
    };
    material.resolve_pbr();
    // SMM-PBR-005 — kept across the glass classifier, which forces its own
    // scalars from names and flags.
    let (resolved_roughness, resolved_metalness) = (material.roughness, material.metalness);
    let mirror_pane_forced = helpers::classify_glass_into_material_with_provenance(
        &mut material,
        mesh_name,
        texture_path.as_deref(),
        // `has_alpha` tracks blended transparency, while broken panes and
        // mirrors commonly express their transparent coverage exclusively
        // through NiAlphaProperty's alpha-test bit.  Both are valid glass
        // coverage; alpha-test must not make an otherwise explicit glass
        // texture look like an opaque wall.
        source.has_alpha || source.alpha_test,
        // #7810 — the mesh-name keyword counts only with blend.
        source.has_alpha,
        source.is_decal,
        source.bgem_glass,
        // #2710 / #4283 — external-material provenance, whatever the
        // format: the `.bgsm`/`.bgem` merge arms and Starfield's CDB
        // fallback all set `external_material_resolved`. Gates the
        // glass-keyword promotion of an effect-shader carrier to
        // external-material content (FO4+ `.bgem` beside the mesh,
        // Starfield's CDB record); Skyrim's inline effect shaders never
        // set it, so their keyword-sharing haze layers stay effects.
        source.external_material_resolved,
        // #4855 — only BGSM provenance authorizes replacing a non-default
        // lit dispatch; a Starfield CDB material only supplies scalars.
        source.from_bgsm,
        // #4237 / FO3-D1-2026-09-11-02 — authored FO3/FNV window/eye
        // environment-mapping bit: a positive glass signal independent of
        // the keyword/mesh-name match, for windows whose filename doesn't
        // happen to contain a glass keyword.
        //
        // #4391 — only with BLENDED coverage. Vanilla authors these bits on
        // alpha-TESTED cutout atlases far more than on panes: the bit alone
        // promoted 458 FNV / 182 FO3 non-keyword meshes, of which 448 / 178
        // were alpha-test-only (Big MT `mz03.dds` room shells, `rowhousetrim01`
        // railings, office/storefront facade atlases). The blend-covered
        // remainder (10 / 4) is transparent content — lighthouse bulbs,
        // recharger bulbs/tubes, bottles, camera lenses. Alpha-test stays
        // valid coverage for the keyword/BGEM arms above, not this one.
        source.window_env_mapping && source.has_alpha,
    );
    if database_authored(source.roughness_source) {
        material.roughness = resolved_roughness;
    }
    if database_authored(source.metalness_source) {
        material.metalness = resolved_metalness;
    }
    (
        material,
        MaterialTranslateProvenance { mirror_pane_forced },
    )
}