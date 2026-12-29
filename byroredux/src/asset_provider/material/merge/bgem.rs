//! BGEM (effect-material) merge arm.
//!
//! Translates a resolved FO4 BGEM sidecar into the canonical
/// `ImportedMaterial` payload. Same contract as [`bgsm::merge_bgsm_arm`]:
/// `Some(outcome)` finishes the merge, `None` continues to the shared tail.

use byroredux_core::ecs::components::material::EmissiveSource;
use byroredux_nif::import::{BsEffectShaderData, ImportedMaterial};

use super::{fill, MergeOutcome};
use crate::asset_provider::MaterialProvider;
use crate::asset_provider::material::{
    bgsm_blend_to_gamebryo, bgem_uses_glass_behavior, bgem_uses_thin_glass_behavior,
};

/// The BGEM (effect-material) arm of [`crate::asset_provider::material::merge::merge_external_material`].
///
/// Same contract as [`bgsm::merge_bgsm_arm`]: `Some(outcome)` finishes the merge,
/// `None` continues to the shared tail.
pub(super) fn merge_bgem_arm(
    material: &mut ImportedMaterial,
    provider: &mut MaterialProvider,
    pool: &mut byroredux_core::string::StringPool,
    path: &str,
    cdb_pbr_fallback: bool,
    touched: &mut bool,
    texture_exists: &dyn Fn(&str) -> bool,
) -> Option<MergeOutcome> {
    let Some(bgem) = provider.resolve_bgem(path) else {
        // #3230 — sibling of the BGSM arm's fallback above.
        if cdb_pbr_fallback {
            // #5284 — the shared tail (the trace the hand copy skipped).
            return Some(super::resolve_through_cdb(
                material, provider, pool, path, touched, texture_exists, None,
            ));
        }
        // #2601 — sibling of the BGSM arm's diagnostic above. Same
        // consequence: this mesh keeps the NIF-native keyword-
        // classified fallback instead of authoritative BGEM data.
        log::warn!(
            "material '{}': BGEM resolve failed — mesh keeps its NIF-native \
             keyword-classified material (legacy Lambert guess) instead of \
             the authoritative BGEM data",
            path
        );
        return Some(MergeOutcome::Unresolved);
    };
    // BGEM (effect material) has no smoothness/specular authoring —
    // metalness and roughness are left as NaN sentinels so resolve_pbr
    // runs the keyword classifier. glass_enabled surfaces get the glass
    // roughness override from classify_glass_into_material downstream.
    material.from_bgsm = true;
    // #4283 — same split as the BGSM arm above: both the FO4-format
    // convention and the external-material-resolved provenance hold.
    material.external_material_resolved = true;
    // #2366 — v20+ BGEMs can explicitly opt into the PBR specular
    // workflow. Preserve an existing true value and promote false only
    // when the parsed effect-material flag requests it.
    material.is_pbr |= bgem.effect_pbr_specular;
    *touched = true;

    fill(
        &mut material.textures.base_color,
        &bgem.base_texture,
        touched,
        pool,
        texture_exists,
    );
    fill(
        &mut material.textures.normal,
        &bgem.normal_texture,
        touched,
        pool,
        texture_exists,
    );
    fill(
        &mut material.textures.emissive,
        &bgem.glow_texture,
        touched,
        pool,
        texture_exists,
    );
    // #1453 — BGEM's grayscale_texture is the palette/gradient LUT for
    // effect materials (fire-gradient, electricity-gradient, magic VFX).
    // Forward it to the same common greyscale_lut role BGSM uses — both
    // resolve through MaterialTextureHandles and the
    // `EFFECT_PALETTE_COLOR` flag.
    //
    // #4425 — mirror of the BGSM arm's #3898 / #4286 handling. On an inline
    // FO4 `BSEffectShaderProperty` the NIF has already won the
    // `greyscale_lut` slot from its own greyscale texture, so the BGEM's
    // authored enable bits must still be ORed in rather than skipped; and in
    // both branches the bits are ORed, never assigned, so neither source can
    // silently disable a remap the other asked for. The texture precedence is
    // unchanged — first non-empty wins.
    if !bgem.grayscale_texture.is_empty() {
        if material.textures.greyscale_lut.is_none() {
            material.textures.greyscale_lut = Some(pool.intern(&bgem.grayscale_texture));
            *touched = true;
        }
        // #1580 / #2643 — BGEM's own alpha-variant bool and the shared
        // color bit are independent authoring (the format permits
        // setting both at once), so track them as two separate flags
        // and let `pack_imported_material_flags` OR both
        // EFFECT_PALETTE_COLOR / EFFECT_PALETTE_ALPHA in independently
        // — see `pack_imported_material_flags` in `material_flags.rs`.
        // Previously `bgsm_greyscale_lut_is_alpha` alone decided
        // COLOR-vs-ALPHA, which silently dropped the color variant
        // whenever a BGEM authored both bits.
        material.bgsm_greyscale_lut_is_alpha |= bgem.grayscale_to_palette_alpha;
        material.bgsm_greyscale_lut_color |= bgem.base.grayscale_to_palette_color;
        // #2108 (SF-D9-01) — either enable bit (the shared
        // `grayscale_to_palette_color`, or BGEM's alpha-variant
        // `grayscale_to_palette_alpha`) turns the remap on; which of
        // COLOR/ALPHA the packer sets is decided separately, above, by
        // `bgsm_greyscale_lut_color` / `bgsm_greyscale_lut_is_alpha`.
        // The texture slot being filled is not itself an enable signal.
        material.bgsm_greyscale_lut_enabled |=
            bgem.base.grayscale_to_palette_color || bgem.grayscale_to_palette_alpha;
    }
    // #2643 (SF-D9-2026-08-07-04) — gate the envmap texture fill on
    // the authored `env_mapping_enabled()` bit, the version-aware
    // accessor `bgem_uses_glass_behavior` above already consults
    // (`reflective_surface_maps`, #2358). Previously this filled
    // unconditionally from `envmap_texture`/`envmap_mask_texture`
    // regardless of whether the material actually enabled env
    // mapping, so the same authored bit was honoured for glass
    // classification and ignored for texture binding within one
    // file — a BGEM with a stale/unused envmap slot but the enable
    // bit off would still bind it.
    if bgem.env_mapping_enabled() {
        fill(
            &mut material.textures.environment,
            &bgem.envmap_texture,
            touched,
            pool,
            texture_exists,
        );
        fill(
            &mut material.textures.environment_mask,
            &bgem.envmap_mask_texture,
            touched,
            pool,
            texture_exists,
        );
    }
    // #1076 / FO4-D6-002 SIBLING — BGEM also exposes
    // `specular_texture` + `lighting_texture` (the two BGSM v>2
    // slots that exist on the BGEM side too; BGEM does NOT
    // author `flow_texture` or `wrinkles_texture` per
    // `crates/bgsm/src/bgem.rs`). Forward them here so the BGEM
    // path has the same coverage as the BGSM path.
    fill(
        &mut material.textures.specular,
        &bgem.specular_texture,
        touched,
        pool,
        texture_exists,
    );
    fill(
        &mut material.textures.lighting,
        &bgem.lighting_texture,
        touched,
        pool,
        texture_exists,
    );

    // BGEM has no inheritance so there's no child-first chain.
    // `base_color × base_color_scale` is the primary effect tint —
    // the same authoring the NIF-side walker reads from
    // `BSEffectShaderProperty.base_color` / `base_color_scale`. Set
    // EmissiveSource::Effect so the renderer knows this slot is an
    // effect-diffuse tint, not a genuine emissive scalar. #1358.
    // `emittance_color` (v≥11 additive glow) is deferred until a
    // second emissive slot exists on `ImportedMesh`.
    // #3371 (SKY-2026-08-27-D7-03) — the fourth writer of
    // `emissive_source`, and the one #2591 missed. Gate it on the
    // same `emissive_contribution_is_authored` predicate as the three
    // NIF-side sites: a BGEM with `base_color == [0,0,0]` or
    // `base_color_scale == 0.0` authored no contribution, and tagging
    // it `Effect` regardless degenerates the discriminator to "has an
    // effect shader" — exactly what #2591 fixed elsewhere.
    material.emissive_color = bgem.base_color;
    material.emissive_mult = bgem.base_color_scale;
    if byroredux_core::ecs::components::material::emissive_contribution_is_authored(
        material.emissive_color,
        material.emissive_mult,
    ) {
        material.emissive_source = EmissiveSource::Effect;
    }
    material.mat_alpha = bgem.base.alpha;
    material.uv_offset = [bgem.base.u_offset, bgem.base.v_offset];
    material.uv_scale = [bgem.base.u_scale, bgem.base.v_scale];
    // #3507 — same `tile_u`/`tile_v` → `texture_clamp_mode` mapping as
    // the BGSM chain above; BGEM shares `BaseMaterial` and has no
    // inheritance, so this is an unconditional write like its
    // `uv_offset`/`uv_scale` neighbours.
    material.texture_clamp_mode = ((bgem.base.tile_u as u8) << 1) | (bgem.base.tile_v as u8);
    if bgem.base.two_sided {
        material.two_sided = true;
    }
    if bgem.base.decal {
        material.is_decal = true;
    }
    if bgem.base.alpha_test {
        material.alpha_test = true;
        material.alpha_threshold = f32::from(bgem.base.alpha_test_ref) / 255.0;
    }
    // BGEM blend factors are Gamebryo-native. `bgsm_blend_to_gamebryo` only narrows them (#1823).
    // BGEM has no inheritance so no child-first guard needed.
    if bgem.base.alpha_blend_mode.function > 0 {
        material.has_alpha = true;
        material.src_blend_mode = bgsm_blend_to_gamebryo(bgem.base.alpha_blend_mode.src_blend);
        material.dst_blend_mode = bgsm_blend_to_gamebryo(bgem.base.alpha_blend_mode.dst_blend);
    }
    // #1280 sub-step 3b — forward BGEM glass semantics so the
    // spawn-time classifier in `helpers::classify_glass_into_material_with_provenance`
    // can fire the glass path even when neither the texture path nor
    // the mesh name carries a glass keyword. v21+ files expose the
    // direct `glass_enabled` field; older FO4 files use the equivalent
    // blend/depth/falloff/environment-map feature bundle recognized by
    // `bgem_uses_glass_behavior` (Port-A-Diner's v2 dome).
    if bgem_uses_glass_behavior(&bgem) {
        material.bgem_glass = true;
        // `non_occluder` is the authored behavioral distinction between
        // a thin transmissive shell (display dome/window sheet) and a
        // closed glass volume. Preserve it independently of BGEM so the
        // shared glass shader can choose a surface-consistent base path;
        // texture maps remain ordinary overlays either way.
        material.thin_glass = bgem_uses_thin_glass_behavior(&bgem);
        // BGEM v21+/v22 glass-overlay suite. These are semantic glass
        // inputs, not generic detail/specular maps: preserve dedicated
        // roles so a material that authors both cannot overwrite one.
        material.glass_fresnel_color = bgem.glass_fresnel_color;
        material.glass_refraction_scale = bgem.glass_refraction_scale_base;
        material.glass_blur_scale = bgem.glass_blur_scale_base;
        material.glass_blur_scale_factor = bgem.glass_blur_scale_factor;
        fill(
            &mut material.textures.glass_roughness_scratch,
            &bgem.glass_roughness_scratch,
            touched,
            pool,
            texture_exists,
        );
        fill(
            &mut material.textures.glass_dirt_overlay,
            &bgem.glass_dirt_overlay,
            touched,
            pool,
            texture_exists,
        );
        //
        // #2608 correction: `environment_mapping_mask_scale` was listed
        // above as sink-less, and no longer is —
        // `ImportedMaterial.env_map_scale` is now wired on the BGSM arm
        // (`forward_bgsm_env_map_scale`), and `env_mapping_enabled()` is
        // the exact authored gate on this side. It is left unforwarded
        // DELIBERATELY rather than overlooked: BGEM leaves the PBR
        // overrides `None`, so `Material::resolve_pbr` runs its keyword
        // classifier, whose `env_map_scale > 0.3` arm would then start
        // moving roughness on every env-mapped FO4 effect material. That
        // is a shading change to evaluate on its own evidence, not a
        // drop to fix in passing.
    }
    // Soft-particle depth fade + view-angle falloff cone. The NIF
    // `BSEffectShaderProperty` path fills `material.effect_shader` from the
    // block; the BGEM path is the FO4+ equivalent and must mirror it so
    // `material_translate` can build `Material.{effect_falloff,
    // effect_shader_flags}` (soft_falloff_depth + MAT_FLAG_EFFECT_SOFT)
    // the same way. Without this every FO4 BGEM mist/steam/beam volume
    // (`soft = true` in the authored file) rendered with no depth feather
    // and stacked to an opaque white-out (HalluciGen labs). `lighting_influence`
    // is authored 0..1 in BGEM but carried 0..255 on the shared payload.
    //
    // #4425 — update the NIF's payload in place rather than replacing it.
    // A wholesale `..Default::default()` rebuild erased every field the BGEM
    // does not re-author, most visibly the NIF's SLSF1 palette bits
    // (`effect_palette_color` / `_alpha`) — which live only here for effect
    // shaders — so 362 vanilla FO4 effect shapes with a bound LUT lost their
    // remap. The identity payload is the base only when the NIF had none.
    let effect = material
        .effect_shader
        .get_or_insert_with(BsEffectShaderData::default);
    effect.falloff_start_angle = bgem.falloff_start_angle;
    effect.falloff_stop_angle = bgem.falloff_stop_angle;
    effect.falloff_start_opacity = bgem.falloff_start_opacity;
    effect.falloff_stop_opacity = bgem.falloff_stop_opacity;
    effect.soft_falloff_depth = bgem.soft_depth;
    effect.effect_soft = bgem.soft_enabled;
    effect.effect_lit = bgem.effect_lighting_enabled;
    effect.lighting_influence = (bgem.lighting_influence.clamp(0.0, 1.0) * 255.0).round() as u8;
    *touched = true;

    None
}
