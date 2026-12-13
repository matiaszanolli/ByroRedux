//! Regression for #4229 / FNV-D2-02 — glass classification keys off the
//! caller's overlay-resolved texture path, but PBR scalars used to arrive
//! pre-computed at NIF-import time from the mesh's own un-overlaid path.
//! An overlay swap could carry the original texture's PBR classification
//! onto a materially different surface. `ResolvedPaths::source_base_color`
//! lets `translate_material` detect the divergence and recompute.

use super::*;
use crate::components::MaterialTextureHandles;
use byroredux_core::ecs::World;
use byroredux_core::ecs::components::material::Material;
use byroredux_nif::import::{ImportedMaterial, MaterialTextureSet, PbrSource};

fn metal_wall_source() -> ImportedMaterial {
    ImportedMaterial {
        material_kind: 0, // lit surface, not glass/effect
        // As if `classify_legacy_pbr` already ran against the mesh's
        // own un-overlaid "metal_wall01.dds" path at NIF-import time
        // (metal keyword arm: roughness 0.55, metalness 0.9).
        metalness_override: Some(0.9),
        roughness_override: Some(0.55),
        bgsm_pbr_scalars_authored: false, // legacy keyword-classified path
        pbr_classified_at_import: true,
        ..ImportedMaterial::default()
    }
}

/// The overlay swaps the effective base-color texture to a
/// keyword-distinct surface (wood, not metal). Pre-fix,
/// `translate_material` would carry the stale metal classification
/// (0.9 metalness / 0.55 roughness) through unchanged; post-fix it
/// must recompute from the overlay's actual path (wood keyword arm:
/// roughness 0.7, metalness 0.0).
#[test]
fn overlay_swap_recomputes_pbr_from_the_effective_path() {
    let source = metal_wall_source();
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/furniture/wood/plank01.dds".to_string()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: Some("textures/architecture/metal_wall01.dds".to_string()),
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("Plank01"), paths, 0);
    assert_eq!(
        material.metalness, 0.0,
        "an overlay swap to a wood-keyword texture must recompute metalness \
         from the new path, not carry over the stale metal classification"
    );
    assert_eq!(
        material.roughness, 0.7,
        "an overlay swap to a wood-keyword texture must recompute roughness \
         from the new path, not carry over the stale metal classification"
    );
}

/// #6816 — the overlay-recompute arm of `translate_material_with_provenance`
/// feeds `has_env_mask` from the resolved `environment_mask` role. Same
/// inputs as the classifier's own unit test, so only the mask wire differs.
#[test]
fn overlay_recompute_forwards_the_environment_mask_role() {
    use byroredux_core::ecs::components::material::ENV_MASK_ROUGHNESS_CEILING;
    let source = ImportedMaterial {
        material_kind: 0,
        glossiness: 70.0,
        env_map_scale: 1.0,
        specular_authored: false,
        metalness_override: Some(0.9),
        roughness_override: Some(0.55),
        bgsm_pbr_scalars_authored: false,
        pbr_classified_at_import: true,
        ..ImportedMaterial::default()
    };
    let paths = |mask: Option<&str>| ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/clutter/office/typewriter01.dds".to_string()),
            normal: Some("textures/clutter/office/typewriter01_n.dds".to_string()),
            environment_mask: mask.map(str::to_string),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: Some("textures/architecture/metal_wall01.dds".to_string()),
        texture_set_flags: 0,
    };
    let unmasked = translate_material(&source, Some("Typewriter"), paths(None), 0);
    assert_eq!(unmasked.roughness, 0.8, "no mask role: the unmasked env-map roughness");
    let masked = translate_material(
        &source,
        Some("Typewriter"),
        paths(Some("textures/clutter/office/typewriter01_em.dds")),
        0,
    );
    assert_eq!(
        masked.roughness, ENV_MASK_ROUGHNESS_CEILING,
        "the recompute arm must forward a resolved environment_mask role"
    );
    let non_default = ImportedMaterial {
        material_kind: 1,
        ..source
    };
    let masked_non_default = translate_material(
        &non_default,
        Some("Typewriter"),
        paths(Some("textures/clutter/office/typewriter01_em.dds")),
        0,
    );
    assert_eq!(masked_non_default.roughness, 0.8);
}

#[test]
fn overlay_swap_preserves_direct_non_keyword_pbr_overrides() {
    let source = ImportedMaterial {
        metalness_override: Some(0.0),
        roughness_override: Some(0.85),
        // SpeedTree's placeholder values are authored directly, not by
        // the texture keyword classifier.
        pbr_classified_at_import: false,
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/glass/replacement.dds".to_string()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: Some(
            "textures/foliage/ShrubGenericElderberryLeaves.dds".to_string(),
        ),
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("Elderberry"), paths, 0);
    assert_eq!(material.metalness, 0.0);
    assert_eq!(material.roughness, 0.85);
}

/// No overlay divergence (`source_base_color == textures.base_color`,
/// the common case for every mesh with no REFR texture-slot override):
/// the pre-computed classification must pass through completely
/// unchanged — this fix must not alter behavior when there is nothing
/// to reconcile.
#[test]
fn no_overlay_divergence_keeps_the_precomputed_classification() {
    let source = metal_wall_source();
    let same_path = "textures/architecture/metal_wall01.dds".to_string();
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some(same_path.clone()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: Some(same_path),
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("MetalWall01"), paths, 0);
    assert_eq!(material.metalness, 0.9);
    assert_eq!(material.roughness, 0.55);
}

/// SMM-PBR-005 (#7422) — a database Constant, and the neutral under a
/// database Map, come through every pass that otherwise rewrites roughness
/// or metalness: the overlay re-classification, both glass-classifier arms
/// and both post-texture passes. Each case first shows that the pass would
/// have rewritten the same material without the database source.
#[test]
fn authored_database_pbr_survives_every_resolver() {
    const AUTHORED: (f32, f32) = (0.62, 0.2);
    // (name, imported material, mesh name, base path, overlaid-from path)
    let overlay = (
        "overlay re-classification",
        ImportedMaterial { pbr_classified_at_import: true, ..ImportedMaterial::default() },
        "Plank01",
        "textures/furniture/wood/plank01.dds",
        Some("textures/architecture/metal_wall01.dds"),
    );
    let glass = (
        "glass behaviour",
        ImportedMaterial { has_alpha: true, bgem_glass: true, ..ImportedMaterial::default() },
        "Bottle",
        "textures/clutter/glass/bottle01.dds",
        None,
    );
    let mirror = (
        "mirror pane",
        ImportedMaterial { has_alpha: true, ..ImportedMaterial::default() },
        "MirrorPane01",
        "textures/clutter/glass/mirrorglass01.dds",
        None,
    );
    for (pass, base, mesh_name, path, overlaid_from) in [overlay, glass, mirror] {
        let translate = |sources: Option<PbrSource>| {
            let source = ImportedMaterial {
                roughness_override: Some(AUTHORED.0),
                metalness_override: Some(AUTHORED.1),
                roughness_source: sources,
                metalness_source: sources,
                ..base.clone()
            };
            let paths = ResolvedPaths {
                textures: MaterialTextureSet {
                    base_color: Some(path.to_string()),
                    ..MaterialTextureSet::default()
                },
                material_path: None,
                source_base_color: overlaid_from.map(str::to_string),
                texture_set_flags: 0,
            };
            let material = translate_material(&source, Some(mesh_name), paths, 0);
            (material.roughness, material.metalness)
        };
        assert_ne!(translate(None), AUTHORED, "{pass}: the case does not reach the pass");
        for decided in [PbrSource::Constant(AUTHORED.0), PbrSource::Map] {
            assert_eq!(translate(Some(decided)), AUTHORED, "{pass}: {decided:?}");
        }
    }

    // The two post-texture passes, run as the spawn path runs them.
    let spawned = |source: &ImportedMaterial| {
        let paths = ResolvedPaths {
            textures: MaterialTextureSet {
                normal: Some("textures/smm/wall_normal.dds".to_string()),
                ..MaterialTextureSet::default()
            },
            material_path: None,
            source_base_color: None,
            texture_set_flags: 0,
        };
        let mut world = World::new();
        let entity = world.spawn();
        world.insert(entity, translate_material(source, Some("Wall01"), paths, 0));
        world.insert(
            entity,
            MaterialTextureHandles {
                textures: MaterialTextureSet { normal: 42, ..MaterialTextureSet::default() },
                normal_has_alpha: false,
                tint_has_alpha: false,
                parallax_height_scale: 0.04,
                parallax_max_passes: 4.0,
            },
        );
        resolve_normal_alpha_spec_roughness(&mut world, entity, source.roughness_is_authored());
        resolve_unresolved_gloss_neutral_roughness(
            &mut world,
            entity,
            source.bgsm_pbr_scalars_authored,
            false,
        );
        world.get::<Material>(entity).expect("material").roughness
    };
    // 0.04 is the floor the BGSM-only near-mirror pass keys on.
    for authored in [AUTHORED.0, NEAR_MIRROR_ROUGHNESS_FLOOR] {
        let source = |decided| ImportedMaterial {
            roughness_override: Some(authored),
            metalness_override: Some(AUTHORED.1),
            specular_strength: 2.5,
            roughness_source: decided,
            ..ImportedMaterial::default()
        };
        assert_ne!(spawned(&source(None)), authored, "the normal-alpha pass is idle");
        for decided in [PbrSource::Constant(authored), PbrSource::Map] {
            assert_eq!(spawned(&source(Some(decided))), authored, "{decided:?}");
        }
    }
}

/// A BGSM-authored material (`bgsm_pbr_scalars_authored = true`) is an
/// explicit external-file signal, not a keyword classification — an
/// overlay-path divergence must NOT trigger a keyword re-classification
/// that would silently discard the authored BGSM scalars.
///
/// Scope: a texture-only overlay. An MSWP material swap
/// never reaches this boundary with the SOURCE sidecar's scalars —
/// `resolve_mesh_paths_with_pre_merge` merges the swap target onto the
/// pre-merge snapshot first, so `source` already carries the target's
/// authored values (#4290).
#[test]
fn bgsm_authored_scalars_are_never_reclassified_by_an_overlay_swap() {
    let mut source = metal_wall_source();
    source.bgsm_pbr_scalars_authored = true;
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/furniture/wood/plank01.dds".to_string()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: Some("textures/architecture/metal_wall01.dds".to_string()),
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("Plank01"), paths, 0);
    assert_eq!(
        material.metalness, 0.9,
        "a BGSM-authored scalar must survive an overlay path swap unchanged"
    );
    assert_eq!(
        material.roughness, 0.55,
        "a BGSM-authored scalar must survive an overlay path swap unchanged"
    );
}
