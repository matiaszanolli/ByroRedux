//! Texture clamp mode translation — exposed for spawn paths that resolve textures before Material exists.

use byroredux_nif::import::ImportedMaterial;

/// The canonical `Material::texture_clamp_mode` for `source` — what
/// [`crate::material_translate::core::translate_material`] stores. Exposed for the one spawn path that must
/// resolve its base texture *before* the `Material` exists (object-LOD, whose
/// translate takes the resolved path as input), so it samples with the same
/// clamp the component will carry instead of the hardcoded WRAP of
/// `resolve_texture` (#4553 / #610).
pub fn translate_texture_clamp_mode(source: &ImportedMaterial) -> u8 {
    // #2571 (OBL-D5-01) — copied verbatim; spawn sites read the canonical
    // value instead of re-reading `ImportedMaterial` independently.
    source.texture_clamp_mode
}