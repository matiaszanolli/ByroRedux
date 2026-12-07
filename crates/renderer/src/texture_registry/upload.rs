//! Upload: the synchronous `load_dds*` path, the deferred `enqueue_dds*`
//! queue, and the per-frame `flush_pending_uploads` drain that turns
//! queued DDS bytes into resident bindless slots.
//!
//! `load_dds*` lives here rather than with lookup because it is the
//! synchronous twin of `enqueue_dds*` — same decode, same slot
//! allocation, a different point in the frame.

use super::residency::{self, Residency};
use crate::vulkan::texture::{DdsPayload, DdsRecording};
use super::*;

/// What [`TextureRegistry::claim_key_slot`] found for a key.
enum KeySlot {
    /// The key has holders; the caller's reference is already counted.
    Held(TextureHandle),
    /// The caller uploads into this slot.
    Upload(TextureHandle),
}

/// One streamed texture as the budget pass sees it (`spend_budget`).
#[derive(Debug, Clone, Copy)]
pub(super) struct BudgetRow {
    handle: TextureHandle,
    /// First resident level once every queued change has landed.
    cur: u32,
    floor_first: u32,
    /// The level the wanted pass wants (the floor when nothing wants it).
    wanted: u32,
    last_wanted: u64,
    /// A change is already queued: its bytes count, but it cannot be moved.
    locked: bool,
    /// Promoted within the hysteresis window: evicted only after every
    /// texture outside the window (TXS-WANT-005).
    recent: bool,
    /// The pass lowered `cur` (a demotion to queue).
    demoted: bool,
}

impl BudgetRow {
    /// Rows equal on this give up levels together, one each in turn; a
    /// smaller key gives up all it can first (TXS-BUD-003).
    fn eviction_key(&self) -> (bool, u64) {
        (self.recent, self.last_wanted)
    }
}

/// The rows `eligible` admits, in TXS-BUD-003's order: outside the hysteresis
/// window first, then oldest last-wanted frame, then handle (rows are in
/// handle order), which keeps the choice among equals deterministic.
fn eviction_order(rows: &[BudgetRow], eligible: impl Fn(&BudgetRow) -> bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rows.len()).filter(|&i| eligible(&rows[i])).collect();
    order.sort_unstable_by_key(|&i| (rows[i].eviction_key(), i));
    order
}

/// Hands out evictions over an [`eviction_order`] one level at a time. It
/// drains one tie set (equal [`BudgetRow::eviction_key`]) before the next: its
/// levels finer than wanted first, then wanted ones, and in each of those two
/// stages every member gives up a level before any gives up a second. It keeps
/// its place between calls, so a second promotion funded in one pass continues
/// the round the first one stopped in.
struct EvictionCursor {
    order: Vec<usize>,
    /// The tie set being drained is `order[start..end]`.
    start: usize,
    end: usize,
    /// `false` while the set gives up surplus, `true` for wanted levels.
    wanted_stage: bool,
    /// The next member of the current round.
    at: usize,
    /// The current round has taken a level, so another round follows it.
    took: bool,
}

impl EvictionCursor {
    fn new(order: Vec<usize>) -> Self {
        Self {
            order,
            start: 0,
            end: 0,
            wanted_stage: false,
            at: 0,
            took: false,
        }
    }

    /// The row that gives up its finest level next, `None` once every row in
    /// the order is at its floor. The caller must lower that row's `cur`.
    fn next(&mut self, rows: &[BudgetRow]) -> Option<usize> {
        loop {
            while self.at < self.end {
                let i = self.order[self.at];
                self.at += 1;
                let limit = if self.wanted_stage {
                    rows[i].floor_first
                } else {
                    rows[i].wanted
                };
                if rows[i].cur < limit {
                    self.took = true;
                    return Some(i);
                }
            }
            if self.took {
                self.took = false;
            } else if !self.wanted_stage && self.start < self.end {
                self.wanted_stage = true;
            } else {
                let key = rows[*self.order.get(self.end)?].eviction_key();
                self.start = self.end;
                self.end += self.order[self.start..]
                    .iter()
                    .take_while(|&&i| rows[i].eviction_key() == key)
                    .count();
                self.wanted_stage = false;
            }
            self.at = self.start;
        }
    }
}

/// The rows a promotion may take from: [`eviction_order`] over the unlocked
/// textures outside the window, from which each promotion may use the prefix
/// last wanted strictly before it (TXS-BUD-004).
struct FundingPool {
    /// `above_floor[n]`: the bytes the first `n` rows held above their floors
    /// when the pool was built.
    above_floor: Vec<u64>,
    cursor: EvictionCursor,
    /// Bytes funding has taken so far, all from the front of the order.
    taken: u64,
}

impl FundingPool {
    fn new(rows: &[BudgetRow], bytes_from: impl Fn(&BudgetRow, u32) -> u64) -> Self {
        let order = eviction_order(rows, |row| {
            !row.locked && !row.recent && row.cur < row.floor_first
        });
        let mut total = 0;
        let above_floor = std::iter::once(0)
            .chain(order.iter().map(|&i| {
                total += bytes_from(&rows[i], rows[i].cur)
                    - bytes_from(&rows[i], rows[i].floor_first);
                total
            }))
            .collect();
        Self {
            above_floor,
            cursor: EvictionCursor::new(order),
            taken: 0,
        }
    }

    /// Bytes still to be had from textures last wanted before `last_wanted`.
    /// Taking from the front keeps this exact: bytes taken beyond that prefix
    /// mean the prefix is empty.
    fn available_before(&self, rows: &[BudgetRow], last_wanted: u64) -> u64 {
        let older = self
            .cursor
            .order
            .partition_point(|&i| rows[i].last_wanted < last_wanted);
        self.above_floor[older].saturating_sub(self.taken)
    }
}

/// View and source metadata forwarded to the slot reservation.
pub(super) struct DdsView {
    pub(super) view_kind: TextureViewKind,
    pub(super) color_space: TextureColorSpace,
    pub(super) has_alpha: bool,
    pub(super) generation: u64,
}

impl TextureRegistry {
    /// Bytes no promotion read can supply: engine-generated maps, and a
    /// provider whose archive generation moved while it was opening files.
    /// Their full DDS uploads stay whole.
    pub const UNSTABLE_SOURCE_GENERATION: u64 = u64::MAX;

    /// Load a DDS texture from raw bytes, or return a cached handle if already loaded.
    ///
    /// Both the initial upload and a cache hit bump the entry's
    /// reference count. Pair each call with a matching `drop_texture`.
    /// See #524. Uses the default WRAP_S_WRAP_T (REPEAT/REPEAT) sampler
    /// — call [`Self::load_dds_with_clamp`] with the source material's
    /// `TexClampMode` (`0..=3` — see `samplers`) when it differs, so
    /// the descriptor write picks the matching
    /// `VkSamplerAddressMode` pair. The default arm also covers
    /// content that has no authored clamp data (procedural / engine-
    /// fallback textures). See #610.
    pub fn load_dds(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        path: &str,
        dds_bytes: &[u8],
    ) -> Result<TextureHandle> {
        // 3 = WRAP_S_WRAP_T per nif.xml — the legacy REPEAT/REPEAT.
        let ctx = GpuUploadCtx {
            device,
            allocator,
            queue,
            command_pool,
        };
        self.load_dds_with_clamp(ctx, path, dds_bytes, 3)
    }

    /// Load a DDS texture with an explicit Gamebryo `TexClampMode`
    /// (`0..=3`, see `samplers` field). Same caching + refcount
    /// semantics as [`Self::load_dds`]; the only behavioural difference
    /// is the sampler bound to the bindless descriptor entry.
    ///
    /// `clamp_mode` values outside `0..=3` are clamped **up** to `3`
    /// (`WRAP_S_WRAP_T` = REPEAT/REPEAT, nif.xml's own default) — a
    /// defensive default for upstream parser garbage that lands on the
    /// legacy behaviour rather than on `0`, which is `CLAMP_S_CLAMP_T`.
    /// Pinned by `out_of_range_clamp_mode_falls_back_to_3`.
    ///
    /// #3757 — this used to read "clamped to `0` (REPEAT)", wrong twice
    /// over: wrong about which index is REPEAT (it is 3; see the
    /// `samplers` field's own table) and wrong about the direction
    /// (`clamp_mode.min(3)` clamps up, not to zero).
    ///
    /// Cache key includes `clamp_mode`: the same `path` requested with
    /// two different clamp modes produces two distinct entries (the
    /// underlying GPU image is uploaded twice — acceptable since this
    /// is rare in Bethesda content; per-material clamp_mode is the
    /// almost-universal authoring pattern). See #610 / D4-NEW-02.
    pub fn load_dds_with_clamp(
        &mut self,
        ctx: GpuUploadCtx,
        path: &str,
        dds_bytes: &[u8],
        clamp_mode: u8,
    ) -> Result<TextureHandle> {
        self.load_dds_with_clamp_and_color_space(
            ctx,
            path,
            dds_bytes,
            clamp_mode,
            TextureColorSpace::Srgb,
        )
    }

    /// Role-aware DDS load. The cache key includes `color_space`, so one GPU
    /// upload is shared by all users of the same `(path, clamp, semantic)`;
    /// a second image is allocated only if content genuinely reuses one path
    /// as both a colour texture and a numeric data map.
    pub fn load_dds_with_clamp_and_color_space(
        &mut self,
        ctx: GpuUploadCtx,
        path: &str,
        dds_bytes: &[u8],
        clamp_mode: u8,
        color_space: TextureColorSpace,
    ) -> Result<TextureHandle> {
        let clamp_mode = clamp_mode.min(3);
        let meta = crate::vulkan::dds::parse_dds_with_color_space(dds_bytes, color_space)?;
        anyhow::ensure!(
            !meta.is_cubemap,
            "DDS '{}' is a cubemap; use the environment-map loader",
            path,
        );
        let normalized =
            texture_keyed_path_with_color_space(path, clamp_mode, TextureViewKind::D2, color_space);

        // Rejects a new key on a full array before the upload cost is paid.
        let handle = match self.claim_key_slot(&normalized)? {
            KeySlot::Held(handle) => return Ok(handle),
            KeySlot::Upload(handle) => handle,
        };

        let device = ctx.device;
        let pixel_data = crate::vulkan::dds::upload_pixels(&meta, dds_bytes);
        let texture = Texture::from_dds_with_mip_chain(
            ctx,
            &meta,
            pixel_data.as_ref(),
            self.samplers[clamp_mode as usize],
            self.staging_pool.as_mut(),
        )
        .with_context(|| format!("Failed to load DDS texture '{}'", path))?;

        self.write_texture_to_all_sets(device, handle, &texture);
        self.install_key_slot(normalized, handle, TextureEntry {
            texture: Some(texture),
            pending_destroy: VecDeque::new(),
            ref_count: 1,
            view_kind: TextureViewKind::D2,
            has_alpha: crate::vulkan::dds::format_has_alpha(meta.format),
            avg_rgb: None,
            residency: None,
        });
        // #1542: for a to-be-expanded 16/24-bpp source the raw bytes aren't
        // RGBA8 yet, so `average_rgb` would misread them; skip. Numeric slots
        // likewise never feed the diffuse GI-albedo cache.
        if color_space == TextureColorSpace::Srgb && meta.expand.is_none()
            && let Some(avg) = crate::vulkan::dds::average_rgb(&meta, dds_bytes)
                && let Some(entry) = self.textures.get_mut(handle as usize) {
                    entry.avg_rgb = Some(avg);
                }

        Ok(handle)
    }

    /// Batched counterpart of [`Self::load_dds_with_clamp_and_color_space`],
    /// and like it uploads every level. It is for bytes the engine made
    /// (terrain heights, derived specular-mask maps): `path` is only a cache
    /// key, so a floor could never be promoted. Archive textures go through
    /// [`Self::enqueue_dds_from_generation`].
    pub fn enqueue_dds_with_clamp_and_color_space(
        &mut self,
        device: &ash::Device,
        path: &str,
        dds_bytes: Vec<u8>,
        clamp_mode: u8,
        color_space: TextureColorSpace,
    ) -> Result<TextureHandle> {
        self.enqueue_dds_from_generation(
            device, path, dds_bytes, clamp_mode, color_space, Self::UNSTABLE_SOURCE_GENERATION,
        )
    }

    /// Queue bytes from a provider whose archive generation is fixed for its lifetime.
    pub fn enqueue_dds_from_generation(
        &mut self,
        device: &ash::Device,
        path: &str,
        dds_bytes: Vec<u8>,
        clamp_mode: u8,
        color_space: TextureColorSpace,
        generation: u64,
    ) -> Result<TextureHandle> {
        let meta = crate::vulkan::dds::parse_dds_with_color_space(&dds_bytes, color_space)?;
        anyhow::ensure!(
            !meta.is_cubemap,
            "DDS '{}' is a cubemap; use enqueue_cubemap_dds_with_clamp",
            path,
        );
        self.enqueue_dds_for_view(
            device,
            path,
            dds_bytes,
            clamp_mode,
            DdsView {
                view_kind: TextureViewKind::D2,
                color_space,
                has_alpha: crate::vulkan::dds::format_has_alpha(meta.format),
                generation,
            },
        )
    }

    /// Queue a six-face DDS environment map for the bindless samplerCube
    /// binding. Validation happens before reserving a handle, so a legacy 2D
    /// sphere map cannot be consumed through an incompatible cube descriptor.
    pub fn enqueue_cubemap_dds_with_clamp(
        &mut self,
        device: &ash::Device,
        path: &str,
        dds_bytes: Vec<u8>,
        clamp_mode: u8,
    ) -> Result<TextureHandle> {
        let meta = crate::vulkan::dds::parse_dds(&dds_bytes)?;
        anyhow::ensure!(meta.is_cubemap, "DDS '{}' is not a six-face cubemap", path);
        self.enqueue_dds_for_view(
            device,
            path,
            dds_bytes,
            clamp_mode,
            DdsView {
                view_kind: TextureViewKind::Cube,
                color_space: TextureColorSpace::Srgb,
                has_alpha: crate::vulkan::dds::format_has_alpha(meta.format),
                generation: self.source_generation(),
            },
        )
    }

    fn enqueue_dds_for_view(
        &mut self,
        device: &ash::Device,
        path: &str,
        dds_bytes: Vec<u8>,
        clamp_mode: u8,
        view: DdsView,
    ) -> Result<TextureHandle> {
        let view_kind = view.view_kind;
        let outcome = self.queue_or_hit_for_view(path, dds_bytes, clamp_mode, view)?;
        // For a fresh enqueue, redirect the freshly-reserved descriptor to
        // the dimension-matched fallback (the checkerboard for 2D, the
        // engine-owned 1x1 cube for a cubemap, #6624). Any
        // GpuInstance.texture_index that resolves to this handle before the
        // flush samples the fallback instead of an unwritten descriptor —
        // same defence `drop_texture` uses on the release side, and the
        // window is frames long on a yielded cell load. Cache hits skip this
        // step (the existing entry already has its real descriptor wired).
        if matches!(outcome, EnqueueOutcome::Reserved(_))
            && let Some(SlotRewrite::Fallback { binding, source }) =
                self.reserved_slot_fallback(view_kind)
                && let Some(fallback) =
                    self.textures.get(source as usize).and_then(|e| e.texture.as_ref())
                {
                    let (image_view, sampler, first_level) = (
                        fallback.image_view,
                        fallback.sampler,
                        fallback.first_level(),
                    );
                    self.apply_descriptor_write(
                        device,
                        outcome.handle(),
                        binding,
                        image_view,
                        sampler,
                        first_level,
                    );
                }
        Ok(outcome.handle())
    }

    /// TXS-SRC-004 — the host read `handle`'s queued first upload from a BA2
    /// DX10 record; it is counted when it installs. No-op when nothing is
    /// queued for the handle.
    pub fn mark_queued_dx10_record(&mut self, handle: TextureHandle) {
        for upload in &mut self.pending_dds_uploads {
            if upload.handle == handle {
                upload.dx10_record = true;
            }
        }
    }

    /// Where a freshly reserved slot of `view_kind` is pointed until its
    /// upload flushes: the binding of its own dimension and the fallback slot
    /// that donates the view. `None` when no fallback of that dimension is
    /// registered. Pure data (the same plan `slot_rewrite` gives a
    /// `texture: None` slot on resize), so a device-free test pins it (#6624).
    pub(super) fn reserved_slot_fallback(&self, view_kind: TextureViewKind) -> Option<SlotRewrite> {
        Some(SlotRewrite::Fallback {
            binding: view_kind.descriptor_binding(),
            source: self.fallback_source(view_kind)?,
        })
    }

    /// The slot lookup both upload paths start from. A held key takes another
    /// reference; a released one hands back its own slot to upload into again;
    /// only a key never seen needs a free slot (#7724).
    fn claim_key_slot(&mut self, key: &str) -> Result<KeySlot> {
        if let Some(&handle) = self.path_map.get(key) {
            let Some(entry) = self.textures.get_mut(handle as usize) else {
                anyhow::bail!("texture key '{key}' names slot {handle}, which does not exist");
            };
            if entry.ref_count == 0 {
                return Ok(KeySlot::Upload(handle));
            }
            entry.ref_count = entry.ref_count.saturating_add(1);
            return Ok(KeySlot::Held(handle));
        }
        self.check_slot_available()?;
        Ok(KeySlot::Upload(self.textures.len() as TextureHandle))
    }

    /// Put `entry` in the slot claimed for `key`: a new one
    /// at the end of the array, or `key`'s released one. A released slot keeps
    /// the images still ageing towards destruction.
    pub(super) fn install_key_slot(&mut self, key: String, handle: TextureHandle, entry: TextureEntry) {
        match self.textures.get_mut(handle as usize) {
            Some(released) => {
                let pending_destroy = std::mem::take(&mut released.pending_destroy);
                *released = TextureEntry {
                    pending_destroy,
                    ..entry
                };
            }
            None => {
                self.textures.push(entry);
                self.path_map.insert(key, handle);
            }
        }
    }

    /// Pure-Rust queueing core — slot reservation, refcount bumping,
    /// path_map maintenance, and queue insertion. Split out of
    /// [`Self::enqueue_dds_with_clamp_and_color_space`] so the unit tests can
    /// exercise the bookkeeping (cache miss reserves a fresh slot
    /// vs. cache hit bumps an existing refcount, queue length
    /// transitions, path_map membership) without needing an
    /// `ash::Device` for the fallback descriptor redirect. See
    /// `enqueue_*` tests in the `tests` module below.
    #[cfg(test)]
    pub(super) fn queue_or_hit(
        &mut self,
        path: &str,
        dds_bytes: Vec<u8>,
        clamp_mode: u8,
    ) -> Result<EnqueueOutcome> {
        self.queue_or_hit_for_view(
            path,
            dds_bytes,
            clamp_mode,
            DdsView {
                view_kind: TextureViewKind::D2,
                color_space: TextureColorSpace::Srgb,
                has_alpha: false,
                generation: self.source_generation(),
            },
        )
    }

    /// `has_alpha` is the DDS format's alpha presence, read by the caller from
    /// the header it already parsed. It is recorded on the reserved slot here
    /// so a spawn that reads `handle_has_alpha` before
    /// [`Self::flush_pending_uploads`] runs sees the real answer, not the
    /// placeholder (#7034).
    pub(super) fn queue_or_hit_for_view(
        &mut self,
        path: &str,
        dds_bytes: Vec<u8>,
        clamp_mode: u8,
        view: DdsView,
    ) -> Result<EnqueueOutcome> {
        let DdsView { view_kind, color_space, has_alpha, generation } = view;
        let clamp_mode = clamp_mode.min(3);
        let normalized =
            texture_keyed_path_with_color_space(path, clamp_mode, view_kind, color_space);

        // Cache hit: same shape as `load_dds_with_clamp` — bump
        // refcount and return the existing handle without touching
        // the queue. A new key on a full array is rejected here,
        // before the queueing cost is paid.
        let handle = match self.claim_key_slot(&normalized)? {
            KeySlot::Held(handle) => return Ok(EnqueueOutcome::Hit(handle)),
            KeySlot::Upload(handle) => handle,
        };

        // Reserve the bindless slot eagerly. `texture: None` until
        // the flush populates it; refcount = 1 mirrors the immediate
        // upload path so a single `drop_texture` symmetrically
        // releases.
        self.install_key_slot(normalized, handle, TextureEntry {
            texture: None,
            pending_destroy: VecDeque::new(),
            ref_count: 1,
            // #4885 — retained so the resize rewrite knows which binding
            // the reserved slot must be fallback-redirected through.
            view_kind,
            // #7034 — known at reservation: the caller parsed the header.
            // Spawn reads it (`normal_has_alpha`, `tint_has_alpha`) before
            // the end-of-cell flush, and nothing refreshes those components
            // afterwards, so the `false` placeholder this used to carry made
            // the flag false for every first-seen texture. The flush
            // re-derives it from the same header. `avg_rgb` is still `None`
            // until then.
            has_alpha,
            avg_rgb: None,
            residency: None,
        });
        self.pending_dds_uploads.push(PendingDdsUpload {
            handle,
            staged_bytes: crate::vulkan::dds::staged_bytes(&dds_bytes),
            dds_bytes,
            clamp_mode,
            view_kind,
            color_space,
            path: path.to_string(),
            change: None,
            generation,
            dx10_record: false,
        });
        Ok(EnqueueOutcome::Reserved(handle))
    }

    /// Number of DDS uploads currently queued. Surfaced for the
    /// regression test (#881) and for telemetry / debug commands —
    /// non-zero between cell-load enqueue calls and the matching
    /// `flush_pending_uploads`.
    pub fn pending_dds_upload_count(&self) -> usize {
        self.pending_dds_uploads.len()
    }

    /// M39 — the `render.texture_streaming` mode (TXS-RES-008). Takes
    /// effect on the next first upload; textures already resident keep
    /// their state.
    pub fn set_streaming(&mut self, mode: TextureStreamingMode) {
        self.streaming = mode;
    }

    /// M39 — plan a promotion or demotion of `handle` that makes `target`
    /// its first resident level, and queue it. `dds_bytes` is a DDS file
    /// (full-chain header, payload from any level at or above the change's
    /// new first level; a demotion needs only the header). `None` when the
    /// handle is not a live streamable texture, nothing would move, or the
    /// bytes cannot supply the levels a promotion uploads.
    pub(crate) fn queue_residency_change(
        &mut self,
        handle: TextureHandle,
        target: u32,
        dds_bytes: Vec<u8>,
        clamp_mode: u8,
        color_space: TextureColorSpace,
        path: String,
    ) -> Option<ResidencyChange> {
        let entry = self.textures.get(handle as usize)?;
        if entry.ref_count == 0 {
            return None;
        }
        let change = entry.residency?.plan(target)?;
        let staged_bytes = if change.is_promotion() {
            let meta =
                crate::vulkan::dds::parse_dds_with_color_space(&dds_bytes, color_space).ok()?;
            let payload = dds_bytes.len().saturating_sub(meta.data_offset);
            if crate::vulkan::dds::payload_first_level(&meta, payload) > change.new_first {
                return None;
            }
            let range = crate::vulkan::dds::level_byte_range(&meta, change.upload_levels());
            (range.end - range.start) as vk::DeviceSize
        } else {
            0
        };
        self.pending_promotions.push(PendingDdsUpload {
            handle,
            dds_bytes,
            staged_bytes,
            clamp_mode,
            view_kind: TextureViewKind::D2,
            color_space,
            path,
            change: Some(change),
            generation: self.source_generation(),
            dx10_record: false,
        });
        Some(change)
    }

    /// M39 — the streaming mode; the host asks for floor reads unless it
    /// is off.
    pub fn streaming(&self) -> TextureStreamingMode {
        self.streaming
    }

    /// M39 — whether any live texture was installed at its floor: with none,
    /// the host has no wanted-mip pass to run.
    pub fn has_streamed_textures(&self) -> bool {
        !self.stream_sources.is_empty()
    }

    /// M39 — up to `max` promotions waiting for the host to read their
    /// levels, oldest first. Each one returned counts against the budget from
    /// here (TXS-BUD-008) until the host reports it back, through
    /// [`Self::queue_promotion_bytes`] or
    /// [`Self::note_promotion_read_failed`], or the texture is released.
    pub fn take_promotion_requests(&mut self, max: usize) -> Vec<PromotionRequest> {
        let take = max.min(self.promotion_requests.len());
        let taken: Vec<(TextureHandle, u32)> = self.promotion_requests.drain(..take).collect();
        taken
            .into_iter()
            .filter_map(|(handle, target)| {
                let source = self.stream_sources.get(&handle)?;
                let path = source.path.to_string();
                let chain_bytes = source.bytes_from(0);
                self.reads_in_flight.insert(handle, target);
                Some(PromotionRequest {
                    handle,
                    path,
                    target,
                    chain_bytes,
                })
            })
            .collect()
    }

    /// M39 — level 0's larger edge of a streamed texture, `None` for one that
    /// is not streamed (the wanted-mip pass skips it).
    pub fn stream_width(&self, handle: TextureHandle) -> Option<u32> {
        self.stream_widths
            .get(handle as usize)
            .copied()
            .filter(|&width| width > 0)
    }

    /// The mip bias the material samplers apply, which the wanted pass adds to
    /// its own LOD estimate.
    pub fn material_mip_bias(&self) -> f32 {
        self.mip_lod_bias
    }

    /// Record a streamed texture's source (and its width for the wanted pass).
    pub(super) fn insert_stream_source(&mut self, handle: TextureHandle, source: StreamSource) {
        let slot = handle as usize;
        if self.stream_widths.len() <= slot {
            self.stream_widths.resize(slot + 1, 0);
        }
        self.stream_widths[slot] = source.width;
        self.stream_sources.insert(handle, source);
    }

    /// The host's archive-replacement counter, stamped on cube maps and
    /// residency changes. Streamed floors pass their provider's snapshot to
    /// `enqueue_dds_from_generation`.
    pub fn set_source_generation_counter(&mut self, counter: &'static std::sync::atomic::AtomicU64) {
        self.generation_source = Some(counter);
    }

    pub(super) fn source_generation(&self) -> u64 {
        self.generation_source
            .map_or(0, |counter| counter.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// #7167, #7169 — the generation the host's promotion reads now come from
    /// (its streamer provider's). Only sources floored under it are promoted:
    /// one floored from a replaced file keeps the levels it holds, all from
    /// that file, so no texture mixes mips of two files (it can still demote,
    /// and is re-floored from the new file once released and loaded again),
    /// while one floored from the new file promotes as soon as the reads do
    /// too. The stamp comes from the provider that read the floor (#7380). A
    /// change drops the requests not yet taken (they were asked for under the
    /// old reads); reads in flight land on the textures they were read for.
    pub fn set_promotable_generation(&mut self, generation: u64) {
        if generation != self.promotable_generation {
            self.promotable_generation = generation;
            self.promotion_requests.clear();
        }
    }

    /// Drop a streamed texture's source on its last release, and with it the
    /// budget a read in flight holds. Both release paths come through here.
    /// The read itself is marked stale: the same slot may be loaded again
    /// before it lands, possibly from a replaced file (#7167, #7724).
    pub(super) fn forget_stream_source(&mut self, handle: TextureHandle) {
        self.stream_sources.remove(&handle);
        if self.reads_in_flight.remove(&handle).is_some() {
            self.stale_reads.insert(handle);
        }
        if let Some(width) = self.stream_widths.get_mut(handle as usize) {
            *width = 0;
        }
    }

    /// M39 — apply this frame's wanted mips (docs/engine/texture-streaming.md
    /// §5–§7). Every streamed texture absent from `wanted` is wanted at its
    /// floor (TXS-WANT-003). A texture wanted finer than it is resident
    /// becomes a promotion request, ordered drawn before TLAS-only before
    /// neither, then larger deficit, then nearer (TXS-WANT-004); the list
    /// replaces last frame's. One wanted coarser for `DEMOTE_AFTER_FRAMES`
    /// frames, and as long after its last promotion, is demoted
    /// (TXS-WANT-005). A texture with a change already queued, or a promotion
    /// the host is still reading, waits.
    ///
    /// With a texture budget set ([`Self::set_texture_budget`]) the same pass
    /// spends it: over budget it demotes one level at a time in
    /// TXS-BUD-003's order, and a promotion that does not fit takes only from
    /// textures wanted strictly before it and is declined, evicting nothing,
    /// when they cannot make room (TXS-BUD-004).
    pub fn apply_wanted<S: std::hash::BuildHasher>(
        &mut self,
        wanted: &HashMap<TextureHandle, residency::WantedMip, S>,
    ) -> WantedStats {
        use residency::{WantedCase, DEMOTE_AFTER_FRAMES};
        let frame = self.current_frame_id;
        // The level each texture with a change on the way will be left at:
        // queued for upload, or still being read by the host (TXS-BUD-008).
        let changing: rustc_hash::FxHashMap<TextureHandle, u32> = self
            .pending_promotions
            .iter()
            .filter_map(|upload| Some((upload.handle, upload.change?.new_first)))
            .chain(self.reads_in_flight.iter().map(|(&handle, &target)| (handle, target)))
            .collect();
        let mut stats = WantedStats::default();
        let mut candidates: Vec<(WantedCase, u32, f32, TextureHandle, u32)> = Vec::new();
        let mut demotions = Vec::new();
        for (&handle, source) in self.stream_sources.iter_mut() {
            let Some(r) = self
                .textures
                .get(handle as usize)
                .and_then(|entry| entry.residency)
            else {
                continue;
            };
            let w = wanted
                .get(&handle)
                .copied()
                .unwrap_or(residency::WantedMip {
                    level: r.floor_first,
                    case: WantedCase::Neither,
                    distance: f32::INFINITY,
                });
            let target = w.level.min(r.floor_first);
            source.wanted = Some((target, w.case));
            if w.case != WantedCase::Neither {
                source.last_wanted_frame = frame;
            }
            if target < r.first_resident {
                stats.deficits += 1;
                source.coarser_since = None;
                // #7167, #7169 — a source floored from other files than the
                // promotion reads keeps its levels.
                if !changing.contains_key(&handle)
                    && frame >= source.retry_after_frame
                    && source.generation == self.promotable_generation
                {
                    candidates.push((
                        w.case,
                        r.first_resident - target,
                        w.distance,
                        handle,
                        target,
                    ));
                }
            } else if target > r.first_resident {
                source.declined_target = None;
                let since = *source.coarser_since.get_or_insert(frame);
                let settled = frame.wrapping_sub(since) >= DEMOTE_AFTER_FRAMES
                    && source
                        .last_promoted_frame
                        .is_none_or(|promoted| frame.wrapping_sub(promoted) >= DEMOTE_AFTER_FRAMES);
                if settled && !changing.contains_key(&handle) {
                    demotions.push((handle, target));
                    source.coarser_since = None;
                }
            } else {
                source.declined_target = None;
                source.coarser_since = None;
            }
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.total_cmp(&b.2)));
        let mut budget_demotions = Vec::new();
        if let Some(budget) = self.texture_budget {
            self.spend_budget(
                budget.bytes,
                &changing,
                &mut candidates,
                &mut budget_demotions,
                &mut stats,
            );
        }
        stats.requests = candidates.len() as u32;
        self.promotion_requests = candidates
            .into_iter()
            .map(|(_, _, _, handle, target)| (handle, target))
            .collect();
        demotions.retain(|(handle, _)| !budget_demotions.iter().any(|(b, _)| b == handle));
        for (handle, target) in budget_demotions {
            if self.queue_demotion(handle, target) {
                stats.demotions += 1;
                stats.evictions += 1;
                self.stream_counters.evictions += 1;
            }
        }
        for (handle, target) in demotions {
            if self.queue_demotion(handle, target) {
                stats.demotions += 1;
            }
        }
        stats
    }

    /// M39 TXS-BUD-002 — `bytes` of **whole** textures will arrive when work
    /// the host calls `key` finishes (a map it derives off the frame thread).
    /// The budget pass counts them from now on, so no promotion is planned
    /// into room they are about to take. The host ends this with
    /// [`Self::settle_expected_whole`].
    pub fn expect_whole_bytes(&mut self, key: &str, bytes: u64) {
        self.expected_whole.insert(key.to_owned(), bytes);
    }

    /// The work under `key` finished: what it made is queued now, or nothing
    /// is coming.
    pub fn settle_expected_whole(&mut self, key: &str) {
        self.expected_whole.remove(key);
    }

    /// M39 TXS-BUD-001 — whether the budget is due for re-derivation: the
    /// first call, `override_mib` having changed, or half a second since the
    /// last derivation. Marks the derivation taken when it answers `true`.
    pub fn texture_budget_due(&mut self, override_mib: u64) -> bool {
        let now = std::time::Instant::now();
        let due = self.texture_budget_sampled.is_none_or(|(at, last)| {
            last != override_mib || now.duration_since(at) >= std::time::Duration::from_millis(500)
        });
        if due {
            self.texture_budget_sampled = Some((now, override_mib));
        }
        due
    }

    /// The budget pass's persistent scratch, as `(len, capacity, element
    /// size)` for `fill_scratch_telemetry`.
    pub fn budget_scratch_telemetry(&self) -> (usize, usize, usize) {
        (
            self.budget_scratch.len(),
            self.budget_scratch.capacity(),
            std::mem::size_of::<BudgetRow>(),
        )
    }

    /// M39 TXS-BUD-001 — set the texture pool budget the wanted pass spends.
    pub fn set_texture_budget(&mut self, budget: TextureBudget) {
        self.texture_budget = Some(budget);
    }

    /// M39 — the budget in force, `None` before the renderer derived one.
    pub fn texture_budget(&self) -> Option<TextureBudget> {
        self.texture_budget
    }

    /// Bytes of every texture image the registry holds, live and retiring:
    /// the figure the budget derivation takes out of the process's device
    /// memory to find what is not a texture.
    pub fn texture_image_bytes(&self) -> u64 {
        (0..self.textures.len() as u32).map(|handle| self.texture_bytes(handle)).sum()
    }

    /// Bytes of one handle's images, live and retiring; 0 for a handle the
    /// registry does not hold.
    pub fn texture_bytes(&self, handle: u32) -> u64 {
        self.textures.get(handle as usize).map_or(0, |entry| {
            entry
                .texture
                .iter()
                .map(|texture| texture.allocation_bytes())
                .chain(
                    entry
                        .pending_destroy
                        .iter()
                        .map(|(_, texture)| texture.allocation_bytes()),
                )
                .sum()
        })
    }

    /// M39 TXS-BUD-002…004 — spend the texture budget on this frame's
    /// plan. `changing` maps a handle with a change queued, or a promotion
    /// being read, to the first level that change leaves resident; those rows
    /// count their bytes but cannot be reordered.
    ///
    /// Accounting is payload bytes from the DDS headers for streamed
    /// textures plus the allocated bytes of **whole** ones. Floors are never
    /// evicted; when floors, whole textures and changes on the way alone
    /// exceed the budget one warning names the totals.
    ///
    /// Both passes take one level at a time in TXS-BUD-003's order
    /// ([`EvictionCursor`]): textures outside the hysteresis window before
    /// those inside it, oldest last-wanted frame first, and among equals the
    /// levels finer than wanted before wanted ones, one level each.
    ///
    /// 1. Over budget: take levels until the plan fits or every unlocked
    ///    texture is at its floor.
    /// 2. Each promotion candidate, in queue order: kept if it fits; else
    ///    made to fit by taking from textures outside the window that were
    ///    last wanted strictly before it; else dropped from the queue,
    ///    evicting nothing, and counted as declined once per episode
    ///    (TXS-BUD-004). A texture wanted this frame is never taken from to
    ///    fund another's promotion, so two wanted textures cannot swap levels
    ///    frame after frame.
    fn spend_budget(
        &mut self,
        budget: u64,
        changing: &rustc_hash::FxHashMap<TextureHandle, u32>,
        candidates: &mut Vec<(residency::WantedCase, u32, f32, TextureHandle, u32)>,
        demotions: &mut Vec<(TextureHandle, u32)>,
        stats: &mut WantedStats,
    ) {
        let frame = self.current_frame_id;
        let mut rows = std::mem::take(&mut self.budget_scratch);
        rows.clear();
        let whole_bytes: u64 = self
            .textures
            .iter()
            .filter(|entry| entry.residency.is_none())
            .filter_map(|entry| entry.texture.as_ref())
            .map(|texture| texture.allocation_bytes())
            .sum::<u64>()
            + self.expected_whole.values().sum::<u64>();
        for (&handle, source) in &self.stream_sources {
            let Some(r) = self
                .textures
                .get(handle as usize)
                .and_then(|entry| entry.residency)
            else {
                continue;
            };
            rows.push(BudgetRow {
                handle,
                cur: changing.get(&handle).copied().unwrap_or(r.first_resident),
                floor_first: r.floor_first,
                wanted: source
                    .wanted
                    .map_or(r.floor_first, |(level, _)| level.min(r.floor_first)),
                last_wanted: source.last_wanted_frame,
                locked: changing.contains_key(&handle),
                recent: source.last_promoted_frame.is_some_and(|promoted| {
                    frame.wrapping_sub(promoted) < residency::DEMOTE_AFTER_FRAMES
                }),
                demoted: false,
            });
        }
        rows.sort_unstable_by_key(|row| row.handle);
        let sources = &self.stream_sources;
        let level_bytes = |row: &BudgetRow| -> u64 {
            sources
                .get(&row.handle)
                .and_then(|source| source.level_bytes.get(row.cur as usize))
                .copied()
                .unwrap_or(0)
        };
        let mut projected: u64 = whole_bytes
            + rows
                .iter()
                .map(|row| sources.get(&row.handle).map_or(0, |s| s.bytes_from(row.cur)))
                .sum::<u64>();

        let bytes_from = |row: &BudgetRow, first: u32| -> u64 {
            sources.get(&row.handle).map_or(0, |s| s.bytes_from(first))
        };
        // Take `row`'s finest planned level out of `projected`.
        let drop_level = |row: &mut BudgetRow, projected: &mut u64| {
            *projected = projected.saturating_sub(level_bytes(row));
            row.cur += 1;
            row.demoted = true;
        };

        if projected > budget {
            let mut cursor = EvictionCursor::new(eviction_order(&rows, |row| {
                !row.locked && row.cur < row.floor_first
            }));
            while projected > budget {
                let Some(i) = cursor.next(&rows) else {
                    break;
                };
                drop_level(&mut rows[i], &mut projected);
            }
            if projected > budget {
                if !self.budget_floor_warned {
                    self.budget_floor_warned = true;
                    let floors: u64 = rows
                        .iter()
                        .map(|row| {
                            sources
                                .get(&row.handle)
                                .map_or(0, |s| s.bytes_from(row.floor_first))
                        })
                        .sum();
                    log::warn!(
                        "texture budget {} MiB cannot be met: floors {} MiB + whole textures \
                         {} MiB leave {} MiB of other residents (queued changes and reads in \
                         flight) above it",
                        budget >> 20,
                        floors >> 20,
                        whole_bytes >> 20,
                        projected.saturating_sub(floors + whole_bytes) >> 20,
                    );
                }
            } else {
                self.budget_floor_warned = false;
            }
        } else {
            self.budget_floor_warned = false;
        }

        // Promotions, in queue order.
        let mut declined: Vec<(TextureHandle, u32)> = Vec::new();
        let mut pool: Option<FundingPool> = None;
        let mut kept = Vec::with_capacity(candidates.len());
        for candidate in candidates.drain(..) {
            let (_, _, _, handle, target) = candidate;
            let Ok(i) = rows.binary_search_by_key(&handle, |row| row.handle) else {
                continue;
            };
            if rows[i].demoted || rows[i].locked || target >= rows[i].cur {
                continue;
            }
            let delta = bytes_from(&rows[i], target) - bytes_from(&rows[i], rows[i].cur);
            if projected + delta > budget {
                let pool = pool.get_or_insert_with(|| FundingPool::new(&rows, bytes_from));
                let need = projected + delta - budget;
                if pool.available_before(&rows, rows[i].last_wanted) < need {
                    declined.push((handle, target));
                    continue;
                }
                let goal = budget.saturating_sub(delta);
                while projected > goal {
                    let Some(j) = pool.cursor.next(&rows) else {
                        break;
                    };
                    let before = projected;
                    drop_level(&mut rows[j], &mut projected);
                    pool.taken += before - projected;
                }
            }
            projected += delta;
            rows[i].cur = target;
            kept.push(candidate);
        }
        *candidates = kept;

        for (handle, target) in declined {
            if let Some(source) = self.stream_sources.get_mut(&handle)
                && source.declined_target != Some(target) {
                    source.declined_target = Some(target);
                    stats.declines += 1;
                    self.stream_counters.declines += 1;
                }
        }
        demotions.extend(
            rows.iter()
                .filter(|row| row.demoted)
                .map(|row| (row.handle, row.cur)),
        );
        self.budget_scratch = rows;
    }

    /// M39 — queue a demotion of a streamed texture to first resident level
    /// `target` (never coarser than its floor). A demotion uploads nothing,
    /// so the source's DDS header is all the queued change carries.
    /// `false` when the handle is not streamed or nothing would move.
    pub fn queue_demotion(&mut self, handle: TextureHandle, target: u32) -> bool {
        let Some(source) = self.stream_sources.get(&handle).cloned() else {
            return false;
        };
        let demotes = self
            .textures
            .get(handle as usize)
            .and_then(|entry| entry.residency)
            .is_some_and(|residency| target > residency.first_resident);
        demotes
            && self
                .queue_residency_change(
                    handle,
                    target,
                    source.header,
                    source.clamp_mode,
                    source.color_space,
                    source.path.to_string(),
                )
                .is_some()
    }

    /// M39 — queue the change a [`PromotionRequest`] asked for, from the
    /// bytes the host read (a DDS file whose payload starts at or above the
    /// request's target). [`PromotionLanding::NothingToDo`] when the handle
    /// was released or already holds the target; [`PromotionLanding::Unusable`]
    /// when the bytes do not cover it, which backs the texture off like a
    /// failed read ([`Self::note_promotion_read_failed`]). Whatever the
    /// outcome, the read is no longer in flight; a queued change carries its
    /// bytes on in the budget.
    pub fn queue_promotion_bytes(
        &mut self,
        handle: TextureHandle,
        target: u32,
        dds_bytes: Vec<u8>,
    ) -> PromotionLanding {
        self.reads_in_flight.remove(&handle);
        if self.stale_reads.remove(&handle) {
            return PromotionLanding::NothingToDo;
        }
        let Some(source) = self.stream_sources.get(&handle).cloned() else {
            return PromotionLanding::NothingToDo;
        };
        let moves = self.textures.get(handle as usize).is_some_and(|entry| {
            entry.ref_count > 0 && entry.residency.is_some_and(|r| r.plan(target).is_some())
        });
        if !moves {
            return PromotionLanding::NothingToDo;
        }
        match self.queue_residency_change(
            handle,
            target,
            dds_bytes,
            source.clamp_mode,
            source.color_space,
            source.path.to_string(),
        ) {
            Some(_) => PromotionLanding::Queued,
            None => {
                self.note_promotion_read_failed(handle);
                PromotionLanding::Unusable
            }
        }
    }

    /// #7129 — the host's read for a promotion of `handle` failed (no entry,
    /// an unreadable one, or bytes too short for the target): it is not
    /// requested again for [`residency::READ_FAILURE_RETRY_FRAMES`] frames,
    /// instead of being re-read every frame it stays wanted.
    pub fn note_promotion_read_failed(&mut self, handle: TextureHandle) {
        self.reads_in_flight.remove(&handle);
        // A stale read's failure says nothing about the texture there now.
        if self.stale_reads.remove(&handle) {
            return;
        }
        if let Some(source) = self.stream_sources.get_mut(&handle) {
            source.retry_after_frame = self
                .current_frame_id
                .wrapping_add(residency::READ_FAILURE_RETRY_FRAMES);
        }
    }

    /// M39 — queued promotions and demotions, for telemetry.
    pub fn pending_promotion_count(&self) -> usize {
        self.pending_promotions.len()
    }

    /// [`Self::note_first_install`] for each first upload of a submitted batch.
    fn note_first_installs(&mut self, staged: &[StagedUpload]) {
        for first in staged.iter().filter(|s| s.change.is_none()) {
            let floor_whole = first.floor.as_ref().map(|&(_, whole, ..)| whole);
            self.note_first_install(first.dx10_record, floor_whole);
        }
    }

    /// M39 TXS-SRC-004 — count one installed first upload. `floor_whole_file`
    /// is `None` for a texture installed whole by class, which has no floor
    /// read, and otherwise whether the floor's bytes were the whole file. A
    /// BA2 DX10 record read whole for its floor is counted apart from a BSA
    /// or loose file.
    pub(crate) fn note_first_install(&mut self, dx10_record: bool, floor_whole_file: Option<bool>) {
        let counters = &mut self.stream_counters;
        counters.dx10_records_resolved += u64::from(dx10_record);
        match floor_whole_file {
            Some(false) => counters.floors_from_tail += 1,
            Some(true) if dx10_record => counters.floors_dx10_whole_file += 1,
            Some(true) => counters.floors_from_whole_file += 1,
            None => {}
        }
    }

    /// M39 — record a residency change that just landed: the hysteresis
    /// frames `apply_wanted` reads (TXS-WANT-005) and the session counters
    /// (TXS-TEL-002). A promotion and a demotion of one texture landing
    /// within `DEMOTE_AFTER_FRAMES` of each other, either order, is churn.
    pub(crate) fn note_change_landed(&mut self, handle: TextureHandle, change: ResidencyChange) {
        use residency::DEMOTE_AFTER_FRAMES;
        let frame = self.current_frame_id;
        let within = |other: Option<u64>| {
            other.is_some_and(|other| frame.wrapping_sub(other) < DEMOTE_AFTER_FRAMES)
        };
        let counters = &mut self.stream_counters;
        let source = self.stream_sources.get_mut(&handle);
        if change.is_promotion() {
            counters.promotions += 1;
            if let Some(source) = source {
                counters.churn += u64::from(within(source.last_demoted_frame));
                source.last_promoted_frame = Some(frame);
            }
        } else {
            counters.demotions += 1;
            if let Some(source) = source {
                counters.churn += u64::from(within(source.last_promoted_frame));
                source.last_demoted_frame = Some(frame);
            }
        }
    }

    /// M39 TXS-TEL-002 — record a cell load's floor-ready time once its last
    /// texture flush has run: every texture the load reserved has left
    /// **reserved** (PRD §8). `started` is the load's own clock, taken after
    /// its record parse (which reads no texture and costs the same with
    /// streaming on and off). With streaming off this times the full-chain
    /// flush, the A6 control. `None` (nothing recorded) while uploads are
    /// still queued.
    pub fn record_cell_load_ready(&mut self, started: std::time::Instant) -> Option<f64> {
        if !self.pending_dds_uploads.is_empty() {
            return None;
        }
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.cell_loads_timed += 1;
        self.last_floor_ready_ms = elapsed_ms;
        Some(elapsed_ms)
    }

    /// M39 TXS-TEL-002 — cell loads `record_cell_load_ready` has timed; a
    /// change restarts the host's settle clock.
    pub fn cell_loads_timed(&self) -> u64 {
        self.cell_loads_timed
    }

    /// M39 — whether no promotion is requested of the host or queued for
    /// upload: the registry's half of "settled" (PRD §8 settle time; the
    /// host adds its reads in flight).
    pub fn promotions_idle(&self) -> bool {
        self.promotion_requests.is_empty()
            && self
                .pending_promotions
                .iter()
                .all(|upload| upload.change.is_none_or(|change| !change.is_promotion()))
    }

    /// M39 — refresh what `tex.residency` and the `tex-stream:` bench line
    /// print (TXS-TEL-001/002). One pass over the slots, every frame (so the
    /// session peak sees each frame's total), reusing `out`'s per-handle
    /// buffer.
    pub fn fill_residency_telemetry(
        &mut self,
        out: &mut byroredux_core::ecs::TextureResidencyTelemetry,
    ) {
        let mut t = byroredux_core::ecs::TextureResidencyTelemetry {
            streaming: self.streaming,
            queued_changes: self.pending_promotions.len() as u64,
            promotion_requests: self.promotion_requests.len() as u64,
            promotions: self.stream_counters.promotions,
            demotions: self.stream_counters.demotions,
            churn: self.stream_counters.churn,
            floors_from_tail: self.stream_counters.floors_from_tail,
            floors_from_whole_file: self.stream_counters.floors_from_whole_file,
            dx10_records_resolved: self.stream_counters.dx10_records_resolved,
            floors_dx10_whole_file: self.stream_counters.floors_dx10_whole_file,
            budget_bytes: self.texture_budget.map_or(0, |b| b.bytes),
            budget_source: self.texture_budget.map_or("none", |b| b.source.label()),
            budget_capacity_bytes: self.texture_budget.map_or(0, |b| b.capacity_bytes),
            budget_reserve_bytes: self.texture_budget.map_or(0, |b| b.reserve_bytes),
            evictions: self.stream_counters.evictions,
            declines: self.stream_counters.declines,
            promotion_cap_bytes: MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME,
            hysteresis_frames: residency::DEMOTE_AFTER_FRAMES,
            cell_loads_timed: self.cell_loads_timed,
            floor_ready_ms: self.last_floor_ready_ms,
            // Refreshed every frame: keep last frame's allocation.
            per_handle: {
                let mut per_handle = std::mem::take(&mut out.per_handle);
                per_handle.clear();
                per_handle
            },
            paths: {
                let mut paths = std::mem::take(&mut out.paths);
                paths.clear();
                paths
            },
            frame: self.current_frame_id,
            last_wanted_frames: {
                let mut frames = std::mem::take(&mut out.last_wanted_frames);
                frames.clear();
                frames
            },
            ..Default::default()
        };
        let add = |slot: &mut (u64, u64), bytes: u64| {
            slot.0 += 1;
            slot.1 += bytes;
        };
        for (slot, entry) in self.textures.iter().enumerate() {
            t.retiring_bytes += entry
                .pending_destroy
                .iter()
                .map(|(_, texture)| texture.allocation_bytes())
                .sum::<u64>();
            let Some(texture) = entry.texture.as_ref() else {
                if entry.ref_count > 0 {
                    t.reserved += 1;
                }
                t.per_handle.push(None);
                t.paths.push(None);
                t.last_wanted_frames.push(0);
                continue;
            };
            let bytes = texture.allocation_bytes();
            t.resident_bytes += bytes;
            match entry.residency {
                Some(r) => {
                    t.floor_bytes += r.floor_bytes;
                    let state = if r.first_resident == 0 {
                        &mut t.full
                    } else if r.first_resident == r.floor_first {
                        &mut t.floor
                    } else {
                        &mut t.partial
                    };
                    add(state, bytes);
                    debug_assert_eq!(r.resident_levels(), r.mip_count - r.first_resident);
                    let (wanted, case) = self
                        .stream_sources
                        .get(&(slot as TextureHandle))
                        .and_then(|source| source.wanted)
                        .map_or((u32::MAX, u32::MAX), |(level, case)| (level, case as u32));
                    if wanted != u32::MAX && wanted < r.first_resident {
                        t.deficits += 1;
                    }
                    t.per_handle.push(Some([
                        r.first_resident,
                        r.floor_first,
                        r.mip_count,
                        wanted,
                        case,
                    ]));
                    let source = self.stream_sources.get(&(slot as TextureHandle));
                    t.paths
                        .push(source.map(|source| std::sync::Arc::clone(&source.path)));
                    t.last_wanted_frames
                        .push(source.map_or(0, |source| source.last_wanted_frame));
                }
                None => {
                    let class = if texture.view_kind == TextureViewKind::Cube {
                        &mut t.whole_cube
                    } else if texture.level_count() <= 1 {
                        &mut t.whole_single_level
                    } else {
                        &mut t.whole_chain
                    };
                    add(class, bytes);
                    t.per_handle.push(None);
                    t.paths.push(None);
                    t.last_wanted_frames.push(0);
                }
            }
        }
        self.peak_resident_bytes = self.peak_resident_bytes.max(t.resident_bytes);
        t.peak_resident_bytes = self.peak_resident_bytes;
        let whole = t.whole_cube.1 + t.whole_single_level.1 + t.whole_chain.1;
        t.above_floor_bytes = t.resident_bytes.saturating_sub(t.floor_bytes + whole);
        self.peak_above_floor_bytes = self.peak_above_floor_bytes.max(t.above_floor_bytes);
        t.peak_above_floor_bytes = self.peak_above_floor_bytes;
        *out = t;
    }

    /// M39 — flush queued promotions and demotions in queue order, staging
    /// at most `max_bytes` (at least one change per call, as one oversized
    /// upload cannot be split), through the same sub-batch path as first
    /// uploads (TXS-UP-004). Called once per frame.
    pub fn flush_pending_promotions(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        transfer_fence: &std::sync::Mutex<vk::Fence>,
        max_bytes: vk::DeviceSize,
    ) -> Result<usize> {
        let take = promotion_take_count(
            &self.pending_promotions,
            max_bytes,
            MAX_RESIDENCY_CHANGES_PER_FRAME,
        );
        if take == 0 {
            return Ok(0);
        }
        let batch: Vec<PendingDdsUpload> = self.pending_promotions.drain(..take).collect();
        self.flush_upload_batch(
            device,
            allocator,
            queue,
            command_pool,
            transfer_fence,
            batch,
        )
    }

    /// Total bytes the queued DDS uploads will stage — the figure the cell
    /// loader's yield trigger compares against [`MAX_UPLOAD_BATCH_BYTES`]
    /// (#4197). Priced by [`crate::vulkan::dds::staged_bytes`], the same
    /// figure the flush budgets its sub-batches by, so it is the expanded
    /// size for a 16/24-bpp source rather than the file's (#4835).
    pub fn pending_dds_upload_bytes(&self) -> vk::DeviceSize {
        queued_upload_sizes(&self.pending_dds_uploads).iter().sum()
    }

    /// Drain the queued DDS uploads with one batched submit + fence-wait
    /// per sub-batch of at most [`MAX_UPLOAD_BATCH_BYTES`] (#4197).
    /// Pre-#881 each `Texture::from_dds_with_mip_chain`
    /// paid its own `vkQueueSubmit` + `vkWaitForFences(.., u64::MAX)`,
    /// so a worldspace edge crossing with 100 fresh DDS textures
    /// burned ~100 sync stalls (~50–100 ms) on the main thread. The
    /// queueing path collapses those to one stall per byte-bounded
    /// sub-batch — usually a single one, since a cell's queue rarely
    /// reaches the bound.
    ///
    /// Returns the number of textures uploaded (≥ 0). On any
    /// recording error the queue is taken and dropped, not preserved
    /// for retry — sub-batches that already completed stay installed, but
    /// every entry in the failed sub-batch and every later one is gone, and any
    /// handle already reserved for it (via `queue_or_hit`) stays
    /// `texture: None` forever, cache-HIT-redirected to a dead handle
    /// until every reference to it drops (see #1922 for the fix-vs-
    /// document tradeoff). A failure before `vkQueueSubmit` frees the
    /// partial command buffer without submitting and destroys the failed
    /// sub-batch's staged images and staging buffers at once. On a submit or
    /// fence-wait error the GPU may still be reading them, so they are
    /// leaked instead — never returned to the pool, never destroyed (#4891;
    /// the same policy as `GpuBuffer::create_device_local_buffers_batched`).
    /// A future-proof alternative would defer-destroy them, but that error
    /// class is device loss, already a fatal-style path.
    ///
    /// Empty queue → no-op (returns `Ok(0)` without allocating a
    /// command buffer or touching the queue mutex).
    pub fn flush_pending_uploads(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        transfer_fence: &std::sync::Mutex<vk::Fence>,
    ) -> Result<usize> {
        if self.pending_dds_uploads.is_empty() {
            return Ok(0);
        }

        // Move the queue out so we can borrow `&mut self` across the
        // record loop without aliasing the field. On a recording
        // error the rest of the taken queue is simply dropped — there
        // is no push-back, so any entries not yet staged at the point
        // of failure are lost, not retried (#1922).
        let pending = std::mem::take(&mut self.pending_dds_uploads);
        let count = pending.len();

        // #4197 — every staging buffer in one submit stays live until that
        // submit's fence wait returns, and `StagingPool` bounds only what it
        // retains. Drain in sub-batches of at most `MAX_UPLOAD_BATCH_BYTES`;
        // each releases its staging back to the pool before the next one
        // acquires, so peak staging is one sub-batch rather than the queue.
        // #4835 — sized by what each upload STAGES, not by its file length: a
        // 128-byte 16/24-bpp header expands to hundreds of MB, and weighing it
        // at 128 B let the queue exceed the bound this split exists to keep.
        let sizes = queued_upload_sizes(&pending);
        let batches = upload_batch_ranges(&sizes, MAX_UPLOAD_BATCH_BYTES);
        let batch_count = batches.len();
        let mut remaining = pending.into_iter();
        let mut uploaded = 0;
        for (index, range) in batches.into_iter().enumerate() {
            let batch: Vec<PendingDdsUpload> = remaining.by_ref().take(range.len()).collect();
            match self.flush_upload_batch(
                device,
                allocator,
                queue,
                command_pool,
                transfer_fence,
                batch,
            ) {
                Ok(staged) => uploaded += staged,
                Err(e) => {
                    let dropped = remaining.len();
                    if dropped > 0 {
                        log::warn!(
                            "flush_pending_uploads: sub-batch {}/{batch_count} failed; \
                             {dropped} later queued uploads dropped with it",
                            index + 1,
                        );
                    }
                    return Err(e);
                }
            }
        }

        log::info!(
            "Flushed {uploaded} queued DDS uploads ({count} originally enqueued, \
             {batch_count} sub-batch(es))",
        );
        Ok(uploaded)
    }

    /// Record, submit, fence-wait and install one sub-batch of queued
    /// uploads for [`Self::flush_pending_uploads`].
    fn flush_upload_batch(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        transfer_fence: &std::sync::Mutex<vk::Fence>,
        pending: Vec<PendingDdsUpload>,
    ) -> Result<usize> {
        let count = pending.len();
        let mut batch = BatchRecording {
            staged: Vec::with_capacity(count),
            failed_changes: Vec::new(),
            changes: residency::StagedChanges::default(),
        };

        // Use the persistent transfer fence (#302) so we don't pay a
        // per-flush vk::Fence create/destroy. `with_one_time_commands_reuse_fence`
        // resets + locks the fence for the duration.
        let record_result = crate::vulkan::texture::with_one_time_commands_reuse_fence(
            device,
            queue,
            command_pool,
            transfer_fence,
            |cmd| {
                for (index, upload) in pending.iter().enumerate() {
                    self.record_queued_upload(device, allocator, cmd, index, upload, &mut batch);
                }
                Ok(())
            },
        );
        let BatchRecording {
            staged,
            failed_changes,
            ..
        } = batch;

        // Submit + wait done by `with_one_time_commands_reuse_fence`.
        // After it returns successfully, every recorded upload's GPU
        // work has retired, so each StagingGuard can be released +
        // each Texture installed into its slot's descriptor.
        if let Err(e) = record_result {
            discard_failed_batch(device, allocator, staged, &e);
            return Err(e);
        }
        self.note_declined_changes(failed_changes);
        let staged_count = staged.len();
        let floor_sources = self.install_staged(device, staged);
        self.record_floor_sources(&pending, floor_sources);

        log::debug!("Flushed DDS upload sub-batch: {staged_count} of {count} staged");
        Ok(staged_count)
    }

    /// Record one queued upload into the batch's command buffer, for
    /// [`Self::flush_upload_batch`]: a residency change of a live streamable
    /// texture, or a first upload (a floor, with streaming on). An upload
    /// that cannot be recorded is logged and left out of `batch`.
    fn record_queued_upload(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        cmd: vk::CommandBuffer,
        index: usize,
        upload: &PendingDdsUpload,
        batch: &mut BatchRecording,
    ) {
        // #4879 — the release path purges queued uploads for
        // freed handles, but a slot whose last reference is
        // already gone must never be installed: `ref_count == 0`
        // means `decrement_ref` will refuse every future
        // release, so the texture would orphan for the process
        // lifetime. Skip before paying the parse/staging cost.
        if self
            .textures
            .get(upload.handle as usize)
            .is_some_and(|entry| entry.ref_count == 0)
        {
            log::warn!(
                "Skipping queued DDS upload '{}': handle {} was released before flush",
                upload.path,
                upload.handle,
            );
            return;
        }
        let meta = match crate::vulkan::dds::parse_dds_with_color_space(
            &upload.dds_bytes,
            upload.color_space,
        ) {
            Ok(m) => m,
            Err(e) => {
                log::warn!(
                    "Failed to parse DDS '{}': {} — dropping queued upload",
                    upload.path,
                    e,
                );
                return;
            }
        };
        let parsed_view_kind = if meta.is_cubemap {
            TextureViewKind::Cube
        } else {
            TextureViewKind::D2
        };
        if parsed_view_kind != upload.view_kind {
            log::warn!(
                "DDS '{}' changed view kind between queue and flush ({:?} -> {:?}); dropping upload",
                upload.path,
                upload.view_kind,
                parsed_view_kind,
            );
            return;
        }
        if let Some(entry) = self.textures.get_mut(upload.handle as usize) {
            entry.has_alpha = crate::vulkan::dds::format_has_alpha(meta.format);
        }
        let pixel_data = crate::vulkan::dds::upload_pixels(&meta, &upload.dds_bytes);
        let sampler = self.samplers[upload.clamp_mode as usize];
        // M39 — a BA2 floor read keeps the full-chain header over
        // a payload that starts at its last chunk's level.
        let payload_first = if meta.array_layers == 1 && meta.expand.is_none() {
            crate::vulkan::dds::payload_first_level(&meta, pixel_data.len())
        } else {
            0
        };

        // M39 — a promotion or demotion of a live streamable
        // texture: only if it still holds the range the change
        // was planned against (a later change or a release may
        // have moved it since).
        if let Some(change) = upload.change {
            let old_image =
                self.textures.get(upload.handle as usize).and_then(|entry| {
                    let current = entry.residency?;
                    let texture = entry.texture.as_ref()?;
                    (current.first_resident == change.old_first)
                        .then_some(texture.image)
                });
            let Some(old_image) = old_image else {
                log::debug!(
                    "Skipping stale residency change for '{}' ({change:?})",
                    upload.path,
                );
                return;
            };
            // #6738 — `entry.residency` moves only when the batch
            // installs, so a second change for this handle would
            // pass the check above too. It is stale by
            // construction; it replans on a later frame.
            if !batch.changes.claim(upload.handle) {
                log::debug!(
                    "Skipping second residency change for '{}' in one batch ({change:?})",
                    upload.path,
                );
                return;
            };
            let upload_levels = change.upload_levels();
            let bytes: &[u8] = if upload_levels.is_empty() {
                &[]
            } else if upload_levels.start < payload_first {
                log::warn!(
                    "Residency change for '{}' needs level {} but its bytes start at {}; dropping it",
                    upload.path,
                    upload_levels.start,
                    payload_first,
                );
                return;
            } else {
                let Some(bytes) = crate::vulkan::dds::level_payload(
                    &meta,
                    &pixel_data,
                    upload_levels,
                    payload_first,
                ) else {
                    // #6737 — a truncated payload cannot hold the
                    // levels its header describes; refuse the
                    // change rather than slice past the end.
                    log::warn!(
                        "Residency change for '{}' needs bytes past the end of its {}-byte payload; dropping it",
                        upload.path,
                        pixel_data.len(),
                    );
                    return;
                };
                bytes
            };
            match crate::vulkan::texture::Texture::record_dds_residency_change(
                DdsRecording { device, allocator, cmd },
                DdsPayload { meta: &meta, pixel_data: bytes },
                change,
                old_image,
                sampler,
                self.staging_pool.as_mut(),
            ) {
                Ok((texture, staging)) => batch.staged.push(StagedUpload {
                    handle: upload.handle,
                    texture,
                    staging,
                    change: Some(change),
                    floor: None,
                    dx10_record: false,
                }),
                Err(e) => {
                    // TXS-BUD-007 — the texture keeps the image
                    // it has (the old one retires only once the
                    // new one is installed): counted, and not
                    // retried for a while.
                    log::warn!(
                        "Failed to record residency change for '{}': {} — texture left as it was",
                        upload.path,
                        e,
                    );
                    batch.failed_changes.push((upload.handle, change.new_first));
                }
            }
            return;
        }

        let floor_first = self.first_upload_floor(
            &meta,
            upload.view_kind,
            upload.generation,
            upload.dx10_record,
            payload_first,
        );
        let first_mip = floor_first.unwrap_or(0);
        // #6737 — the range comes from the header; a truncated
        // payload is refused here, before any slice, so the
        // size check in `record_dds_upload` is reached by
        // well-formed uploads only.
        let Some(level_bytes) = crate::vulkan::dds::upload_payload(
            &meta,
            &pixel_data,
            first_mip,
            payload_first,
        ) else {
            log::warn!(
                "DDS '{}' payload ({} bytes) is shorter than its header's chain; dropping queued upload",
                upload.path,
                pixel_data.len(),
            );
            return;
        };
        // #1542: a 16/24-bpp `DDPF_RGB` source is CPU-expanded to
        // R8G8B8A8. Its raw bytes aren't RGBA8 yet, so skip
        // `average_rgb` for it (it would misread the packed
        // pixels) — these are UI/font atlases, never diffuse
        // albedo anyway. The average reads the smallest level,
        // which a floor holds (TXS-RES-006).
        if upload.color_space == TextureColorSpace::Srgb && meta.expand.is_none()
            && let Some(avg) = crate::vulkan::dds::average_rgb_levels(
                &meta,
                level_bytes,
                first_mip,
            )
                && let Some(entry) = self.textures.get_mut(upload.handle as usize) {
                    entry.avg_rgb = Some(avg);
                }
        let (texture, staging) =
            match crate::vulkan::texture::Texture::record_dds_upload(
                DdsRecording { device, allocator, cmd },
                DdsPayload { meta: &meta, pixel_data: level_bytes },
                first_mip,
                floor_first.is_some(),
                sampler,
                self.staging_pool.as_mut(),
            ) {
                Ok(t) => t,
                Err(e) => {
                    log::warn!(
                        "Failed to record DDS upload '{}': {} — dropping queued upload",
                        upload.path,
                        e,
                    );
                    return;
                }
            };
        let floor = floor_first.map(|floor_first| {
            let floor = crate::vulkan::dds::level_byte_range(
                &meta,
                floor_first..meta.mip_count,
            );
            (
                Residency::at_floor(
                    meta.mip_count,
                    floor_first,
                    (floor.end - floor.start) as u64,
                ),
                payload_first == 0,
                index,
                meta.data_offset,
            )
        });
        batch.staged.push(StagedUpload {
            handle: upload.handle,
            texture,
            staging: Some(staging),
            change: None,
            floor,
            dx10_record: upload.dx10_record,
        });
    }

    /// M39 — the floor a first upload installs instead of the whole chain
    /// (TXS-RES-001), or `None` to upload every level: where the streaming
    /// mode covers it, a streamable 2D texture from a promotable source.
    /// 16/24-bpp sources expanded on the CPU stay whole. Bytes that start
    /// above level 0 (a BA2 floor read) can only install as a floor,
    /// whatever the mode says now.
    pub(crate) fn first_upload_floor(
        &self,
        meta: &crate::vulkan::dds::DdsMetadata,
        view_kind: TextureViewKind,
        generation: u64,
        dx10_record: bool,
        payload_first: u32,
    ) -> Option<u32> {
        if payload_first > 0 {
            return Some(payload_first);
        }
        let streamable = self.streaming.streams(dx10_record)
            && generation != Self::UNSTABLE_SOURCE_GENERATION
            && view_kind == TextureViewKind::D2
            && !meta.is_cubemap
            && meta.array_layers == 1
            && meta.expand.is_none();
        streamable
            .then(|| residency::floor_first_level(meta.width, meta.height, meta.mip_count))
            .flatten()
    }

    /// TXS-BUD-007 — a residency change that could not be recorded is
    /// counted, and its texture is not retried for a while.
    fn note_declined_changes(&mut self, failed_changes: Vec<(TextureHandle, u32)>) {
        for (handle, target) in failed_changes {
            self.stream_counters.declines += 1;
            if let Some(source) = self.stream_sources.get_mut(&handle) {
                source.declined_target = Some(target);
                source.retry_after_frame = self
                    .current_frame_id
                    .wrapping_add(residency::DEMOTE_AFTER_FRAMES);
            }
        }
    }

    /// Install a submitted batch's textures: land residency changes, write
    /// the real descriptors over the enqueue-time fallback, move each texture
    /// into its slot and release its staging. Returns the floors installed,
    /// as `(handle, whole, source index, header length)`.
    fn install_staged(
        &mut self,
        device: &ash::Device,
        staged: Vec<StagedUpload>,
    ) -> Vec<(TextureHandle, usize, usize)> {
        // Install textures + write real descriptors. Replaces the
        // fallback redirect installed at enqueue time.
        self.note_first_installs(&staged);
        let current_frame_id = self.current_frame_id;
        let mut floor_sources = Vec::new();
        let mut landed_changes = Vec::new();
        for s in staged {
            let StagedUpload {
                handle,
                texture,
                staging,
                change,
                floor,
                dx10_record: _,
            } = s;

            // #6738 — land a residency change on the tracked residency
            // *before* anything points at the new image: a change planned
            // against a range the entry no longer holds is refused, and its
            // image retires instead of replacing the live one.
            let refused = change.is_some_and(|change| {
                self.textures.get_mut(handle as usize).is_some_and(|entry| {
                    !residency::land_change(entry.residency.as_mut(), change)
                })
            });
            if refused {
                log::warn!(
                    "Residency change for handle {handle} no longer matches its residency at install; retiring the new image"
                );
                if let Some(entry) = self.textures.get_mut(handle as usize) {
                    entry.pending_destroy.push_back((current_frame_id, texture));
                }
            } else {
                // Write descriptor for the real image view + sampler.
                let image_view = texture.image_view;
                let sampler = texture.sampler;
                let binding = texture.view_kind.descriptor_binding();
                let first_level = texture.first_level();
                self.apply_descriptor_write(
                    device,
                    handle,
                    binding,
                    image_view,
                    sampler,
                    first_level,
                );

                // Move the texture into its reserved slot. A residency
                // change replaces the live image, which retires through
                // `pending_destroy` like any replaced image (TXS-RES-004).
                if let Some(entry) = self.textures.get_mut(handle as usize) {
                    if let Some(change) = change {
                        landed_changes.push((handle, change));
                        if let Some(old) = entry.texture.replace(texture) {
                            entry.pending_destroy.push_back((current_frame_id, old));
                        }
                    } else {
                        entry.texture = Some(texture);
                        if let Some((residency, _, source, header_len)) = floor {
                            entry.residency = Some(residency);
                            floor_sources.push((handle, source, header_len));
                        }
                    }
                } else {
                    log::warn!(
                        "flush_pending_uploads: handle {handle} out of bounds; dropping texture"
                    );
                }
            }

            // Release staging back to the pool (or destroy if no
            // pool). The fence-wait above guarantees the GPU is done.
            if let Some(staging) = staging {
                if let Some(pool) = self.staging_pool.as_mut() {
                    staging.release_to(pool);
                } else {
                    staging.destroy();
                }
            }
        }

        for (handle, change) in landed_changes {
            self.note_change_landed(handle, change);
        }
        floor_sources
    }

    /// Record each installed floor's source.
    pub(super) fn record_floor_sources(
        &mut self,
        pending: &[PendingDdsUpload],
        floor_sources: Vec<(TextureHandle, usize, usize)>,
    ) {
        let current_frame_id = self.current_frame_id;
        // M39 — every floor records its source; from then on the wanted-mip
        // pass (`apply_wanted`) decides its promotions, read back by the
        // host. No high-mip bytes are kept (decision Q2 (b)).
        for (handle, source, header_len) in floor_sources {
            let upload = &pending[source];
            let header = upload.dds_bytes[..header_len.min(upload.dds_bytes.len())].to_vec();
            let parsed = crate::vulkan::dds::parse_dds(&header).ok();
            let width = parsed
                .as_ref()
                .map_or(0, |meta| meta.width.max(meta.height));
            let level_bytes = parsed
                .as_ref()
                .map_or_else(Vec::new, crate::vulkan::dds::level_sizes);
            self.insert_stream_source(
                handle,
                StreamSource {
                    path: upload.path.as_str().into(),
                    clamp_mode: upload.clamp_mode,
                    color_space: upload.color_space,
                    header,
                    width,
                    wanted: None,
                    last_wanted_frame: current_frame_id,
                    last_promoted_frame: None,
                    last_demoted_frame: None,
                    coarser_since: None,
                    level_bytes,
                    declined_target: None,
                    retry_after_frame: 0,
                    generation: upload.generation,
                },
            );
        }
    }
}

// Per-upload outputs assembled during recording; consumed
// after the submit + wait completes.
struct StagedUpload {
    handle: TextureHandle,
    texture: crate::vulkan::texture::Texture,
    staging: Option<crate::vulkan::buffer::StagingGuard>,
    /// M39 — `Some` when this replaces a live streamable image.
    change: Option<ResidencyChange>,
    /// M39 — the residency a floor-first upload installs, whether
    /// its source bytes hold the whole chain, the index of that
    /// source in `pending`, and its header length.
    floor: Option<(Residency, bool, usize, usize)>,
    /// TXS-SRC-004 — [`PendingDdsUpload::dx10_record`] of a first upload.
    dx10_record: bool,
}

/// What recording one sub-batch produces, for [`TextureRegistry::flush_upload_batch`].
struct BatchRecording {
    staged: Vec<StagedUpload>,
    /// Residency changes that could not be recorded: `(handle, target first level)`.
    failed_changes: Vec<(TextureHandle, u32)>,
    /// #6738 — the handles this batch already changes.
    changes: residency::StagedChanges,
}

/// A submission failed (#4891): when the copies may still be executing, leak
/// both sides, as the batched buffer path does; when nothing was submitted,
/// destroy the partially-staged textures so their `VkImage` / staging buffer
/// don't leak.
fn discard_failed_batch(
    device: &ash::Device,
    allocator: &SharedAllocator,
    staged: Vec<StagedUpload>,
    e: &anyhow::Error,
) {
    // The pending queue is gone (we `take`d it) — but `path_map`
    // was already populated by `queue_or_hit` at enqueue time, so a
    // later request for the same path cache-HITs the dead
    // `texture: None` handle instead of re-queuing (#1922).
    log::warn!(
        "flush_pending_uploads submission failed ({} uploads dropped): {}",
        staged.len(),
        e,
    );
    if crate::vulkan::texture::OneTimeCommandError::may_be_in_flight(e) {
        // #4891 — submit or fence wait failed: the copies may still
        // be executing, so a host-side destroy could race them. Leak
        // both sides, as the batched buffer path does.
        std::mem::forget(staged);
    } else {
        // Nothing was submitted: destroy the partially-staged
        // textures so their VkImage / staging buffer don't leak.
        for mut s in staged {
            s.texture.destroy(device, allocator);
            if let Some(staging) = s.staging {
                staging.destroy();
            }
        }
    }
}

/// How many queued changes one flush takes: in queue order while their
/// staged bytes fit `max_bytes` and their count stays within `max_changes`
/// (a demotion stages nothing, but still allocates an image and copies the
/// levels it keeps), and always the first (it cannot be split).
pub(super) fn promotion_take_count(
    pending: &[PendingDdsUpload],
    max_bytes: vk::DeviceSize,
    max_changes: usize,
) -> usize {
    let mut bytes: vk::DeviceSize = 0;
    let mut take = 0;
    for upload in pending {
        if take > 0
            && (take >= max_changes || bytes.saturating_add(upload.staged_bytes) > max_bytes)
        {
            break;
        }
        bytes = bytes.saturating_add(upload.staged_bytes);
        take += 1;
    }
    take
}

/// Bytes each queued upload stages, in queue order — the sizes
/// [`upload_batch_ranges`] budgets. The one place the queue is priced for
/// batching, shared by the flush and by [`TextureRegistry::pending_dds_upload_bytes`]
/// (#4835).
pub(super) fn queued_upload_sizes(pending: &[PendingDdsUpload]) -> Vec<vk::DeviceSize> {
    pending.iter().map(|upload| upload.staged_bytes).collect()
}

/// #4197 — split queued uploads, in queue order, into contiguous sub-batches
/// whose byte sizes sum to at most `budget`.
///
/// An upload larger than `budget` on its own gets a sub-batch of one: a single
/// image cannot be split across submits here, and refusing it would turn a
/// memory bound into a missing texture. Every returned range is non-empty and
/// together they cover `0..sizes.len()` exactly, in order.
pub(super) fn upload_batch_ranges(
    sizes: &[vk::DeviceSize],
    budget: vk::DeviceSize,
) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut bytes: vk::DeviceSize = 0;
    for (index, &size) in sizes.iter().enumerate() {
        if index > start && bytes.saturating_add(size) > budget {
            ranges.push(start..index);
            start = index;
            bytes = 0;
        }
        bytes = bytes.saturating_add(size);
    }
    if start < sizes.len() {
        ranges.push(start..sizes.len());
    }
    ranges
}
