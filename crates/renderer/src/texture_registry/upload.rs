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

    /// [`Self::note_first_install`] for each first upload of a submitted batch.
    fn note_first_installs(&mut self, staged: &[StagedUpload]) {
        for first in staged.iter().filter(|s| s.change.is_none()) {
            let floor_whole = first.floor.as_ref().map(|&(_, whole, ..)| whole);
            self.note_first_install(first.dx10_record, floor_whole);
        }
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
