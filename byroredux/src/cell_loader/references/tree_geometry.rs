//! Generated `.spt` tree geometry in the cell loader (TREE PRD Phase 2,
//! `docs/engine/exal-trees.md` §4).
//!
//! The preview setting ([`TREE_GEOMETRY_PREVIEW_SETTING_ID`]) is off by
//! default, and with it off every `.spt` placement draws the placeholder
//! billboard exactly as before (TREE-GEN-027). With it on, a placement draws a
//! variant grown from its record's definition and one of the record's seeds
//! (TREE-GEN-015); a variant that ends as a Fallback keeps the placeholder
//! (TREE-GEN-010).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use byroredux_core::ecs::{Resource, World};
use byroredux_core::string::StringPool;
use byroredux_plugin::esm::records::TreeRecord;
use byroredux_scripting::LoadOrderIdentity;
use byroredux_spt::generate::{LeafShape, placement_seed};
use byroredux_spt::GrownVariant;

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
    let identity = world.try_resource::<LoadOrderIdentity>()?;
    geometry_for(&identity, record, form_id)
}

/// What the placement `form_id` asks of the generator. The placement's stable
/// identity is its plugin and plugin-local object ID: the stored FormID is
/// load-order global and must not be hashed (TREE PRD §4.3), so without the
/// load order a placement is not grown at all.
fn geometry_for(
    identity: &LoadOrderIdentity,
    record: &TreeRecord,
    form_id: u32,
) -> Option<TreeGeometry> {
    let pair = identity.pair(form_id)?;
    Some(TreeGeometry {
        seed: placement_seed(&record.seeds, pair.plugin.0, pair.local.0),
    })
}

/// What a streaming worker needs of the main thread to grow a cell's trees
/// ahead of its apply: present only while the preview setting is on.
#[derive(Debug)]
pub(crate) struct TreePreview {
    identity: LoadOrderIdentity,
}

/// The snapshot a worker request carries: `None` with the preview off, or with
/// no load order to take a placement's identity from.
pub(crate) fn preview_snapshot(world: &World) -> Option<Arc<TreePreview>> {
    if !crate::setting_bool(world, TREE_GEOMETRY_PREVIEW_SETTING_ID, false) {
        return None;
    }
    let identity = world.try_resource::<LoadOrderIdentity>()?.clone();
    Some(Arc::new(TreePreview { identity }))
}

/// A variant a worker grew, or why it did not: the cache key it will be
/// imported under (TREE-GEN-021).
pub(crate) type StagedVariant = (String, Result<GrownVariant, String>);

/// The variants a streaming worker grew for the cell being applied, until its
/// placements take them. One apply runs at a time, so a new payload replaces
/// whatever the last cell left; an entry no placement takes is dropped with it.
#[derive(Default)]
pub(crate) struct GrownTreeVariants(HashMap<String, Result<GrownVariant, String>>);

impl Resource for GrownTreeVariants {}

impl GrownTreeVariants {
    pub(crate) fn new(staged: Vec<StagedVariant>) -> Self {
        Self(staged.into_iter().collect())
    }

    fn take(&mut self, key: &str) -> Option<Result<GrownVariant, String>> {
        self.0.remove(key)
    }
}

/// What growing a cell's trees reads from the archives.
pub(crate) trait TreeArchives {
    /// Whether `path` is a definition's exact archive key.
    fn has_definition(&self, path: &str) -> bool;
    /// The bytes of the definition at an exact archive key.
    fn definition(&self, path: &str) -> Option<Vec<u8>>;
    /// Whether a texture exists, `path` relative to `textures\`.
    fn has_texture(&self, path: &str) -> bool;
}

impl TreeArchives for crate::asset_provider::TextureProvider {
    fn has_definition(&self, path: &str) -> bool {
        self.has_mesh_exact(path)
    }
    fn definition(&self, path: &str) -> Option<Vec<u8>> {
        self.extract_mesh_exact(path)
    }
    fn has_texture(&self, path: &str) -> bool {
        crate::asset_provider::TextureProvider::has_texture(self, path)
    }
}

/// Grow every variant `references` (one cell's placements) will ask for, on the
/// worker thread (TREE-GEN-014): the same record, seed and cache key the cell
/// loader derives, so its cache miss finds the result staged. A variant whose
/// key is already cached is not grown again.
pub(crate) fn grow_cell_variants(
    preview: &TreePreview,
    index: &byroredux_plugin::esm::records::EsmIndex,
    references: &[byroredux_plugin::esm::cell::PlacedRef],
    archives: &dyn TreeArchives,
    cached_keys: &HashSet<String>,
) -> Vec<StagedVariant> {
    let mut staged: HashMap<String, Result<GrownVariant, String>> = HashMap::new();
    for placement in references {
        let Some(object) = index.cells.statics.get(&placement.base_form_id) else {
            continue;
        };
        if !crate::streaming::is_spt_model_path(&object.model_path) {
            continue;
        }
        let Some(record) = index.trees.get(&placement.base_form_id) else {
            continue;
        };
        let Some(geometry) = geometry_for(&preview.identity, record, placement.form_id) else {
            continue;
        };
        let key = super::super::nif_import_registry::spt_geometry_cache_key(
            &object.model_path,
            placement.base_form_id,
            geometry.seed,
        );
        if cached_keys.contains(&key) || staged.contains_key(&key) {
            continue;
        }
        let path = super::import::resolve_spt_model_path(&object.model_path, |p| {
            archives.has_definition(p)
        });
        let Some(definition) = archives.definition(&path) else {
            continue;
        };
        let grown = byroredux_spt::grow_variant(
            &definition,
            Some(record.leaf_texture.trim_start_matches(['\\', '/'])).filter(|i| !i.is_empty()),
            leaf_shape(record),
            geometry.seed,
            &|texture| archives.has_texture(texture),
        );
        staged.insert(key, grown);
    }
    staged.into_iter().collect()
}

/// The variant a worker staged for `key`, taken out of the stage.
pub(super) fn take_staged(world: &World, key: &str) -> Option<Result<GrownVariant, String>> {
    world.try_resource_mut::<GrownTreeVariants>()?.take(key)
}

/// A staged variant as the cell loader's cached model; `None` when it is a
/// Fallback, which keeps the placeholder (TREE-GEN-010).
pub(super) fn import_staged_spt(
    grown: Result<GrownVariant, String>,
    label: &str,
    pool: &mut StringPool,
) -> Option<Arc<CachedNifImport>> {
    match grown.and_then(|grown| grown.import(pool)) {
        Ok(variant) => Some(cached_variant(variant, label)),
        Err(reason) => {
            log::warn!("SPT '{label}' draws the placeholder: {reason}");
            None
        }
    }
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
    Some(cached_variant(variant, label))
}

/// A grown variant as the cached import every placement shares.
fn cached_variant(variant: byroredux_spt::GeneratedVariant, label: &str) -> Arc<CachedNifImport> {
    for reason in &variant.reasons {
        log::debug!("SPT '{label}' seed {:#x} is {:?}: {reason}", variant.seed, variant.outcome);
    }
    spt_cached_import(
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
    )
}

/// The archives hold no definition at the path a placement resolved to.
pub(super) struct SptNotFound;

/// The cached model of one `.spt` placement whose key is not cached yet: the
/// variant a streaming worker staged (TREE-GEN-014), else one grown here, else
/// the placeholder billboard (a variant that ends as a Fallback, TREE-GEN-010,
/// or no preview). `Ok(None)` is a definition that does not parse, cached
/// negatively like any other model.
pub(super) fn import_spt_placement(
    world: &World,
    tex_provider: &crate::asset_provider::TextureProvider,
    tree_record: Option<&TreeRecord>,
    model_path: &str,
    geometry: Option<TreeGeometry>,
    cache_key: &str,
) -> Result<Option<Arc<CachedNifImport>>, SptNotFound> {
    let staged = geometry.and_then(|_| take_staged(world, cache_key));
    let staged_failed = match staged {
        Some(grown) => {
            let imported = {
                let mut pool = world.resource_mut::<StringPool>();
                import_staged_spt(grown, model_path, &mut pool)
            };
            if imported.is_some() {
                return Ok(imported);
            }
            true
        }
        None => false,
    };
    let data = tex_provider.extract_mesh_exact(model_path).ok_or(SptNotFound)?;
    let mut pool = world.resource_mut::<StringPool>();
    Ok(geometry
        .zip(tree_record)
        .filter(|_| !staged_failed)
        .and_then(|(geometry, record)| {
            import_generated_spt(
                &data,
                model_path,
                record,
                geometry,
                &mut pool,
                &|path| tex_provider.has_texture(path),
            )
        })
        // #3528 — the provider resolves TREE.ICON's bare filename against the
        // real archive layout.
        .or_else(|| {
            super::import::parse_and_import_spt(
                &data,
                model_path,
                tree_record,
                &mut pool,
                Some(tex_provider),
            )
        }))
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
    /// Archives holding one definition, with every texture present.
    struct OneTree(Vec<u8>);

    impl TreeArchives for OneTree {
        fn has_definition(&self, path: &str) -> bool {
            path == "trees\\synth.spt"
        }
        fn definition(&self, path: &str) -> Option<Vec<u8>> {
            self.has_definition(path).then(|| self.0.clone())
        }
        fn has_texture(&self, _: &str) -> bool {
            true
        }
    }

    fn cell_index(model: &str) -> byroredux_plugin::esm::records::EsmIndex {
        let mut index = byroredux_plugin::esm::records::EsmIndex::default();
        index.cells.statics.insert(
            0x17fc,
            byroredux_plugin::esm::cell::StaticObject {
                form_id: 0x17fc,
                editor_id: "Tree".to_owned(),
                model_path: model.to_owned(),
                record_type: byroredux_plugin::record::RecordType::TREE,
                light_data: None,
                addon_data: None,
                has_script: false,
                script_instance: None,
                script_form_id: 0,
                visible_when_distant: false,
                destruction: None,
                door: None,
            },
        );
        index.trees.insert(0x17fc, record(&[11, 22, 33, 44]));
        index
    }

    fn placements() -> Vec<byroredux_plugin::esm::cell::PlacedRef> {
        (0..32)
            .map(|n| {
                byroredux_plugin::esm::cell::PlacedRef::at(0x2000 + n, 0x17fc, [0.0; 3], [0.0; 3])
            })
            .collect()
    }

    fn preview(world: &World) -> TreePreview {
        TreePreview { identity: world.try_resource::<LoadOrderIdentity>().unwrap().clone() }
    }

    /// The worker stages under the key the cell loader looks the placement up
    /// by, one entry per seed the cell's placements use (TREE-GEN-014, -015,
    /// -021), and a key already in the cache is not grown again.
    #[test]
    fn the_worker_stages_each_placements_variant_under_the_loaders_key() {
        let world = world(true);
        let index = cell_index("trees\\synth.spt");
        let refs = placements();
        let archives = OneTree(byroredux_spt::synthetic_definition());

        let staged = grow_cell_variants(&preview(&world), &index, &refs, &archives, &HashSet::new());
        let expected: HashSet<String> = refs
            .iter()
            .map(|r| {
                let seed = requested(&world, index.trees.get(&0x17fc), r.form_id).unwrap().seed;
                super::super::super::nif_import_registry::spt_geometry_cache_key("trees\\synth.spt", 0x17fc, seed)
            })
            .collect();
        let keys: HashSet<String> = staged.iter().map(|(key, _)| key.clone()).collect();
        assert_eq!(keys, expected);
        assert!(expected.len() > 1, "placements spread over the record's seeds");
        assert_eq!(staged.len(), expected.len(), "one variant per key, not per placement");
        assert!(staged.iter().all(|(_, grown)| grown.is_ok()));

        let cached: HashSet<String> = expected.iter().take(1).cloned().collect();
        let again = grow_cell_variants(&preview(&world), &index, &refs, &archives, &cached);
        assert_eq!(again.len(), expected.len() - 1);
    }

    #[test]
    fn the_worker_leaves_a_model_that_is_not_a_definition_alone() {
        let world = world(true);
        let index = cell_index("trees\\bush.nif");
        let archives = OneTree(byroredux_spt::synthetic_definition());
        assert!(
            grow_cell_variants(&preview(&world), &index, &placements(), &archives, &HashSet::new())
                .is_empty()
        );
    }

    /// The main thread takes a staged variant once, imports it as the cached
    /// model, and a Fallback keeps the placeholder.
    #[test]
    fn a_staged_variant_is_taken_once_and_a_fallback_keeps_the_placeholder() {
        let definition = byroredux_spt::synthetic_definition();
        let grown = byroredux_spt::grow_variant(&definition, Some("Leaves.dds"), None, Some(5), &|_| true);
        let world = {
            let mut world = World::new();
            world.insert_resource(GrownTreeVariants::new(vec![
                ("ok".to_owned(), grown),
                ("bad".to_owned(), Err("seed 0x1: no trunk".to_owned())),
            ]));
            world
        };
        let mut pool = StringPool::new();

        let ok = take_staged(&world, "ok").expect("staged");
        let cached = import_staged_spt(ok, "trees\\synth.spt", &mut pool).expect("imports");
        assert_eq!(cached.meshes.len(), 2);
        assert!(take_staged(&world, "ok").is_none(), "taken once");
        assert!(take_staged(&World::new(), "ok").is_none(), "no stage, no variant");

        let bad = take_staged(&world, "bad").expect("staged");
        assert!(import_staged_spt(bad, "trees\\synth.spt", &mut pool).is_none());
    }
}
