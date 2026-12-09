//! #4413 — authored ground-cover templates (EXAL §12.12 Phase C).
//!
//! Every `GRAS` record in the worldspace's [`AuthoredCover`] draws its own
//! model, instanced by the GPU across the terrain. The instances are written
//! by the renderer, but each shape still needs what a placed object gets
//! from the spawn path: its mesh in the global pools, its textures in the
//! bindless registry and its canonical `Material`, resolved through NIFAL
//! exactly as for any placed reference. So each record's model is spawned
//! once, through [`spawn_mesh_instance`], as a hidden template: its shape
//! entities carry [`AuthoredCoverTemplate`] and are never drawn themselves
//! (see `render::static_meshes`).
//!
//! The templates hang off one pseudo cell root registered in
//! `CellRootIndex`, so leaving the worldspace reclaims their meshes and
//! textures through the ordinary `unload_cells` path.

use super::mesh_instance::{
    prepare_mesh_uploads, resolve_mesh_paths_with_pre_merge, spawn_mesh_instance, PlacementCtx,
};
use super::MissingCollisionFallback;
use crate::asset_provider::{MaterialProvider, TextureProvider};
use crate::cell_loader::load::{register_cell_root, stamp_cell_root_range};
use crate::cell_loader::nif_import_registry::canonical_model_path_key;
use crate::cell_loader::references::parse_and_import_nif_pub;
use crate::components::{AlphaBlend, AuthoredCoverTemplate};
use byroredux_core::ecs::components::groundcover::AuthoredCover;
use byroredux_core::ecs::components::{
    Children, GlobalTransform, MeshHandle, RenderLayer, Transform,
};
use byroredux_core::ecs::{EntityId, Material, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_renderer::VulkanContext;

/// Spawn every record's model as a hidden template and return the pseudo
/// cell root that owns them.
///
/// Always `Some` with the root: it is allocated and registered before any model
/// is tried, so a cover where no record's model loaded still returns an empty
/// root (each failure is warned per record, and the loaded/total count is
/// logged), never `None`. The `Option` is the signature's, not a signal.
pub(crate) fn spawn_authored_cover_templates(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mat_provider: &mut MaterialProvider,
    cover: &AuthoredCover,
) -> Option<EntityId> {
    let cover_root = world.spawn();
    register_cell_root(world, cover_root);
    let first = world.next_entity_id();
    let mut shapes = 0usize;
    let mut records = 0usize;
    for (record_index, record) in cover.records.iter().enumerate() {
        let spawned = spawn_template(
            world,
            ctx,
            tex_provider,
            mat_provider,
            record_index as u32,
            &record.model_path,
        );
        if spawned > 0 {
            records += 1;
            shapes += spawned;
        } else {
            log::warn!(
                target: "engine::groundcover",
                "authored ground cover: GRAS {:08X} ({}) model '{}' did not load",
                record.form_id,
                record.editor_id,
                record.model_path,
            );
        }
    }
    let last = world.next_entity_id();
    stamp_cell_root_range(world, cover_root, first, last);
    log::info!(
        target: "engine::groundcover",
        "authored ground cover: {records}/{} GRAS models loaded as {shapes} template shapes \
         (grid {} units)",
        cover.records.len(),
        cover.grid_spacing,
    );
    Some(cover_root)
}

/// Spawn one record's model under its own template root; returns how many
/// shapes were tagged.
fn spawn_template(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mat_provider: &mut MaterialProvider,
    record: u32,
    model_path: &str,
) -> usize {
    let cache_key = canonical_model_path_key(model_path);
    let Some(bytes) = tex_provider.extract_mesh(&cache_key) else {
        return 0;
    };
    let cached = {
        let mut pool = world.resource_mut::<byroredux_core::string::StringPool>();
        parse_and_import_nif_pub(
            &bytes,
            &cache_key,
            Some(&mut *mat_provider),
            &mut pool,
            Some(tex_provider),
            &|p| tex_provider.has_texture(p),
            // A ground-cover template, not a REFR placement: the
            // placement-root rule has not been established for it.
            false,
        )
    };
    let Some(cached) = cached else {
        return 0;
    };
    // #7741 — a template is never bound, and the placements of a model that binds upload weighted
    // vertices under the same cache key. Such a model cannot be a template.
    if cached.cell_skin == Some(crate::cell_loader::skinned_placement::CellSkin::Bound) {
        log::warn!(
            target: "engine::groundcover",
            "authored ground cover: model '{model_path}' has a driven skin, which a cover template cannot bind"
        );
        return 0;
    }

    let root = world.spawn();
    world.insert(root, Transform::IDENTITY);
    world.insert(root, GlobalTransform::IDENTITY);
    let resolved = resolve_mesh_paths_with_pre_merge(
        world,
        &cached.meshes,
        &cached.pre_merge_materials,
        None,
        Some(mat_provider),
        Some(tex_provider),
    );
    let pc = PlacementCtx {
        tex_provider,
        geometry_dedup: &cached.geometry_dedup,
        ref_pos: Vec3::ZERO,
        ref_rot: Quat::IDENTITY,
        ref_scale: 1.0,
        // Vegetation is rooted ground, the layer the spawn path would give a
        // placed plant; small shapes still escalate to Clutter as usual.
        base_layer: RenderLayer::Architecture,
        mesh_cache_key: Some(&cache_key),
        refr_overlay: None,
        light_data: None,
        light_animation_flags: 0,
        light_shadow_flags: 0,
        light_kind: byroredux_core::ecs::EmitterKind::Point,
        light_direction: [0.0; 3],
        light_outer_angle: 0.0,
        light_falloff_exponent: 1.0,
        placement_root: root,
        // A template is never placed: no collider, fallback or otherwise.
        collision_fallback: MissingCollisionFallback::None,
        collision_authoring: cached.collision_authoring,
        spawned_nif_lights: 0,
        // Ground-cover vegetation has no window cards.
        interior: false,
    };
    let prepared = prepare_mesh_uploads(ctx, &pc, &cached, &resolved);
    // Templates never enter the TLAS (the tier is receive-only), so the BLAS
    // specs a fresh upload queues are dropped rather than built.
    let mut blas_specs = Vec::new();
    let mut proxy = false;
    for (index, (mesh, prepared)) in cached.meshes.iter().zip(prepared).enumerate() {
        spawn_mesh_instance(
            world,
            ctx,
            &pc,
            &cached,
            mesh,
            index,
            &resolved[index],
            index,
            prepared,
            &mut blas_specs,
            &mut proxy,
            None,
            None,
        );
    }
    let children: Vec<EntityId> = world
        .get::<Children>(root)
        .map(|c| c.0.clone())
        .unwrap_or_default();
    let mut tagged = 0;
    for child in children {
        if world.get::<MeshHandle>(child).is_some() {
            let excluded = blend_only_cover_shape(
                world.get::<AlphaBlend>(child).is_some(),
                world.get::<Material>(child).as_deref(),
            );
            if excluded {
                log::warn!(
                    target: "engine::groundcover",
                    "authored ground cover: GRAS model '{model_path}' has an alpha-blend-only \
                     shape (entity {child}); the model tier draws opaque and cannot blend, so \
                     the shape is skipped rather than drawn as a solid card (#4924)"
                );
            }
            world.insert(child, AuthoredCoverTemplate { record, excluded });
            tagged += 1;
        }
    }
    tagged
}

/// #4924 — whether a template shape blends without an alpha test. The tier
/// draws with the opaque pipeline and never sets `DIFFUSE_ALPHA`, and
/// `triangle.frag` pins texture alpha to 1.0 when the material's alpha
/// threshold is 0, so such a shape would render as an opaque quad. The
/// threshold rule mirrors the static-mesh collector's: a threshold counts only
/// with `alpha_test` on. No threshold is fabricated for these shapes; they are
/// skipped (no survey has found one yet — see the issue).
pub(crate) fn blend_only_cover_shape(alpha_blend: bool, material: Option<&Material>) -> bool {
    let alpha_tested = material.is_some_and(|m| m.alpha_test && m.alpha_threshold > 0.0);
    alpha_blend && !alpha_tested
}

#[cfg(test)]
mod tests {
    use super::blend_only_cover_shape;
    use byroredux_core::ecs::Material;

    /// #4924 — the model tier draws opaque, so only a shape that blends with
    /// no effective alpha test is excluded. The threshold counts only with
    /// `alpha_test` on, the same rule the static-mesh collector packs.
    #[test]
    fn only_blend_without_an_effective_alpha_test_is_excluded() {
        let tested = Material {
            alpha_test: true,
            alpha_threshold: 0.5,
            ..Material::default()
        };
        let untested = Material {
            alpha_test: false,
            alpha_threshold: 0.5,
            ..Material::default()
        };
        let zero_threshold = Material {
            alpha_test: true,
            alpha_threshold: 0.0,
            ..Material::default()
        };
        // Opaque and alpha-tested cards draw through the tier as before.
        assert!(!blend_only_cover_shape(false, Some(&untested)));
        assert!(!blend_only_cover_shape(false, None));
        assert!(!blend_only_cover_shape(true, Some(&tested)));
        // Blend with no alpha test, a test with a zero threshold, or no
        // material at all would all render as an opaque card.
        assert!(blend_only_cover_shape(true, Some(&untested)));
        assert!(blend_only_cover_shape(true, Some(&zero_threshold)));
        assert!(blend_only_cover_shape(true, None));
    }
}
