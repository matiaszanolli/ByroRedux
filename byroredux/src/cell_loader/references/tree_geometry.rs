//! Generated `.spt` tree geometry in the cell loader (TREE PRD Phase 2,
//! `docs/engine/exal-trees.md` §4).
//!
//! The preview setting ([`TREE_GEOMETRY_PREVIEW_SETTING_ID`]) is off by
//! default, and with it off every `.spt` placement draws the placeholder
//! billboard exactly as before (TREE-GEN-027). With it on, a placement draws a
//! variant grown from its record's definition and one of the record's seeds
//! (TREE-GEN-015); a variant that ends as a Fallback keeps the placeholder
//! (TREE-GEN-010).

use std::sync::Arc;

use byroredux_core::ecs::World;
use byroredux_core::string::StringPool;
use byroredux_plugin::esm::records::TreeRecord;
use byroredux_scripting::LoadOrderIdentity;
use byroredux_spt::generate::{LeafShape, placement_seed};

use super::import::spt_cached_import;
use crate::cell_loader::nif_import_registry::CachedNifImport;

pub(crate) use byroredux_debug_ui::TREE_GEOMETRY_PREVIEW_SETTING_ID;

/// What a placement asks of the generator: the seed it grows from, `None` for
/// the definition's own main seed (a record that authors none, #7461).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TreeGeometry {
    pub(super) seed: Option<u32>,
}

/// Whether the placement `form_id` (of `record`) draws generated geometry, and
/// from which seed. `None` is the placeholder: the preview setting is off, or
/// there is no `TREE` record to take the leaf texture and seeds from.
pub(super) fn requested(
    world: &World,
    record: Option<&TreeRecord>,
    form_id: u32,
) -> Option<TreeGeometry> {
    let record = record?;
    if !crate::setting_bool(world, TREE_GEOMETRY_PREVIEW_SETTING_ID, false) {
        return None;
    }
    // The placement's stable identity: plugin and plugin-local object ID. The
    // stored FormID is load-order global and must not be hashed (TREE PRD
    // §4.3); without the load order a placement is not grown at all.
    let identity = world.try_resource::<LoadOrderIdentity>()?;
    let pair = identity.pair(form_id)?;
    Some(TreeGeometry {
        seed: placement_seed(&record.seeds, pair.plugin.0, pair.local.0),
    })
}

/// A `TREE` record's `CNAM` leaf values as the generator takes them.
pub(crate) fn leaf_shape(record: &TreeRecord) -> Option<LeafShape> {
    record.tree_data.map(|data| LeafShape {
        curvature: data.leaf_curvature,
        min_angle: data.min_leaf_angle,
        max_angle: data.max_leaf_angle,
    })
}

/// The variant `geometry` asks for, as the cached import every other model
/// goes through; `None` when it does not generate, so the caller imports the
/// placeholder instead. `texture_exists` answers for a path under `textures\`.
pub(super) fn import_generated_spt(
    spt_data: &[u8],
    label: &str,
    record: &TreeRecord,
    geometry: TreeGeometry,
    pool: &mut StringPool,
    texture_exists: &dyn Fn(&str) -> bool,
) -> Option<Arc<CachedNifImport>> {
    let icon = Some(record.leaf_texture.trim_start_matches(['\\', '/'])).filter(|i| !i.is_empty());
    let variant = match byroredux_spt::import_variant(
        spt_data,
        icon,
        leaf_shape(record),
        geometry.seed,
        texture_exists,
        pool,
    ) {
        Ok(variant) => variant,
        Err(reason) => {
            log::warn!("SPT '{label}' draws the placeholder: {reason}");
            return None;
        }
    };
    for reason in &variant.reasons {
        log::debug!("SPT '{label}' seed {:#x} is {:?}: {reason}", variant.seed, variant.outcome);
    }
    Some(spt_cached_import(
        variant.scene,
        // Sway is TREE Phase 4 (#7462): no shear on generated geometry.
        None,
        // No collider (TREE-COL-003): the generated mesh authors none, and a
        // classic-dialect model that authors none has none in the original
        // engine (#6549), so the architecture stand-in is not synthesized.
        byroredux_nif::import::collision::CollisionAuthoringSummary {
            classic_dialect: true,
            ..Default::default()
        },
    ))
}

/// The loose `--tree` route's variant: the definition grown from its own main
/// seed, its foliage taken from `icon` (a loose file has no `TREE` record to
/// name one). `None` is the placeholder: the preview setting is off, or the
/// variant is a Fallback (TREE-GEN-010). `exists` answers for a path under
/// `textures\`.
pub(crate) fn import_loose_spt(
    world: &World,
    definition: &[u8],
    label: &str,
    icon: Option<&str>,
    pool: &mut StringPool,
    exists: &dyn Fn(&str) -> bool,
) -> Option<byroredux_nif::import::ImportedScene> {
    if !crate::setting_bool(world, TREE_GEOMETRY_PREVIEW_SETTING_ID, false) {
        return None;
    }
    let icon = icon.map(|icon| icon.trim_start_matches(['\\', '/'])).filter(|i| !i.is_empty());
    match byroredux_spt::import_variant(definition, icon, None, None, exists, pool) {
        Ok(variant) => {
            for reason in &variant.reasons {
                log::debug!(
                    "SPT '{label}' seed {:#x} is {:?}: {reason}",
                    variant.seed,
                    variant.outcome
                );
            }
            Some(variant.scene)
        }
        Err(reason) => {
            log::warn!("SPT '{label}' draws the placeholder: {reason}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::form_id::PluginId;
    use byroredux_core::settings::{SettingValue, SettingsRegistry};
    use byroredux_plugin::esm::reader::GlobalSlot;

    /// A world whose load order is one plugin, with the preview `on` or off.
    fn world(preview: bool) -> World {
        let mut settings = SettingsRegistry::default();
        byroredux_debug_ui::register_builtin_settings(&mut settings).unwrap();
        settings
            .set(TREE_GEOMETRY_PREVIEW_SETTING_ID, SettingValue::Bool(preview))
            .unwrap();
        let mut world = World::new();
        world.insert_resource(settings);
        world.insert_resource(LoadOrderIdentity::new(vec![(
            GlobalSlot::Regular(0),
            PluginId::from_filename("Fixture.esm"),
        )]));
        world
    }

    fn record(seeds: &[u32]) -> TreeRecord {
        TreeRecord {
            form_id: 0x17fc,
            leaf_texture: "Leaves.dds".to_owned(),
            seeds: seeds.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn the_setting_is_off_by_default_and_gates_the_whole_route() {
        let record = record(&[1, 2, 3]);
        assert_eq!(
            requested(&world(false), Some(&record), 0x0000_1234),
            None,
            "off: every placement draws the placeholder (TREE-GEN-027)"
        );
        assert!(requested(&world(true), Some(&record), 0x0000_1234).is_some());
        // A registry that was never built reads as off.
        assert_eq!(requested(&World::new(), Some(&record), 0x1234), None);
        // No TREE record, nothing to take a leaf texture or seeds from.
        assert_eq!(requested(&world(true), None, 0x1234), None);
    }

    #[test]
    fn a_placement_keeps_its_seed_and_a_record_with_no_seed_uses_the_main_one() {
        let world = world(true);
        let seeded = record(&[11, 22, 33, 44]);
        let pick = |form_id| requested(&world, Some(&seeded), form_id).unwrap().seed;
        assert_eq!(pick(0x1234), pick(0x1234));
        assert!(pick(0x1234).is_some_and(|seed| seeded.seeds.contains(&seed)));
        let spread: std::collections::BTreeSet<_> = (0..64).map(|n| pick(0x2000 + n)).collect();
        assert!(spread.len() > 1, "placements spread over the seeds");
        assert_eq!(requested(&world, Some(&record(&[])), 0x1234).unwrap().seed, None);
        // A FormID in no loaded plugin has no stable identity.
        assert_eq!(requested(&world, Some(&seeded), 0x7F00_0001), None);
    }

    #[test]
    fn a_generated_import_is_two_meshes_with_no_collider_and_no_sway() {
        let definition = byroredux_spt::synthetic_definition();
        let mut pool = StringPool::new();
        let cached = import_generated_spt(
            &definition,
            "trees\\synth.spt",
            &record(&[5]),
            TreeGeometry { seed: Some(5) },
            &mut pool,
            &|path| path.starts_with("trees\\"),
        )
        .expect("a synthetic definition generates");

        assert_eq!(cached.meshes.len(), 2, "bark and leaf cards");
        assert!(cached.collisions.is_empty());
        // The generated mesh authors no collider, and the model reads as a
        // classic-dialect one, so no architecture stand-in is synthesized.
        assert!(cached.collision_authoring.walk_through_by_authoring());
        assert_eq!(cached.speedtree_wind, None, "sway is TREE Phase 4");
        assert_eq!(cached.placement_root_billboard, None);
        assert!(cached.meshes.iter().all(|mesh| mesh.billboard_mode.is_none()));
    }

    #[test]
    fn the_seed_chooses_the_geometry_and_the_same_seed_gives_the_same_bytes() {
        let definition = byroredux_spt::synthetic_definition();
        let grow = |seed| {
            let mut pool = StringPool::new();
            import_generated_spt(
                &definition,
                "trees\\synth.spt",
                &record(&[1, 2]),
                TreeGeometry { seed: Some(seed) },
                &mut pool,
                &|path| path.starts_with("trees\\"),
            )
            .unwrap()
            .meshes[0]
                .positions
                .clone()
        };
        assert_eq!(grow(1), grow(1));
        assert_ne!(grow(1), grow(2));
    }

    #[test]
    fn a_definition_that_does_not_read_keeps_the_placeholder() {
        let mut pool = StringPool::new();
        let none = import_generated_spt(
            b"not an spt",
            "trees\\broken.spt",
            &record(&[1]),
            TreeGeometry { seed: Some(1) },
            &mut pool,
            &|_| true,
        );
        assert!(none.is_none(), "the caller imports the placeholder instead");
    }
    #[test]
    fn the_loose_route_grows_the_definition_only_with_the_setting_on() {
        let definition = byroredux_spt::synthetic_definition();
        let exists = |path: &str| path.starts_with("trees\\");
        let mut pool = StringPool::new();
        assert!(
            import_loose_spt(&world(false), &definition, "t.spt", None, &mut pool, &exists)
                .is_none(),
            "off: the placeholder billboard (TREE-GEN-027)"
        );
        let scene = import_loose_spt(
            &world(true),
            &definition,
            "t.spt",
            Some("\\Trees\\Leaves\\Synth.dds"),
            &mut pool,
            &exists,
        )
        .expect("a synthetic definition generates from its own seed");
        assert!(!scene.meshes.is_empty());
        assert!(scene.meshes.iter().all(|mesh| mesh.billboard_mode.is_none()));
        // Bytes that are not a definition keep the placeholder route.
        assert!(
            import_loose_spt(&world(true), b"junk", "t.spt", None, &mut pool, &exists).is_none()
        );
    }
}
