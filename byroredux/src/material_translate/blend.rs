//! Blend and facing markers attachment — post-translation component insertion.

use crate::components::{
    AlphaBlend, IsDecalMesh, NoSorter, TwoSided, decal_uses_implicit_alpha_blend,
};
use byroredux_core::ecs::{EntityId, World};
use byroredux_nif::import::ImportedMaterial;

/// Derive the blend / decal / facing **marker components** from the raw
/// [`ImportedMaterial`] — the marker-component counterpart to
/// [`crate::material_translate::translate_material`]'s `Material` lowering (#2490 / NIFAL-D6-04).
///
/// Both spawn sites ran a byte-identical copy of this block:
/// `scene::nif_loader` (loose-NIF load) and
/// `cell_loader::spawn::mesh_instance` (REFR cell placement) — the same
/// duplicated-construction shape that silently diverged the `Material`
/// literal before this module existed, just for the marker subset. A
/// blend/decal rule added to one site and not the other renders the same
/// NIF differently depending on how it was loaded, with no test that can
/// see the difference.
///
/// The canonical blend factors are passed in rather than re-read from
/// `raw`: the authored pair reaches this helper only after
/// [`crate::material_translate::translate_material`] has lowered it, so the explicit branch stays on
/// the canonical side of the boundary while the fallback pair stays a
/// property of the decal rule.
pub fn attach_blend_and_facing_markers(
    world: &mut World,
    entity: EntityId,
    raw: &ImportedMaterial,
    canonical_src_blend_mode: u8,
    canonical_dst_blend_mode: u8,
) {
    let implicit_decal_blend = decal_uses_implicit_alpha_blend(
        raw.is_decal,
        raw.has_alpha,
        raw.alpha_test,
        raw.alpha_threshold,
    );
    if raw.has_alpha || implicit_decal_blend {
        // FO4's dedicated decal pass composites texture alpha even when the
        // BGSM generic blend function is `None` for low-threshold soft
        // decals. Preserve explicit factors; otherwise use alpha-over.
        let (src_blend, dst_blend) = if raw.has_alpha {
            (canonical_src_blend_mode, canonical_dst_blend_mode)
        } else {
            (6, 7)
        };
        world.insert(
            entity,
            AlphaBlend {
                src_blend,
                dst_blend,
            },
        );
    }
    if raw.is_decal {
        world.insert(entity, IsDecalMesh);
    }
    if raw.two_sided {
        world.insert(entity, TwoSided);
    }
    // #3797 — NiAlphaProperty.flags bit 13 ("No Sorter"). Consumed by
    // the alpha-over sort key's slot 3 (render/mod.rs::draw_sort_key);
    // harmless on opaque/additive draws where the flag doesn't affect
    // ordering.
    if raw.no_sorter {
        world.insert(entity, NoSorter);
    }
}