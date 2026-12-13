//! Material translation provenance — decisions made during translation that affect downstream passes.

/// #5230 — what [`crate::translate_material_with_provenance`] decided about a
/// material beyond its lowered [`byroredux_core::ecs::components::material::Material`] fields.
/// Spawn-time passes that would second-guess a scalar from its value alone must exempt deliberate
/// classifier states, and this is the channel for that exemption.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MaterialTranslateProvenance {
    /// The glass classifier's mirror-pane branch fired: an opaque-conductor
    /// mirror (`*mirror*` mesh on a glass-keyword texture, kind-0) forced
    /// metalness 1.0 / roughness 0.04 onto the material. The forced floor is
    /// NOT "a BGSM stuck at the clamp floor", so
    /// [`crate::material_translate::mirror_gloss::unresolved_gloss_neutral_roughness`] must leave it alone — the
    /// value-based inference read exactly 0.04 as #3639's clamp and
    /// neutralised it to 0.5, producing metalness 1.0 / roughness 0.5: a
    /// blurred chrome sheet that is neither the authored values nor the
    /// classifier's mirror (#5230).
    pub mirror_pane_forced: bool,
}