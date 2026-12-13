//! Near-mirror gloss resolution — neutralizes the clamp floor for BGSM materials
//! with no resolved gloss map.

use byroredux_core::ecs::components::material::{Material, PbrMaterial};
use byroredux_core::ecs::{EntityId, World};
use crate::components::MaterialTextureHandles;

/// The classifier's no-signal roughness when a near-mirror BGSM has no
/// bound gloss map to modulate its clamp floor (#3639, #3905, #6818).
/// This keeps missing gloss bindings above the renderer's reflection cutoff.
/// `near_mirror_gloss_census` found 4,378 specular-enabled, full-smoothness
/// BGSMs in Fallout4 - Materials.ba2: 4,261 gloss bindings extracted,
/// 56 had no gloss slot, and 61 referenced a path absent from both the
/// base and standard DLC texture archives. Three of 6,616 BGSMs failed
/// to resolve. Counts are per sidecar before inline NIF overrides.
pub(crate) const NEAR_MIRROR_NEUTRAL_ROUGHNESS: f32 = PbrMaterial::NO_SIGNAL_NEUTRAL.roughness;

/// The floor `(1.0 - smoothness).clamp(..)` pins a near-mirror BGSM to. A
/// material still sitting exactly here at spawn has had no gloss map recover
/// it, which is what [`NEAR_MIRROR_NEUTRAL_ROUGHNESS`] exists to fix (#3905).
pub(crate) const NEAR_MIRROR_ROUGHNESS_FLOOR: f32 = 0.04;

/// #3905 (NIFAL-2026-09-05-D1-01) — the resolved-state half of #3639's
/// near-mirror fallback. Returns the neutral roughness when a BGSM material
/// is still pinned at the clamp floor and no gloss map RESOLVED to modulate
/// it per-texel; `None` leaves the caller's roughness alone.
///
/// #3639 put the whole rule at the merge boundary, gated on
/// `textures.smooth_spec.is_none()` — was a gloss map *authored*. The shader
/// escape it exists to restore is gated on `mat.glossMapIndex != 0u` — did a
/// gloss map *resolve*. An authored-but-unresolvable gloss map (missing from
/// the archive, failed load) satisfies the first and fails the second, so it
/// stayed pinned at the over-dark 0.04 floor instead of taking the neutral.
/// The boundary cannot close that itself: it holds the MATERIALS archive pool
/// while textures resolve out of `TextureProvider`'s separate pool, so it has
/// no way to ask whether a path will resolve. This runs where the answer
/// exists — at spawn, off `MaterialTextureHandles`, using the shader's own
/// predicate — and is the same "resolve once into canonical state, never
/// re-derive per draw" shape as [`crate::material_translate::normal_alpha_spec::normal_alpha_spec_roughness`] beside it.
///
/// The floor test is what keeps this a no-op on everything else, including
/// the population the boundary already neutralised and every material whose
/// authored smoothness was not near-mirror.
///
/// `mirror_pane_forced` (#5230) exempts the glass classifier's forced mirror
/// state: its 0.04 has exactly the floor's value but not the floor's meaning,
/// and rewriting it would erase the classifier's deliberate mirror finish.
pub(crate) fn unresolved_gloss_neutral_roughness(
    bgsm_pbr_scalars_authored: bool,
    mirror_pane_forced: bool,
    roughness: f32,
    gloss_map_index: u32,
) -> Option<f32> {
    // Scoped to BGSM content: the floor is reached by
    // `(1.0 - smoothness).clamp(..)` in the BGSM merge, and #3639 is a
    // statement about authored BGSM smoothness. Keyword-classified legacy
    // content never lands here and must not be second-guessed.
    if !bgsm_pbr_scalars_authored {
        return None;
    }
    // #5230 — the classifier's mirror wrote this 0.04 deliberately; the
    // value alone cannot tell the two apart.
    if mirror_pane_forced {
        return None;
    }
    // The shader's own predicate, verbatim: a handle of 0 is "no gloss map
    // bound", whether none was authored or the authored one failed to resolve.
    if gloss_map_index != 0 {
        return None;
    }
    (roughness <= NEAR_MIRROR_ROUGHNESS_FLOOR).then_some(NEAR_MIRROR_NEUTRAL_ROUGHNESS)
}

/// Apply [`unresolved_gloss_neutral_roughness`] once at spawn, after
/// `MaterialTextureHandles` is attached. Sibling of
/// [`crate::material_translate::normal_alpha_spec::resolve_normal_alpha_spec_roughness`]; idempotent, since the value it
/// writes fails its own floor test on a rerun.
pub(crate) fn resolve_unresolved_gloss_neutral_roughness(
    world: &mut World,
    entity: EntityId,
    bgsm_pbr_scalars_authored: bool,
    mirror_pane_forced: bool,
) {
    let Some(roughness) = world.get::<Material>(entity).map(|m| m.roughness) else {
        return;
    };
    let gloss_map_index = world
        .get::<MaterialTextureHandles>(entity)
        .map(|handles| handles.textures.smooth_spec)
        .unwrap_or(0);
    if let Some(r) = unresolved_gloss_neutral_roughness(
        bgsm_pbr_scalars_authored,
        mirror_pane_forced,
        roughness,
        gloss_map_index,
    )
        && let Some(m) = world.get_mut::<Material>(entity) {
            m.roughness = r;
        }
}