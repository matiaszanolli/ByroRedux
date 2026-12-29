//! Starfield Component Database merge arm.
//!
//! Translates a resolved CDB material into the canonical `ImportedMaterial`
//! payload. Pure role translation at the NIFAL boundary: no game branch,
//! no render-time fallback.

use byroredux_nif::import::{ImportedMaterial, ImportedTextureSource, PbrSource};
use byroredux_sfmaterial::{CdbMaterial, SLOT_AMBIENT_OCCLUSION};

use super::{fill, fill_database_map, record_external_texture_sources, MergeOutcome};
use crate::asset_provider::material::loose_mat::{self as loose_mat_mod, LooseMatStage};
use crate::asset_provider::material::opacity;
use crate::asset_provider::material::pbr;

/// #3398 Phase 2 — translate one resolved CDB material into the
/// canonical `ImportedMaterial` payload. Pure role translation at the
/// NIFAL boundary: no game branch, no render-time fallback.
///
/// **Texture slots** (measured census, 2026-09-30): 0=color and 1=normal
/// land in their canonical `MaterialTextureSet` roles through
/// the same NIF-first [`fill`] precedence the BGSM/BGEM arms use (slot 7,
/// emissive, is parked with the emissive colour, MRS-TEX-002), slot 2
/// (opacity) through [`opacity::apply_cdb_opacity`]'s one-layer rule,
/// slots 3/4 (roughness, metalness) through
/// [`pbr::apply_cdb_pbr`]'s, and slot 5 (occlusion) through
/// [`opacity::single_channel_source`] over `one_layer`.
/// Slots 6/8 (height, transmissive) are deliberately NOT forwarded: `MaterialTextureSet` has no such
/// fields (beyond the roles below), and those Starfield kinds stay in
/// nifal.md's parked table under the #4429 XOR guard until the struct +
/// GPU slots grow them. #5381: slot 6 (`_height`) is a layer
/// height-*blend* input in the vanilla CDB (consumed by
/// `AlphaBlenderSettings` / `TerrainSettingsComponent`); the only POM
/// fields in the 97-class schema live on `ProjectedDecalSettings`.
/// Forwarding it into the canonical `height` role armed
/// `parallaxMapIndex` and ray-marched every Starfield surface at the
/// engine-default scale — an unauthored effect from a wrong role, the
/// exact near-miss class nifal.md forbids.
///
/// **Scalars**: `MaterialParamFloat` values stay untranslated — which
/// param index means what is not verified. Roughness and metalness come from
/// slots and replacements instead. Alpha/glass/translucency settings carry
/// field names, not positions, so they DO land.
pub(super) fn apply_cdb_material(
    material: &mut ImportedMaterial,
    cdb_mat: &CdbMaterial,
    pool: &mut byroredux_core::string::StringPool,
    touched: &mut bool,
    texture_exists: &dyn Fn(&str) -> bool,
) {
    // #1352-equivalent for the CDB: an authored Starfield material is a
    // resolved external PBR description — Disney lobe + the
    // format-agnostic glass provenance (#4283). `from_bgsm` stays clear
    // (FO4 spec-glossiness convention only).
    material.is_pbr = true;
    material.external_material_resolved = true;

    // Roughness and metalness, scalars and Maps (SMM-SRC / SMM-PBR, #7422).
    // Every database hit leaves with both scalars set (#5197).
    let pbr_maps = pbr::apply_cdb_pbr(material, cdb_mat, touched);
    fill_database_map(
        pbr_maps.roughness,
        &mut material.textures.roughness,
        &mut material.texture_sources.roughness,
        touched,
        pool,
        texture_exists,
    );
    fill_database_map(
        pbr_maps.metalness,
        &mut material.textures.metalness,
        &mut material.texture_sources.metalness,
        touched,
        pool,
        texture_exists,
    );
    // A role something else had already filled keeps it (SMM-SRC-006).
    if material.roughness_source == Some(PbrSource::Map)
        && material.texture_sources.roughness != ImportedTextureSource::Mat
    {
        material.roughness_source = Some(PbrSource::Override);
    }
    if material.metalness_source == Some(PbrSource::Map)
        && material.texture_sources.metalness != ImportedTextureSource::Mat
    {
        material.metalness_source = Some(PbrSource::Override);
    }

    for (slot, path) in &cdb_mat.textures {
        match *slot {
            byroredux_sfmaterial::SLOT_COLOR => fill(
                &mut material.textures.base_color,
                path,
                touched,
                pool,
                texture_exists,
            ),
            byroredux_sfmaterial::SLOT_NORMAL => fill(
                &mut material.textures.normal,
                path,
                touched,
                pool,
                texture_exists,
            ),
            // Slot 7 (emissive) is parked with the emissive colour, below:
            // the shader multiplies the map by an emissive colour and
            // multiplier that stay zero until the luminance mapping lands, so
            // binding it would upload a texture nothing samples (MRS-TEX-001,
            // -002). Un-parking the colour binds the map in the same change.
            //
            // Roughness, metalness, occlusion and opacity are not taken from
            // this merged walk: each comes from one layer (SMM-SRC-010,
            // SMM-OPA-005). Parked slots (height/transmissive):
            // present in the CDB, no canonical destination yet. #5381 moved
            // height here: a Starfield `_height` map blends alpha layers —
            // it is not a parallax input, and the canonical `height` role
            // arms the POM ray-march in `triangle.frag`. See the nifal.md
            // parked table + the #4429 XOR guard.
            _ => {}
        }
    }

    // Starfield's flat-colour materials: an enabled TextureReplacement
    // authors a solid colour INSTEAD of the texture in the slot it
    // replaces (#5190 — keyed by the texture-set's `Components.Index`,
    // the same slot space `MRTextureFile` uses; 36,866 corpus instances,
    // the alpha channel carried but not consumed yet). Translate ONLY the
    // SLOT_COLOR replacement, and only when no colour texture landed in
    // that slot — the shader multiplies the albedo by `diffuse_color`, so
    // applying it beside a bound colour texture is a tint, not a
    // replacement. Non-colour-slot replacements (normal/roughness/AO/…)
    // have no flat-colour consumer role and stay parked with the parked
    // texture kinds (#4429 table) — pre-fix the first walked replacement
    // tinted the albedo whatever slot it sat on (a flat-normal became a
    // blue tint).
    if material.textures.base_color.is_none()
        && let Some((_, [r, g, b, _a])) = cdb_mat
            .flat_color_slots
            .iter()
            .find(|(slot, _)| *slot == byroredux_sfmaterial::SLOT_COLOR)
        {
            material.diffuse_color = [*r, *g, *b];
            *touched = true;
        }

    // Opacity and its cutout (SMM-SRC / SMM-OPA, #7421).
    let opacity_map = opacity::apply_cdb_opacity(material, cdb_mat, touched);
    fill_database_map(
        opacity_map,
        &mut material.textures.opacity,
        &mut material.texture_sources.opacity,
        touched,
        pool,
        texture_exists,
    );
    // Material occlusion (SMM-SRC / SMM-AO, #7423): a Map or a Constant from
    // the one layer that supplies it, else Absent. Nothing else on the
    // material changes with it (SMM-AO-002).
    fill_database_map(
        opacity::single_channel_source(&cdb_mat.one_layer, SLOT_AMBIENT_OCCLUSION),
        &mut material.textures.occlusion,
        &mut material.texture_sources.occlusion,
        touched,
        pool,
        texture_exists,
    );
    // #5196 — `IsGlass` is the authoritative authored glass signal, the
    // same semantics the FO4 BGEM `glass_enabled` flag carries. Route it
    // to the spawn-time classifier's positive input (`bgem_glass`) so an
    // authored-glass CDB material becomes `MATERIAL_KIND_GLASS` even when
    // neither the texture path nor the node name carries a glass keyword.
    // `thin_glass` is NOT implied: that flag is the authored thin-shell /
    // non-occluder distinction (the BGEM v21+ behavior bundle), the CDB
    // carries no such component, and forcing it here rendered closed glass
    // volumes as thin sheets.
    if cdb_mat.is_glass == Some(true) {
        material.bgem_glass = true;
        *touched = true;
    }
    // #5277 — authored CDB blend state, the Starfield twin of the BGSM
    // arm's `alpha_blend_mode` forwarding below. Starfield moved blend
    // state out of NiAlphaProperty into the CDB (884 NiAlphaProperty
    // blocks against 190,549 BSGeometry — `has_alpha` reaches the
    // classifier false for effectively every shape), and without this
    // forward the `bgem_glass` input set just above is dead: the
    // classifier's no-transparent-coverage early return fires first, and
    // authored glass renders as an opaque kind-0 dielectric — the exact
    // symptom #5196 was filed for, surviving its own fix (3,449
    // glass-named shapes, 23 `has_alpha`). `EffectSettingsComponent.
    // BlendingMode` is the only live CDB blend signal (the Alpha side's
    // Blender edge has zero top-level instances, schema probe 2026-10-09).
    // Explicit arms, no guessing: "AlphaBlend" is standard
    // SRC_ALPHA / ONE_MINUS_SRC_ALPHA, already `src_blend_mode` /
    // `dst_blend_mode`'s (6, 7) defaults, so only `has_alpha` needs
    // setting; any other authored string stays untouched until its
    // mapping is sourced.
    //
    // #5509 — `Additive` and `Multiply` are sourced from the same studio's FO4
    // BGSM preset table (`BaseMaterialFile.cs` `ConvertAlphaBlendMode`:
    // Additive = (SRC_ALPHA, ONE) = Gamebryo (6, 0), Multiplicative =
    // (DEST_COLOR, ZERO) = (4, 1)), the same native factors the BGSM arm below
    // forwards. They cover 182 and 1 vanilla shapes; without them an additive
    // glow card (ship projectile, pedestal glow) takes the opaque, lit,
    // depth-writing path. The soft variants (`SourceSoftAdditive` 277 shapes,
    // `DestinationInvertedSoftAdditive` 29, `DestinationSoftAdditive` 1) and
    // `TakeSmaller` (1) have no local source and stay parked
    // (nifal.md, "Starfield additive-family blend modes").
    match cdb_mat.blending_mode.as_deref() {
        Some("AlphaBlend") => {
            material.has_alpha = true;
            *touched = true;
        }
        Some("Additive") => {
            material.has_alpha = true;
            material.src_blend_mode = 6; // SRC_ALPHA
            material.dst_blend_mode = 0; // ONE
            *touched = true;
        }
        Some("Multiply") => {
            material.has_alpha = true;
            material.src_blend_mode = 4; // DEST_COLOR
            material.dst_blend_mode = 1; // ZERO
            *touched = true;
        }
        _ => {}
    }
    // #5283 / #5503 — `EmissiveSettingsComponent` is PARKED: the capture
    // stays in `byroredux_sfmaterial` (Enabled / EmissiveTint /
    // LuminousEmittance), but nothing is forwarded onto the canonical
    // `Material`. #5283 forwarded `LuminousEmittance` raw into
    // `emissive_mult` under the `Lighting` tag; that value is a PHYSICAL
    // luminance (authored 50-5,199 where enabled, 100-500 on the 215
    // `ColorEmissive`-inheriting referenced roots) against the 0.05-10
    // modes the other games' emissive scales census to (nifal.md §4), so
    // 100x-10,000x the rest of the pipeline, every bright texel saturating
    // the shader's 64 ceiling — and the same `Lighting` tag would have mixed
    // Skyrim/FO4 multipliers with Starfield nits under any per-source
    // policy. The earlier comment that the HDR pipeline "consumes linear
    // luminance natively" was unsourced (the rest of the scene is
    // monitor-space radiance) and is withdrawn. Un-parking needs a measured
    // physical-luminance -> canonical mapping (or a Starfield-specific
    // `EmissiveSource`) per nifal.md §4's Starfield row, plus the dropped
    // `AdaptiveEmittance` / `ExposureOffset` and the dominant
    // `BSMaterial::LayeredEmissivityComponent` capture. Until then a
    // Starfield emissive map is not bound at all (MRS-TEX-002, Q6): it was
    // zero-weighted, an upload no shader read. Un-parking binds it with the
    // colour — the slot-7 arm above is the other half.
    let _ = (
        cdb_mat.emissive_enabled,
        cdb_mat.emissive_tint,
        cdb_mat.luminous_emittance,
    );
    // #5196 — `UseSSS` stays untranslated until a subsurface-colour source
    // exists. `translucency_subsurface_color` defaults to [0,0,0]; the
    // lighting lobe multiplies by it and evaluates to exactly 0, while the
    // shader's `sssGate` (which ignores the colour) would still pass every
    // back-facing light and buy visibility rays for a zero term. Setting
    // `has_translucency` here was pure cost. Parked with the slot table
    // (#3398): when the colour source lands, this arm sets the gate, the
    // colour and the scale together.
}

/// #4277 — merge the loose `.mat` file's bytes. The caller (the `.mat`
/// arm above) has already confirmed the bytes exist in the archives.
/// Payload decode is `parse_loose_mat`'s; this fn owns the boundary-side
/// application. #5396 — only a file that decodes is applied (and routes
/// the material as authored external PBR); `None` means "not decodable",
/// and the caller falls through to the CDB lookup and its miss fallback
/// (`apply_cdb_pbr_fallback`), so an undecodable loose file neither hides
/// the CDB row nor half-implements the fallback's provenance (#5436).
pub(super) fn apply_loose_mat(
    material: &mut ImportedMaterial,
    bytes: &[u8],
    parent: Option<&CdbMaterial>,
    pool: &mut byroredux_core::string::StringPool,
    touched: &mut bool,
    texture_exists: &dyn Fn(&str) -> bool,
) -> Option<MergeOutcome> {
    let (stage, cdb_mat) = loose_mat_mod::parse_loose_mat(bytes, parent)?;
    if stage != LooseMatStage::Decoded {
        log::debug!("loose .mat present but no recognized component — resolving through the CDB");
        return None;
    }
    material.is_pbr = true;
    let textures_before = material.textures;
    apply_cdb_material(material, &cdb_mat, pool, touched, texture_exists);
    record_external_texture_sources(material, &textures_before, ImportedTextureSource::Mat);
    Some(if *touched {
        MergeOutcome::Merged
    } else {
        MergeOutcome::PresenceOnly
    })
}
