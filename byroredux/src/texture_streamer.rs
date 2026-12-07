//! M39 — the host half of texture promotion (docs/engine/texture-streaming.md
//! §4, §10): the renderer's registry asks for a streamed texture's missing
//! levels (`TextureRegistry::take_promotion_requests`), this reads them from
//! the archives as `texture_read` jobs of the engine's worker pool, and hands the bytes back
//! (`TextureRegistry::queue_promotion_bytes`), which queues the promotion
//! the per-frame flush uploads.
//!
//! It owns its provider, built from the same archive arguments as every
//! other one, so promotions work in interiors (whose cell-load provider is
//! dropped after the load) as well as exteriors. A BA2 re-read inflates only
//! the chunks the promotion needs (`Ba2Archive::extract_dx10_mips`); a BSA
//! or loose re-read is whole, the cost decision Q2 (b) accepted.

use rustc_hash::FxHashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use byroredux_core::ecs::TextureResidencyTelemetry;
use byroredux_core::math::{Mat4, Vec3};
use byroredux_renderer::texture_registry::{
    PromotionLanding, TextureHandle, TextureRegistry, WantedCase, WantedMip, WantedStats,
};
use byroredux_renderer::vulkan::context::DrawCommand;
use byroredux_renderer::VulkanContext;

use crate::asset_provider::TextureProvider;
use crate::worker_pool::{Class, Finished, JobCtx, JobId, JobSpec, Outcome, WorkerPool, TEXTURE_READ};

/// Reads submitted and not yet landed. The kind runs two at once, so two more
/// wait behind them: enough to keep it busy without letting a burst of
/// promotion requests stage an unbounded amount of inflated bytes. Phase 3's
/// per-frame cap (TXS-BUD-006) replaces this interim bound with a measured one.
const MAX_READS_IN_FLIGHT: usize = 4;

/// Host bytes a read holds per byte of the texture's mip chain (WKP-RES-003): the stored entry and
/// the inflated copy of it. `read_footprint_covers_the_measured_peak` re-measures it.
pub(crate) const READ_BYTES_PER_CHAIN_BYTE: u64 = 2;

struct FinishedRead {
    handle: TextureHandle,
    target: u32,
    bytes: Option<Vec<u8>>,
}

pub(crate) struct TextureStreamer {
    provider: Arc<TextureProvider>,
    /// The handle and target level of each read the pool has not handed back.
    in_flight: FxHashMap<JobId, (TextureHandle, u32)>,
    /// This frame's wanted mips, kept across frames so the pass allocates
    /// nothing in steady state.
    wanted: FxHashMap<TextureHandle, WantedMip>,
    /// What the last wanted pass found.
    pub(crate) last_wanted: WantedStats,
    /// PRD §8 settle time.
    settle: SettleClock,
    /// Last observed archive generation, used to decide when to rebuild the provider.
    archive_generation: u64,
}

/// Camera position, forward and vertical field of view: what the wanted-mip
/// pass reads, so a change of any of them restarts the settle clock.
pub(crate) type StreamPose = ([f32; 3], [f32; 3], f32);

/// A camera within this many world units of the pose its settle clock
/// started at has not moved. A pinned bench camera wobbles by ~0.002 units
/// between frames (MedTekResearch01, 2026-11-04), far below anything that
/// moves a wanted level; comparing against the clock's start pose rather
/// than last frame's lets a slow drift still add up to a move.
const SETTLE_MOVE_UNITS: f32 = 1.0;
/// cos 0.1°: a forward vector turned less than this has not turned.
const SETTLE_TURN_COS: f32 = 0.999_998_5;

/// M39 — PRD §8 settle time: "camera stop → no promotion queued or in
/// flight". The clock starts when the camera moves or turns past the
/// tolerances above, its field of view changes, or a cell load's textures
/// land (the load is a camera stop for the textures it brings), and stops on
/// the first frame with no promotion requested, queued or being read.
#[derive(Debug, Default)]
pub(crate) struct SettleClock {
    pose: Option<StreamPose>,
    loads_seen: u64,
    since: Option<Instant>,
    last: Option<Duration>,
    /// Times the clock restarted: a reading is only meaningful when the
    /// camera stopped, which a count near the frame count disproves.
    restarts: u64,
}

/// What the `tex-stream:` line prints for settle: whether the clock is
/// stopped, and its last reading (or, while it runs, the time so far).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SettleReading {
    pub(crate) settled: bool,
    pub(crate) ms: f64,
    pub(crate) restarts: u64,
}

impl SettleClock {
    pub(crate) fn observe(&mut self, pose: StreamPose, loads: u64, idle: bool, now: Instant) {
        let moved = self.pose.is_none_or(|start| {
            Vec3::from_array(start.0).distance(Vec3::from_array(pose.0)) > SETTLE_MOVE_UNITS
                || Vec3::from_array(start.1).dot(Vec3::from_array(pose.1)) < SETTLE_TURN_COS
                || start.2 != pose.2
        });
        if moved || self.loads_seen != loads {
            self.pose = Some(pose);
            self.loads_seen = loads;
            self.since = Some(now);
            self.restarts += 1;
        }
        if idle
            && let Some(since) = self.since.take() {
                self.last = Some(now.saturating_duration_since(since));
            }
    }

    pub(crate) fn reading(&self, now: Instant) -> SettleReading {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        match self.since {
            Some(since) => SettleReading {
                settled: false,
                ms: ms(now.saturating_duration_since(since)),
                restarts: self.restarts,
            },
            None => SettleReading {
                settled: true,
                ms: self.last.map_or(0.0, ms),
                restarts: self.restarts,
            },
        }
    }
}

impl TextureStreamer {
    pub(crate) fn new(provider: TextureProvider) -> Self {
        let archive_generation = provider.archive_generation()
            .unwrap_or_else(crate::asset_provider::archive_replacements);
        Self {
            provider: Arc::new(provider),
            in_flight: FxHashMap::default(),
            wanted: FxHashMap::default(),
            last_wanted: WantedStats::default(),
            settle: SettleClock::default(),
            archive_generation,
        }
    }

    /// #7144 — rebuild the provider with `build` when an archive was replaced on disk since it was
    /// built. The streamer keeps its provider across cell transitions, where every other provider
    /// is rebuilt and re-checks each archive (`Archive::open_shared`); without this its promotions
    /// kept reading a replaced archive through the old file table while floors came from the new
    /// one. Reads already in flight finish on the old provider. Answers whether it rebuilt.
    /// `generation` is [`crate::asset_provider::archive_replacements`] read *before* `build` runs:
    /// a replacement the build itself notices then costs one more rebuild, not a miss. It is an
    /// argument rather than read here so a test can drive the rule without the process-wide
    /// counter other tests move (#7164).
    pub(crate) fn refresh_provider(&mut self, generation: u64, build: impl FnOnce() -> TextureProvider) -> bool {
        if generation == self.archive_generation && self.provider.archive_generation().is_some() {
            return false;
        }
        self.provider = Arc::new(build());
        self.archive_generation = generation;
        true
    }

    pub(crate) fn provider_generation(&self) -> Option<u64> {
        self.provider.archive_generation()
    }

    /// Advance the settle clock after this frame's reads and flush.
    pub(crate) fn observe_settle(&mut self, registry: &TextureRegistry, pose: StreamPose) {
        let idle = self.in_flight.is_empty() && registry.promotions_idle();
        self.settle
            .observe(pose, registry.cell_loads_timed(), idle, Instant::now());
    }

    pub(crate) fn settle_reading(&self) -> SettleReading {
        self.settle.reading(Instant::now())
    }

    /// M39 — the wanted-mip pass over this frame's draws ([`compute_wanted`]),
    /// applied to the registry: promotion requests in priority order and
    /// hysteresis demotions (TXS-WANT-001…005).
    pub(crate) fn update_wanted(
        &mut self,
        draws: &[DrawCommand],
        ctx: &mut VulkanContext,
        camera_pos: [f32; 3],
        fov_y: f32,
    ) {
        compute_wanted(draws, ctx, camera_pos, fov_y, &mut self.wanted);
        self.last_wanted = ctx.texture_registry.apply_wanted(&self.wanted);
    }

    /// Land the reads that finished since the last frame, then start new
    /// ones for the registry's queued requests, up to the in-flight bound.
    /// Returns (landed, started).
    pub(crate) fn step(&mut self, registry: &mut TextureRegistry, pool: &WorkerPool) -> (usize, usize) {
        let mut landed = 0;
        for read in self.take_finished(pool) {
            // #7129 — a failed read backs the texture off in the registry, so
            // it is not re-read (and re-warned) every frame it stays wanted.
            let Some(bytes) = read.bytes else {
                registry.note_promotion_read_failed(read.handle);
                log::warn!(
                    "texture promotion read for handle {} (level {}) returned nothing: \
                     no archive entry, an unreadable one (the archive layer names it), \
                     or a panicked read; backing off",
                    read.handle,
                    read.target,
                );
                continue;
            };
            match registry.queue_promotion_bytes(read.handle, read.target, bytes) {
                PromotionLanding::Queued => landed += 1,
                PromotionLanding::NothingToDo => log::debug!(
                    "texture promotion for handle {} to level {} was not queued (released or already there)",
                    read.handle,
                    read.target,
                ),
                PromotionLanding::Unusable => log::warn!(
                    "texture promotion read for handle {} does not supply level {} \
                     (short or undecodable payload); backing off",
                    read.handle,
                    read.target,
                ),
            }
        }
        let room = MAX_READS_IN_FLIGHT.saturating_sub(self.in_flight.len());
        let mut started = 0;
        for request in registry.take_promotion_requests(room) {
            let provider = Arc::clone(&self.provider);
            let footprint = READ_BYTES_PER_CHAIN_BYTE.saturating_mul(request.chain_bytes);
            started += usize::from(self.submit_read(pool, request.handle, request.target, footprint, move || {
                provider.extract_texture_from(&request.path, request.target)
            }));
        }
        self.raise_drawn(pool);
        (landed, started)
    }

    /// Queue one archive `read`, unless this texture already has one out. The
    /// pool guards it: a read inflates untrusted archive bytes, and one that
    /// panics lands as unreadable (#6810).
    fn submit_read(
        &mut self,
        pool: &WorkerPool,
        handle: TextureHandle,
        target: u32,
        footprint: u64,
        read: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
    ) -> bool {
        let key = handle.to_string();
        if pool.holds(TEXTURE_READ, &key) {
            return false;
        }
        match pool.submit(TEXTURE_READ, JobSpec::new(footprint).keyed(key), move |_: &JobCtx| read()) {
            Ok(id) => {
                self.in_flight.insert(id, (handle, target));
                true
            }
            // The kind is declared in `KINDS`; a refusal is a build that dropped it.
            Err(e) => {
                debug_assert!(false, "the texture_read kind is declared: {e:?}");
                false
            }
        }
    }

    /// The reads the pool finished since the last call.
    fn take_finished(&mut self, pool: &WorkerPool) -> Vec<FinishedRead> {
        let mut finished = Vec::new();
        pool.apply(TEXTURE_READ, |f: Finished<Option<Vec<u8>>>| finished.push(f));
        finished
            .into_iter()
            .filter_map(|f| {
                let (handle, target) = self.in_flight.remove(&f.id)?;
                let bytes = match f.outcome {
                    Outcome::Done(bytes) => bytes,
                    Outcome::Failed => None,
                };
                Some(FinishedRead { handle, target, bytes })
            })
            .collect()
    }

    /// WKP-PRIO-003 — a read still queued for a texture this frame draws moves
    /// to Visible: the screen shows it at a coarser level until the read lands.
    /// One that only rays see stays in Streaming.
    fn raise_drawn(&self, pool: &WorkerPool) {
        for (&id, &(handle, _)) in &self.in_flight {
            if self.wanted.get(&handle).is_some_and(|w| w.case == WantedCase::Drawn) {
                pool.promote(id, Class::Visible);
            }
        }
    }
}

/// M39 TXS-TEL-002 — the per-session `tex-stream:` bench line, from the
/// residency telemetry and the streamer's settle clock (`None` when no
/// streamer runs). No streamer means no texture was installed at its floor,
/// so nothing promotes: the run is settled at zero, and with streaming off
/// `floor_ready_ms` times the full-chain control (A6).
/// Evictions and declines are the budget's (TXS-BUD): they read zero while
/// the budget is not exceeded.
pub(crate) fn tex_stream_bench_line(
    t: &TextureResidencyTelemetry,
    settle: Option<SettleReading>,
) -> String {
    let settle = settle.unwrap_or(SettleReading {
        settled: true,
        ms: 0.0,
        restarts: 0,
    });
    format!(
        "tex-stream: streaming={} resident_bytes={} peak_bytes={} floor_bytes={} \
         promotions={} demotions={} evictions={} declines={} churn={} \
         hysteresis_frames={} cell_loads={} floor_ready_ms={:.2} reserved={} \
         deficits={} settled={} settle_ms={:.2} settle_restarts={} budget_bytes={} \
         peak_above_floor_bytes={}",
        t.streaming.choice(),
        t.resident_bytes,
        t.peak_resident_bytes,
        t.floor_bytes,
        t.promotions,
        t.demotions,
        t.evictions,
        t.declines,
        t.churn,
        t.hysteresis_frames,
        t.cell_loads_timed,
        t.floor_ready_ms,
        t.reserved,
        t.deficits,
        u8::from(settle.settled),
        settle.ms,
        settle.restarts,
        t.budget_bytes,
        t.peak_above_floor_bytes,
    )
}

/// Every 2D material texture one draw samples at its own UVs: the dedicated
/// lanes and the whole supplemental array (SMM-GPU-004, #7421). Some lanes
/// carry a channel selector in bit 31, which is not part of the handle.
fn material_map_handles(draw: &DrawCommand) -> impl Iterator<Item = TextureHandle> + '_ {
    use byroredux_renderer::shader_constants::{
        NORMAL_ALPHA_SPEC_BIT, PARALLAX_ALPHA_HEIGHT_BIT, TINT_ALPHA_WEIGHT_BIT,
    };
    const SELECTORS: u32 =
        NORMAL_ALPHA_SPEC_BIT | PARALLAX_ALPHA_HEIGHT_BIT | TINT_ALPHA_WEIGHT_BIT;
    [
        draw.texture_handle,
        draw.normal_map_index,
        draw.dark_map_index,
        draw.glow_map_index,
        draw.detail_map_index,
        draw.gloss_map_index,
        draw.parallax_map_index,
        draw.env_mask_index,
    ]
    .into_iter()
    .chain(draw.supplemental_texture_indices.iter().copied())
    .map(|handle| handle & !SELECTORS)
}

/// The finest chain level the sampler reads for a `width`-texel map spread over
/// `px_per_uv` render pixels: the derivative LOD plus the sampler's `mip_bias`.
fn wanted_level(width: u32, px_per_uv: f32, mip_bias: f32) -> u32 {
    let lod = (width as f32 / px_per_uv.max(1.0e-6)).log2() + mip_bias;
    lod.floor().max(0.0) as u32
}

/// M39 TXS-WANT-001/002 — this frame's wanted mip for every streamed texture
/// a draw references (docs/engine/texture-streaming.md §5.2–§5.3), into
/// `out` (cleared first; kept by the caller so steady state allocates
/// nothing). Per draw: the mesh's object-space bound and UV texel density,
/// scaled by the largest axis of the model matrix; the distance from the
/// camera to the bound's surface; and
/// [`wanted_level`] of that, with
/// `px_per_uv = render_height / (2·tan(fov_y/2)) · world_per_uv · scale / distance`.
/// A texture's wanted mip is the finest over its instances; one seen only
/// through the TLAS is wanted one level coarser (the secondary-ray rule,
/// §5.3). A mesh with degenerate UVs wants no level finer than the floor,
/// so it contributes nothing. A drawn terrain tile wants its layer textures
/// at level 0: layer UVs tile by a per-layer scale this estimate does not
/// model yet.
pub(crate) fn compute_wanted(
    draws: &[DrawCommand],
    ctx: &VulkanContext,
    camera_pos: [f32; 3],
    fov_y: f32,
    out: &mut FxHashMap<TextureHandle, WantedMip>,
) {
    out.clear();
    let registry = &ctx.texture_registry;
    // The raster pass samples at the render extent with the material samplers'
    // mip bias, not at the swapchain's: under FSR the two differ.
    let (_, render_height) = ctx.render_extent();
    let px_per_unit_at_unit_depth = crate::render::px_per_unit_at_unit_depth(render_height, fov_y);
    let mip_bias = registry.material_mip_bias();
    let camera = Vec3::from_array(camera_pos);
    let mut want = |handle: TextureHandle, level: u32, case: WantedCase, distance: f32| {
        if handle == 0 || registry.stream_width(handle).is_none() {
            return;
        }
        let candidate = WantedMip {
            level,
            case,
            distance,
        };
        out.entry(handle)
            .and_modify(|w| {
                if (level, case) < (w.level, w.case) {
                    w.level = level;
                    w.case = case;
                }
                w.distance = w.distance.min(distance);
            })
            .or_insert(candidate);
    };
    for draw in draws {
        if !(draw.in_raster || draw.in_tlas) {
            continue;
        }
        let case = if draw.in_raster {
            WantedCase::Drawn
        } else {
            WantedCase::TlasOnly
        };
        if let Some(tile) = draw
            .terrain_tile_index
            .and_then(|slot| ctx.terrain_tile(slot))
        {
            for &handle in tile
                .layer_diffuse_index
                .iter()
                .chain(&tile.layer_normal_index)
                .chain(&tile.layer_specular_index)
                .chain(std::iter::once(&tile.base_diffuse_index))
            {
                want(handle, 0, case, 0.0);
            }
            continue;
        }
        let meshes = &ctx.mesh_registry;
        let (Some(world_per_uv), Some(bound)) = (
            meshes.world_per_uv(draw.mesh_handle),
            meshes.local_bound(draw.mesh_handle),
        ) else {
            continue;
        };
        let model = Mat4::from_cols_array(&draw.model_matrix);
        let scale = model
            .x_axis
            .truncate()
            .length()
            .max(model.y_axis.truncate().length())
            .max(model.z_axis.truncate().length());
        let centre = model.transform_point3(Vec3::new(bound[0], bound[1], bound[2]));
        let distance = (camera.distance(centre) - bound[3] * scale).max(0.1);
        let px_per_uv = px_per_unit_at_unit_depth * world_per_uv * scale / distance;
        for handle in material_map_handles(draw) {
            let Some(width) = registry.stream_width(handle) else {
                continue;
            };
            let mut level = wanted_level(width, px_per_uv, mip_bias);
            if case == WantedCase::TlasOnly {
                level += 1;
            }
            want(handle, level, case, distance);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSE: StreamPose = ([0.0, 1.0, 2.0], [0.0, 0.0, 1.0], 1.2);

    /// SMM-GPU-004 (A8) — a role in the supplemental array is wanted like any
    /// other. A handle the walk misses stays at its floor for good.
    #[test]
    fn material_map_roles_receive_a_wanted_level() {
        use byroredux_renderer::shader_constants::TINT_ALPHA_WEIGHT_BIT;
        use byroredux_renderer::vulkan::material::supplemental_texture_slot as slot;
        let mut draw = crate::render::draw_sort_key_tests::cmd(false, false, false);
        for (lane, handle) in draw.supplemental_texture_indices.iter_mut().enumerate() {
            *handle = 100 + lane as u32;
        }
        draw.supplemental_texture_indices[slot::TINT] |= TINT_ALPHA_WEIGHT_BIT;
        let visited: Vec<TextureHandle> = material_map_handles(&draw).collect();
        for role in [slot::OPACITY, slot::ROUGHNESS, slot::METALNESS, slot::OCCLUSION] {
            assert!(visited.contains(&(100 + role as u32)), "material-map lane {role} is wanted");
        }
        for lane in 0..slot::COUNT {
            assert!(visited.contains(&(100 + lane as u32)), "supplemental lane {lane}");
        }
        let pass = byroredux_core::source_scan::function_text(
            include_str!("texture_streamer.rs"),
            "pub(crate) fn compute_wanted(",
        );
        assert!(pass.contains("for handle in material_map_handles(draw)"));
    }

    /// #6629 — under FSR the sampler reads one level finer than the output
    /// resolution suggests (render extent, plus its negative mip bias), so a
    /// wanted level that ignores either leaves every drawn texture short while
    /// reporting no deficit.
    #[test]
    fn wanted_level_follows_the_render_extent_and_sampler_bias() {
        // A 1024-texel map covering 192 output pixels per UV unit.
        let native = wanted_level(1024, 192.0, 0.0);
        let bias = (853.0_f32 / 1280.0).log2() - 1.0;
        let fsr = wanted_level(1024, 192.0 * 853.0 / 1280.0, bias);
        assert_eq!((native, fsr), (2, 1));
        assert_eq!(wanted_level(256, 1024.0, 0.0), 0, "magnified: level 0");
        assert_eq!(wanted_level(256, 256.0, bias), 0, "never below level 0");
        let pass = byroredux_core::source_scan::function_text(
            include_str!("texture_streamer.rs"),
            "pub(crate) fn compute_wanted(",
        );
        assert!(pass.contains("ctx.render_extent()") && !pass.contains("swapchain_extent"));
        assert!(pass.contains("registry.material_mip_bias()"));
    }

    /// #7144 — the provider is rebuilt only when an archive was replaced since it was built.
    /// #7164 — driven by explicit generations: reading the process-wide counter raced the
    /// `open_shared` tests that move it (2 failures in 200 parallel runs).
    #[test]
    fn the_provider_is_rebuilt_only_after_an_archive_replacement() {
        let mut streamer = TextureStreamer::new(TextureProvider::new());
        streamer.archive_generation = 5;
        let mut builds = 0;
        let mut refresh = |streamer: &mut TextureStreamer, generation| {
            streamer.refresh_provider(generation, || {
                builds += 1;
                TextureProvider::new()
            })
        };
        assert!(!refresh(&mut streamer, 5), "no replacement, no rebuild");
        assert!(refresh(&mut streamer, 6), "a replacement since the build rebuilds");
        assert_eq!(streamer.archive_generation, 6);
        assert!(!refresh(&mut streamer, 6), "once per replacement");
        assert_eq!(builds, 1);
    }

    fn finished_within_ten_seconds(streamer: &mut TextureStreamer, pool: &WorkerPool) -> FinishedRead {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(read) = streamer.take_finished(pool).pop() {
                return read;
            }
            assert!(Instant::now() < deadline, "the read never reported");
            std::thread::yield_now();
        }
    }

    /// A read that panics must not abort the process (#6810): the pool's guard
    /// catches it and it lands as an unreadable entry, so the handle can be
    /// requested again.
    #[test]
    fn a_panicking_read_is_reported_unreadable_not_fatal() {
        let pool = WorkerPool::default();
        let mut streamer = TextureStreamer::new(TextureProvider::new());
        assert!(streamer.submit_read(&pool, 7, 2, 0, || panic!("decoder blew up")));
        let read = finished_within_ten_seconds(&mut streamer, &pool);
        assert_eq!((read.handle, read.target), (7, 2));
        assert!(read.bytes.is_none());
        assert!(streamer.in_flight.is_empty());
        // The workers survived the panic and still serve reads.
        assert!(streamer.submit_read(&pool, 7, 1, 0, || Some(vec![1, 2, 3])), "the key was released");
        let read = finished_within_ten_seconds(&mut streamer, &pool);
        assert_eq!(read.bytes.as_deref(), Some(&[1u8, 2, 3][..]));
    }

    /// WKP-PRIO-003 — a queued read of a drawn texture moves to Visible and so starts before an
    /// older one only rays see. One worker, held, so both are still queued when they are ranked.
    #[test]
    fn a_queued_read_of_a_drawn_texture_runs_first() {
        let mut cfg = crate::worker_pool::PoolConfig::engine();
        cfg.workers = 1;
        let pool = WorkerPool::new(cfg);
        let (release, held) = std::sync::mpsc::channel::<()>();
        pool.submit(TEXTURE_READ, JobSpec::new(0), move |_: &JobCtx| {
            let _ = held.recv();
            None::<Vec<u8>>
        })
        .unwrap();
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut streamer = TextureStreamer::new(TextureProvider::new());
        for handle in [1u32, 2] {
            let order = Arc::clone(&order);
            assert!(streamer.submit_read(&pool, handle, 0, 0, move || {
                order.lock().unwrap().push(handle);
                Some(Vec::new())
            }));
        }
        for (handle, case) in [(1, WantedCase::TlasOnly), (2, WantedCase::Drawn)] {
            streamer.wanted.insert(handle, WantedMip { level: 0, case, distance: 1.0 });
        }
        streamer.raise_drawn(&pool);
        release.send(()).unwrap();
        // Count every read a drain returns: both can finish between two polls.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut landed = 0;
        while landed < 2 {
            landed += streamer.take_finished(&pool).len();
            assert!(Instant::now() < deadline, "the reads never reported");
            std::thread::yield_now();
        }
        assert_eq!(*order.lock().unwrap(), [2, 1]);
    }

    /// The read footprint's measurement, on the largest texture of Fallout: New Vegas's first
    /// texture archive (1.10 bytes held per byte read on 2026-12-06). It reads the process's peak
    /// resident size, so it runs alone: `BYROREDUX_FNV_DATA=<Data> cargo test
    /// -p byroredux --bin byroredux -- --ignored --exact
    /// texture_streamer::tests::read_footprint_covers_the_measured_peak --nocapture`.
    #[test]
    #[ignore = "needs Fallout: New Vegas data and reads the process's peak RSS: run alone"]
    fn read_footprint_covers_the_measured_peak() {
        let data = std::env::var("BYROREDUX_FNV_DATA").expect("BYROREDUX_FNV_DATA");
        let archive = crate::asset_provider::Archive::open(&format!("{data}/Fallout - Textures.bsa"))
            .expect("the texture archive opens");
        // One of the largest entries, and the one that compresses worst of those sampled.
        let path = r"textures\dlc05\creatures\alien\dlc05alien2_n.dds";
        let size = archive.declared_size(path).expect("a vanilla entry");
        let (bytes, growth) = crate::memory_report::process::peak_growth(|| archive.extract(path));
        let len = bytes.expect("the entry extracts").len() as u64;
        eprintln!("{path}: {size} declared, {len} read, peak growth {growth} bytes ({:.2} per byte)", growth as f64 / len as f64);
        assert!(READ_BYTES_PER_CHAIN_BYTE * len >= growth, "the footprint under-counts the measured peak");
    }

    /// The clock starts on the first pose, stops on the first idle frame,
    /// and restarts on a pose change or a newly timed cell load.
    #[test]
    fn settle_clock_restarts_on_a_pose_change_or_a_cell_load() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut clock = SettleClock::default();
        clock.observe(POSE, 1, false, at(0));
        assert_eq!(clock.reading(at(40)), SettleReading { settled: false, ms: 40.0, restarts: 1 });
        clock.observe(POSE, 1, false, at(50));
        clock.observe(POSE, 1, true, at(120));
        assert_eq!(clock.reading(at(500)), SettleReading { settled: true, ms: 120.0, restarts: 1 });
        // Idle frames after settling leave the reading alone.
        clock.observe(POSE, 1, true, at(600));
        assert_eq!(clock.reading(at(700)).ms, 120.0);
        // The camera turns: a new run.
        let turned = (POSE.0, [1.0, 0.0, 0.0], POSE.2);
        clock.observe(turned, 1, false, at(1_000));
        clock.observe(turned, 1, true, at(1_030));
        assert_eq!(clock.reading(at(1_100)), SettleReading { settled: true, ms: 30.0, restarts: 2 });
        // Sub-unit wobble is not a move: no restart.
        let wobble = ([0.0, 1.002, 2.0], turned.1, POSE.2);
        clock.observe(wobble, 1, false, at(1_200));
        assert_eq!(clock.reading(at(1_300)), SettleReading { settled: true, ms: 30.0, restarts: 2 });
        // A cell load's textures land with the camera still: a new run, and
        // already idle on the frame it starts.
        clock.observe(turned, 2, true, at(2_000));
        assert_eq!(clock.reading(at(2_100)), SettleReading { settled: true, ms: 0.0, restarts: 3 });
    }

    /// The line carries every TXS-TEL-002 field; with streaming off and no
    /// streamer it reads settled at zero.
    #[test]
    fn bench_line_carries_the_tel_002_fields() {
        let t = TextureResidencyTelemetry {
            resident_bytes: 100,
            peak_resident_bytes: 200,
            floor_bytes: 30,
            promotions: 4,
            demotions: 1,
            evictions: 2,
            declines: 3,
            budget_bytes: 4096,
            peak_above_floor_bytes: 77,
            churn: 0,
            hysteresis_frames: 120,
            cell_loads_timed: 1,
            floor_ready_ms: 812.345,
            deficits: 0,
            ..Default::default()
        };
        let line = tex_stream_bench_line(&t, None);
        assert_eq!(
            line,
            "tex-stream: streaming=off resident_bytes=100 peak_bytes=200 floor_bytes=30 \
             promotions=4 demotions=1 evictions=2 declines=3 churn=0 \
             hysteresis_frames=120 cell_loads=1 floor_ready_ms=812.35 reserved=0 \
             deficits=0 settled=1 settle_ms=0.00 settle_restarts=0 budget_bytes=4096 \
             peak_above_floor_bytes=77"
        );
        let on = TextureResidencyTelemetry {
            streaming: byroredux_core::settings::builtin::TextureStreamingMode::Auto,
            ..Default::default()
        };
        assert!(tex_stream_bench_line(&on, None).ends_with("settle_restarts=0 budget_bytes=0 peak_above_floor_bytes=0"));
        assert!(tex_stream_bench_line(
            &on,
            Some(SettleReading { settled: true, ms: 1.5, restarts: 2 })
        )
        .ends_with("settle_restarts=2 budget_bytes=0 peak_above_floor_bytes=0"));
    }
}
