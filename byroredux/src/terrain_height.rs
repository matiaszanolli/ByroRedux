//! Per-terrain-layer height maps: background generation and GPU hand-off
//! (#6195).
//!
//! A terrain layer's height map is generated once per source texture
//! (`asset_provider::terrain_height` picks the source and caches the result on
//! disk) as a `terrain_height` job of the engine's worker pool, never on the
//! main thread. Terrain spawn
//! binds every map that is already available; a lane whose map is still being
//! generated starts at 0 ("no height") and [`apply_ready_heights`] patches it
//! into the live tile the frame its map lands. Each patched handle is owned by
//! the tile record, so the ordinary cell-unload release
//! (`GpuTerrainTile::texture_indices`) drops it with the rest.
//!
//! A map still being made holds its room in the texture budget (#7798), so no
//! mip promotion is planned into bytes that are about to arrive.

use std::collections::HashMap;

use byroredux_core::ecs::{Resource, World};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_renderer::shader_constants::TERRAIN_SPLAT_LAYERS;
use byroredux_renderer::{TextureColorSpace, TextureRegistry, VulkanContext};

use crate::asset_provider::terrain_height::{
    default_cache_dir, normal_map_green, run_job, CachedHeight, HeightJob, LayerHeightSources,
    FOOTPRINT_BYTES,
};
use crate::asset_provider::TextureProvider;
use crate::components::{TerrainLayerHeights, TerrainTileSlot};
use crate::worker_pool::{Finished, JobCtx, JobId, JobSpec, Outcome, WorkerPool, TERRAIN_HEIGHT};

/// Where the room of a map still being made is held (TXS-BUD-002): the
/// texture registry, or a stand-in under test.
pub(crate) trait PendingRoom {
    fn hold(&mut self, key: &str, bytes: u64);
    fn release(&mut self, key: &str);
}

impl PendingRoom for TextureRegistry {
    fn hold(&mut self, key: &str, bytes: u64) {
        self.expect_whole_bytes(key, bytes);
    }

    fn release(&mut self, key: &str) {
        self.settle_expected_whole(key);
    }
}

/// The room one pending map holds: the largest map generation writes. The job
/// reads its own source, so the real size is not known at submit.
fn pending_map_bytes() -> u64 {
    let edge = byroredux_terrain_height::MAX_EDGE as u64;
    byroredux_terrain_height::bc4::chain_bytes(edge, edge, usize::MAX)
}

fn room_key(job: JobId) -> String {
    format!("terrain_height:{job:?}")
}

/// Where a layer's map stands this session.
#[derive(Debug, Clone)]
pub(crate) enum HeightState {
    Pending,
    Ready(CachedHeight),
    Failed(String),
}

/// Session state for every layer source seen so far.
pub(crate) struct TerrainHeightService {
    cache_dir: std::path::PathBuf,
    states: HashMap<LayerHeightSources, HeightState>,
    /// The sources of each job the pool has not handed back.
    jobs: HashMap<JobId, LayerHeightSources>,
}
impl Resource for TerrainHeightService {}

impl TerrainHeightService {
    pub(crate) fn new(cache_dir: std::path::PathBuf) -> Self {
        Self {
            cache_dir,
            states: HashMap::new(),
            jobs: HashMap::new(),
        }
    }

    pub(crate) fn state(&self, sources: &LayerHeightSources) -> Option<&HeightState> {
        self.states.get(sources)
    }

    /// The map for `sources` if it is ready; otherwise make sure a job is
    /// queued for it and return `None`.
    pub(crate) fn request(
        &mut self,
        pool: &WorkerPool,
        sources: &LayerHeightSources,
        game: GameKind,
        tex_provider: &TextureProvider,
        room: &mut impl PendingRoom,
    ) -> Option<CachedHeight> {
        match self.states.get(sources) {
            Some(HeightState::Ready(cached)) => return Some(cached.clone()),
            Some(_) => return None,
            None => {}
        }
        let job = HeightJob {
            sources: sources.clone(),
            green: normal_map_green(game),
            archives: tex_provider.texture_archive_snapshot(),
            cache_dir: self.cache_dir.clone(),
        };
        self.submit(pool, room, sources.clone(), move || run_job(&job));
        None
    }

    fn submit(
        &mut self,
        pool: &WorkerPool,
        room: &mut impl PendingRoom,
        sources: LayerHeightSources,
        job: impl FnOnce() -> Result<CachedHeight, String> + Send + 'static,
    ) {
        let spec = JobSpec::new(FOOTPRINT_BYTES);
        match pool.submit(TERRAIN_HEIGHT, spec, move |_: &JobCtx| job()) {
            Ok(id) => {
                room.hold(&room_key(id), pending_map_bytes());
                self.states.insert(sources.clone(), HeightState::Pending);
                self.jobs.insert(id, sources);
            }
            // The kind is declared in `KINDS`; a refusal is a build that dropped it.
            Err(e) => debug_assert!(false, "the terrain_height kind is declared: {e:?}"),
        }
    }

    /// Fold finished jobs into the state map; returns the ones now ready. A job
    /// that panicked (it extracts and decodes archive bytes, #6233) leaves its
    /// layer `Failed`, which renders without height. Every job taken back gives
    /// up its room: the caller queues the ready maps before the next budget
    /// pass, and nothing is coming for the rest.
    fn drain(
        &mut self,
        pool: &WorkerPool,
        room: &mut impl PendingRoom,
    ) -> Vec<(LayerHeightSources, CachedHeight)> {
        let mut finished = Vec::new();
        pool.apply(TERRAIN_HEIGHT, |f: Finished<Result<CachedHeight, String>>| finished.push(f));
        let mut ready = Vec::new();
        for job in finished {
            let Some(sources) = self.jobs.remove(&job.id) else {
                continue;
            };
            room.release(&room_key(job.id));
            let result = match job.outcome {
                Outcome::Done(result) => result,
                Outcome::Failed => Err("height job panicked".to_string()),
            };
            match result {
                Ok(cached) => {
                    log::debug!(
                        target: "engine::terrain_height",
                        "height ready: {} ({:?}, relief {:.1})",
                        cached.source_path,
                        cached.meta.source,
                        cached.meta.relief
                    );
                    self.states
                        .insert(sources.clone(), HeightState::Ready(cached.clone()));
                    ready.push((sources, cached));
                }
                Err(reason) => {
                    log::warn!(target: "engine::terrain_height", "no height map for {sources:?}: {reason}");
                    self.states.insert(sources, HeightState::Failed(reason));
                }
            }
        }
        ready
    }
}

/// Bind `cached` as a texture: the registry's live entry if there is one
/// (refcount bump), else the cached `.dds` enqueued for the next upload flush.
/// Heights are data, so linear; terrain tiles, so wrap (`clamp_mode` 3).
pub(crate) fn acquire_height_texture(ctx: &mut VulkanContext, cached: &CachedHeight) -> u32 {
    if let Some(handle) = ctx
        .texture_registry
        .acquire_by_path_with_clamp_and_color_space(
            &cached.registry_key,
            3,
            TextureColorSpace::Linear,
        )
    {
        return handle;
    }
    let bytes = match std::fs::read(&cached.dds_path) {
        Ok(bytes) => bytes,
        Err(e) => {
            log::warn!(target: "engine::terrain_height", "read {}: {e}", cached.dds_path.display());
            return 0;
        }
    };
    match ctx.texture_registry.enqueue_dds_with_clamp_and_color_space(
        &ctx.device,
        &cached.registry_key,
        bytes,
        3,
        TextureColorSpace::Linear,
    ) {
        Ok(handle) => {
            crate::asset_provider::bound_upload_queue(ctx);
            handle
        }
        Err(e) => {
            log::warn!(target: "engine::terrain_height", "upload {}: {e}", cached.dds_path.display());
            0
        }
    }
}

/// Terrain spawn: the height handles for a tile's base and splat lanes. A
/// lane whose map is ready is bound now (one acquire each, owned by the tile);
/// the rest are queued and stay 0 until [`apply_ready_heights`].
pub(crate) fn acquire_spawn_heights(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    game: GameKind,
    lanes: &TerrainLayerHeights,
) -> (u32, [u32; TERRAIN_SPLAT_LAYERS as usize]) {
    // The session's service, created on first use.
    if world.try_resource::<TerrainHeightService>().is_none() {
        world.insert_resource(TerrainHeightService::new(default_cache_dir()));
    }
    let room = &mut ctx.texture_registry;
    let mut ready = |sources: &Option<LayerHeightSources>| -> Option<CachedHeight> {
        let sources = sources.as_ref()?;
        // Pool, then service: the order `apply_ready_heights` takes them in.
        let pool = world.try_resource::<WorkerPool>()?;
        world
            .resource_mut::<TerrainHeightService>()
            .request(&pool, sources, game, tex_provider, room)
    };
    let base = ready(&lanes.base);
    let layers: Vec<Option<CachedHeight>> = lanes.layers.iter().map(&mut ready).collect();
    let mut layer_indices = [0u32; TERRAIN_SPLAT_LAYERS as usize];
    for (index, cached) in layer_indices.iter_mut().zip(&layers) {
        if let Some(cached) = cached {
            *index = acquire_height_texture(ctx, cached);
        }
    }
    let base_index = base.map_or(0, |cached| acquire_height_texture(ctx, &cached));
    (base_index, layer_indices)
}

/// Per frame: patch every finished map into the live tiles still waiting on
/// it. Cheap when nothing finished (a few uncontended locks).
pub(crate) fn apply_ready_heights(world: &World, ctx: &mut VulkanContext) {
    // Take the finished list and release both resources before touching any
    // component storage.
    let ready = {
        let Some(pool) = world.try_resource::<WorkerPool>() else {
            return;
        };
        let Some(mut service) = world.try_resource_mut::<TerrainHeightService>() else {
            return;
        };
        service.drain(&pool, &mut ctx.texture_registry)
    };
    if ready.is_empty() {
        return;
    }
    let (maps, began) = (ready.len(), std::time::Instant::now());
    let ready: HashMap<&LayerHeightSources, &CachedHeight> = ready
        .iter()
        .map(|(sources, cached)| (sources, cached))
        .collect();
    let mut patches: Vec<(u32, Option<usize>, &CachedHeight)> = Vec::new();
    {
        let (Some(slots), Some(lanes)) = (
            world.query::<TerrainTileSlot>(),
            world.query::<TerrainLayerHeights>(),
        ) else {
            return;
        };
        for (entity, lanes) in lanes.iter() {
            let Some(slot) = slots.get(entity) else {
                continue;
            };
            let base = std::iter::once((None, &lanes.base));
            let layers = lanes.layers.iter().enumerate().map(|(i, s)| (Some(i), s));
            for (lane, sources) in base.chain(layers) {
                if let Some(cached) = sources.as_ref().and_then(|s| ready.get(s)) {
                    patches.push((slot.0, lane, cached));
                }
            }
        }
    }
    let mut patched = 0usize;
    for (slot, lane, cached) in patches {
        let current = ctx.terrain_tile(slot).map(|tile| match lane {
            None => tile.base_height_index,
            Some(i) => tile.layer_height_index[i],
        });
        // Only an empty lane: a non-zero one was bound at spawn and already
        // owns its reference.
        if current != Some(0) {
            continue;
        }
        let handle = acquire_height_texture(ctx, cached);
        if handle == 0 {
            continue;
        }
        ctx.update_terrain_tile(slot, |tile| match lane {
            None => tile.base_height_index = handle,
            Some(i) => tile.layer_height_index[i] = handle,
        });
        patched += 1;
    }
    if patched > 0 {
        crate::scene::flush_pending_loose_textures(ctx);
        log::debug!(
            target: "engine::terrain_height",
            "patched {patched} terrain height lanes from {maps} maps in {:.2} ms",
            began.elapsed().as_secs_f64() * 1000.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Held(HashMap<String, u64>);

    impl PendingRoom for Held {
        fn hold(&mut self, key: &str, bytes: u64) {
            self.0.insert(key.to_owned(), bytes);
        }

        fn release(&mut self, key: &str) {
            self.0.remove(key);
        }
    }

    fn sources(diffuse: &str) -> LayerHeightSources {
        LayerHeightSources::new(None, None, Some(diffuse)).unwrap()
    }

    /// Drain until no job is outstanding; returns how many maps came back.
    fn finish_all(
        service: &mut TerrainHeightService,
        pool: &WorkerPool,
        held: &mut Held,
    ) -> usize {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut ready = 0;
        while !service.jobs.is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "the job never reported"
            );
            ready += service.drain(pool, held).len();
            std::thread::yield_now();
        }
        ready
    }

    /// #7798 - a map holds its room from submit until its job reports, whether
    /// or not any live tile then wants it, and when the job makes nothing.
    #[test]
    fn a_pending_map_holds_its_room_until_its_job_reports() {
        let dir = std::env::temp_dir().join("byro-terrain-height-room-test");
        let mut service = TerrainHeightService::new(dir.clone());
        let (pool, mut held) = (WorkerPool::default(), Held::default());
        let made = CachedHeight {
            registry_key: "byro-generated\\terrain-height\\a.dds".to_string(),
            dds_path: dir.join("a.dds"),
            source_path: "textures\\a.dds".to_string(),
            meta: byroredux_terrain_height::from_brightness(&byroredux_terrain_height::Rgba {
                width: 4,
                height: 4,
                pixels: &[0; 64],
            })
            .meta,
        };
        service.submit(&pool, &mut held, sources("textures\\a.dds"), move || Ok(made));
        service.submit(&pool, &mut held, sources("textures\\b.dds"), || {
            Err("no usable height source".to_string())
        });
        // A 1024 x 1024 BC4 map with its mips.
        assert_eq!(held.0.values().copied().collect::<Vec<_>>(), [699_064; 2]);

        assert_eq!(finish_all(&mut service, &pool, &mut held), 1);
        assert!(held.0.is_empty(), "{:?}", held.0);
    }

    /// #6233 - a panicking job completes its slot as `Failed`: the pool's guard
    /// catches it, and the service reads the failure back.
    #[test]
    fn a_panicking_height_job_is_reported_failed() {
        let dir = std::env::temp_dir().join("byro-terrain-height-panic-test");
        let mut service = TerrainHeightService::new(dir);
        let pool = WorkerPool::default();
        let sources = sources("textures\\a.dds");
        let mut held = Held::default();
        service.submit(&pool, &mut held, sources.clone(), || panic!("decoder blew up"));
        assert_eq!(finish_all(&mut service, &pool, &mut held), 0);
        assert!(held.0.is_empty(), "a panicked job gives its room back");
        match service.state(&sources) {
            Some(HeightState::Failed(reason)) => assert_eq!(reason, "height job panicked"),
            other => panic!("expected Failed, got {other:?}"),
        }
        assert_eq!(pool.pending(TERRAIN_HEIGHT), 0, "a gate no longer waits for it");
    }
}
