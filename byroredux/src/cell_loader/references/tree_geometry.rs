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
use std::sync::{mpsc, Arc};

use byroredux_core::ecs::{Resource, World};
use byroredux_core::string::StringPool;
use byroredux_plugin::esm::records::TreeRecord;
use byroredux_scripting::LoadOrderIdentity;
use byroredux_spt::generate::{LeafShape, Prepared, placement_seed};
use byroredux_spt::GrownVariant;

use super::import::spt_cached_import;
use crate::cell_loader::nif_import_registry::{CachedNifImport, NifImportRegistry};
use crate::cell_loader::FrameTimeBudget;
use crate::worker_pool::{Class, JobId, JobSpec, PoolHandle, WorkerPool, TREE_GROWTH};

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

/// What growing a cell's trees ahead of its apply needs of the world: present
/// only while the preview setting is on.
#[derive(Debug)]
pub(crate) struct TreePreview {
    identity: LoadOrderIdentity,
}

/// The snapshot a streaming request carries and an interior load grows from:
/// `None` with the preview off, or with no load order to take a placement's
/// identity from.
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

/// The variants a worker grew for the cell being applied, until its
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

/// One variant ready to grow: its definition read and its textures resolved,
/// so nothing is left to ask the archives.
struct VariantJob {
    key: String,
    prepared: Result<Prepared, String>,
    seed: Option<u32>,
}

impl VariantJob {
    /// Read `definition` for a record, or a loose file, whose `ICON` is `icon`.
    /// `exists` answers for a texture path under `textures\`.
    fn new(
        key: String,
        definition: &[u8],
        icon: Option<&str>,
        leaf: Option<LeafShape>,
        seed: Option<u32>,
        exists: &dyn Fn(&str) -> bool,
    ) -> Self {
        let icon = icon.map(|i| i.trim_start_matches(['\\', '/'])).filter(|i| !i.is_empty());
        Self { key, prepared: Prepared::new(definition, icon, leaf, exists), seed }
    }
}

/// The variants `references` (one cell's placements) will ask for: the same
/// record, seed and cache key the cell loader derives, so its cache miss finds
/// the result staged. A variant `is_cached` knows is not listed again.
fn variant_jobs(
    preview: &TreePreview,
    index: &byroredux_plugin::esm::records::EsmIndex,
    references: &[byroredux_plugin::esm::cell::PlacedRef],
    archives: &dyn TreeArchives,
    is_cached: &dyn Fn(&str) -> bool,
) -> Vec<VariantJob> {
    let mut jobs: HashMap<String, VariantJob> = HashMap::new();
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
        if is_cached(&key) || jobs.contains_key(&key) {
            continue;
        }
        let path = super::import::resolve_spt_model_path(&object.model_path, |p| {
            archives.has_definition(p)
        });
        let Some(definition) = archives.definition(&path) else {
            continue;
        };
        let job = VariantJob::new(
            key.clone(),
            &definition,
            Some(&record.leaf_texture),
            leaf_shape(record),
            geometry.seed,
            &|texture| archives.has_texture(texture),
        );
        jobs.insert(key, job);
    }
    jobs.into_values().collect()
}

/// Grow each job's variant. Needs neither the world nor the archives.
fn grow_jobs(jobs: Vec<VariantJob>) -> Vec<StagedVariant> {
    grow_jobs_with(jobs, byroredux_spt::grow_prepared)
}

/// [`grow_jobs`] with the generator as an argument. Each variant grows under its
/// own panic guard: a panic is staged as that key's failure, so its placements
/// keep the placeholder (TREE-GEN-010) instead of growing the same definition
/// and seed again on the main thread, and the other variants are unaffected
/// (#7756).
fn grow_jobs_with(
    jobs: Vec<VariantJob>,
    grow: impl Fn(Prepared, Option<u32>) -> Result<GrownVariant, String>,
) -> Vec<StagedVariant> {
    jobs.into_iter()
        .map(|VariantJob { key, prepared, seed }| {
            let grown = prepared.and_then(|prepared| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| grow(prepared, seed)))
                    .unwrap_or_else(|_| Err(format!("the generator panicked on seed {seed:?}")))
            });
            (key, grown)
        })
        .collect()
}

/// What one variant holds while it grows, as the job declares it. An estimate
/// from the generator's limits (TREE PRD §8.1: 16,000 vertices and 20,000
/// triangles), not a measured peak.
const VARIANT_BYTES: u64 = 4 << 20;

/// Grow `jobs` as one `tree_growth` job; the receiver gets the staged variants
/// when it ends, and disconnects if the job is dropped unrun.
fn grow_on_pool(
    pool: &PoolHandle,
    jobs: Vec<VariantJob>,
) -> Option<(JobId, mpsc::Receiver<Vec<StagedVariant>>)> {
    let (tx, rx) = mpsc::channel();
    let spec = JobSpec::new(VARIANT_BYTES * jobs.len() as u64);
    pool.spawn(TREE_GROWTH, spec, move |_| {
        let _ = tx.send(grow_jobs(jobs));
    })
    .map_err(|error| log::warn!("SPT: growth job refused: {error:?}"))
    .ok()
    .map(|id| (id, rx))
}

/// Grow one variant on the pool and wait for it (TREE-GEN-014): for a load
/// that staged none, the loose `--tree` route or a cache miss no worker
/// prepared. A world with no pool grows it here.
fn grow_waiting(world: &World, job: VariantJob) -> Result<GrownVariant, String> {
    let only = |staged: Vec<StagedVariant>| staged.into_iter().next().map(|(_, grown)| grown);
    // The pool's guard is released before the wait.
    let done = {
        let Some(pool) = world.try_resource::<WorkerPool>() else {
            return only(grow_jobs(vec![job])).expect("one job, one result");
        };
        let (id, done) = grow_on_pool(&pool, vec![job]).ok_or("the pool refused the growth job")?;
        pool.promote(id, Class::Visible);
        done
    };
    done.recv()
        .ok()
        .and_then(only)
        .unwrap_or_else(|| Err("the growth job did not finish".to_owned()))
}

/// Grow every variant a streamed cell asks for, for the cell-stream
/// coordinator (TREE-GEN-014): it reads the definitions here and waits for the
/// pool to grow them. Variants it gets none of are grown by their placements.
///
/// #7859 — `batch_keys` is the dispatch's memo, as for models (#3670): a key an
/// earlier cell of the same batch grew is skipped, and each key grown here is
/// added. The request's `cached_keys` snapshot is frozen when the whole radius
/// is queued, so without it every cell grew every variant it places again
/// (7,724 growths for 160 variants on Oblivion's default radius).
pub(crate) fn grow_cell_variants(
    preview: &TreePreview,
    index: &byroredux_plugin::esm::records::EsmIndex,
    references: &[byroredux_plugin::esm::cell::PlacedRef],
    archives: &dyn TreeArchives,
    cached_keys: &HashSet<String>,
    batch_keys: &mut HashSet<String>,
    pool: &PoolHandle,
) -> Vec<StagedVariant> {
    let jobs = variant_jobs(preview, index, references, archives, &|key| {
        cached_keys.contains(key) || batch_keys.contains(key)
    });
    if jobs.is_empty() {
        return Vec::new();
    }
    batch_keys.extend(jobs.iter().map(|job| job.key.clone()));
    grow_on_pool(pool, jobs)
        .and_then(|(_, grown)| grown.recv().ok())
        .unwrap_or_default()
}

/// An interior load's variants, growing on the pool (TREE-GEN-014). The load's
/// atomic prefix runs meanwhile; its reference pass starts once they are
/// staged.
pub(crate) struct GrowingTrees {
    done: mpsc::Receiver<Vec<StagedVariant>>,
    /// Received by [`Self::defers`] ahead of [`Self::stage`].
    ready: Option<Vec<StagedVariant>>,
}

impl GrowingTrees {
    /// Read the definitions `references` need here, where the archives are,
    /// and grow them on the pool. `None` when there is nothing to grow (the
    /// preview is off, or every variant is cached), and when no pool takes the
    /// job: each placement then asks for its own.
    pub(crate) fn start(
        world: &World,
        index: &byroredux_plugin::esm::records::EsmIndex,
        references: &[byroredux_plugin::esm::cell::PlacedRef],
        archives: &dyn TreeArchives,
    ) -> Option<Self> {
        let preview = preview_snapshot(world)?;
        let jobs = {
            let cache = world.try_resource::<NifImportRegistry>();
            variant_jobs(&preview, index, references, archives, &|key| {
                cache.as_ref().is_some_and(|cache| cache.get(key).is_some())
            })
        };
        if jobs.is_empty() {
            return None;
        }
        let pool = world.try_resource::<WorkerPool>()?;
        let (id, done) = grow_on_pool(&pool, jobs)?;
        // The load is waiting for these.
        pool.promote(id, Class::Visible);
        Some(Self { done, ready: None })
    }

    /// Whether the reference pass should wait for a later frame. A load with
    /// no frame budget never defers: [`Self::stage`] waits instead.
    pub(crate) fn defers(&mut self, budget: &FrameTimeBudget) -> bool {
        if !budget.is_limited() || self.ready.is_some() {
            return false;
        }
        match self.done.try_recv() {
            Ok(staged) => {
                self.ready = Some(staged);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        }
    }

    /// Stage the variants for the reference pass, waiting for them if need be.
    /// It takes the world mutably, so no ECS lock is held across the wait.
    pub(crate) fn stage(self, world: &mut World) {
        match self.ready.or_else(|| self.done.recv().ok()) {
            Some(staged) => {
                log::info!("SPT: {} variant(s) grown off the main thread", staged.len());
                world.insert_resource(GrownTreeVariants::new(staged));
            }
            // Each variant has its own guard in `grow_jobs`, so this is a
            // panic outside the generator, or a pool shutting down.
            None => log::warn!("SPT: the growth job did not finish; its placements grow their own"),
        }
    }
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

/// A cache miss's variant job.
fn placement_job(
    key: &str,
    definition: &[u8],
    record: &TreeRecord,
    geometry: TreeGeometry,
    texture_exists: &dyn Fn(&str) -> bool,
) -> VariantJob {
    VariantJob::new(
        key.to_owned(),
        definition,
        Some(&record.leaf_texture),
        leaf_shape(record),
        geometry.seed,
        texture_exists,
    )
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
        // Uploads in the pool's tree tier (TREE-GEN-032).
        true,
    )
}

/// The archives hold no definition at the path a placement resolved to.
pub(super) struct SptNotFound;

/// The cached model of one `.spt` placement whose key is not cached yet: the
/// variant a worker staged, else one grown on the pool now (TREE-GEN-014),
/// else the placeholder billboard (a variant that ends as a Fallback,
/// TREE-GEN-010, or no preview). A definition that does not parse still
/// draws the placeholder (`parse_and_import_spt` returns `Some` for every
/// input, #3078), so the answer is never `Ok(None)` in practice;
/// `Err(SptNotFound)` is a path no archive holds.
pub(super) fn import_spt_placement(
    world: &World,
    tex_provider: &crate::asset_provider::TextureProvider,
    tree_record: Option<&TreeRecord>,
    model_path: &str,
    geometry: Option<TreeGeometry>,
    cache_key: &str,
) -> Result<Option<Arc<CachedNifImport>>, SptNotFound> {
    let extract = || tex_provider.extract_mesh_exact(model_path).ok_or(SptNotFound);
    let mut grown = geometry.and_then(|_| take_staged(world, cache_key));
    let mut data = None;
    if grown.is_none()
        && let Some((geometry, record)) = geometry.zip(tree_record)
    {
        let definition = extract()?;
        let job = placement_job(cache_key, &definition, record, geometry, &|path| {
            tex_provider.has_texture(path)
        });
        grown = Some(grow_waiting(world, job));
        data = Some(definition);
    }
    if let Some(grown) = grown {
        let mut pool = world.resource_mut::<StringPool>();
        if let Some(imported) = import_staged_spt(grown, model_path, &mut pool) {
            return Ok(Some(imported));
        }
    }
    let data = match data {
        Some(data) => data,
        None => extract()?,
    };
    let mut pool = world.resource_mut::<StringPool>();
    // #3528 — the provider resolves TREE.ICON's bare filename against the
    // real archive layout.
    Ok(super::import::parse_and_import_spt(
        &data,
        model_path,
        tree_record,
        &mut pool,
        Some(tex_provider),
    ))
}

/// The vertices, indices and meshes `cached` would add to the geometry pool:
/// its meshes not already resident under `key`.
fn upload_cost(
    registry: &byroredux_renderer::MeshRegistry,
    cached: &CachedNifImport,
    key: &str,
) -> (usize, usize, usize) {
    cached
        .meshes
        .iter()
        .enumerate()
        .filter(|(index, _)| !registry.is_cached(key, *index as u32))
        .fold((0, 0, 0), |(v, i, m), (_, mesh)| {
            (v + mesh.positions.len(), i + mesh.indices.len(), m + 1)
        })
}

/// TREE-GEN-032 — a generated variant the pool has no room for is drawn as
/// its placeholder, so no tree upload is ever refused for want of room: the
/// variant's cost is checked against the tree tier before the spawn, and the
/// placeholder (cached under its own key) takes its place. A variant that
/// would carry the resident trees past their cap (TREE-GEN-024) is drawn the
/// same way. Each is counted by its reason. Anything else, or a variant that
/// fits, passes unchanged.
#[allow(clippy::too_many_arguments)] // The placement's lookup context: each argument is the caller's own.
pub(super) fn placeholder_if_no_room(
    world: &World,
    registry: &mut byroredux_renderer::MeshRegistry,
    accum: &mut super::RefLoadAccum,
    tex_provider: &crate::asset_provider::TextureProvider,
    tree_record: Option<&TreeRecord>,
    record_model_path: &str,
    model_path: &str,
    tree_form_id: u32,
    key: String,
    cached: Arc<CachedNifImport>,
) -> (String, Arc<CachedNifImport>) {
    if !cached.generated_tree {
        return (key, cached);
    }
    let (vertices, indices, meshes) = upload_cost(registry, &cached, &key);
    let fit = registry.tree_upload_fit(vertices, indices, meshes);
    if vertices == 0 || fit == byroredux_renderer::TreeFit::Fits {
        return (key, cached);
    }
    registry.note_tree_left_without_geometry(fit);
    log::debug!(
        "SPT '{model_path}' draws the placeholder: {vertices} vertices / {indices} indices \
         {} (TREE-GEN-032, 024)",
        match fit {
            byroredux_renderer::TreeFit::OverCap => "would pass the resident tree cap",
            _ => "do not fit the tree tier",
        }
    );
    let placeholder_key =
        super::super::nif_import_registry::spt_cache_key(record_model_path, tree_form_id);
    let placeholder = if let Some(entry) = accum.pending_new.get(&placeholder_key).cloned() {
        entry
    } else if let Some(entry) =
        world.resource::<super::super::nif_import_registry::NifImportRegistry>().get(&placeholder_key).cloned()
    {
        accum.pending_hits.insert(placeholder_key.clone());
        entry
    } else {
        let imported = tex_provider.extract_mesh_exact(model_path).and_then(|data| {
            let mut pool = world.resource_mut::<StringPool>();
            super::import::parse_and_import_spt(&data, model_path, tree_record, &mut pool, Some(tex_provider))
        });
        accum.this_call_misses += 1;
        accum.pending_new.insert(placeholder_key.clone(), imported.clone());
        imported
    };
    match placeholder {
        Some(placeholder) => (placeholder_key, placeholder),
        // No placeholder either: the variant goes to the upload, which the
        // tree tier refuses.
        None => (key, cached),
    }
}

/// The loose `--tree` route's variant: the definition grown from its own main
/// seed on the pool (TREE-GEN-014), its foliage taken from `icon` (a loose file
/// has no `TREE` record to name one). `None` is the placeholder: the preview
/// setting is off, or the variant is a Fallback (TREE-GEN-010). `exists`
/// answers for a path under `textures\`.
pub(crate) fn import_loose_spt(
    world: &World,
    definition: &[u8],
    label: &str,
    icon: Option<&str>,
    exists: &dyn Fn(&str) -> bool,
) -> Option<byroredux_nif::import::ImportedScene> {
    if !crate::setting_bool(world, TREE_GEOMETRY_PREVIEW_SETTING_ID, false) {
        return None;
    }
    let job = VariantJob::new(label.to_owned(), definition, icon, None, None, exists);
    let grown = grow_waiting(world, job);
    match grown.and_then(|grown| grown.import(&mut world.resource_mut::<StringPool>())) {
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
        world.insert_resource(StringPool::new());
        world
    }

    /// A cache miss as [`import_spt_placement`] runs it, without the archives.
    fn import_unstaged(
        world: &World,
        definition: &[u8],
        record: &TreeRecord,
        seed: u32,
        exists: &dyn Fn(&str) -> bool,
    ) -> Option<Arc<CachedNifImport>> {
        let geometry = TreeGeometry { seed: Some(seed) };
        let job = placement_job("key", definition, record, geometry, exists);
        let grown = grow_waiting(world, job);
        import_staged_spt(grown, "trees\\synth.spt", &mut world.resource_mut::<StringPool>())
    }

    /// How many tree growth jobs `world`'s pool has been given.
    fn growth_jobs(world: &World) -> u64 {
        let pool = world.resource::<WorkerPool>();
        pool.kind_reports().iter().map(|kind| kind.submitted).sum()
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
        let cached = import_unstaged(&world(true), &definition, &record(&[5]), 5, &|path| {
            path.starts_with("trees\\")
        })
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
            import_unstaged(&world(true), &definition, &record(&[1, 2]), seed, &|path| {
                path.starts_with("trees\\")
            })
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
        let none = import_unstaged(&world(true), b"not an spt", &record(&[1]), 1, &|_| true);
        assert!(none.is_none(), "the caller imports the placeholder instead");
    }

    /// TREE-GEN-014 — a variant no worker staged is grown by the pool, on the
    /// loose route and on a cache miss, and is the same variant either way.
    #[test]
    fn an_unstaged_variant_is_grown_by_the_pool() {
        let definition = byroredux_spt::synthetic_definition();
        let exists = |path: &str| path.starts_with("trees\\");
        let mut pooled = world(true);
        pooled.insert_resource(WorkerPool::default());

        let scene = import_loose_spt(&pooled, &definition, "t.spt", None, &exists).unwrap();
        assert_eq!(growth_jobs(&pooled), 1, "the loose route");
        let cached = import_unstaged(&pooled, &definition, &record(&[5]), 5, &exists).unwrap();
        assert_eq!(growth_jobs(&pooled), 2, "a cache miss");

        let here = world(true);
        assert_eq!(
            import_loose_spt(&here, &definition, "t.spt", None, &exists).unwrap().meshes[0].positions,
            scene.meshes[0].positions
        );
        assert_eq!(
            import_unstaged(&here, &definition, &record(&[5]), 5, &exists).unwrap().meshes[0].positions,
            cached.meshes[0].positions
        );
    }
    #[test]
    fn the_loose_route_grows_the_definition_only_with_the_setting_on() {
        let definition = byroredux_spt::synthetic_definition();
        let exists = |path: &str| path.starts_with("trees\\");
        assert!(
            import_loose_spt(&world(false), &definition, "t.spt", None, &exists).is_none(),
            "off: the placeholder billboard (TREE-GEN-027)"
        );
        let scene = import_loose_spt(
            &world(true),
            &definition,
            "t.spt",
            Some("\\Trees\\Leaves\\Synth.dds"),
            &exists,
        )
        .expect("a synthetic definition generates from its own seed");
        assert!(!scene.meshes.is_empty());
        assert!(scene.meshes.iter().all(|mesh| mesh.billboard_mode.is_none()));
        // Bytes that are not a definition keep the placeholder route.
        assert!(import_loose_spt(&world(true), b"junk", "t.spt", None, &exists).is_none());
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
                alternate_textures: Vec::new(),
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
        let pool = WorkerPool::default();

        let staged = grow_cell_variants(&preview(&world), &index, &refs, &archives, &HashSet::new(), &mut HashSet::new(), &pool);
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
        let again = grow_cell_variants(&preview(&world), &index, &refs, &archives, &cached, &mut HashSet::new(), &pool);
        assert_eq!(again.len(), expected.len() - 1);

        // #7859 — the next cell of the same dispatch, placing the same variants, grows none of them again.
        let mut batch = HashSet::new();
        let first = grow_cell_variants(&preview(&world), &index, &refs, &archives, &HashSet::new(), &mut batch, &pool);
        assert_eq!(first.len(), expected.len());
        assert_eq!(batch, expected, "the memo records what this cell grew");
        let next = grow_cell_variants(&preview(&world), &index, &refs, &archives, &HashSet::new(), &mut batch, &pool);
        assert!(next.is_empty(), "an earlier cell of the batch grew them");
    }

    #[test]
    fn the_worker_leaves_a_model_that_is_not_a_definition_alone() {
        let world = world(true);
        let index = cell_index("trees\\bush.nif");
        let archives = OneTree(byroredux_spt::synthetic_definition());
        let pool = WorkerPool::default();
        assert!(
            grow_cell_variants(&preview(&world), &index, &placements(), &archives, &HashSet::new(), &mut HashSet::new(), &pool)
                .is_empty()
        );
        assert_eq!(pool.kind_reports().iter().map(|k| k.submitted).sum::<u64>(), 0, "nothing to grow, no job");
    }

    /// An interior load's job stages the keys the streaming coordinator would,
    /// and there is no job with nothing to grow: every variant cached, or
    /// the preview off (TREE-GEN-014, -027).
    #[test]
    fn an_interior_loads_job_stages_what_the_worker_would() {
        let mut world = world(true);
        world.insert_resource(NifImportRegistry::new());
        world.insert_resource(WorkerPool::default());
        let index = cell_index("trees\\synth.spt");
        let refs = placements();
        let archives = OneTree(byroredux_spt::synthetic_definition());
        let pool = WorkerPool::default();
        let keys: Vec<String> =
            grow_cell_variants(&preview(&world), &index, &refs, &archives, &HashSet::new(), &mut HashSet::new(), &pool)
                .into_iter()
                .map(|(key, _)| key)
                .collect();

        GrowingTrees::start(&world, &index, &refs, &archives)
            .expect("variants to grow")
            .stage(&mut world);
        assert_eq!(world.resource::<GrownTreeVariants>().0.len(), keys.len());
        for key in &keys {
            assert!(take_staged(&world, key).expect("staged under the loader's key").is_ok());
        }

        for key in &keys {
            let _evicted = world.resource_mut::<NifImportRegistry>().insert(key.clone(), None);
        }
        assert!(GrowingTrees::start(&world, &index, &refs, &archives).is_none(), "all cached");
        let off = self::world(false);
        assert!(GrowingTrees::start(&off, &index, &refs, &archives).is_none(), "preview off");
    }

    /// A load with a frame budget leaves an unfinished job for a later frame;
    /// a load without one must finish in the call, so it never defers. A job
    /// dropped unrun does not defer either: the placements grow their own.
    #[test]
    fn only_a_budgeted_load_defers_for_an_unfinished_job() {
        let (tx, done) = mpsc::channel();
        let mut trees = GrowingTrees { done, ready: None };
        let budgeted = FrameTimeBudget::until(std::time::Instant::now());
        assert!(trees.defers(&budgeted));
        assert!(!trees.defers(&FrameTimeBudget::unlimited()));
        tx.send(Vec::new()).unwrap();
        assert!(!trees.defers(&budgeted), "finished: the reference pass starts");
        assert!(trees.ready.is_some(), "and the result is kept for `stage`");

        let (tx, done) = mpsc::channel::<Vec<StagedVariant>>();
        drop(tx);
        assert!(!GrowingTrees { done, ready: None }.defers(&budgeted));
    }

    /// #7756 — a variant whose generation panics is staged as its failure, so
    /// no placement grows it again, and the rest of the batch still grows.
    #[test]
    fn a_panicking_variant_is_staged_as_failed_and_the_rest_still_grow() {
        let definition = byroredux_spt::synthetic_definition();
        let job = |key: &str, seed| VariantJob {
            key: key.to_owned(),
            prepared: Prepared::new(&definition, Some("Leaves.dds"), None, &|_| true),
            seed: Some(seed),
        };
        let staged = grow_jobs_with(vec![job("a", 1), job("b", 2), job("c", 3)], |p, seed| {
            assert_ne!(seed, Some(2), "injected generator panic");
            byroredux_spt::grow_prepared(p, seed)
        });
        let grown: Vec<(&str, bool)> =
            staged.iter().map(|(key, grown)| (key.as_str(), grown.is_ok())).collect();
        assert_eq!(grown, [("a", true), ("b", false), ("c", true)]);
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
    /// TREE-GEN-032 — a variant the tree tier has no room for draws its
    /// placeholder under the placeholder's key, and is counted; one that fits,
    /// or any other model, passes unchanged.
    #[test]
    fn a_variant_with_no_room_draws_its_placeholder() {
        let definition = byroredux_spt::synthetic_definition();
        let variant =
            import_unstaged(&self::world(true), &definition, &record(&[5]), 5, &|_| true).unwrap();
        assert!(variant.generated_tree);
        let mut pool = StringPool::new();
        let placeholder =
            super::super::import::parse_and_import_spt(&definition, "trees\\synth.spt", None, &mut pool, None)
                .unwrap();
        assert!(!placeholder.generated_tree);

        let mut world = World::new();
        world.insert_resource(super::super::super::nif_import_registry::NifImportRegistry::new());
        world.insert_resource(StringPool::new());
        let provider = crate::asset_provider::TextureProvider::new();
        let placeholder_key =
            super::super::super::nif_import_registry::spt_cache_key("trees\\synth.spt", 0x17fc);
        let variant_key = "trees\\synth.spt|variant".to_owned();
        let run = |registry: &mut byroredux_renderer::MeshRegistry, cached: Arc<CachedNifImport>| {
            let mut accum = super::super::RefLoadAccum::new();
            accum.pending_new.insert(placeholder_key.clone(), Some(placeholder.clone()));
            placeholder_if_no_room(
                &world,
                registry,
                &mut accum,
                &provider,
                None,
                "trees\\synth.spt",
                "trees\\synth.spt",
                0x17fc,
                variant_key.clone(),
                cached,
            )
            .0
        };

        let mut roomy = byroredux_renderer::MeshRegistry::new();
        assert_eq!(run(&mut roomy, variant.clone()), variant_key, "it fits");
        assert_eq!(roomy.tree_geometry_refusals(), 0);

        // A props' bound as large as the pool leaves trees no room at all.
        let mut full = byroredux_renderer::MeshRegistry::new();
        full.set_pool_reserve(byroredux_renderer::PoolReserve {
            prop_vertices: usize::MAX / 4,
            prop_indices: usize::MAX / 4,
            ..full.pool_reserve()
        });
        assert_eq!(run(&mut full, variant.clone()), placeholder_key);
        assert_eq!(full.tree_geometry_refusals(), 1);

        // A resident-tree cap already spent (TREE-GEN-024) draws the
        // placeholder too, counted apart from the pool's refusals.
        let mut capped = byroredux_renderer::MeshRegistry::new();
        capped.set_blas_charge(byroredux_renderer::BlasCharge {
            fixed: byroredux_renderer::TREE_RESIDENT_BYTE_CAP,
            per_triangle: 0.0,
        });
        assert_eq!(run(&mut capped, variant.clone()), placeholder_key);
        assert_eq!((capped.tree_cap_refusals(), capped.tree_geometry_refusals()), (1, 0));
        assert_eq!(
            run(&mut full, placeholder.clone()),
            variant_key,
            "a model that is not a generated variant passes unchanged"
        );
    }
}
