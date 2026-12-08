//! Bindless texture registry — all textures in a single descriptor array.
//!
//! Instead of per-texture descriptor sets, all textures live in a global
//! `sampler2D textures[]` array (Vulkan descriptor indexing). The draw
//! loop binds this once per frame; the fragment shader indexes into it
//! via a per-instance `texture_index` from the instance SSBO.
//!
//! One descriptor set per frame-in-flight. Writes race carefully:
//! updates (`update_rgba`, `drop_texture` fallback redirect, texture
//! registration) target ONLY the current recording slot's set
//! immediately, and queue the same write on each other slot. The queue
//! is flushed in [`TextureRegistry::begin_frame`] once the caller has
//! already waited on the new slot's fence — guaranteeing no in-flight
//! command buffer still references the set being updated, per
//! VUID-vkUpdateDescriptorSets-None-03047. See #92.

use crate::vulkan::allocator::SharedAllocator;
use crate::vulkan::buffer::{GpuBuffer, StagingPool};
use crate::vulkan::descriptors::{sampled_image_info, write_combined_image_sampler_at};
use crate::vulkan::sync::MAX_FRAMES_IN_FLIGHT;
use crate::vulkan::texture::{Texture, TextureViewKind};
use crate::vulkan::GpuUploadCtx;
use anyhow::{Context, Result};
use ash::vk;
use byroredux_core::settings::builtin::TextureStreamingMode;
use std::collections::{HashMap, HashSet, VecDeque};

pub use crate::vulkan::dds::TextureColorSpace;

mod budget;
pub use budget::{
    derive_budget, BudgetInputs, BudgetSource, TextureBudget, BUDGET_FRACTION_PERMILLE,
    MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME, MAX_RESIDENCY_CHANGES_PER_FRAME,
    MIN_DERIVED_BUDGET_BYTES,
};
/// Gamebryo `TexClampMode` address pairs in their on-disk enum order.
mod lookup;
mod residency;
pub(crate) use residency::ResidencyChange;
pub use residency::{WantedCase, WantedMip};
mod dynamic_rgba;
mod release;
mod streaming;
mod upload;

const SAMPLER_ADDRESS_MODES: [(vk::SamplerAddressMode, vk::SamplerAddressMode); 4] = [
    (
        vk::SamplerAddressMode::CLAMP_TO_EDGE,
        vk::SamplerAddressMode::CLAMP_TO_EDGE,
    ),
    (
        vk::SamplerAddressMode::CLAMP_TO_EDGE,
        vk::SamplerAddressMode::REPEAT,
    ),
    (
        vk::SamplerAddressMode::REPEAT,
        vk::SamplerAddressMode::CLAMP_TO_EDGE,
    ),
    (
        vk::SamplerAddressMode::REPEAT,
        vk::SamplerAddressMode::REPEAT,
    ),
];

/// Handle into the TextureRegistry (index into the bindless array).
pub type TextureHandle = u32;

/// One queued `vkUpdateDescriptorSets` payload for a slot whose
/// descriptor set is not currently being recorded. The write is
/// replayed on the slot's next `begin_frame` after its fence
/// signals. See #92.
#[derive(Debug, Clone, Copy)]
struct PendingSetWrite {
    handle: TextureHandle,
    binding: u32,
    image_view: vk::ImageView,
    sampler: vk::Sampler,
    /// [`Texture::first_level`] of the image behind `image_view`, written
    /// into the slot's first-level table with the descriptor (binding 2).
    first_level: u32,
}

/// Upper bound on the DDS bytes one `flush_pending_uploads` submit stages
/// (#4197).
///
/// Every staging buffer recorded into a submit stays live until that
/// submit's fence wait returns, and `StagingPool`'s budget bounds only what
/// it *retains*, so a batch sized by texture count alone had no memory bound:
/// 64 × a 4K BC7 mip chain is ~1.4 GB of simultaneous host-visible staging,
/// 64 × a 512² BC1 is ~11 MB. The flush splits its queue into sub-batches of
/// at most this many bytes (one oversized texture still goes alone), and the
/// cell loader's yield trigger also fires once the queue reaches it. Tied to
/// the pool's retention budget so a sub-batch's buffers can all return to the
/// pool instead of being destroyed.
pub const MAX_UPLOAD_BATCH_BYTES: vk::DeviceSize =
    crate::vulkan::buffer::DEFAULT_STAGING_BUDGET_BYTES;

/// One queued DDS upload waiting for the next batched
/// `flush_pending_uploads` call. Pre-#881 every fresh DDS paid its
/// own `with_one_time_commands` (submit + fence-wait); the queue
/// collects them so a cell-load completion gate can drain N uploads
/// with one submit + fence-wait per byte-bounded sub-batch (#4197).
/// The DDS bytes are owned (boxed
/// `Vec<u8>`) because the parser holds borrowed slices and we don't
/// retain the source `BsaArchive` extraction past `acquire_by_path`'s
/// return. See `flush_pending_uploads` for the drain side.
struct PendingDdsUpload {
    handle: TextureHandle,
    dds_bytes: Vec<u8>,
    /// What flushing this upload stages, per [`crate::vulkan::dds::staged_bytes`]
    /// — the expanded size for a 16/24-bpp source, not `dds_bytes.len()`. Priced
    /// once at enqueue, while the file is in hand, and read by both the flush's
    /// sub-batch budget and the cell loader's yield trigger so neither can
    /// disagree about what the queue costs (#4835).
    staged_bytes: vk::DeviceSize,
    clamp_mode: u8,
    view_kind: TextureViewKind,
    color_space: TextureColorSpace,
    /// Lowercased path — for diagnostic logging only. The path_map
    /// entry is set up by `enqueue_dds_with_clamp_and_color_space` at queue time.
    path: String,
    /// The host's source generation when this upload was queued, which a
    /// floor's [`StreamSource`] keeps (#7167, #7169).
    generation: u64,
    /// M39 — `Some` for a promotion or demotion of a live streamable
    /// texture (queued on `pending_promotions`); `None` for a first upload.
    change: Option<residency::ResidencyChange>,
    /// The host's word that these bytes were read from a BA2 DX10 record
    /// ([`TextureRegistry::mark_queued_dx10_record`], TXS-SRC-004). The
    /// registry sees no archive type of its own (TXS-SRC-003).
    dx10_record: bool,
}

/// M39 — where a streamed texture's levels come from: the archive key it
/// was queued under, its sampler and colour space, and its DDS header (the
/// file's bytes before the payload), which is enough to queue a demotion.
#[derive(Debug, Clone)]
struct StreamSource {
    /// Shared so the per-frame telemetry sample carries it without copying.
    path: std::sync::Arc<str>,
    clamp_mode: u8,
    color_space: TextureColorSpace,
    header: Vec<u8>,
    /// Level 0's larger edge, the texel count the wanted-mip estimate
    /// divides by (docs/engine/texture-streaming.md §5.2).
    width: u32,
    /// The wanted level and case the last `apply_wanted` set.
    wanted: Option<(u32, residency::WantedCase)>,
    /// Last frame an instance wanted it (drawn or TLAS-only): the eviction
    /// order of TXS-BUD-003.
    last_wanted_frame: u64,
    /// Last frame a promotion of it landed (TXS-WANT-005 hysteresis).
    last_promoted_frame: Option<u64>,
    /// Last frame a demotion of it landed: a promotion landing within
    /// `DEMOTE_AFTER_FRAMES` of it is churn (TXS-TEL-002).
    last_demoted_frame: Option<u64>,
    /// First frame of the current run in which it was wanted coarser than
    /// it is resident.
    coarser_since: Option<u64>,
    /// Payload bytes of each level of the full chain, from the DDS header:
    /// the budget's unit of account (`level_bytes[l..]` is what a first
    /// resident level `l` holds).
    level_bytes: Vec<u64>,
    /// The promotion target the budget last declined for this texture, so a
    /// decline is counted once per episode, not once per frame (TXS-BUD-004).
    declined_target: Option<u32>,
    /// No promotion is requested before this frame: the backoff after a
    /// failed image allocation (TXS-BUD-007).
    retry_after_frame: u64,
    /// The host's source generation when its floor was queued: which archive
    /// files its bytes came from. #7167, #7169 — it is promoted only while
    /// that is the generation the host's promotion reads come from
    /// ([`TextureRegistry::set_promotable_generation`]).
    generation: u64,
}

impl StreamSource {
    /// Bytes resident when the first resident level is `first`.
    fn bytes_from(&self, first: u32) -> u64 {
        self.level_bytes.iter().skip(first as usize).sum()
    }
}

/// M39 TXS-TEL-002 — session counts of landed residency changes. Churn is
/// a promotion and a demotion of one texture landing within
/// `DEMOTE_AFTER_FRAMES` frames of each other, in either order (the PRD §8
/// definition). `apply_wanted` never demotes inside the window after a
/// promotion, so in practice churn counts a demotion the texture was
/// promoted back from within the window: the demotion was wasted work.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StreamCounters {
    pub(crate) promotions: u64,
    pub(crate) demotions: u64,
    pub(crate) churn: u64,
    /// Floor installs whose payload began at the floor (the archive layer
    /// read only the tail) against those whose payload was a whole BSA or
    /// loose file.
    pub(crate) floors_from_tail: u64,
    pub(crate) floors_from_whole_file: u64,
    /// TXS-SRC-004 — first uploads that the texture resolve path queued from a
    /// BA2 DX10 record while streaming, whatever their class (cubemaps and
    /// textures with no level above the floor included), and those among them
    /// whose floor needed a whole-file read. The sun sprite and loading-screen
    /// art upload synchronously and are not counted.
    pub(crate) dx10_records_resolved: u64,
    pub(crate) floors_dx10_whole_file: u64,
    /// TXS-BUD-003 — demotions the budget ordered (one per texture per
    /// pass, however many levels it dropped).
    pub(crate) evictions: u64,
    /// TXS-BUD-004 / -007 — promotions refused because eviction could not
    /// make room, or whose image allocation failed; the texture stayed as it
    /// was either way.
    pub(crate) declines: u64,
}

/// M39 — what one `apply_wanted` pass found (`tex-stream:` and
/// `tex.residency`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WantedStats {
    /// Streamed textures resident coarser than they are wanted.
    pub deficits: u32,
    /// Promotion requests queued for the host, in priority order.
    pub requests: u32,
    /// Demotions queued this pass (hysteresis and budget).
    pub demotions: u32,
    /// Of those, demotions the budget ordered (TXS-BUD-003).
    pub evictions: u32,
    /// Promotions the budget declined this pass (TXS-BUD-004).
    pub declines: u32,
}

/// M39 — a promotion whose levels the host must read: re-read `path` from
/// chain level `target` down and hand the bytes to
/// [`TextureRegistry::queue_promotion_bytes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromotionRequest {
    pub handle: TextureHandle,
    pub path: String,
    pub target: u32,
    /// Payload bytes of the texture's full mip chain: what sizes the read, since a BSA or loose
    /// read is whole whatever the target.
    pub chain_bytes: u64,
}

/// M39 — what [`TextureRegistry::queue_promotion_bytes`] did with a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromotionLanding {
    /// The promotion is queued for upload.
    Queued,
    /// Nothing is left to do: the handle was released, or it already holds
    /// the target.
    NothingToDo,
    /// The bytes cannot supply the levels the promotion uploads (a short or
    /// undecodable read). The texture backs off like a failed read (#7129).
    Unusable,
}

/// Outcome of [`TextureRegistry::queue_or_hit`]. Distinguishes a
/// fresh reservation (caller must redirect the descriptor to the
/// fallback) from a cache hit (descriptor already wired). Both
/// variants carry the resulting bindless handle.
#[derive(Debug, Clone, Copy)]
enum EnqueueOutcome {
    Reserved(TextureHandle),
    Hit(TextureHandle),
}

impl EnqueueOutcome {
    fn handle(&self) -> TextureHandle {
        match self {
            EnqueueOutcome::Reserved(h) | EnqueueOutcome::Hit(h) => *h,
        }
    }
}

struct TextureEntry {
    /// Live texture, or `None` after the handle has been dropped via
    /// [`TextureRegistry::drop_texture`]. Bindless indexing still works
    /// for dropped handles: they are redirected to the fallback
    /// checkerboard so a stale draw call degrades gracefully instead of
    /// reading a freed `VkImageView`. See #372. Loading the slot's key
    /// again fills it (#7724).
    texture: Option<Texture>,
    /// Ring of replaced / dropped textures awaiting deferred destruction.
    /// See issues #134, #372.
    pending_destroy: VecDeque<(u64, Texture)>,
    /// Live reference count. Incremented on every acquisition (initial
    /// upload, `load_dds` cache hit, `acquire_by_path` cache hit) and
    /// decremented by `drop_texture`. The GPU resource is freed only
    /// when the count reaches zero. Without this, cell A's unload
    /// would free textures still in use by a still-resident cell B
    /// once M40 doorwalking lands. See #524.
    ///
    /// Invariant: `texture.is_some() iff ref_count > 0`.
    ref_count: u32,
    /// Which bindless binding this slot's descriptor lives in — binding 0
    /// (`D2`) or binding 1 (`Cube`). Outlives the texture itself: a slot
    /// with `texture: None` (reserved-unflushed #881, dead after a failed
    /// flush #1922, or dropped #372) still needs the dimension-correct
    /// fallback redirect when `recreate_descriptor_sets` rebuilds the sets,
    /// or a live draw sampling it reads an unwritten PARTIALLY_BOUND
    /// descriptor (#4885).
    view_kind: TextureViewKind,
    /// The DDS format carries an alpha channel, captured at load. Gates the
    /// normal-alpha-as-spec path: Skyrim/Gamebryo author the gloss mask in
    /// the normal-map alpha, but BC5/BC4/BC1 normals have none (`.a`
    /// samples as 1.0). `false` for handles never loaded from DDS
    /// (fallbacks, reserved-but-unflushed).
    ///
    /// #3682 — was a sibling `HashMap<TextureHandle, bool>` keyed by this
    /// same dense index; moved onto the entry itself so the per-draw read
    /// in the `GpuInstance` build loop (up to ~4k probes/frame) is a
    /// direct `Vec` index instead of a SipHash-1-3 hash.
    has_alpha: bool,
    /// Average texel colour of the diffuse texture, in raw monitor
    /// (sRGB-encoded) space, captured at DDS load (#1628). Folded into the
    /// GI bounce albedo so a textured surface bleeds its mean texel
    /// colour rather than the flat material tint. `None` for fallback
    /// handles, normal/mask maps, BC7, and any handle never loaded from a
    /// diffuse-colour DDS.
    ///
    /// #3682 — same move as `has_alpha`, same reason.
    avg_rgb: Option<[f32; 3]>,
    /// M39 — the resident mip range of a streamable texture
    /// (docs/engine/texture-streaming.md §3). `None` for a **whole**
    /// texture and for every texture while streaming is off.
    residency: Option<residency::Residency>,
}

/// Outcome of [`TextureRegistry::slot_rewrite`] — what a freshly recreated
/// bindless set must write for one slot. #4885.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SlotRewrite {
    /// The slot's own live texture.
    Live {
        binding: u32,
        view: vk::ImageView,
        sampler: vk::Sampler,
        first_level: u32,
    },
    /// The slot holds no texture (reserved-unflushed #881, dead after a
    /// failed flush #1922, dropped #372) — redirect to the dimension-matched
    /// fallback slot `source`.
    Fallback { binding: u32, source: TextureHandle },
}

/// [`Texture::from_rgba`] or [`Texture::from_rgba_linear`].
type RgbaUpload = fn(
    GpuUploadCtx,
    u32,
    u32,
    &[u8],
    vk::Sampler,
    Option<&mut StagingPool>,
) -> Result<Texture>;

/// Bindless texture registry.
///
/// All textures are stored in a `sampler2D textures[max_textures]` descriptor
/// array. Two copies exist (per frame-in-flight) for safe descriptor updates.
pub struct TextureRegistry {
    dynamic_rgba: dynamic_rgba::DynamicRgbaUploads,
    textures: Vec<TextureEntry>,
    /// Cache key → the slot it owns. An entry outlives its holders, so the
    /// key's next load reuses the slot (#7724); a lookup must also check
    /// `ref_count` (`held_by_key`).
    path_map: HashMap<String, TextureHandle>,
    /// Magenta-checker handle — "this entity should have had a
    /// texture, but the file isn't in the archive / failed to load."
    /// Diagnostic indicator; visible artefact in-game.
    fallback_handle: TextureHandle,
    /// White 1×1 handle — "this entity is intentionally textureless
    /// (artist-authored alpha-blend overlay, emissive halo, vertex-
    /// color shape with no diffuse texture). Bethesda's renderer would
    /// sample white × material constants × vertex color here. F2 from
    /// the 2026-05-26 Fallout symptom sweep — without splitting the
    /// fallback handle, 117 textureless-by-design surfaces across
    /// FNV+FO3+FO4 rendered as magenta checker (which we treat as
    /// "broken"). With this split, those surfaces render as the
    /// artist intended.
    neutral_fallback_handle: TextureHandle,
    /// First successfully uploaded cubemap, pinned for the registry lifetime
    /// and also written to cube binding element 0. It is the dimension-correct
    /// fallback for stale/dropped cubemap handles.
    cube_fallback_handle: Option<TextureHandle>,
    descriptor_pool: vk::DescriptorPool,
    /// Layout for set 0: binding 0 = sampler2D[max_textures], binding 1 =
    /// samplerCube[max_textures], both PARTIALLY_BOUND; binding 2 = the
    /// first-level table (`first_level_tables`).
    pub descriptor_set_layout: vk::DescriptorSetLayout,
    /// One bindless descriptor set per frame-in-flight.
    bindless_sets: Vec<vk::DescriptorSet>,
    /// M39 — one `uint[max_textures]` table per frame-in-flight, bound at
    /// set 0 binding 2 of that slot's set: each 2D slot's
    /// [`Texture::first_level`]. A partly resident texture's view starts at
    /// chain level `first_resident`, so a shader's explicit LOD counted from
    /// the full chain (rough reflections, refraction, glass blur) subtracts
    /// it (`residentLod`, `bindings.glsl`). Written in the same call that
    /// writes the slot's descriptor, so the level and the view it describes
    /// always change together. Empty on a device-free test registry.
    first_level_tables: Vec<GpuBuffer>,
    /// Default LINEAR/REPEAT sampler. Aliased onto `samplers[0]` so
    /// the legacy `shared_sampler` field stays valid for non-bindless
    /// callers (composite.rs reads it for the HDR sampler in some
    /// codepaths).
    pub shared_sampler: vk::Sampler,
    /// Samplers indexed by Gamebryo `TexClampMode` (`#610`). Encoding
    /// matches nif.xml's `<enum name="TexClampMode">`:
    ///   0 = CLAMP_S_CLAMP_T  (decals / scope reticles / skybox seams)
    ///   1 = CLAMP_S_WRAP_T
    ///   2 = WRAP_S_CLAMP_T
    ///   3 = WRAP_S_WRAP_T    (default — the legacy REPEAT/REPEAT)
    /// Decoded at NIF parse time into `TexDesc::clamp_mode`
    /// (`crates/nif/src/blocks/properties.rs`), which since #3516 picks
    /// between the two on-disk encodings by file version rather than
    /// masking a fixed nibble here, and from
    /// `BSEffectShaderProperty.texture_clamp_mode` directly. Pre-#610
    /// the renderer hardcoded REPEAT for every texture and CLAMP-
    /// authored decals / Oblivion architecture trim rendered with
    /// bleeding edges.
    samplers: [vk::Sampler; 4],
    /// Device-clamped anisotropy used to build every clamp-mode sampler.
    /// Retained so swapchain recreation can rebuild the set when an FSR
    /// quality preset changes the material mip bias.
    max_sampler_anisotropy: f32,
    /// Current device-clamped material-texture mip bias.
    mip_lod_bias: f32,
    max_textures: u32,
    /// Monotonic frame counter for deferred-destroy aging (issue #134).
    current_frame_id: u64,
    /// Retained staging buffers for texture uploads (#239). Reuses
    /// staging memory across `load_dds` / `register_rgba` calls
    /// instead of hitting gpu-allocator per-texture. See
    /// `vulkan::buffer::DEFAULT_STAGING_BUDGET_BYTES` for the
    /// retention cap. `destroy()` tears this down alongside the
    /// descriptor pool + sampler.
    ///
    /// `Option` so unit tests can build a registry without a real
    /// Vulkan device/allocator (StagingPool requires both). Production
    /// construction via [`TextureRegistry::new`] always sets this.
    staging_pool: Option<StagingPool>,
    /// Descriptor-set writes queued per frame slot. Written to the
    /// current slot (`current_slot`) immediately; queued on every
    /// other slot so the write doesn't race with a still-in-flight
    /// command buffer referencing that slot's set. Flushed in
    /// `begin_frame` after the caller waits on the new slot's fence.
    /// See #92 / VUID-vkUpdateDescriptorSets-None-03047.
    pending_set_writes: Vec<Vec<PendingSetWrite>>,
    /// Frame-in-flight slot index (`0..MAX_FRAMES_IN_FLIGHT`) currently
    /// being recorded by the CPU. Updated by `begin_frame`. Immediate
    /// descriptor writes target `bindless_sets[current_slot]`; writes
    /// for every other slot go into `pending_set_writes[other]`.
    current_slot: usize,
    /// #2715 (CONC-D7-UI-01) — `Some(slot)` exactly when `bindless_sets[slot]`
    /// is *known*, via a completed fence wait, to be idle: no submitted
    /// command buffer can be reading it. Set by `begin_frame` (which the
    /// caller may only invoke after waiting on `slot`'s fence). Cleared by
    /// `note_frame_submitted` once `draw_frame`'s `queue_submit` for that
    /// slot succeeds, since that call creates a new pending submission
    /// against it.
    ///
    /// `apply_descriptor_write`'s immediate-write fast path is safe ONLY
    /// while this equals `Some(current_slot)`. A caller outside that
    /// window — e.g. the UI overlay's `update_rgba`, called from the host
    /// app's per-iteration update *before* that iteration's `draw_frame`
    /// (and thus before its fence wait) — would otherwise write into a
    /// slot whose command buffer from the *previous* iteration is still
    /// in the pending state, racing a live shader read
    /// (`VUID-vkUpdateDescriptorSets-None-03047`). Outside the window,
    /// `apply_descriptor_write` queues the write for every slot instead,
    /// including `current_slot` — the next `begin_frame` flush applies it
    /// before that frame's command buffer is recorded.
    fence_confirmed_idle_slot: Option<usize>,
    /// DDS uploads queued by `enqueue_dds_with_clamp_and_color_space` and drained by
    /// `flush_pending_uploads` (#881 / CELL-PERF-03). Each entry's
    /// bindless slot is already reserved (with the descriptor
    /// redirected to the fallback texture) so callers can attach the
    /// returned `TextureHandle` to a placement immediately; the
    /// real image upload — and the descriptor write that points the
    /// slot at it — happens during the batched flush. Mirrors the
    /// `pending_set_writes` deferred-flush pattern (#92), extended
    /// from descriptor writes to the upload itself.
    pending_dds_uploads: Vec<PendingDdsUpload>,
    /// M39 — queued promotions and demotions of live streamable textures.
    /// Flushed by `flush_pending_promotions` under a per-frame byte bound,
    /// through the same staging pool and sub-batch code as first uploads
    /// (TXS-UP-004); purged with the handle on its last release
    /// (TXS-RES-007).
    pending_promotions: Vec<PendingDdsUpload>,
    /// M39 — where each streamed texture's levels come from, so the host can
    /// re-read the levels a promotion needs (and a demotion can be queued
    /// from the header alone). Removed with the handle's last release.
    stream_sources: rustc_hash::FxHashMap<TextureHandle, StreamSource>,
    /// The host's source-generation counter, read when an upload is queued
    /// ([`Self::set_source_generation_counter`]); `None` reads as 0 (#7169).
    generation_source: Option<&'static std::sync::atomic::AtomicU64>,
    /// The generation the host's promotion reads come from; only sources
    /// floored under it are promoted (#7167, #7169).
    promotable_generation: u64,
    /// Level 0's larger edge of each streamed handle, indexed by handle (`0`
    /// = not streamed): the wanted-mip pass asks per draw per texture slot,
    /// which a hash lookup made the pass's dominant cost (1.5 ms a frame on
    /// MedTek's 8 000 draws).
    stream_widths: Vec<u32>,
    /// M39 — promotions waiting for the host to read their levels
    /// (`take_promotion_requests` → `queue_promotion_bytes`).
    promotion_requests: Vec<(TextureHandle, u32)>,
    /// M39 TXS-BUD-008 — the target level of each promotion the host is
    /// reading. Until the read lands, fails or the texture is released, the
    /// wanted pass treats it like a queued change: counted at the target and
    /// left alone.
    reads_in_flight: rustc_hash::FxHashMap<TextureHandle, u32>,
    /// Handles whose read in flight was overtaken by their release; that
    /// read is discarded when it lands, even if the slot is loaded again.
    stale_reads: rustc_hash::FxHashSet<TextureHandle>,
    /// M39 TXS-BUD-002 — bytes of **whole** textures the host has started
    /// making and not queued yet, by its own key for the work
    /// ([`TextureRegistry::expect_whole_bytes`]).
    expected_whole: rustc_hash::FxHashMap<String, u64>,
    /// M39 — the `render.texture_streaming` mode (TXS-RES-008). A first
    /// upload it covers installs only its floor
    /// ([`TextureStreamingMode::streams`]); promotions follow from the
    /// wanted-mip pass. `Off` is the full-chain upload.
    streaming: TextureStreamingMode,
    /// M39 — the largest live image total seen by
    /// `fill_residency_telemetry` (TXS-TEL-001's session peak).
    peak_resident_bytes: u64,
    /// M39 — the largest resident-less-floors-and-whole total seen by
    /// `fill_residency_telemetry` (PRD §8 budget adherence).
    peak_above_floor_bytes: u64,
    /// M39 TXS-TEL-002 — session counts of landed residency changes.
    stream_counters: StreamCounters,
    /// M39 TXS-BUD-001 — the texture pool budget (`None` until the renderer
    /// has derived one: nothing evicts or declines without it).
    texture_budget: Option<TextureBudget>,
    /// When the budget was last derived and with which override (MiB).
    texture_budget_sampled: Option<(std::time::Instant, u64)>,
    /// TXS-BUD-002 — the floors-and-whole-exceed-the-budget warning is
    /// logged once per episode.
    budget_floor_warned: bool,
    /// Reused by the budget pass so the steady state allocates nothing.
    budget_scratch: Vec<streaming::BudgetRow>,
    /// M39 TXS-TEL-002 — cell loads timed by `record_cell_load_ready`, and
    /// the last one's floor-ready time.
    cell_loads_timed: u64,
    last_floor_ready_ms: f64,
    /// Set once `check_slot_available` has already logged the
    /// approaching-capacity warning (#2030 / MEM-D3-01), so a long
    /// streaming session logs it once instead of once per subsequent
    /// registration.
    slot_capacity_warning_emitted: bool,
}

/// Build the bindless texture descriptor-set-layout bindings consumed by the
/// raster pipelines. Binding 0 is the ordinary 2D array; binding 1 is the
/// authored environment cubemap array; binding 2 is the per-slot first-level
/// table (`TextureFirstLevels`) that `residentLod` reads to clamp a streamed
/// texture's sampled mip to its resident range (M39, #6629). Pure data — no
/// Vulkan device required — so the
/// `cargo test` reflection check can validate against the
/// include_bytes!'d SPIR-V before the first frame runs. Production
/// `TextureRegistry::new` routes through the same helper so test and
/// runtime can't drift. See #427 / #950.
pub(crate) fn build_bindless_descriptor_bindings(
    max_textures: u32,
) -> [vk::DescriptorSetLayoutBinding<'static>; 3] {
    // FRAGMENT | COMPUTE. The fragment stage is the historical consumer
    // (`triangle.frag`, `water.frag`, `composite.frag`); COMPUTE was added
    // for the SKYAL sky-cubemap bake (`sky_cube.comp`), which samples the
    // WTHR cloud layers and the CLMT sun sprite through `include/sky.glsl`
    // exactly as the background pass does.
    //
    // Stage flags only widen where a descriptor is *visible*; they bind
    // nothing extra and cost nothing. Omitting the stage is accepted by the
    // shader compiler and rejected at pipeline creation
    // (VUID-VkComputePipelineCreateInfo-layout-07988) — validation-layer-only,
    // invisible to `cargo test`.
    let stages = vk::ShaderStageFlags::FRAGMENT | vk::ShaderStageFlags::COMPUTE;
    let sampler_array = |binding| {
        vk::DescriptorSetLayoutBinding::default()
            .binding(binding)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(max_textures)
            .stage_flags(stages)
    };
    [
        sampler_array(0),
        sampler_array(1),
        // M39 — the per-slot first-level table (`first_level_tables`).
        crate::vulkan::descriptors::layout_binding(
            FIRST_LEVEL_BINDING,
            vk::DescriptorType::STORAGE_BUFFER,
            stages,
        ),
    ]
}

/// Set 0 binding of the first-level table (`textureFirstLevel[]` in
/// `bindings.glsl`).
const FIRST_LEVEL_BINDING: u32 = 2;

/// Binding flags matching [`build_bindless_descriptor_bindings`]. The two
/// sampler arrays are written while earlier frames are in flight, so they are
/// `UPDATE_AFTER_BIND` and `PARTIALLY_BOUND`. The first-level table's
/// descriptor is written once per set, before the set is first bound (`new`,
/// `recreate_descriptor_sets`); only the buffer's contents change afterwards.
/// So it needs neither flag, nor the device feature
/// `descriptorBindingStorageBufferUpdateAfterBind`.
const BINDLESS_BINDING_FLAGS: [vk::DescriptorBindingFlags; 3] = [
    vk::DescriptorBindingFlags::from_raw(
        vk::DescriptorBindingFlags::PARTIALLY_BOUND.as_raw()
            | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND.as_raw(),
    ),
    vk::DescriptorBindingFlags::from_raw(
        vk::DescriptorBindingFlags::PARTIALLY_BOUND.as_raw()
            | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND.as_raw(),
    ),
    vk::DescriptorBindingFlags::empty(),
];

/// One frame slot's first-level table: `max_textures` zeroed `u32`s in
/// host-visible memory, so a write lands without a transfer. 128 KiB at the
/// usual 32 767 slots (`docs/engine/memory-budget.md` § Texture Registry).
fn create_first_level_table(
    device: &ash::Device,
    allocator: &SharedAllocator,
    max_textures: u32,
) -> Result<GpuBuffer> {
    let size = max_textures as vk::DeviceSize * std::mem::size_of::<u32>() as vk::DeviceSize;
    let mut table = GpuBuffer::create_host_visible(
        device,
        allocator,
        size,
        vk::BufferUsageFlags::STORAGE_BUFFER,
    )
    .context("Failed to create the bindless first-level table")?;
    if let Err(e) = table.write_mapped(device, &vec![0u32; max_textures as usize]) {
        table.destroy(device, allocator);
        return Err(e).context("Failed to zero the bindless first-level table");
    }
    Ok(table)
}

/// Pool sizes for `MAX_FRAMES_IN_FLIGHT` bindless sets: two
/// `max_textures`-sized sampler arrays and one first-level table each. One
/// definition for `new` and `recreate_descriptor_sets`.
fn bindless_pool_sizes(max_textures: u32) -> [vk::DescriptorPoolSize; 2] {
    [
        vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: max_textures * 2 * MAX_FRAMES_IN_FLIGHT as u32,
        },
        vk::DescriptorPoolSize {
            ty: vk::DescriptorType::STORAGE_BUFFER,
            descriptor_count: MAX_FRAMES_IN_FLIGHT as u32,
        },
    ]
}

impl TextureRegistry {
    /// Reject a registration that would exceed the bindless array bound.
    ///
    /// Before #425 the array was sized to a hardcoded 1024 and callers
    /// would silently write past the bound once a cell loaded more unique
    /// textures, producing corrupted descriptor state or driver crashes.
    /// Now `max_textures` is driven by the device's
    /// `maxPerStageDescriptorUpdateAfterBindSampledImages` limit (clamped
    /// at 65535, the historical u16 bindless ceiling), and this check
    /// returns an error
    /// when the slot count is truly exhausted — the caller
    /// (`asset_provider::resolve_texture`) already falls back to the
    /// checkerboard handle on `Err`, so overflow degrades gracefully.
    fn check_slot_available(&mut self) -> Result<()> {
        if self.textures.len() as u32 >= self.max_textures {
            anyhow::bail!(
                "TextureRegistry is full: {} of {} bindless slots in use — raise the device's maxPerStageDescriptorUpdateAfterBindSampledImages limit or reduce unique texture count (#425)",
                self.textures.len(),
                self.max_textures
            );
        }
        // #2030 / MEM-D3-01 — surface the slot high-water mark before the
        // hard failure above hits, which degrades every texture not already
        // registered to the checkerboard fallback. The array holds one slot
        // per distinct key seen this session (#7724); `live` vs `released`
        // says how many of them something is holding now.
        if !self.slot_capacity_warning_emitted
            && self.textures.len() as u64 * 10 >= self.max_textures as u64 * 9
        {
            self.slot_capacity_warning_emitted = true;
            log::warn!(
                "TextureRegistry approaching capacity: {} of {} bindless slots used \
                 ({} live, {} released and kept for a reload — see \
                 docs/engine/memory-budget.md § Texture Registry)",
                self.textures.len(),
                self.max_textures,
                self.live_slot_count(),
                self.dead_slot_count(),
            );
        }
        Ok(())
    }

    /// Create a new bindless texture registry.
    ///
    /// Requires `descriptorBindingPartiallyBound` and `runtimeDescriptorArray`
    /// to be enabled on the device (Vulkan 1.2 core features).
    pub fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        max_textures: u32,
        max_sampler_anisotropy: f32,
        mip_lod_bias: f32,
    ) -> Result<Self> {
        // Descriptor set layout: binding 0 = sampler2D[max_textures],
        // binding 1 = samplerCube[max_textures].
        // PARTIALLY_BOUND allows uninitialized array elements (the shader
        // only accesses indices that correspond to loaded textures).
        // UPDATE_AFTER_BIND allows writing new texture descriptors to a set
        // while a prior frame's command buffer still references it — safe
        // because only previously-unbound array indices are written.
        //
        // #954 originally added `VARIABLE_DESCRIPTOR_COUNT` here as a
        // forward-looking knob to allow allocating below `max_textures`
        // for a hypothetical low-RAM startup path. The matching
        // `VkDescriptorSetVariableDescriptorCountAllocateInfo` was never
        // wired into the allocation below, and the
        // `descriptorBindingVariableDescriptorCount` device feature
        // wasn't enabled either, so the flag was driving the validation
        // layer to report descriptorCount=0 on every descriptor write —
        // previously hidden by the sync2 noise that the device-create
        // diff just cleared. Dropping the flag restores the layout to
        // what the allocator and the device features actually support.
        // When/if a real low-RAM path lands, re-add the flag *and* the
        // allocate-info struct *and* enable the device feature in
        // device.rs in the same change.
        let mut binding_flags_info = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default()
            .binding_flags(&BINDLESS_BINDING_FLAGS);

        let bindings = build_bindless_descriptor_bindings(max_textures);

        // Validate against every shader that consumes the bindless texture
        // array — triangle.frag, ui.frag, composite.vert/frag (#427).
        // Composite references the bindless array via set=1 in the pipeline
        // layout, but validation here asserts set=0 agreement with triangle/ui.
        crate::vulkan::reflect::validate_set_layout(
            0,
            &bindings,
            &[
                crate::vulkan::reflect::ReflectedShader {
                    name: "triangle.frag",
                    spirv: crate::vulkan::pipeline::TRIANGLE_FRAG_SPV,
                },
                crate::vulkan::reflect::ReflectedShader {
                    name: "ui.frag",
                    spirv: crate::vulkan::pipeline::UI_FRAG_SPV,
                },
            ],
            "bindless textures (set=0)",
            &[],
        )
        .expect("bindless texture layout drifted against triangle/ui frag shaders (see #427)");

        let layout_info = vk::DescriptorSetLayoutCreateInfo::default()
            .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
            .bindings(&bindings)
            .push_next(&mut binding_flags_info);

        // RL-14 / #203 — build a partially-valid `Self` with null handles up
        // front so a mid-chain creation failure can free everything created
        // so far via `destroy()` (which tolerates null handles — vkDestroy*
        // on null is a no-op per the Vulkan spec — and iterates the empty
        // texture/staging collections harmlessly). Mirrors the blessed
        // SSAO / ClusterCull partial-destroy pattern. `TextureRegistry` has
        // no `Drop` impl, so `destroy()` + the subsequent `return` frees the
        // GPU resources exactly once.
        let mut partial = Self {
            dynamic_rgba: Default::default(),
            textures: Vec::new(),
            path_map: HashMap::new(),
            fallback_handle: 0,
            neutral_fallback_handle: 0,
            cube_fallback_handle: None,
            descriptor_pool: vk::DescriptorPool::null(),
            descriptor_set_layout: vk::DescriptorSetLayout::null(),
            bindless_sets: Vec::new(),
            first_level_tables: Vec::new(),
            shared_sampler: vk::Sampler::null(),
            samplers: [vk::Sampler::null(); 4],
            max_sampler_anisotropy,
            mip_lod_bias,
            max_textures,
            current_frame_id: 0,
            staging_pool: None,
            pending_set_writes: vec![Vec::new(); MAX_FRAMES_IN_FLIGHT],
            current_slot: 0,
            // No fence has been waited on yet — nothing is known-idle until
            // the first `begin_frame` call.
            fence_confirmed_idle_slot: None,
            pending_dds_uploads: Vec::new(),
            pending_promotions: Vec::new(),
            stream_sources: Default::default(),
            generation_source: None,
            promotable_generation: 0,
            stream_widths: Vec::new(),
            promotion_requests: Vec::new(),
            reads_in_flight: Default::default(),
            stale_reads: Default::default(),
            expected_whole: Default::default(),
            streaming: TextureStreamingMode::Off,
            peak_resident_bytes: 0,
            peak_above_floor_bytes: 0,
            stream_counters: StreamCounters::default(),
            texture_budget: None,
            texture_budget_sampled: None,
            budget_floor_warned: false,
            budget_scratch: Vec::new(),
            cell_loads_timed: 0,
            last_floor_ready_ms: 0.0,
            slot_capacity_warning_emitted: false,
        };

        // SAFETY: `device` is a live logical device (constructor precondition);
        // `layout_info` + `binding_flags_info` are valid structs built above,
        // and the `push_next` chain outlives this call.
        partial.descriptor_set_layout =
            match unsafe { device.create_descriptor_set_layout(&layout_info, None) }
                .context("Failed to create bindless texture descriptor set layout")
            {
                Ok(layout) => layout,
                Err(e) => {
                    partial.destroy(device, allocator);
                    return Err(e);
                }
            };

        // Pool: two max_textures-sized sampler arrays and one first-level
        // table in each per-frame set.
        let pool_sizes = bindless_pool_sizes(max_textures);
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
            .pool_sizes(&pool_sizes)
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32);

        // SAFETY: `device` is live; `pool_info` sizes cover exactly
        // `MAX_FRAMES_IN_FLIGHT` sets of the three bindings, matching the
        // allocation below.
        partial.descriptor_pool = match unsafe { device.create_descriptor_pool(&pool_info, None) }
            .context("Failed to create bindless texture descriptor pool")
        {
            Ok(pool) => pool,
            Err(e) => {
                // Frees the layout created above. RL-14 / #203.
                partial.destroy(device, allocator);
                return Err(e);
            }
        };

        // Allocate per-frame-in-flight descriptor sets.
        let layouts = vec![partial.descriptor_set_layout; MAX_FRAMES_IN_FLIGHT];
        let alloc_info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(partial.descriptor_pool)
            .set_layouts(&layouts);
        // SAFETY: `descriptor_pool` was just created above with capacity for
        // exactly `layouts.len()` sets of `descriptor_set_layout`.
        partial.bindless_sets = match unsafe { device.allocate_descriptor_sets(&alloc_info) }
            .context("Failed to allocate bindless texture descriptor sets")
        {
            Ok(sets) => sets,
            Err(e) => {
                // Frees the pool + layout created above. RL-14 / #203.
                partial.destroy(device, allocator);
                return Err(e);
            }
        };

        // M39 — one zeroed first-level table per set (every slot reads level
        // 0 of a whole image until a streamed one is written), bound before
        // any set is.
        for _ in 0..MAX_FRAMES_IN_FLIGHT {
            match create_first_level_table(device, allocator, max_textures) {
                Ok(table) => partial.first_level_tables.push(table),
                Err(e) => {
                    partial.destroy(device, allocator);
                    return Err(e);
                }
            }
        }
        partial.write_first_level_table_descriptors(device, &partial.bindless_sets);

        // Build one sampler per Gamebryo `TexClampMode` value (4
        // total) so a per-texture `clamp_mode` can route to the right
        // VkSamplerAddressMode pair. All four share the LINEAR /
        // anisotropic / mipmap-LINEAR filtering setup; only U/V wrap
        // axes differ. See #610 / D4-NEW-02.
        // Index order matches `TexClampMode` from nif.xml. The lower 4
        // bits of `TexDesc.flags` are written in this exact encoding by
        // the parser at `properties.rs:464`, and BSEffectShaderProperty
        // ships the same encoding directly. Note `0` is CLAMP/CLAMP
        // (the audit's primary fix target — decals / scope reticles)
        // and `3` is REPEAT/REPEAT (the default Skyrim wrap).
        // Build one sampler per `TexClampMode` value into `partial.samplers`
        // one at a time so a mid-array failure frees the earlier ones (plus
        // the pool + layout) via `destroy()`. Index order matches
        // `TexClampMode` from nif.xml — the lower 4 bits of `TexDesc.flags`
        // written by the parser at `properties.rs:464` (and BSEffectShader
        // ships the same): 0 = CLAMP/CLAMP (decals / scope reticles / skybox
        // seams, the audit's primary fix target), 1 = CLAMP_S/WRAP_T,
        // 2 = WRAP_S/CLAMP_T, 3 = WRAP/WRAP (pre-#610 default). See #610.
        partial.samplers =
            match create_material_samplers(device, max_sampler_anisotropy, mip_lod_bias) {
                Ok(samplers) => samplers,
                Err(e) => {
                    partial.destroy(device, allocator);
                    return Err(e);
                }
            };
        // Legacy public field — kept as an alias on `samplers[3]` (the
        // REPEAT/REPEAT entry) so any non-bindless caller that reads
        // it (composite.rs's HDR sampler path) keeps the pre-#610
        // wrap behaviour.
        partial.shared_sampler = partial.samplers[3];
        let anisotropy_enable = max_sampler_anisotropy > 1.0;

        log::info!(
            "TextureRegistry created: bindless 2D+cube arrays[{}] × {} frames, anisotropy {}, mip bias {:.3}",
            max_textures,
            MAX_FRAMES_IN_FLIGHT,
            if anisotropy_enable {
                format!("{:.0}×", max_sampler_anisotropy)
            } else {
                "disabled".to_string()
            },
            mip_lod_bias,
        );

        // Staging pool owns cloned device + allocator handles so that
        // texture uploads amortize the gpu-allocator bookkeeping across
        // a burst. Default 128 MB retained cap — see #239 / #511.
        partial.staging_pool = Some(StagingPool::new(device.clone(), allocator.clone()));

        Ok(partial)
    }

    /// Register the fallback texture as handle 0. Must be called once after new().
    pub fn set_fallback(&mut self, device: &ash::Device, fallback_texture: Texture) -> Result<()> {
        let handle = self.textures.len() as TextureHandle;
        self.write_texture_to_all_sets(device, handle, &fallback_texture);
        // Fallback is special: `drop_texture` is a no-op for it at the
        // call site (cell_loader filters `th.0 != fallback`), so it
        // never decrements. Start at `u32::MAX` so any stray decrement
        // can't underflow into a freed state.
        self.textures.push(TextureEntry {
            texture: Some(fallback_texture),
            pending_destroy: VecDeque::new(),
            ref_count: u32::MAX,
            view_kind: TextureViewKind::D2,
            has_alpha: false,
            avg_rgb: None,
            residency: None,
        });
        self.fallback_handle = handle;
        Ok(())
    }

    /// The dimension-matched fallback a reserved, dropped or never-flushed
    /// slot of `view_kind` reads through: the checkerboard for a 2D slot, the
    /// engine-owned cube fallback ([`Self::set_cube_fallback`]) for a cube
    /// one. One definition for the reserve, drop and recreate paths (#6624).
    fn fallback_source(&self, view_kind: TextureViewKind) -> Option<TextureHandle> {
        match view_kind {
            TextureViewKind::D2 => Some(self.fallback_handle),
            TextureViewKind::Cube => self.cube_fallback_handle,
        }
    }

    /// Register the **cube** fallback: a 1x1 six-face environment map that
    /// every cube slot reads until its real cubemap lands (#6624). Call once
    /// after [`Self::set_neutral_fallback`]. Without it a freshly reserved
    /// cube slot sampled an unwritten `PARTIALLY_BOUND` descriptor for every
    /// frame until the flush, and the first cubemap of a session had no cube
    /// view to redirect to at all. It is written to its own slot and to slot 0
    /// of the cube binding (which `resolve_pending_set_writes` resolves to
    /// it), and ref-pinned like the other fallbacks.
    pub fn set_cube_fallback(&mut self, device: &ash::Device, cube_texture: Texture) -> Result<()> {
        anyhow::ensure!(
            cube_texture.view_kind == TextureViewKind::Cube,
            "the cube fallback must be a cube texture"
        );
        anyhow::ensure!(
            self.cube_fallback_handle.is_none(),
            "the cube fallback is registered once"
        );
        let handle = self.textures.len() as TextureHandle;
        let binding = cube_texture.view_kind.descriptor_binding();
        self.apply_descriptor_write(
            device,
            0,
            binding,
            cube_texture.image_view,
            cube_texture.sampler,
            cube_texture.first_level(),
        );
        self.write_texture_to_all_sets(device, handle, &cube_texture);
        self.textures.push(TextureEntry {
            texture: Some(cube_texture),
            pending_destroy: VecDeque::new(),
            ref_count: u32::MAX,
            view_kind: TextureViewKind::Cube,
            has_alpha: false,
            avg_rgb: None,
            residency: None,
        });
        self.cube_fallback_handle = Some(handle);
        Ok(())
    }

    /// Register the **neutral** (white) fallback texture. Call once after
    /// [`Self::set_fallback`]; lands at handle 1. Used for entities whose
    /// NIF authoring intentionally omitted a diffuse texture (alpha-blend
    /// overlays, emissive halos, vertex-color-driven shapes). The fragment
    /// shader samples this slot and the material's emissive / alpha /
    /// vertex-color terms multiply through to produce the artist-intended
    /// look. F2 from the 2026-05-26 Fallout symptom sweep — pre-fix these
    /// surfaces shared the magenta-checker fallback and rendered as
    /// chrome.
    pub fn set_neutral_fallback(
        &mut self,
        device: &ash::Device,
        neutral_texture: Texture,
    ) -> Result<()> {
        let handle = self.textures.len() as TextureHandle;
        self.write_texture_to_all_sets(device, handle, &neutral_texture);
        // Same `u32::MAX` ref-count pattern as the magenta fallback —
        // `drop_texture` skips both sentinels so the neutral handle's
        // ref count must not be decrementable into a freed state.
        self.textures.push(TextureEntry {
            texture: Some(neutral_texture),
            pending_destroy: VecDeque::new(),
            ref_count: u32::MAX,
            view_kind: TextureViewKind::D2,
            has_alpha: false,
            avg_rgb: None,
            residency: None,
        });
        self.neutral_fallback_handle = handle;
        Ok(())
    }

    /// Get the bindless descriptor set for a frame-in-flight.
    ///
    /// This single set contains ALL textures. Bind it once per frame —
    /// the fragment shader indexes into `textures[texture_index]` via
    /// the per-instance data.
    pub fn descriptor_set(&self, frame_index: usize) -> vk::DescriptorSet {
        self.bindless_sets[frame_index]
    }

    /// Register an RGBA texture directly (for dynamic UI textures).
    pub fn register_rgba(
        &mut self,
        ctx: GpuUploadCtx,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<TextureHandle> {
        self.register_rgba_slot(ctx, None, width, height, pixels, Texture::from_rgba)
    }

    /// [`Self::register_rgba`] for numeric data such as a normal map
    /// ([`Texture::from_rgba_linear`]). Not for textures that are written
    /// to afterwards.
    pub fn register_rgba_linear(
        &mut self,
        ctx: GpuUploadCtx,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<TextureHandle> {
        self.register_rgba_slot(ctx, None, width, height, pixels, Texture::from_rgba_linear)
    }

    /// [`Self::register_rgba`] for a texture that is the same thing each time
    /// it is registered, such as a menu document's canvas: once `key` has been
    /// released, its next registration gets the slot back (#7724). While `key`
    /// is held, the caller gets a slot of its own — these textures are written
    /// to, so two holders never share one.
    pub fn register_rgba_keyed(
        &mut self,
        ctx: GpuUploadCtx,
        key: &str,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<TextureHandle> {
        // "rgba:" keeps these apart from the `textures/…` keys of DDS loads.
        let key = Some(format!("rgba:{key}"));
        self.register_rgba_slot(ctx, key, width, height, pixels, Texture::from_rgba)
    }

    /// The slot an RGBA registration goes into, and the key to record on it:
    /// `key`'s released slot, else a new one — recorded under `key` only when
    /// no slot owns it yet.
    fn claim_rgba_slot(&mut self, key: Option<String>) -> Result<(TextureHandle, Option<String>)> {
        let owned = key.as_deref().and_then(|key| self.path_map.get(key)).copied();
        let released = owned.filter(|&handle| {
            self.textures
                .get(handle as usize)
                .is_some_and(|entry| entry.ref_count == 0)
        });
        if let Some(handle) = released {
            return Ok((handle, key));
        }
        self.check_slot_available()?;
        let record = if owned.is_some() { None } else { key };
        Ok((self.textures.len() as TextureHandle, record))
    }

    fn register_rgba_slot(
        &mut self,
        ctx: GpuUploadCtx,
        key: Option<String>,
        width: u32,
        height: u32,
        pixels: &[u8],
        upload: RgbaUpload,
    ) -> Result<TextureHandle> {
        let (handle, key) = self.claim_rgba_slot(key)?;

        let texture = upload(
            ctx,
            width,
            height,
            pixels,
            self.shared_sampler,
            self.staging_pool.as_mut(),
        )
        .context("Failed to create dynamic RGBA texture")?;

        self.write_texture_to_all_sets(ctx.device, handle, &texture);
        let entry = TextureEntry {
            texture: Some(texture),
            pending_destroy: VecDeque::new(),
            ref_count: 1,
            view_kind: TextureViewKind::D2,
            // Dynamic RGBA textures (UI, procedural) are never diffuse-DDS
            // loads — no alpha-channel gloss signal, no GI-albedo tint.
            has_alpha: false,
            avg_rgb: None,
            residency: None,
        };
        match key {
            Some(key) => self.install_key_slot(key, handle, entry),
            None => self.textures.push(entry),
        }

        Ok(handle)
    }

    /// Advance the frame counter for deferred-destroy aging (issue #134).
    /// Advance the deferred-destroy frame counter and mark `slot` as
    /// the descriptor-set that will be recorded next. The caller MUST
    /// have already waited on `slot`'s fence before entering this
    /// function — that's what makes the pending-descriptor-write flush
    /// below safe (no command buffer can still be referencing
    /// `bindless_sets[slot]` at this point). See #92.
    pub fn begin_frame(&mut self, device: &ash::Device, slot: usize) {
        self.current_frame_id = self.current_frame_id.wrapping_add(1);
        self.current_slot = slot;
        self.flush_pending_set_writes(device, slot);
        // #2715 — the caller's contract (see doc comment above) guarantees
        // `slot`'s fence has already been waited on, so `bindless_sets[slot]`
        // is now known-idle for `apply_descriptor_write`'s immediate-write
        // fast path, until this frame's `queue_submit` (see
        // `note_frame_submitted`).
        self.fence_confirmed_idle_slot = Some(slot);
    }

    /// #2715 (CONC-D7-UI-01) — must be called once `draw_frame`'s
    /// `queue_submit` for `slot` succeeds. From that point a new command
    /// buffer is pending against `bindless_sets[slot]`, so
    /// `apply_descriptor_write` may no longer write into it immediately.
    pub fn note_frame_submitted(&mut self, slot: usize) {
        self.dynamic_rgba.submitted(slot);
        if self.fence_confirmed_idle_slot == Some(slot) {
            self.fence_confirmed_idle_slot = None;
        }
    }

    /// Bring queued descriptor writes up to date before they replay: for each
    /// `(handle, binding)` keep only the latest write, and point it at the
    /// view and sampler the handle's entry holds now — the fallback of its
    /// kind when the handle has been released. The pinned cube fallback
    /// written to slot 0 of the cube binding resolves to itself. Nothing
    /// returned names an image that is not live, however many frames the
    /// deferred-destroy ring has advanced since the write was queued.
    fn resolve_pending_set_writes(&self, drained: Vec<PendingSetWrite>) -> Vec<PendingSetWrite> {
        let cube_binding = TextureViewKind::Cube.descriptor_binding();
        let live = |handle: TextureHandle| {
            self.textures
                .get(handle as usize)
                .and_then(|entry| entry.texture.as_ref())
        };
        let fallback = |binding: u32| {
            if binding == cube_binding {
                self.cube_fallback_handle.and_then(live)
            } else {
                live(self.fallback_handle)
            }
        };
        let mut seen: HashSet<(TextureHandle, u32)> = HashSet::with_capacity(drained.len());
        let mut resolved = Vec::with_capacity(drained.len());
        for write in drained.into_iter().rev() {
            if !seen.insert((write.handle, write.binding)) {
                continue;
            }
            let texture = if write.handle == 0 && write.binding == cube_binding {
                fallback(cube_binding)
            } else {
                live(write.handle)
                    .filter(|texture| texture.view_kind.descriptor_binding() == write.binding)
                    .or_else(|| fallback(write.binding))
            };
            if let Some(texture) = texture {
                resolved.push(PendingSetWrite {
                    handle: write.handle,
                    binding: write.binding,
                    image_view: texture.image_view,
                    sampler: texture.sampler,
                    first_level: texture.first_level(),
                });
            }
        }
        resolved.reverse();
        resolved
    }

    /// Apply every queued descriptor write for `slot` via a single
    /// `vkUpdateDescriptorSets` batch. Safe to call only when the
    /// caller has waited on `slot`'s fence.
    fn flush_pending_set_writes(&mut self, device: &ash::Device, slot: usize) {
        if self.pending_set_writes[slot].is_empty() {
            return;
        }
        // Snapshot the queue so we can drain without holding a borrow
        // on `self.pending_set_writes` while we read `self.bindless_sets`.
        let drained: Vec<PendingSetWrite> = std::mem::take(&mut self.pending_set_writes[slot]);
        // A queued write carries the view that was current when it was
        // queued. That view may have been replaced (a promotion, a demotion)
        // and destroyed since: the deferred-destroy ring ages by frames
        // begun, and this slot is only replayed on its own turn. Replay what
        // each slot entry holds now instead, so no write names a freed view.
        let drained = self.resolve_pending_set_writes(drained);
        if drained.is_empty() {
            return;
        }
        let set = self.bindless_sets[slot];
        // `DescriptorImageInfo` must outlive the `WriteDescriptorSet`
        // referencing it, so we build parallel vectors and index in
        // lockstep.
        let image_infos: Vec<vk::DescriptorImageInfo> = drained
            .iter()
            .map(|w| sampled_image_info(w.sampler, w.image_view))
            .collect();
        let writes: Vec<vk::WriteDescriptorSet> = drained
            .iter()
            .enumerate()
            .map(|(i, w)| {
                write_combined_image_sampler_at(set, w.binding, w.handle, &image_infos[i])
            })
            .collect();
        // SAFETY: caller contract (see doc comment above) guarantees the
        // caller already waited on `slot`'s fence, so no in-flight command
        // buffer references `set` right now; `image_infos` outlives `writes`.
        unsafe {
            device.update_descriptor_sets(&writes, &[]);
        }
        for write in &drained {
            self.write_first_level(device, slot, write.handle, write.binding, write.first_level);
        }
    }

    /// Record `first_level` for `handle` in `slot`'s first-level table, beside
    /// the descriptor write it belongs to. Only the 2D binding has a table
    /// entry: cubemaps are never streamed and the shaders read the table for
    /// `textures[]` only. Callers hold the same idle-slot guarantee the
    /// descriptor write needs; a device-free test registry has no tables.
    fn write_first_level(
        &mut self,
        device: &ash::Device,
        slot: usize,
        handle: TextureHandle,
        binding: u32,
        first_level: u32,
    ) {
        if binding != TextureViewKind::D2.descriptor_binding() {
            return;
        }
        let Some(table) = self.first_level_tables.get_mut(slot) else {
            return;
        };
        let offset = handle as usize * std::mem::size_of::<u32>();
        if let Err(e) = table.write_mapped_at(device, offset, &[first_level]) {
            log::warn!("first-level table write for handle {handle} on slot {slot} failed: {e:#}");
        }
    }

    /// Point binding 2 of each of `sets` at the first-level table of the same
    /// frame slot. Run before any of `sets` is bound: the binding is not
    /// `UPDATE_AFTER_BIND` (see [`BINDLESS_BINDING_FLAGS`]).
    fn write_first_level_table_descriptors(
        &self,
        device: &ash::Device,
        sets: &[vk::DescriptorSet],
    ) {
        let infos: Vec<[vk::DescriptorBufferInfo; 1]> = self
            .first_level_tables
            .iter()
            .map(|table| {
                [vk::DescriptorBufferInfo {
                    buffer: table.buffer,
                    offset: 0,
                    range: vk::WHOLE_SIZE,
                }]
            })
            .collect();
        let writes: Vec<vk::WriteDescriptorSet> = sets
            .iter()
            .zip(&infos)
            .map(|(&set, info)| {
                crate::vulkan::descriptors::write_storage_buffer(set, FIRST_LEVEL_BINDING, info)
            })
            .collect();
        // SAFETY: `sets` are freshly allocated and not yet bound by any
        // command buffer (caller contract above); `infos` outlives `writes`.
        unsafe {
            device.update_descriptor_sets(&writes, &[]);
        }
    }

    /// Apply a descriptor write by writing to the current recording
    /// slot immediately and queuing the same payload for every other
    /// slot. The deferred writes fire from `begin_frame` on each slot's
    /// next turn, after the caller has waited on that slot's fence.
    /// See #92.
    ///
    /// `first_level` is [`Texture::first_level`] of the image behind
    /// `image_view`; it lands in the same slot's first-level table at the same
    /// time as the descriptor (M39).
    fn apply_descriptor_write(
        &mut self,
        device: &ash::Device,
        handle: TextureHandle,
        binding: u32,
        image_view: vk::ImageView,
        sampler: vk::Sampler,
        first_level: u32,
    ) {
        // #2715 (CONC-D7-UI-01) — the immediate-write fast path is safe
        // ONLY while a completed fence wait has proven `current_slot`
        // idle (see `fence_confirmed_idle_slot`'s doc comment). A caller
        // outside that window — e.g. the UI overlay's texture upload,
        // which runs before its iteration's `draw_frame`/fence-wait —
        // would otherwise write into a slot whose command buffer from the
        // *previous* iteration is still pending, racing a live shader
        // read (`VUID-vkUpdateDescriptorSets-None-03047`). Queue for
        // every slot, `current_slot` included, in that case; the next
        // `begin_frame` flush applies it before that frame records.
        if self.fence_confirmed_idle_slot != Some(self.current_slot) {
            self.record_pending_write_for_all_slots(
                handle,
                binding,
                image_view,
                sampler,
                first_level,
            );
            return;
        }

        // Immediate write on the current slot — safe: a completed fence
        // wait has just proven no submitted command buffer can be reading
        // `bindless_sets[self.current_slot]`.
        let image_info = sampled_image_info(sampler, image_view);
        let write = write_combined_image_sampler_at(
            self.bindless_sets[self.current_slot],
            binding,
            handle,
            &image_info,
        );
        // SAFETY: `self.fence_confirmed_idle_slot == Some(self.current_slot)`
        // (checked above) — a completed fence wait has proven no submitted
        // command buffer can be reading `bindless_sets[self.current_slot]`.
        unsafe {
            device.update_descriptor_sets(&[write], &[]);
        }
        self.write_first_level(device, self.current_slot, handle, binding, first_level);
        self.record_pending_writes_for_other_slots(
            handle,
            binding,
            image_view,
            sampler,
            first_level,
        );
    }

    /// Pure queue bookkeeping: push a pending write onto every slot
    /// except `current_slot`. Split out of `apply_descriptor_write`
    /// so unit tests can exercise the queue mechanics without a real
    /// Vulkan device. See #92.
    fn record_pending_writes_for_other_slots(
        &mut self,
        handle: TextureHandle,
        binding: u32,
        image_view: vk::ImageView,
        sampler: vk::Sampler,
        first_level: u32,
    ) {
        for (slot, queue) in self.pending_set_writes.iter_mut().enumerate() {
            if slot == self.current_slot {
                continue;
            }
            queue.push(PendingSetWrite {
                handle,
                binding,
                image_view,
                sampler,
                first_level,
            });
        }
    }

    /// #2715 (CONC-D7-UI-01) — pure queue bookkeeping: push a pending
    /// write onto EVERY slot, `current_slot` included. Used by
    /// `apply_descriptor_write` when `fence_confirmed_idle_slot` doesn't
    /// prove `current_slot` idle, so the immediate-write fast path isn't
    /// safe for it either this call. Split out (mirroring
    /// `record_pending_writes_for_other_slots`) so unit tests can
    /// exercise the queue mechanics without a real Vulkan device.
    fn record_pending_write_for_all_slots(
        &mut self,
        handle: TextureHandle,
        binding: u32,
        image_view: vk::ImageView,
        sampler: vk::Sampler,
        first_level: u32,
    ) {
        for queue in &mut self.pending_set_writes {
            queue.push(PendingSetWrite {
                handle,
                binding,
                image_view,
                sampler,
                first_level,
            });
        }
    }

    /// Replace the texture data for an existing handle with new RGBA pixels.
    ///
    /// Matching RGBA images are updated in the next frame's command buffer.
    /// Multiple updates before submission coalesce to the latest pixels.
    /// Extent/format changes replace the image and defer the old one's destroy.
    pub fn update_rgba(
        &mut self,
        ctx: GpuUploadCtx,
        handle: TextureHandle,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<()> {
        let entry = self.textures.get(handle as usize)
            .ok_or_else(|| anyhow::anyhow!("update_rgba: unknown handle {handle}"))?;
        // #4879 — refuse rather than revive. An entry whose last reference
        // was released has `texture: None`; swapping a fresh image into it
        // would re-arm the bindless slot with nothing
        // left to ever release it (the invariant below only frees through a
        // `ref_count` decrement, and `decrement_ref` refuses already-released
        // handles). Both callers log and skip on `Err`, so refusing is safe.
        if entry.ref_count == 0 {
            anyhow::bail!(
                "update_rgba: handle {handle} was released; refusing to revive it (#4879)"
            );
        }
        if entry.texture.as_ref().is_some_and(|texture| texture.can_update_rgba(width, height)) {
            return self.dynamic_rgba.queue(handle, width, height, pixels);
        }
        let current_frame_id = self.current_frame_id;
        let entry = &mut self.textures[handle as usize];

        // Drain old textures that have aged out.
        while let Some(&(queued, _)) = entry.pending_destroy.front() {
            if !should_destroy_pending(current_frame_id, queued) {
                break;
            }
            if let Some((_, mut old)) = entry.pending_destroy.pop_front() {
                old.destroy(ctx.device, ctx.allocator);
            }
        }

        // Swap in the new texture. The `ref_count == 0` guard above means
        // the entry cannot have been dropped earlier — the old "quietly
        // revives it" hole is closed (#4879).
        let new_texture = Texture::from_rgba(
            ctx,
            width,
            height,
            pixels,
            self.shared_sampler,
            self.staging_pool.as_mut(),
        )
        .context("Failed to create updated dynamic RGBA texture")?;
        self.dynamic_rgba.updates.remove(&handle);
        if let Some(prev) = entry.texture.replace(new_texture) {
            entry.pending_destroy.push_back((current_frame_id, prev));
        }

        // Update the bindless array entry. Current slot writes
        // immediately; other slots are queued until their fence
        // signals in `begin_frame` (#92).
        let live = self.textures[handle as usize]
            .texture
            .as_ref()
            .expect("entry was just populated above");
        let image_view = live.image_view;
        let sampler = live.sampler;
        let first_level = live.first_level();
        self.apply_descriptor_write(ctx.device, handle, 0, image_view, sampler, first_level);

        Ok(())
    }

    /// In-place mip-0 overwrite of an existing RGBA texture — the
    /// streaming companion to [`Self::update_rgba`].
    ///
    /// Queues a pixel replacement in the frame's own command buffer, with
    /// the same persistent image and per-frame staging used by `update_rgba`.
    /// Unlike `update_rgba`, an extent/format mismatch is an error. Graphics
    /// queue barriers order prior sampling before the copy and new sampling
    /// after it; callers need no separate image-rotation/fence protocol.
    pub fn write_rgba_inplace(
        &mut self,
        _ctx: GpuUploadCtx,
        handle: TextureHandle,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<()> {
        let entry = self.textures
            .get_mut(handle as usize)
            .ok_or_else(|| anyhow::anyhow!("write_rgba_inplace: unknown handle {handle}"))?;
        let texture = entry
            .texture
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("write_rgba_inplace: handle {handle} has no live texture"))?;
        anyhow::ensure!(texture.can_update_rgba(width, height),
            "write_rgba_inplace: extent or format mismatch for handle {handle}");
        self.dynamic_rgba.queue(handle, width, height, pixels)
    }

    /// Number of loaded textures (including fallback).
    pub fn len(&self) -> usize {
        self.textures.len()
    }

    /// Whether no textures are loaded.
    pub fn is_empty(&self) -> bool {
        self.textures.is_empty()
    }

    /// Number of bindless slots still holding a live texture
    /// (`ref_count > 0`). Paired with [`Self::dead_slot_count`]: together
    /// they are every key registered this session (#2030).
    pub fn live_slot_count(&self) -> usize {
        self.textures.iter().filter(|e| e.ref_count > 0).count()
    }

    /// Number of bindless slots whose texture was dropped
    /// (`ref_count == 0`). A keyed slot waits for its own texture to be
    /// loaded again (#7724); an unkeyed one (`register_rgba`) is retired
    /// for good (#372). See `docs/engine/memory-budget.md` § Texture
    /// Registry.
    pub fn dead_slot_count(&self) -> usize {
        self.textures.len() - self.live_slot_count()
    }

    /// The descriptor write one freshly recreated bindless set needs for
    /// `handle`. #4885 — the decision is split out as pure data so a
    /// device-free test can pin that `texture: None` slots get a fallback
    /// redirect instead of being skipped.
    fn slot_rewrite(&self, handle: TextureHandle) -> Option<SlotRewrite> {
        let entry = self.textures.get(handle as usize)?;
        let binding = entry.view_kind.descriptor_binding();
        match entry.texture.as_ref() {
            Some(texture) => Some(SlotRewrite::Live {
                binding,
                view: texture.image_view,
                sampler: texture.sampler,
                first_level: texture.first_level(),
            }),
            None => {
                // Same dimension-matched fallback `drop_released_texture`
                // and `enqueue_dds_for_view` redirect through. `None` only
                // on a registry whose engine-owned cube fallback was never
                // registered (`set_cube_fallback`; a device-free test).
                self.reserved_slot_fallback(entry.view_kind)
            }
        }
    }

    /// Recreate descriptor sets for a new swapchain.
    ///
    /// With bindless textures, the descriptor sets are independent of swapchain
    /// image count. This method recreates them to ensure a clean state and
    /// re-writes all texture bindings.
    ///
    /// #4886 — transactional: the replacement pool and sets are created (the
    /// only fallible steps) BEFORE the old pool is destroyed. Destroy-first
    /// left `self.descriptor_pool` naming a destroyed pool and
    /// `self.bindless_sets` naming freed sets on an allocation failure, and
    /// both re-entry paths destroyed the dead handle again: the #2156
    /// rollback in `set_upscaler_mode` re-enters via `recreate_swapchain` →
    /// here, and a fatal resize failure reaches `TextureRegistry::destroy` —
    /// a third destroy. Now an `Err` return leaves the registry exactly as it
    /// was: old pool and sets still live, re-entry safe, `destroy()` correct.
    pub fn recreate_descriptor_sets(
        &mut self,
        device: &ash::Device,
        _new_swapchain_image_count: u32,
        mip_lod_bias: f32,
    ) -> Result<()> {
        // Recreate pool + sets (must match new() flags: UPDATE_AFTER_BIND).
        // #4886 — allocate into locals first; `self.descriptor_pool` and
        // `self.bindless_sets` keep naming the live old objects until every
        // fallible step below has succeeded.
        let pool_sizes = bindless_pool_sizes(self.max_textures);
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
            .pool_sizes(&pool_sizes)
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32);
        // SAFETY: `device` is live; sizes mirror `new()`'s pool exactly.
        let new_pool = unsafe {
            device
                .create_descriptor_pool(&pool_info, None)
                .context("Failed to recreate bindless texture descriptor pool")?
        };
        let layouts = vec![self.descriptor_set_layout; MAX_FRAMES_IN_FLIGHT];
        let alloc_info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(new_pool)
            .set_layouts(&layouts);
        // SAFETY: `new_pool` was just created above with capacity for
        // exactly `layouts.len()` sets of `descriptor_set_layout`.
        let new_sets = match unsafe { device.allocate_descriptor_sets(&alloc_info) } {
            Ok(sets) => sets,
            Err(e) => {
                // Destroy only the pool THIS call created. The old pool and
                // sets are untouched, so the registry stays usable and the
                // rollback / destroy re-entry paths stay safe (#4886).
                // SAFETY: `new_pool` is the live pool created above; its
                // failed allocation freed no sets.
                unsafe {
                    device.destroy_descriptor_pool(new_pool, None);
                }
                return Err(e)
                    .context("Failed to reallocate bindless texture descriptor sets");
            }
        };

        // #5207 — the replacement samplers are the LAST fallible step, not
        // the first. Created up top they were a local
        // `Option<[vk::Sampler; 4]>` with no Drop and no error-arm consumer,
        // so a pool-creation or set-allocation failure leaked all four
        // handles (and #2156's `set_upscaler_mode` rollback re-enters this
        // function — four more per retry). `create_material_samplers`
        // unwinds its own partial failure; this arm frees the pool+sets it
        // created so the registry is still left exactly as it was.
        let replacement_samplers = if (self.mip_lod_bias - mip_lod_bias).abs() > f32::EPSILON {
            match create_material_samplers(
                device,
                self.max_sampler_anisotropy,
                mip_lod_bias,
            ) {
                Ok(samplers) => Some(samplers),
                Err(e) => {
                    // SAFETY: `new_pool` is the live pool created above;
                    // destroying it implicitly frees `new_sets`, which was
                    // allocated from it and never committed.
                    unsafe {
                        device.destroy_descriptor_pool(new_pool, None);
                    }
                    return Err(e);
                }
            }
        } else {
            None
        };

        // Past the last fallible step — retire the old pool (destroying it
        // implicitly frees the old sets) and commit the replacement.
        // SAFETY: caller contract (swapchain recreation only runs after
        // `device_wait_idle`) guarantees no command buffer is still
        // referencing the old pool's sets.
        unsafe {
            device.destroy_descriptor_pool(self.descriptor_pool, None);
        }
        self.descriptor_pool = new_pool;
        self.bindless_sets = new_sets;
        // M39 — the tables outlive the sets and keep their contents; the
        // fresh sets only need pointing at them. Every slot's level is
        // rewritten below with its descriptor anyway.
        self.write_first_level_table_descriptors(device, &self.bindless_sets);

        if let Some(new_samplers) = replacement_samplers {
            let old_samplers = self.samplers;
            for entry in &mut self.textures {
                if let Some(texture) = entry.texture.as_mut() {
                    let clamp_mode = old_samplers
                        .iter()
                        .position(|&sampler| sampler == texture.sampler)
                        .unwrap_or(3);
                    texture.sampler = new_samplers[clamp_mode];
                }
            }
            self.samplers = new_samplers;
            self.shared_sampler = self.samplers[3];
            self.mip_lod_bias = mip_lod_bias;

            // SAFETY: swapchain recreation waits for device idle before this
            // method and the old descriptor pool (whose sets held these
            // sampler handles) was destroyed above. No live descriptor or
            // command buffer can still reference these handles.
            unsafe {
                for sampler in old_samplers {
                    device.destroy_sampler(sampler, None);
                }
            }
        }

        // Fresh sets have no stale pending writes to replay — the
        // per-slot queue is invalid against the new `VkDescriptorSet`
        // handles so discard it. The re-write loop below writes every
        // live texture directly. See #92.
        for queue in &mut self.pending_set_writes {
            queue.clear();
        }

        // Re-write every texture binding. #4885 — the fresh sets start with
        // EVERY element unwritten, and `texture: None` slots are still
        // sampled by live draws: reserved-but-unflushed slots (a resize
        // during a multi-frame streaming apply — `enqueue_dds_for_view`
        // explicitly writes the fallback "so a draw before the flush samples
        // the checkerboard") and dead handles from a failed flush (#1922),
        // which remain cache-hit targets. `drop_released_texture`'s redirect
        // is one-shot at drop time and the queued writes were just cleared,
        // so the rewrite pass itself must re-point every `None` slot at the
        // dimension-matched fallback. Collect into a Vec first so the
        // `self.textures` immutable borrow doesn't alias
        // `apply_descriptor_write`'s `&mut self`.
        let rewrites: Vec<(TextureHandle, u32, vk::ImageView, vk::Sampler, u32)> =
            (0..self.textures.len() as TextureHandle)
                .filter_map(|handle| match self.slot_rewrite(handle)? {
                    SlotRewrite::Live {
                        binding,
                        view,
                        sampler,
                        first_level,
                    } => Some((handle, binding, view, sampler, first_level)),
                    SlotRewrite::Fallback { binding, source } => {
                        let fallback = self.textures[source as usize].texture.as_ref()?;
                        Some((
                            handle,
                            binding,
                            fallback.image_view,
                            fallback.sampler,
                            fallback.first_level(),
                        ))
                    }
                })
                .collect();
        for (handle, binding, image_view, sampler, first_level) in rewrites {
            self.apply_descriptor_write(device, handle, binding, image_view, sampler, first_level);
        }
        if let Some(cube_fallback_handle) = self.cube_fallback_handle
            && let Some(cube) = self
                .textures
                .get(cube_fallback_handle as usize)
                .and_then(|entry| entry.texture.as_ref())
            {
                let image_view = cube.image_view;
                let sampler = cube.sampler;
                let first_level = cube.first_level();
                self.apply_descriptor_write(device, 0, 1, image_view, sampler, first_level);
            }

        log::info!(
            "TextureRegistry descriptor sets recreated: {} textures (bindless), mip bias {:.3}",
            self.textures.len(),
            self.mip_lod_bias,
        );

        Ok(())
    }

    /// Destroy all textures, descriptor pool, and layout.
    pub fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        self.dynamic_rgba.destroy(device, allocator);
        // #732 — factored the per-entry pending_destroy drain into
        // `drain_pending_destroys` so the App-level shutdown sweep can
        // call the same drain explicitly before `Drop`. Per-texture
        // teardown that follows still iterates `self.textures` directly
        // because it consumes each entry's `texture` Option.
        self.drain_pending_destroys(device, allocator);
        for entry in &mut self.textures {
            if let Some(mut t) = entry.texture.take() {
                t.destroy(device, allocator);
            }
        }
        self.textures.clear();
        self.path_map.clear();

        // Tear down the texture staging pool before the descriptor
        // set + sampler — the pool holds VkBuffers that must be
        // destroyed while the device is still valid. See #239.
        //
        // #732 LIFE-N1 — `take()` drops the `StagingPool` struct after
        // `destroy()` trims its free-list to zero, releasing the
        // pool's own `Arc<Mutex<Allocator>>` clone. Pre-fix the
        // `as_mut()` form left a populated `Some(StagingPool)` in
        // place; the Arc clone only released when `TextureRegistry`
        // itself naturally dropped at the tail of
        // `VulkanContext::Drop`, after `Arc::try_unwrap` had already
        // failed.
        if let Some(mut pool) = self.staging_pool.take() {
            pool.destroy();
        }
        for mut table in self.first_level_tables.drain(..) {
            table.destroy(device, allocator);
        }

        // SAFETY: caller contract (`destroy()` runs only during shutdown,
        // after `device_wait_idle`) guarantees none of these handles are
        // referenced by any in-flight command buffer. `self.samplers`
        // holds 4 distinct handles (`shared_sampler` aliases `samplers[3]`,
        // not a separate handle), so the loop destroys each exactly once.
        unsafe {
            // #610 — destroy every clamp-mode sampler. `shared_sampler`
            // aliases `samplers[3]` so iterating the array covers it
            // too; don't double-destroy.
            for sampler in self.samplers {
                device.destroy_sampler(sampler, None);
            }
            device.destroy_descriptor_pool(self.descriptor_pool, None);
            device.destroy_descriptor_set_layout(self.descriptor_set_layout, None);
        }
    }

    /// Write a texture's image view + sampler to the bindless array.
    ///
    /// Writes the current recording slot immediately and queues the
    /// same payload on the remaining slots, which flush in their next
    /// `begin_frame` after the caller waits on that slot's fence. See
    /// `apply_descriptor_write` + #92.
    fn write_texture_to_all_sets(
        &mut self,
        device: &ash::Device,
        handle: TextureHandle,
        texture: &Texture,
    ) {
        self.write_texture_to_sets_inner(device, handle, texture);
    }

    fn write_texture_to_sets_inner(
        &mut self,
        device: &ash::Device,
        handle: TextureHandle,
        texture: &Texture,
    ) {
        self.apply_descriptor_write(
            device,
            handle,
            texture.view_kind.descriptor_binding(),
            texture.image_view,
            texture.sampler,
            texture.first_level(),
        );
    }
}

/// Normalize a texture path for use as a `path_map` cache key.
///
/// Canonical form: lowercase, forward slashes, guaranteed `textures/`
/// prefix. Matches the canonicalization
/// `asset_provider::normalize_texture_path` applies for BSA/BA2
/// lookups, so both sites — the archive extract and the
/// `TextureRegistry` cache — agree on what the "same texture" means.
///
/// Pre-#522 this stopped at lowercase + slash-flip. The `textures\`
/// prefix was added opportunistically by `asset_provider::extract` for
/// the archive lookup but never propagated back into the registry's
/// cache key, so two callers passing `landscape\dirt02.dds` and
/// `textures\landscape\dirt02.dds` for the same texel produced
/// separate cache entries + separate bindless slots + double the
/// VRAM. Silent — no log, no error. See #522.
///
/// `pub` (#3558, RT-12) so `byroredux`'s `tex.missing` diagnostic can
/// bucket by the same canonical key the real cache already uses,
/// instead of grouping by the raw authored `Material::texture_path`
/// string — which legitimately varies in casing/separator/prefix across
/// content without implying a second cache entry (that half was already
/// fixed by #522; only the diagnostic's own display grouping still
/// double-counted spelling variants as distinct textures).
pub fn normalize_path(path: &str) -> String {
    // #7180 — the archives' case fold, so a non-ASCII spelling variant is one cache entry.
    let lowered = byroredux_core::paths::fold_case(path).replace('\\', "/");
    if lowered.starts_with("textures/") {
        lowered
    } else {
        format!("textures/{}", lowered)
    }
}

/// Cache key for the per-`(path, clamp_mode)` map (#610). Normalises
/// the path the same way as [`normalize_path`] then suffixes the
/// clamp-mode byte so the same texture path requested with different
/// `TexClampMode` values lands in separate entries — the underlying
/// GPU image is uploaded twice in that case but the descriptor binds
/// the right `VkSamplerAddressMode` pair. The default-REPEAT path is
/// `clamp_mode = 3` (`WRAP_S_WRAP_T`), which is what `acquire_by_path` /
/// `get_by_path` pass implicitly, so the legacy single-entry shape still
/// hits. `0` is `CLAMP_S_CLAMP_T`, the opposite end of the table (#3757).
#[cfg(test)]
fn clamp_keyed_path(path: &str, clamp_mode: u8) -> String {
    texture_keyed_path(path, clamp_mode, TextureViewKind::D2)
}

fn texture_keyed_path(path: &str, clamp_mode: u8, view_kind: TextureViewKind) -> String {
    let mut s = normalize_path(path);
    s.push('|');
    s.push_str(&clamp_mode.to_string());
    if view_kind == TextureViewKind::Cube {
        s.push_str("|cube");
    }
    s
}

fn texture_keyed_path_with_color_space(
    path: &str,
    clamp_mode: u8,
    view_kind: TextureViewKind,
    color_space: TextureColorSpace,
) -> String {
    let mut s = texture_keyed_path(path, clamp_mode, view_kind);
    s.push_str(color_space_key_suffix(color_space));
    s
}

/// The cache-key suffix that keeps two views of one file apart.
const fn color_space_key_suffix(color_space: TextureColorSpace) -> &'static str {
    match color_space {
        TextureColorSpace::Srgb => "",
        TextureColorSpace::Linear => "|linear",
        TextureColorSpace::AsAuthored => "|authored",
    }
}

fn should_destroy_pending(current_frame: u64, queued_frame: u64) -> bool {
    current_frame.wrapping_sub(queued_frame) >= MAX_FRAMES_IN_FLIGHT as u64
}

fn material_sampler_info(
    max_sampler_anisotropy: f32,
    mip_lod_bias: f32,
    u_mode: vk::SamplerAddressMode,
    v_mode: vk::SamplerAddressMode,
) -> vk::SamplerCreateInfo<'static> {
    let anisotropy_enable = max_sampler_anisotropy > 1.0;
    vk::SamplerCreateInfo::default()
        .mag_filter(vk::Filter::LINEAR)
        .min_filter(vk::Filter::LINEAR)
        .address_mode_u(u_mode)
        .address_mode_v(v_mode)
        // W is unused by 2D bindless reads; retain the legacy setting.
        .address_mode_w(vk::SamplerAddressMode::REPEAT)
        .mip_lod_bias(mip_lod_bias)
        .anisotropy_enable(anisotropy_enable)
        .max_anisotropy(if anisotropy_enable {
            max_sampler_anisotropy
        } else {
            1.0
        })
        .border_color(vk::BorderColor::INT_OPAQUE_BLACK)
        .unnormalized_coordinates(false)
        .compare_enable(false)
        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
        .min_lod(0.0)
        .max_lod(16.0)
}

fn create_material_samplers(
    device: &ash::Device,
    max_sampler_anisotropy: f32,
    mip_lod_bias: f32,
) -> Result<[vk::Sampler; 4]> {
    let mut samplers = [vk::Sampler::null(); 4];
    for (index, &(u_mode, v_mode)) in SAMPLER_ADDRESS_MODES.iter().enumerate() {
        let info = material_sampler_info(max_sampler_anisotropy, mip_lod_bias, u_mode, v_mode);
        // SAFETY: `device` is live and `info` contains no borrowed extension
        // structures. On failure, destroy every handle already created here.
        match unsafe { device.create_sampler(&info, None) }
            .context("Failed to create texture sampler")
        {
            Ok(sampler) => samplers[index] = sampler,
            Err(error) => {
                // SAFETY: these are the sampler handles successfully created
                // by this function; null entries are valid no-op destroys.
                unsafe {
                    for sampler in samplers {
                        device.destroy_sampler(sampler, None);
                    }
                }
                return Err(error);
            }
        }
    }
    Ok(samplers)
}

#[cfg(test)]
#[path = "../texture_registry_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../texture_registry_bindless_tests.rs"]
mod bindless_descriptor_reflection_tests;

/// Every production file in this directory, concatenated.
///
/// #3737 split `texture_registry.rs` into this directory, and
/// `vulkan/context/mod.rs`'s #3682 guard reads the registry as text. Two
/// of its four assertions are *negative* — "this field has not come back
/// as a hash map keyed by `TextureHandle`" — so a guard left pointing at
/// `mod.rs` alone would go on passing while the shape it forbids
/// reappeared in `lookup.rs`, `streaming.rs` or `upload.rs`. A negative assertion over a
/// corpus that just shrank is the "passes by not looking" failure, so the
/// guard reads this instead of one file.
#[cfg(test)]
pub(crate) const SOURCES: &str = concat!(
    include_str!("lookup.rs"),
    include_str!("release.rs"),
    include_str!("streaming.rs"),
    include_str!("upload.rs"),
    // LAST, and load-bearing: this is the only module here carrying a
    // `#[cfg(test)]` item, and a consumer that strips test text by brace
    // matching is not string-aware — an unbalanced `{` inside a literal
    // runs the strip into whatever follows. Nothing follows.
    include_str!("mod.rs"),
);
