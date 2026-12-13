//! Shared material translation constants.

/// High bit OR'd into `GpuMaterial.glossMapIndex` to tell the fragment shader
/// "the gloss/smoothness mask lives in the NORMAL map's ALPHA channel"
/// (Skyrim/Gamebryo normal-alpha-as-spec). Set per-draw CPU-side in
/// `byroredux::render::static_meshes`; the shader masks it off for the index
/// (`glossMapIndex & ~NORMAL_ALPHA_SPEC_BIT`) and samples `.a` instead of `.r`.
/// Lockstep with `triangle.frag` and `byroredux::material_translate`, which
/// re-exports this value rather than re-declaring it (#1500 / REN2-15).
pub(crate) const NORMAL_ALPHA_SPEC_BIT: u32 = 0x8000_0000;

/// High bit OR'd into `GpuMaterial.tintMapIndex` to tell the fragment shader
/// "the tint mask's weight lives in the ALPHA channel, not `.r`".
/// Same mechanism and same value as `NORMAL_ALPHA_SPEC_BIT` above, on a
/// different field — named separately because it encodes a different fact and
/// the two are set from different predicates.
///
/// #3530 — Oblivion's only authored parallax signal is
/// `NiTexturingProperty`'s `APPLY_HILIGHT2` Apply Mode, and that game ships no
/// separate height texture (`Oblivion - Textures - Compressed.bsa` has zero
/// `_p.dds` entries), so the parser binds the NORMAL map into the height slot
/// and flags the channel. Set per-draw CPU-side in
/// `byroredux::render::static_meshes`; the shader masks it off for the index
/// (`tintMapIndex & ~TINT_ALPHA_WEIGHT_BIT`) and samples `.a` instead of `.r`.
/// Lockstep with `triangle.frag` and `byroredux::material_translate`, which
/// re-exports this value rather than re-declaring it (#1500 / REN2-15).
pub(crate) const TINT_ALPHA_WEIGHT_BIT: u32 = 0x8000_0000;

/// High bit OR'd into `GpuMaterial.parallaxMapIndex` to tell the fragment
/// shader "this height map's values live in the ALPHA channel, not `.r`".
/// Same mechanism and same value as `NORMAL_ALPHA_SPEC_BIT` above, on a
/// different field — named separately because it encodes a different fact and
/// the two are set from different predicates.
///
/// #3530 — Oblivion's only authored parallax signal is
/// `NiTexturingProperty`'s `APPLY_HILIGHT2` Apply Mode, and that game ships no
/// separate height texture (`Oblivion - Textures - Compressed.bsa` has zero
/// `_p.dds` entries), so the parser binds the NORMAL map into the height slot
/// and flags the channel. Set per-draw CPU-side in
/// `byroredux::render::static_meshes`; the shader masks it off for the index
/// (`parallaxMapIndex & ~PARALLAX_ALPHA_HEIGHT_BIT`) and samples `.a` instead of `.r`.
/// Lockstep with `triangle.frag` and `byroredux::material_translate`, which
/// re-exports this value rather than re-declaring it (#1500 / REN2-15).
pub(crate) const PARALLAX_ALPHA_HEIGHT_BIT: u32 = 0x8000_0000;

/// Material kinds that author their own optical/emissive response and must NOT
/// receive the generic dielectric/emissive fallback logic in
/// [`crate::core::translate_material`].
/// Engine-synthesized kinds (>= 100) are the ones with dedicated shader paths.
pub(crate) const fn has_own_optics(material_kind: u32) -> bool {
    material_kind >= 100
}

/// `GpuMaterial.ior` is a discriminated optical scalar. For ordinary
/// materials it remains the canonical dielectric index of refraction. A
/// fire-refraction proxy instead stores the authored heat-haze distortion
/// strength there; the material kind makes the two meanings unambiguous
/// without adding another field to the hot GPU material record. That
/// record's size is pinned by `gpu_material_size_is_448_bytes`
/// (`crates/renderer/src/vulkan/material.rs`) — cited rather than restated
/// here because the literal has already drifted once: this doc said
/// "348-byte" through the 348 → 364 → 396 → 432 → 428 B size chain, and #3240's
/// sweep of that same stale figure out of `bindings.glsl` missed this site
/// (#3414).
///
/// **SKY-D7-02 / #2327 — the non-`FIRE_REFRACTION` discard below is
/// deliberate, not an oversight.** `refraction_strength` (`BSLightingShaderProperty`'s
/// SLSF1 `Refraction`-gated scalar, captured for every Skyrim+ material at
/// `dedicated_shader.rs`'s `apply_bs_lighting_shader` — shared code, so
/// this covers FO4/FO76/Starfield identically, not just Skyrim) is NOT a
/// physical index of refraction: nif.xml's own field spec for "Refraction
/// Strength" states verbatim "**Not based on physically accurate
/// refractive index**" (range 0-1, "the amount of distortion"). Reusing
/// its authored value as `ior` for an ordinary dielectric — a real 1.0+
/// physical IOR the RT refraction path traces against — would be a
/// category error, not a fix: a surface authored with e.g.
/// `refraction_strength = 0.3` would get `ior = 0.3`, physically nonsense
/// (below vacuum) and worse than the `DEFAULT_DIELECTRIC_IOR` fallback it
/// would replace.
///
/// What IS a real, undone gap: ordinary Skyrim+ content that authors the
/// standalone SLSF1 `Refraction` bit (normal-map-driven distortion,
/// without `Fire_Refraction`) has zero engine consumer for that authored
/// intent — building one would mean a new screen-space distortion shader
/// path for non-fire refractive materials (own canonical field, own
/// `MAT_FLAG_*` bit, new `triangle.frag` consumer), not a change to this
/// function. Tracked as future work, not silently fixed here. See
/// `docs/engine/nifal.md`'s Shader flags section for the canonical-tier
/// framing.
pub(crate) fn material_optical_scalar(material_kind: u32, refraction_strength: f32) -> f32 {
    if material_kind == byroredux_renderer::MATERIAL_KIND_FIRE_REFRACTION {
        if refraction_strength.is_finite() {
            refraction_strength.clamp(0.0, 1.0)
        } else {
            0.0
        }
    } else {
        byroredux_core::ecs::components::material::DEFAULT_DIELECTRIC_IOR
    }
}