//! Shared material translation constants.

/// High bit OR'd into the gloss texture slot to tell the fragment shader
/// "sample the per-pixel spec/smoothness mask from the NORMAL map's alpha
/// channel" — the Skyrim/Gamebryo normal-alpha-as-spec convention. The
/// gloss slot then points at the normal map's bindless handle. This bit is
/// applied per-draw in `render::static_meshes` because it is a transient
/// texture-binding instruction, not canonical material state; the matching
/// *roughness* scalar is resolved once at spawn by
/// [`crate::material_translate::resolve_normal_alpha_spec_roughness`] (#1480 / REN-D22-NEW-01).
///
/// #1500 / REN2-15 — re-exported from the renderer's shader-constants single
/// source of truth (which also generates the `triangle.frag` `#define`),
/// rather than re-declaring the literal here. A value flip now changes both
/// sides in lockstep and is impossible to desync.
pub(crate) const NORMAL_ALPHA_SPEC_BIT: u32 =
    byroredux_renderer::shader_constants::NORMAL_ALPHA_SPEC_BIT;

/// Same re-export discipline as [`NORMAL_ALPHA_SPEC_BIT`] above (#4423): the
/// high bit OR'd into `GpuMaterial.tintMapIndex` when the bound tint texture
/// carries a real alpha channel. Set in `render/static_meshes`; the shaders
/// mask it off for the bindless index.
pub(crate) const TINT_ALPHA_WEIGHT_BIT: u32 =
    byroredux_renderer::shader_constants::TINT_ALPHA_WEIGHT_BIT;

/// High bit OR'd into `GpuMaterial.parallaxMapIndex` to tell the shader the
/// height values live in the bound texture's **alpha** channel (#3530).
///
/// Same re-export discipline as [`NORMAL_ALPHA_SPEC_BIT`] above: the value
/// comes from the renderer's shader-constants single source of truth, which
/// also generates the GLSL `#define`, so the two sides cannot desync.
///
/// Unlike `NORMAL_ALPHA_SPEC_BIT`, this is **not** a render-time predicate —
/// it transports a decision already made at the parser→`Material` boundary
/// (`Material::parallax_height_in_alpha`). Oblivion's `APPLY_HILIGHT2` rule
/// lives in the NIF importer; this side only moves the answer to the GPU.
pub(crate) const PARALLAX_ALPHA_HEIGHT_BIT: u32 =
    byroredux_renderer::shader_constants::PARALLAX_ALPHA_HEIGHT_BIT;

/// A glass or effect kind (>= 100) carries its own optics (roughness, transmission), which a pass that runs
/// after the textures resolve must not rewrite: the normal-alpha specular gate below and the legacy
/// specular-mask maps (`legacy_mask`, #7839) both ask.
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