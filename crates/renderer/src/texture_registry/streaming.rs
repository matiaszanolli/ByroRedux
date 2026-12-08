//! M39 streaming policy: which mips stay resident and what the texture
//! budget pays for — the wanted-mip pass, budget spending and eviction
//! order, promotion and demotion requests, and residency telemetry.
//!
//! The device work those decisions queue is recorded and submitted by the
//! `upload` sibling; the budget arithmetic is `budget`, the per-texture
//! residency rules `residency`.

use super::residency;
use super::*;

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

impl TextureRegistry {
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
}
