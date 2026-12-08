# Texture Streaming — Product Requirements

**Status**: ACTIVE (2026-12-08). Revision 27 folds in review round 7. The
history of every revision is in §12.
Statements about how an original engine, a file format, a tool or an
external specification behaves cite an external source; a claim that could
not be verified is marked **Phase 0: verify** instead of being stated as
fact.

**Tracking**: #6626 (parent). Phases: #6627 (0), #6628 (1), #6629 (2),
#6630 (3), #6631 (4).

**Scope**: M39 in the [ROADMAP Tier 5 table](../../ROADMAP.md#tier-5--renderer-polish-quality-not-capability).
Every 2D DDS texture the engine loads from a BSA, a BA2 or the loose tier
becomes sampleable at a coarse resolution (its *floor*) as soon as it is
first used, gains its finer mips only while something on screen or in the
ray-traced scene wants them, and loses them again, least recently wanted
first, when the texture pool goes over its budget. In scope: the upload
path's mip-range support (and confirming closed the BC2 staging-overrun
Known Issue that #4512 fixed), mip-range reads in the archive layer, the
residency state per texture, the wanted-mip signal, the budget, eviction,
and the telemetry that proves each one. Out of scope: bindless slot reuse
(the generational free-list [Memory Budget § Texture Registry](../engine/memory-budget.md#texture-registry)
tracks as tech debt), offline
re-baking of archives into mip-ordered bundles (M82), geometry streaming
(M53), page-granular virtual texturing, and texture recompression or
upscaling (`tools/texture-upscale`).

**Related**: this document states the *promise*; the designs below own the
*how*. The streamer's own design is
[Texture Streaming](../engine/texture-streaming.md), written in Phase 0.

| Mechanism | Owning design |
|---|---|
| VRAM ceilings, texture registry slots, staging pool, deferred destroy, BLAS LRU precedent | [Memory Budget](../engine/memory-budget.md) |
| DDS parse, staging copy, layout transitions, bindless registry | [Vulkan Renderer § Texture upload](../engine/renderer.md#texture-upload) |
| Texture resolve, cache keys, batched upload at cell load | [Asset Pipeline § 12](../engine/asset-pipeline.md#12-texture-lookup-and-upload) |
| BSA compression, BA2 DX10 mip chunks, DDS header reconstruction, texture prefetch | [Archives](../engine/archives.md) |
| Per-game engine tiers | [Game Compatibility](../engine/game-compatibility.md) |
| `SettingsRegistry`, settings persistence, graphics presets, GPU pre-flight | [Launcher § 4 Settings](../engine/launcher.md#4-settings-one-model-two-skins) |
| Dotted console commands (`tex.*`) served to `byro-dbg` | [Debug CLI § CommandRegistry dispatch](../engine/debug-cli.md#commandregistry-dispatch-dotted-names) |
| Per-mesh UV texel density captured at import (Q2 (a)) | [NIFAL](../engine/nifal.md) |
| Wanted-mip signal, residency state machine, budget arithmetic, eviction order, run records | [Texture Streaming design](../engine/texture-streaming.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `TXS-` prefix.

---

## 1. Product thesis

Without streaming, texture memory is the one large VRAM consumer with no
ceiling. The [Memory Budget](../engine/memory-budget.md) page states the
owner's frame (the dev card, the ray-tracing minimum card and the
whole-renderer target, in its opening paragraph and under its
[VRAM Rough Budget](../engine/memory-budget.md#vram-rough-budget-rtx-4070-ti-typical-fnv-interior)
table); the minimum card is the one this feature exists for. Static
BLAS residency is held to a fixed budget with LRU eviction
([Memory Budget § LRU eviction](../engine/memory-budget.md#lru-eviction)).
With streaming off, the default for BSA and loose sources
(`render.texture_streaming`, `crates/core/src/settings/builtin.rs`; BA2 DX10
sources stream by default since 2026-12-07, decision Q6),
textures are uploaded as full mip chains, stay resident until the last cell
that references them unloads
([Memory Budget § Texture Registry](../engine/memory-budget.md#texture-registry))
and have no byte ceiling; with it on, the pool of §5.5 bounds them.
The rough budget's texture row is the content row with the widest
typical-to-peak spread in bytes
([Memory Budget § VRAM Rough Budget](../engine/memory-budget.md#vram-rough-budget-rtx-4070-ti-typical-fnv-interior)).

The feature is for two readers. The player on the minimum card needs exteriors
and dense interiors (FO4 MedTek, Commonwealth grid-crosses) to fit; the
player on any card needs a newly streamed cell to show its surfaces without
waiting for the finest mip of every DDS to inflate and upload.

Gamebryo already trades resolution for memory, but globally. Its renderer
interface carries one mipmap skip level that "tells the renderer how many
of the largest mipmap levels to skip when loading a texture to VRAM",
described as "a quick and easy way to lower the VRAM requirements of an
application, though it can result in a possible loss in image quality"
(Gamebryo 3.2 reference, `Documentation/Reference/NiMain/NiRenderer.htm`,
`SetMipmapSkipLevel`, under `/mnt/data/src/reference/gamebryo-v32/`). In
the 2.6 headers the DX9 implementation stores it in one static member for
every texture (`NiDX9Renderer/NiDX9SourceTextureData.h` and `.inl`,
`ms_uiSkipLevels`, under `/mnt/data/src/reference/gamebryo-v26/`).
Oblivion's texture-quality setting is `iTexMipMapSkip` ("the user's
texture quality setting (iTexMipMapSkip in Oblivion.ini)", CS wiki,
*Oblivion XML Reference*, local dump
`cs-uesp-wiki/(main)/Oblivion XML Reference.wiki`), and its video
presets set it from 2 (Very Low, Low) through 1 (Medium) to 0 (High, Ultra
High) (UESP, *Oblivion Mod:Oblivion.ini*, § Video Settings Presets; local
dump `uesp-wiki/Oblivion Mod/Oblivion.ini.wiki`). Fallout: New Vegas ships
`iTexMipMapSkip` and `iTexMipMapMinimum` in `[Display]`, and third-party
sources (Fallout Mod Manager's graphics tool, the *Viva New Vegas* guide)
treat `iTexMipMapSkip` as its texture-quality setting. What its number
counts, and anything about `iTexMipMapMinimum`, are declared gaps (#7418);
the sources, the shipped values and the gaps are in
[design §13](../engine/texture-streaming.md#13-original-texture-quality-keys-txs-ng-006-7418).
Redux replaces the global skip with a per-texture decision.

**Corollary that shapes every requirement below: resolution is spent per
texture, where it is seen, under one byte budget; the floor of every
texture is always resident, and no texture ever samples a mip level that
is not resident.** The engine will not reduce every texture uniformly, will
not page sub-mip tiles, will not rebake the archives, and will not let a
budget overrun turn a surface into the missing-texture checker.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Mip chain** | A DDS's levels from the main image (level 0) down to the declared last level; level 0 is stored first, each following level after it (Microsoft, *DDS Texture Example*, <https://learn.microsoft.com/en-us/windows/win32/direct3ddds/dds-file-layout-for-textures>) |
| **Streamable texture** | A 2D, single-layer DDS whose mip chain extends above its floor. Every other texture is **non-streamable** (§3.2) |
| **Floor** | The coarsest levels of a streamable texture, uploaded on first use and never evicted while the texture has a holder. Its size rule is decision Q3 |
| **High mips** | The levels finer than the floor |
| **Resident range** | The levels `[first_resident, mip_count)` present in GPU memory for one texture. `first_resident = 0` means the full chain |
| **Wanted mip** | The finest level the streamer wants resident for a texture this update. The term is this document's; Unreal Engine's overview calls the comparable quantities the texture's "ideal" resolution and, after the budget pass, its "planned" one (Epic Games, *Texture Streaming Overview*, <https://dev.epicgames.com/documentation/en-us/unreal-engine/texture-streaming-overview-for-unreal-engine>) |
| **Mip deficit** | A texture whose resident range is coarser than its wanted mip |
| **Payload bytes** | A streamed texture's resident levels as its DDS header prices them. The image's allocation runs slightly larger ([design §7.2](../engine/texture-streaming.md#72-eviction-txs-bud-002004--007)) |
| **Last-wanted frame** | The latest frame in which an instance referencing the texture was in the raster draw list or the TLAS (§5.4). Every texture wanted in one frame has the same last-wanted frame |
| **Promotion / demotion** | Moving `first_resident` toward level 0 / away from it |
| **Texture pool budget** | The byte ceiling on the GPU memory that resident texture images may hold (§5.5, decision Q4) |
| **Holder** | One acquisition of a texture's handle, counted by `TextureEntry::ref_count` (`crates/renderer/src/texture_registry/mod.rs`). The registry calls it a "reference" (#524) and its batch release a "holder-counted" drop (`drop_textures`, `texture_registry/release.rs`) |
| **Retiring image** | An image that a promotion or a demotion has replaced, or that a release has dropped, waiting in its entry's `pending_destroy` ring for `MAX_FRAMES_IN_FLIGHT` frames ([Memory Budget § Deferred-Destroy Queue](../engine/memory-budget.md#deferred-destroy-queue)). Its bytes are counted apart from resident bytes |
| **Chunk** | One independently compressed piece of a BA2 DX10 texture record, covering a contiguous mip range (`Dx10Chunk` in `crates/bsa/src/ba2.rs`; [Archives § DX10 records](../engine/archives.md#dx10-records-24-bytes-base--24-bytes-per-chunk)) |
| **Settle** | The point after a load or camera move where no promotion is queued and none is in flight |
| **Read in flight** | A promotion whose source read has been handed to the host and has not yet landed or failed |
| **Moving route** | A `--bench-frames 1800 --bench-mode renderer-stepped --bench-camera grid-soak --fly --upscaler taa` run at 1280 × 720 from `--grid 0,0 --radius 1`, in FO4's `Commonwealth` or FNV's `WastelandNV` |
| **Steady frame** | A frame of a moving-route run after its first 60, excluding any frame period of 1 s or more (a blocking load) |
| **Frame period** | The time from the start of one frame to the start of the next |
| **Streaming CPU time** | The main-thread time one frame spends choosing wanted mips, turning them into requests and residency changes (budget and eviction included), re-deriving the budget, taking finished reads and applying changes. It excludes time waiting for earlier frames' GPU work only as far as `draw_frame` would wait for that same work anyway before recording the frame; every other wait made while applying changes is included |

---

## 3. Core model

### 3.1 Residency states

A texture is in exactly one state. `tex.residency` (TXS-TEL-001) prints the
state count, and the state per texture on request.

| State | Meaning | Descriptor points at |
|---|---|---|
| **reserved** | Handle allocated, upload queued, nothing on the GPU (the #881 deferred-upload behaviour that exists today) | for a 2D slot, the fallback checkerboard, written at enqueue (`enqueue_dds_for_view`, `texture_registry/upload.rs`). Cubemaps are never streamable (§3.2), so this state matters only for 2D slots |
| **floor** | Only the floor is resident | the floor image |
| **partial** | The floor plus some, not all, high mips | an image whose levels are exactly the resident range |
| **full** | The whole chain is resident | the full image |
| **whole** | A non-streamable texture, uploaded whole (§3.2) | its image |

Transitions: reserved → floor or whole at the batched flush; floor ⇄ partial
⇄ full by promotion and demotion. When the last holder drops, the entry
leaves the table: its image becomes a retiring image and its slot is
redirected to the fallback (§3.3 row 5). A failed promotion leaves the
texture in its prior state.

### 3.2 Texture classes

| Class | Streamable | `tex.residency` bucket | Why |
|---|---|---|---|
| 2D DDS with a mip chain above the floor (diffuse, normal, gloss, glow, detail, …) | yes | `floor`, `partial` or `full` by state (§3.1); `whole: chain` while it is not streamed (setting `off`, or the next row) | the case M39 exists for |
| 2D DDS with a mip chain above the floor, read from a BSA or loose file while `render.texture_streaming` is `auto` | no, **whole** | `whole: chain` | Q6: those sources stream from Phase 4's exit |
| 2D DDS whose whole chain fits inside the floor | no, **whole** | `whole: chain` | nothing to stream |
| Single-mip DDS | no, **whole** | `whole: single level` | no coarser level exists. The CS wiki, writing about Oblivion menu textures, says some exporters "write a mipmap count of 1 when it should be 0", which "causes the textures to display corrupted pixels if the player's texture quality isn't at the maximum setting" (*Oblivion XML Reference*, local dump `cs-uesp-wiki/(main)/Oblivion XML Reference.wiki`); `parse_dds` already treats a count of 0 as 1. Redux uploads them whole and counts them against the budget |
| Cubemap DDS (six layers, `TextureViewKind::Cube`) | no, **whole** | `whole: cubemap` | environment maps are sampled by direction, not by on-screen texel density |
| RGBA uploads (`register_rgba`, `update_rgba`, `DynamicRgbaUploads`: Scaleform, MenuXml HUD, egui) | no, **whole** | `whole: single level` | engine-generated, single-mip |
| Fallback and neutral-fallback handles | no, **whole** | `whole: single level`; the cube fallback `whole: cubemap` | the targets of every redirect |
| Terrain per-layer height maps (#6195) | no, **whole** | `whole: chain` | engine-generated BC4 with mips, queued as an unstable source, and already capped ([Memory Budget § Terrain height maps](../engine/memory-budget.md#terrain-per-layer-height-maps-6195-6314)) |

`tex.residency` reports **whole** textures by image shape, not by class: a
cube view is `whole: cubemap`, an image of one level `whole: single level`,
any other `whole: chain` (the residency telemetry sample in
`texture_registry/streaming.rs`). The third column is where each class lands.

### 3.3 Inventory at HEAD

The inventory below is the code at HEAD on 2026-11-25 (`25d12ae76`), after
the Phase 2–4 build; it replaces the pre-build inventory of 2026-11-03,
which is in this file's history. It is hand-written and describes code, not
a running session: `tex.residency` (TXS-TEL-001) is the source for
residency states and byte counts, and the
[Memory Budget](../engine/memory-budget.md) ledger remains the home of the
constants. "Streaming" means the texture's first upload streams: the
setting is `on`, or `auto` and the texture came from a BA2 DX10 record. Rows name
files and symbols, not line numbers, which drift; every symbol below was
re-checked to exist at HEAD on 2026-12-04 (`4695315f2`), while the
behaviour each row describes is as of the dates given.

| # | Piece | Today |
|---|---|---|
| 1 | DDS parse | `parse_dds` (`crates/renderer/src/vulkan/dds.rs`) clamps the header mip count to the full chain and rejects edges above `MAX_TEXTURE_DIMENSION` |
| 2 | Upload | `Texture::record_dds_upload` (`crates/renderer/src/vulkan/texture.rs`) takes a first level and creates an image of the levels from it to the end of the chain; `build_dds_copy_regions` (same file) records their copy regions and returns the byte total of that same walk. A residency change builds a new image and copies the shared levels on the GPU |
| 3 | Staging-size check | a short payload is a release error (`check_dds_payload`, #4511), and so are copy regions that address past the staging buffer (`check_regions_fit_staging`, `texture.rs`). The live +8 B overrun was traced by #4512 (closed 2026-09-20, `80813026a`) to pooled staging released at the driver-rounded `allocation.size()`, not to region pricing |
| 4 | Batched flush | `TextureRegistry::enqueue_dds_with_clamp*` reserves the slot with a fallback descriptor and `flush_pending_uploads` drains the queue in sub-batches of at most `MAX_UPLOAD_BATCH_BYTES` (`crates/renderer/src/texture_registry/upload.rs`, `mod.rs`). During a load the queue is also bounded: each successful enqueue calls `bound_upload_queue`, which flushes through `flush_queued_texture_uploads` once queued bytes reach `MAX_UPLOAD_BATCH_BYTES` (`byroredux/src/asset_provider/texture.rs`; [Memory Residency PRD](memory-residency.md), MRS-UPL-001). Residency changes queue apart and `flush_pending_promotions` applies them under the per-frame caps in `texture_registry/budget.rs` |
| 5 | Holders and release | `TextureEntry::ref_count`; the last `drop_texture` / `drop_textures` moves the image to the entry's `pending_destroy` ring, redirects the slot to the fallback, purges the path cache and cancels the handle's queued upload and residency changes (`texture_registry/release.rs`); cell unload calls `drop_textures` (`byroredux/src/cell_loader/unload.rs`) |
| 6 | Slot space | grow-only: a dropped slot's index is never reused (`release.rs` module doc, #372). #2030 closed with the slot telemetry only (`live_slot_count` / `dead_slot_count`); the free-list is tracked as tech debt ([Memory Budget § Texture Registry](../engine/memory-budget.md#texture-registry)) |
| 7 | Texture budget | with streaming, `derive_budget` (`texture_registry/budget.rs`) takes a fraction of the live `VK_EXT_memory_budget` DEVICE_LOCAL budget, or of the smallest DEVICE_LOCAL heap, less a measured non-texture reserve, or takes the `render.texture_budget_mib` override; `refresh_texture_budget` (`vulkan/context/telemetry.rs`) re-derives it. With the setting at `off` no budget is derived; at `auto` or `on` one is derived on every game (`prepare_texture_streaming`, same file), including a BSA game under `auto` where no texture streams. The allocator also warns once at 80% of the smallest DEVICE_LOCAL heap (`allocator::approaching_oom_line`); static BLAS has `MAX_BLAS_BUDGET_BYTES` (`acceleration/constants.rs`) |
| 8 | Eviction | with streaming, `apply_wanted` (`texture_registry/streaming.rs`) queues demotions after the hysteresis window and, through `spend_budget`, budget evictions and declines. At HEAD on 2026-11-26 (`612bb68a8`, #7417; the rest of this table is not re-measured) its order and its choice of victims follow TXS-BUD-003 and TXS-BUD-004. Static BLAS has `AccelerationManager::evict_unused_blas` (`acceleration/blas_static.rs`) |
| 9 | Sampling clamp | the material samplers are shared per clamp mode with `min_lod(0.0)` / `max_lod(16.0)` (`material_sampler_info`, `texture_registry/mod.rs`), so there is no per-texture sampler clamp; each image view spans only its image's levels. Explicit full-chain levels pass through `residentLod` (`shaders/include/bindings.glsl`) with a per-slot first-level table (TXS-RES-009) |
| 10 | BA2 DX10 chunks | `Ba2Archive::extract` assembles every chunk; `extract_dx10_mips` (`crates/bsa/src/ba2.rs`) reads only the chunks that reach a first level, and `dx10_layout` exposes each chunk's range |
| 11 | BSA and loose | `Archive::extract` (`byroredux/src/asset_provider/archive.rs`) returns the whole file. `extract_texture_floor_or_warn` reads only the last chunk of a multi-chunk 2D BA2 record and everything else whole; `extract_texture_from_or_warn` reads a BA2 DX10 record from a level down and everything else whole |
| 12 | CPU prefetch | `PrefetchStore` stages DDS bytes on the stream pool under `STAGED_BYTE_CAP` (`byroredux/src/asset_provider/texture_prefetch.rs`); with streaming it stages floor reads |
| 13 | Per-texture derived data | `average_rgb` reads the smallest mip, and `average_rgb_levels` does so for a payload that starts at a later level (`dds.rs`); `has_alpha` comes from the format (`format_has_alpha`) |
| 14 | Telemetry | `tex.loaded` / `tex.missing` count entities and paths, and `tex.residency` prints states, the **whole** shape buckets (§3.2), bytes, the budget and one texture's state (`byroredux/src/commands/assets.rs`); the `bench:` line's `textures=` (`byroredux/src/app_events/harness.rs`) is `TextureRegistry::len()`, dead slots included, sampled into `DebugStats::texture_count` (`byroredux/src/app_events/telemetry.rs`); `ownership_sample.rs` samples `texture_live_slots` and `texture_resident_bytes` |
| 15 | Image replacement under a held handle | `TextureRegistry::update_rgba` (`texture_registry/mod.rs`) replaces an RGBA handle's image when extent or format changes; with streaming, promotions and demotions replace a DDS image. Both retire the old image through `pending_destroy` |

---

## 4. Goals and non-goals

### 4.1 Goals

- **TXS-G-001 — Floor first.** A cell's streamable textures are sampleable at
  their floor no later than the same cell's full chains are today, measured
  by the floor-ready metric (§8).
- **TXS-G-002 — Bounded texture memory.** Resident texture bytes stay within
  TXS-BUD-002's limit in every in-scope game's acceptance scenes.
- **TXS-G-003 — No loss at settle.** With the budget not exceeded, a pinned
  camera bench scene settles with zero mip deficits.
- **TXS-G-004 — No new slots.** Streaming adds no bindless slot: a scene's
  `TextureRegistry::len()` is the same with streaming on and off.
- **TXS-G-005 — Clean uploads.** The BC2 staging-copy overrun Known Issue is
  shown closed by a validation-clean long run after #4512's fix, and the
  region-versus-staging check is a release-mode error.

### 4.2 Non-goals

- **TXS-NG-001.** Bindless slot reuse. The grow-only slot space and the
  generational free-list that would fix it are tracked as tech debt in
  [Memory Budget § Texture Registry](../engine/memory-budget.md#texture-registry)
  (#2030 closed with telemetry only, §3.3 row 6). Streaming must not make it
  worse (TXS-RES-002); it does not fix it.
- **TXS-NG-002.** Rebaking BSA/BA2 into a mip-ordered native bundle. That is
  M82, which ROADMAP lists as depending on M39
  ([Tier 10](../../ROADMAP.md#tier-10--ecosystem-unlock-post-tier-4-horizon));
  M39 reads the archives as shipped.
- **TXS-NG-003.** Geometry and BLAS streaming. Mesh residency is M53's
  cluster format ([Tier 11](../../ROADMAP.md#tier-11--performance-ceiling-post-tier-4-horizon));
  static BLAS already has its own budget and LRU.
- **TXS-NG-004.** Page-granular virtual texturing (sub-mip tiles, feedback
  pages). The granularity is one whole mip level; a sparse-residency
  *mechanism* for whole levels is decision Q1, not a tile scheme.
- **TXS-NG-005.** Texture recompression, mip regeneration or upscaling.
  Those belong to `tools/texture-upscale` (ROADMAP Known Issue "Offline
  texture-set upscale finalization").
- **TXS-NG-006.** Reading the original games' INI texture-quality settings.
  Redux does not honour `iTexMipMapSkip` (Oblivion's and Fallout: New Vegas's
  texture-quality setting, §1), `iTexMipMapMinimum` or any other title's INI
  texture-quality key; the budget setting replaces them (TXS-BUD-005, §6
  row 1).

---

## 5. Requirements by area

**State at HEAD on 2026-12-08 (`dcef344e6`).** *Met*: a named test or
the named code shows it. *Built*: the code exists and a live gate in §7.2
judges it; that gate's runs and results are in the design's
[§12](../engine/texture-streaming.md#12-measured-results-2026-11-04), not
here. *Not met* and *not judged* say why. The table is hand-written; the
next review re-checks it.

| ID | State | Proof or gate |
|---|---|---|
| TXS-UP-001 | not met | clean with streaming off (Phase 0, #6627); the streaming-on half is A5, which the design does not record as run |
| TXS-UP-002 | met | `staging_overrun_is_a_release_error` (`vulkan/texture.rs`) |
| TXS-UP-003 | met | `copy_regions_for_mip_range_match_staging` (`vulkan/texture.rs`) |
| TXS-UP-004 | met | promotions use the cell-load staging pool and sub-batch path ([Memory Budget](../engine/memory-budget.md#texture-registry) ledger, "Promotion upload cap") |
| TXS-SRC-001 | met | `dx10_extract_mip_range_reads_only_tail_chunks` (`ba2.rs`) |
| TXS-SRC-002 | built | `extract_texture_floor_or_warn` (`asset_provider/archive.rs`); A6 on the BSA games |
| TXS-SRC-003 | met | `crates/renderer/Cargo.toml` has no `byroredux-bsa` dependency |
| TXS-SRC-004 | met | `dx10_whole_file_fallbacks_are_counted_apart_from_bsa_and_loose_reads` (`texture_registry_tests.rs`); `tex.residency`'s `BA2 DX10:` line (`commands/assets.rs`); #7728 |
| TXS-SRC-005 | met | `texture_prefetch.rs` stages floor reads when streaming is on |
| TXS-RES-001 | built | A6 |
| TXS-RES-002 | met | `promotion_keeps_handle_and_slot_count` |
| TXS-RES-003 | met | `slot_view_covers_only_resident_range` (`texture_registry/residency.rs`) |
| TXS-RES-004 | built | retirement through `pending_destroy` (`texture_registry/release.rs`); `texture_pending_destroy_count` is on the `rt-integrity` line; A9 |
| TXS-RES-005 | met | `tex.residency` prints the three **whole** shape buckets (`commands/assets.rs`), tallied in `texture_registry/streaming.rs` |
| TXS-RES-006 | met | `average_rgb_from_floor_matches_full_chain` (`vulkan/dds.rs`) |
| TXS-RES-007 | met | `last_drop_cancels_queued_promotion` |
| TXS-RES-008 | met | `render.texture_streaming` (`core::settings::builtin`): `off` is the control; default `auto`, which streams BA2 DX10 sources (Q6) |
| TXS-RES-009 | met | `explicit_bindless_lods_are_view_relative_under_streaming` (`vulkan/scene_buffer/shader_contract_tests.rs`); the on-screen check A11 passed on 2026-12-07 |
| TXS-WANT-001 | built | `byroredux/src/texture_streamer.rs`; A7 |
| TXS-WANT-002 | built | `WantedCase::TlasOnly` (`texture_streamer.rs`, `texture_registry/residency.rs`); A11 |
| TXS-WANT-003 | built | A7 |
| TXS-WANT-004 | met | `promotion_queue_orders_drawn_first` |
| TXS-WANT-005 | built | A7 (zero churn at settle) |
| TXS-BUD-001 | built | `refresh_texture_budget` (`vulkan/context/telemetry.rs`); A8 |
| TXS-BUD-002 | built | the floors-over-budget warning is tested (`a_budget_below_the_wanted_set_demotes_to_the_floors_and_no_further`, `texture_registry_tests.rs`); the 1.03 limit is A8 and A10 |
| TXS-BUD-003 | met | `EvictionCursor` (`texture_registry/streaming.rs`), #7417 |
| TXS-BUD-004 | met | `FundingPool` (`texture_registry/streaming.rs`), #7417 |
| TXS-BUD-005 | met | `render.texture_budget_mib` (`core::settings::builtin`); the shipped presets set neither texture setting |
| TXS-BUD-006 | met | `MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME` (`texture_registry/budget.rs`) with its ledger test |
| TXS-BUD-007 | built | a failed promotion allocation backs off (`StreamSource::retry_after_frame`) and is counted in `declines` (`texture_registry/mod.rs`); no test makes an allocation fail |
| TXS-BUD-008 | met | `promotion_read_in_flight_counts_against_budget`, #7417 |
| TXS-TEL-001 | met | `tex.residency` (`commands/assets.rs`) |
| TXS-TEL-002 | met | the `tex-stream:` line (`texture_streamer.rs`) |
| TXS-TEL-003 | built | `texture_resident_bytes` sampled (`ownership_sample.rs`) under the `Occupancy` policy; the growth check is A9 |
| TXS-TEL-004 | met | [Memory Budget § Texture Registry](../engine/memory-budget.md#texture-registry) describes the pool, its budget and its eviction; the "no explicit texture-count eviction policy" paragraph is gone |
| TXS-TEL-005 | not met | the `bench:` line prints `frame_p50_ms` / `frame_p95_ms` of CPU samples (`app_events/harness.rs`): no frame period, no p99, no streaming CPU time |
| TXS-PERF-001 | not judged | needs TXS-TEL-005; A13 |
| TXS-PERF-002 | not judged | needs TXS-TEL-005; A12 |

### 5.1 Upload path (`TXS-UP`)

- **TXS-UP-001.** A recorded long-run command (game, cell or grid, run
  length) MUST produce zero `vkCmdCopyBufferToImage` "exceeds VkBuffer total
  size" validation messages under `BYRO_VALIDATION=1`, both before streaming
  lands and with it on. The command is
  `BYRO_VALIDATION=1 BYROREDUX_SOAK_FRAMES=12000 docs/smoke-tests/m-exteriors.sh fnv soak`
  (FNV WastelandNV, 12 000 frames, 24 grid crossings). Verified clean
  before streaming in Phase 0 (2026-11-03, #6627): zero `VUID-` or
  `SYNC-HAZARD` messages. The 2026-09-18 Known Issue is closed in the
  [ROADMAP archive](../archive/roadmap-history.md#7-known-issues-full-open-and-closed)
  citing #4512's fix (§3.3 row 3), which traced the +8 B overrun to pooled
  staging release, not to `dds::mip_size`. The "with it on" half is A5.
- **TXS-UP-002.** `record_dds_upload` MUST return an error, in release
  builds, when the copy regions address more bytes than the staging buffer
  holds. Met at HEAD on 2026-11-25 (§3.3 row 3; the
  `staging_overrun_is_a_release_error` test).
- **TXS-UP-003.** The upload path MUST accept a mip range
  `[first, mip_count)` of a parsed DDS and record copy regions for exactly
  those levels, with the staging size taken from the same walk that builds
  the regions. Met at HEAD on 2026-11-25 (§3.3 row 2; the
  `copy_regions_for_mip_range_match_staging` test).
- **TXS-UP-004.** A promotion's upload MUST go through the same staging pool
  and the same `MAX_UPLOAD_BATCH_BYTES` sub-batch bound as a cell-load
  flush; it MUST NOT add a second staging retention budget.

### 5.2 Source reads (`TXS-SRC`)

- **TXS-SRC-001.** The BA2 DX10 reader MUST expose an extraction of the
  chunks covering a requested mip range, returning their bytes and the
  covered `start_mip`/`end_mip`, without decompressing any other chunk of
  the record. At HEAD on 2026-11-25 `extract_dx10_mips` returns the bytes
  and the covered first level, and the payload runs to the end of the chain
  (§3.3 row 10; the `dx10_extract_mip_range_reads_only_tail_chunks` test).
  Archive2, the FO4 Creation Kit archiver, splits a DDS into at most
  `-maxChunkCount` chunks (default 4) and gives a mip its own chunk when it
  is at least `-singleMipChunkX` × `-singleMipChunkY` (default 512 × 512)
  (Fallout 4 CK wiki, *Archive2*, local dump
  `falloutck-uesp-wiki/(main)/Archive2.wiki`). The Phase 0 census (A4,
  [design §2.1](../engine/texture-streaming.md#21-ba2-dx10-chunk-layout-txs-src-001-a4))
  confirms it on every multi-chunk vanilla record, one level per head chunk
  and the rest of the chain in the last chunk, and records how large the
  last chunk's top level is.
- **TXS-SRC-002.** For a BSA texture the provider MUST serve the floor's
  bytes from one extraction of the file. A BSA file is stored either raw or
  as one zlib (v103/v104) or LZ4 (v105) block, with a per-file inversion of
  the archive default (UESP, *Oblivion Mod:BSA File Format* and *Skyrim
  Mod:Archive File Format*, local dumps under `uesp-wiki/`). A raw file or a
  loose file MAY be read from the floor's byte offset alone. Decision Q2,
  part (b), fixes what a later promotion of a BSA texture reads.
- **TXS-SRC-003.** Per-game and per-archive differences MUST stay in
  `crates/bsa` and `Archive` (`byroredux/src/asset_provider/archive.rs`).
  The renderer's upload API receives DDS metadata, a mip range, bytes, and
  whether the bytes came from a BA2 DX10 record (Q6;
  `TextureRegistry::mark_queued_dx10_record`, `texture_registry/upload.rs`);
  it MUST NOT branch on game or archive version, and
  `crates/renderer/Cargo.toml` MUST NOT gain a `byroredux-bsa`
  dependency. At HEAD on 2026-12-08 it has none.
- **TXS-SRC-004.** A DX10 record whose chunk layout does not allow a floor
  read (a single chunk, or a last chunk finer than the floor rule) MUST
  fall back to a whole-file read and be counted under its own
  `tex.residency` line, not refused. At HEAD on 2026-12-05 `tex.residency`
  prints the fallback count beside the count of DX10 records resolved, apart
  from BSA and loose whole-file reads (#7728). A record resolved is a first
  upload that the texture resolve path (`asset_provider/texture.rs`) queues
  from a DX10 record while streaming is on, whatever its class, counted when
  it installs. The sun sprite and loading-screen art, uploaded synchronously
  and whole, are not counted.
- **TXS-SRC-005.** `PrefetchStore` SHOULD stage floor reads for streamable
  textures instead of whole files once TXS-SRC-001 lands, under the same
  `STAGED_BYTE_CAP` ([Archives § Texture prefetch](../engine/archives.md#texture-prefetch)).

### 5.3 Residency (`TXS-RES`)

- **TXS-RES-001.** On first use a streamable texture MUST reach the
  **floor** state in the batched flush that installs textures today
  (`flush_pending_uploads`); a cell-load path MUST NOT wait for its high
  mips.
- **TXS-RES-002.** Promotion and demotion MUST keep the texture's
  `TextureHandle`: `TextureRegistry::len()` MUST NOT change across either.
  A Vulkan-free registry test (`promotion_keeps_handle_and_slot_count`,
  `crates/renderer/src/texture_registry_tests.rs`) checks it.
- **TXS-RES-003.** The image view written into a texture's bindless slot
  MUST address no level outside that texture's resident range, so no
  sampling path, raster or RT hit, can read a non-resident level. A
  Vulkan-free registry test (`slot_view_covers_only_resident_range`)
  checks the view's level range against the resident range after a
  promotion and after a demotion; it exists at HEAD on 2026-11-25. The
  mechanism is decision Q1.
- **TXS-RES-004.** A replaced image MUST retire through the entry's
  `pending_destroy` ring with the existing `MAX_FRAMES_IN_FLIGHT` aging
  ([Memory Budget § Deferred-Destroy Queue](../engine/memory-budget.md#deferred-destroy-queue));
  a promotion or demotion path MUST NOT call `device_wait_idle`.
  `texture_pending_destroy_count` on the `rt-integrity` line MUST return to
  zero after settle.
- **TXS-RES-005.** The classes in §3.2 marked **whole** MUST be uploaded
  whole, and `tex.residency` MUST print the count and bytes of each shape
  bucket (`whole: cubemap`, `whole: single level`, `whole: chain`); §3.2
  gives the bucket of each class.
- **TXS-RES-006.** `avg_rgb` and `has_alpha` MUST be available from the
  floor upload and MUST NOT change on promotion. A `dds.rs` unit test
  (`average_rgb_from_floor_matches_full_chain`) checks that the average
  over a floor's bytes equals it over the whole file; at HEAD on 2026-11-25
  `average_rgb_levels` takes the first level present (§3.3 row 13).
- **TXS-RES-007.** When the last holder drops, every resident level MUST be
  released in that drop, whatever the residency state, and a promotion still
  queued or in flight for that handle MUST be cancelled, as #4879 does for a
  queued first upload (`release_ref`). A Vulkan-free registry test
  (`last_drop_cancels_queued_promotion`, `texture_registry_tests.rs`)
  checks it.
- **TXS-RES-008.** Disabling streaming with one switch (a setting, decision
  Q5) MUST restore the full-chain upload used before M39, so every A/B in
  §7.2 has a same-binary control.
- **TXS-RES-009.** On a streamed texture, a sample with an explicit level
  counted from the full chain MUST read that chain level when it is
  resident, and otherwise the finest resident level. At HEAD on 2026-11-25
  the shaders pass such levels through `residentLod` (`f754eee28`;
  [design §3.2](../engine/texture-streaming.md#32-states-and-transitions)).
  The `explicit_bindless_lods_are_view_relative_under_streaming` test holds
  every `textureLod` and `texelFetch` on the 2D bindless array, in every
  shader source, to level 0, `residentLod` or a reviewed exception. A11 is
  the on-screen check.

### 5.4 Wanted mip (`TXS-WANT`)

- **TXS-WANT-001.** The streamer MUST compute a wanted mip for each
  streamable texture with a holder, at a cadence the design states, from the
  instances that reference it. The signal is decision Q2.
  `tex.residency <path>` MUST print the wanted mip and the resident range.
- **TXS-WANT-002.** A texture referenced by an instance in the TLAS but not
  in the raster draw list (seen only by reflections, GI or shadows) MUST be
  wanted at the level a secondary-ray rule gives, which the design names,
  and `tex.residency <path>` MUST print which case set its wanted mip
  (drawn, TLAS only, or neither). A11 measures the visual result.
- **TXS-WANT-003.** A texture whose instances are neither drawn nor in the
  TLAS MUST be wanted at the floor.
- **TXS-WANT-004.** The promotion queue MUST place every texture referenced
  by an instance in the raster draw list ahead of every texture referenced
  only by TLAS instances or by neither. A queue unit test
  (`promotion_queue_orders_drawn_first`, `texture_registry_tests.rs`)
  checks it. This follows the first
  load-priority criterion Unreal documents, "Load visible mips first" (Epic
  Games, *Texture Streaming Overview*).
- **TXS-WANT-005.** A texture MUST NOT be demoted within a hysteresis window
  of its last promotion, with one exception: over budget, TXS-BUD-003 MAY
  demote such a texture when no texture outside its window is above its
  floor. The window is design-owned and printed by `tex.residency`. The
  churn counter (TXS-TEL-002) MUST read zero on a pinned-camera bench whose
  budget is not exceeded.

### 5.5 Budget and eviction (`TXS-BUD`)

- **TXS-BUD-001.** The texture pool budget MUST be one number of bytes.
  While streaming is on it MUST be logged with its derivation (decision Q4)
  at the first derivation and on each change of source, and `tex.residency`
  MUST print it.
- **TXS-BUD-002.** The streamer MUST plan against the budget with each
  streamed texture counted at its payload bytes and each **whole** texture
  at its allocation size. The resident texture bytes `tex.residency` prints
  (allocation sizes, retiring images excluded) MUST stay at or under 1.03
  times the budget. Floors and **whole** textures are never evicted; when
  they alone exceed the budget, every streamed texture MUST be brought to
  its floor, and a single warning line MUST name both totals.
- **TXS-BUD-003.** Over budget, the streamer MUST demote textures outside
  TXS-WANT-005's window before textures inside it, and within each group
  the oldest last-wanted frame first. Textures with the same last-wanted
  frame MUST first give up levels finer than they are wanted, then wanted
  levels; in each of those two stages each of them gives up one level before
  any gives up a second. The plan MUST drop one level at a time until it
  fits the budget, never below a floor; the levels planned for one texture
  MAY be applied as one image replacement. Unreal's overview describes its
  budget pass as "dropping one mip at a time, until the planned solution
  gets under budget", with the rule "Drop mips that are not visible,
  dropping the last recently seen first" (Epic Games, *Texture Streaming
  Overview*). Met at HEAD on 2026-11-26 (#7417): `EvictionCursor`
  (`texture_registry/streaming.rs`) takes one level at a time in this order. A
  texture with a change queued or a read in flight is not moved until the
  change lands, so the order holds among the others (design §7.2).
- **TXS-BUD-004.** A promotion that would exceed the budget MUST first
  evict, in TXS-BUD-003's order, only from textures whose last-wanted frame
  is strictly older than the promoted texture's and that are outside
  TXS-WANT-005's window. It MUST be declined when that cannot make room: a
  declined promotion evicts nothing, leaves the texture in its state and is
  counted. Met at HEAD on 2026-11-26 (#7417): a promotion takes only from
  `FundingPool` (`texture_registry/streaming.rs`), the textures outside the
  window that were last wanted strictly before it.
- **TXS-BUD-005.** The budget MUST be overridable through one registered
  setting in `SettingsRegistry` (`crates/core/src/settings/`), so the
  minimum card can be emulated on the dev card and presets in
  `assets/graphics_presets.toml` can move it
  ([Launcher § 4.3](../engine/launcher.md#43-presets-and-hardware-pre-flight)).
  At HEAD on 2026-11-25 `core::settings::builtin` registers it as
  `render.texture_budget_mib`, beside the `render.texture_streaming` switch,
  and the shipped presets set neither.
- **TXS-BUD-006.** Promotion upload bytes per frame MUST be capped by a
  design-owned constant, and the cap MUST appear in the
  [Memory Budget](../engine/memory-budget.md) ledger with a ledger test of
  the existing `memory_budget_ledger_tests` shape.
- **TXS-BUD-007.** A declined allocation for a promotion MUST leave the
  texture at its prior state and MUST NOT fall back to the missing-texture
  checker. At HEAD on 2026-12-04 a failed first enqueue returns the fallback handle
  (`resolve_texture_view_with_clamp`, `byroredux/src/asset_provider/texture.rs`)
  and a failed flush leaves the slot on the fallback (#1922); those
  first-upload paths are unchanged.

- **TXS-BUD-008.** A promotion MUST count against the budget at its target
  level from the hand-off of its read to the host until the change lands,
  the read fails or the texture is released, so that a landing read adds no
  bytes the budget pass has not counted. Met at HEAD on 2026-11-26 (#7417):
  the registry holds each handed-off read in `reads_in_flight`
  (`texture_registry/streaming.rs`), and the host sets the budget before the
  first wanted pass (`prepare_texture_streaming`, `byroredux/src/app_frame.rs`).
  A Vulkan-free registry test
  (`promotion_read_in_flight_counts_against_budget`) checks it, including the
  release of the count when the read fails and when the texture is released.

### 5.6 Telemetry (`TXS-TEL`)

- **TXS-TEL-001.** The console command `tex.residency`
  (`byroredux/src/commands/assets.rs`) MUST print the
  count and bytes per residency state (§3.1) and per **whole** shape bucket
  (§3.2), the
  current and session-peak resident bytes, the retiring-image bytes, the
  budget, the floor bytes, the deficit count and the decline count; with a
  path argument it MUST print that texture's state, resident range, wanted
  mip, the case that set it (TXS-WANT-002) and last-wanted frame.
- **TXS-TEL-002.** A per-session bench line (`tex-stream:`,
  `byroredux/src/texture_streamer.rs`) MUST carry
  resident bytes (current and peak), promotions, demotions, evictions,
  declines, churn and the floor-ready time of the last cell load.
- **TXS-TEL-003.** `ownership_sample.rs` MUST sample resident texture bytes,
  live and retiring, beside `texture_live_slots`, and `m-exteriors.sh soak`
  MUST fail when the figure rises on every cycle and by more than 1% of its
  first sample. It is not held to an exact return, because with streaming
  the bytes follow the camera
  ([design §9](../engine/texture-streaming.md#9-telemetry-txs-tel)). At HEAD
  on 2026-11-25 this is the `Occupancy` policy
  (`crates/core/src/ecs/resources/ownership.rs`).
- **TXS-TEL-004.** The [Memory Budget](../engine/memory-budget.md) Texture
  Registry section MUST describe the pool, its budget and its eviction, and
  its "no explicit texture-count eviction policy" paragraph MUST be
  rewritten in the same change that lands TXS-BUD-003.
- **TXS-TEL-005.** A `--bench-frames` run MUST report, with streaming on or
  off, its steady-frame count, the p50 and p99 frame period over those
  frames, and the mean and p99 streaming CPU time over them (zero with
  streaming off). Not met at HEAD on 2026-12-05: the `bench:` line carries
  `frame_p50_ms`, `frame_p95_ms` and `frame_max_ms` of per-frame CPU
  samples (`byroredux/src/app_events/harness.rs`), not the frame period,
  and no p99 or streaming CPU time.

### 5.7 Performance (`TXS-PERF`)

Both requirements are judged on the reference machine, an RTX 4070 Ti with a
Ryzen 9 7950X, as the median of three runs, and every run of a judged set is
recorded with it. Neither can be judged at HEAD on 2026-12-05
(TXS-TEL-005). The measurements the owner chose the limits from used
temporary timers that are not checked in.

- **TXS-PERF-001.** On FO4's moving route with streaming on, at the derived
  budget and with the budget pinned at 340 MiB and at 260 MiB, streaming CPU
  time MUST average no more than 2.0 ms per steady frame and MUST be no more
  than 4.0 ms at the 99th percentile.
- **TXS-PERF-002.** On the FO4 and FNV moving routes, the p50 and the p99
  frame period with streaming on at the derived budget MUST each be no more
  than 1.05 times the same figure with streaming off, from the same binary
  on the same machine. This is a coarse check: the route's camera waits at
  cell boundaries, so the two settings can render different numbers of
  frames.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | One skip count of the largest mip levels applies to every texture as it loads (Gamebryo 3.2 reference, `NiRenderer::SetMipmapSkipLevel`; 2.6 headers, static `ms_uiSkipLevels`); Oblivion exposes it as the texture-quality setting `iTexMipMapSkip` (CS wiki, *Oblivion XML Reference*; presets in UESP *Oblivion.ini*), and third-party sources treat Fallout: New Vegas's key of the same name as its texture-quality setting (§1; [design §13](../engine/texture-streaming.md#13-original-texture-quality-keys-txs-ng-006-7418)) | Per-texture residency under one byte budget (TXS-BUD-001) | The `iTexMipMapSkip` "texture quality" tweak as a VRAM lever | A user who lowers texture quality in the original INI sees no effect → the budget setting is the lever (TXS-BUD-005, TXS-NG-006) |
| 2 | A texture's levels are decided once, "when loading a texture to VRAM" (Gamebryo 3.2 reference, `NiRenderer::SetMipmapSkipLevel`) | High mips arrive after first use, and leave again under budget pressure | — | Visible pop-in on a fresh cell or a fast turn → floor first (TXS-RES-001), on-screen first (TXS-WANT-004), hysteresis (TXS-WANT-005), deficit metric (§8) |
| 3 | An Oblivion menu texture exported with a mip count of 1 instead of 0 shows corrupted pixels below maximum texture quality (CS wiki, *Oblivion XML Reference*) | Single-mip files are **whole** and always full resolution | The header hex-edit workaround the CS wiki describes | Large single-mip files bypass streaming → counted against the budget and reported by class (TXS-RES-005, TXS-BUD-002) |
| 4 | FO4 BA2 textures are split into mip chunks by Archive2 (CK wiki) | The last chunk is read first as the floor (TXS-SRC-001) | — | A mod archive built with `-maxChunkCount 1` or unusual chunk settings has no separate tail → whole-file fallback, counted (TXS-SRC-004) |
| 5 | Engine-internal: RT hits sample explicit LODs, some at level 0 (`ray_hit.glsl`) | Off-screen surfaces seen by rays may hold coarser mips than raster would | — | Blurrier reflections or alpha-tested shadow cutouts of off-screen objects → TXS-WANT-002 and the Phase 2 reflection A/B |
| 6 | Engine-internal: with streaming off, a held DDS texture's image is not replaced; only `update_rgba` replaces a held image, for engine-generated RGBA (§3.3 row 15) | DDS images are replaced on promotion and demotion, on the same `pending_destroy` path `update_rgba` uses | — | Use-after-free of a retiring image → deferred destroy ring and validation-clean soak (TXS-RES-004, A9); VRAM held by retiring images → counted and printed apart (TXS-TEL-001) |
| 7 | Engine-internal: shaders count some explicit levels from the full chain (reflection blur, refraction floor, glass blurs) | A streamed image starts at its first resident level | — | The same level number reads a coarser chain level than on the fully resident texture → TXS-RES-009 |
| 8 | Engine-internal: one setting decides streaming for every source | Under the default `auto`, BA2 DX10 textures stream; BSA and loose textures upload whole under the same derived budget (Q6) | — | An FO4 or Starfield load order with loose texture overrides, or any BSA game, holds full chains the budget counts but cannot demote, so the floors-plus-whole warning, not eviction, is what the user sees → TXS-BUD-002, Q6, Phase 4 |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

The renderer side is the same code for every game. Per-game differences are
archive formats, handled in the archive layer (TXS-SRC-003). Waves follow
what the archive allows: BA2 games can read a floor without inflating the
high mips; BSA games cannot when the file is compressed (TXS-SRC-002, whose
UESP citations give each BSA version's codec).

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Wave 2. BSA v103, zlib ([Archives § Compression by version](../engine/archives.md#compression-by-version)); cells load (ROADMAP compatibility matrix) |
| Fallout 3 | yes | Wave 2. BSA v104, zlib |
| Fallout: New Vegas | yes | Wave 2. BSA v104, zlib; the reference title for the soak and HUD gates |
| Skyrim (LE / SE / AE) | SE / AE yes; LE no | Wave 2 for SE (BSA v105, LZ4). LE is parse-only in the compatibility matrix, so there is no rendered scene to accept against |
| Fallout 4 | yes | Wave 1. BA2 DX10 chunks (Archive2); MedTek, Dugout Inn and the Commonwealth grid-cross are existing bench and smoke scenes |
| Fallout 76 | no | Parse-only, no cell loader ([Game Compatibility](../engine/game-compatibility.md#per-game-support-detail)). Its BA2 DX10 reads share FO4's code, so TXS-SRC-001 serves it with no extra work once cells render |
| Starfield | yes | Wave 1. BA2 v2/v3 DX10 chunks. Each chunk is stored at its own offset and is either raw or compressed on its own with the archive's codec: zlib, or the method a v3 header names (0 zlib, 3 LZ4) (xEdit, `TES5Edit/TES5Edit` `Core/wbBSArchive.pas` at `610b60c35063`: the v3 header read and the per-chunk DX10 extraction loop). The reader at HEAD follows the same rule (`ba2.rs` module doc, § Compression model), so a mip-range read does too; the walkable Cydonia interior is the acceptance scene |

### 7.2 Acceptance

Game data stays on the machine; nothing below implies redistribution. Every
live scenario follows the [bench methodology](../../ROADMAP.md#how-to-run-a-bench)
(pinned `--camera-pos` / `--camera-forward`, same-machine control) and uses
the TXS-RES-008 switch as its control. Release builds need
`BYRO_DEBUG_SERVER=1` for `byro-dbg` to attach.

| # | Scenario | Driven by | Data | Passes when |
|---|---|---|---|---|
| A1 | Mip-range regions and pricing | `cargo test -p byroredux-renderer` tests `copy_regions_for_mip_range_match_staging` and `staging_overrun_is_a_release_error` (`vulkan/texture.rs`) | none (hand-built `DdsMetadata`) | regions cover exactly the range; overrun returns `Err` |
| A2 | BA2 chunk-range extract | `cargo test -p byroredux-bsa` test `dx10_extract_mip_range_reads_only_tail_chunks` (`ba2.rs`) | synthetic fixture | only the tail chunks are decompressed; bytes equal the tail of a full extract |
| A3 | Handle stability | Vulkan-free registry test `promotion_keeps_handle_and_slot_count` (`texture_registry_tests.rs`) | none | TXS-RES-002 holds |
| A4 | Chunk-layout census | example `crates/bsa/examples/ba2_mip_chunk_census.rs` | vanilla FO4 and Starfield texture BA2s | every DX10 record classified (floor-readable / whole fallback) |
| A5 | Staging overrun stays closed | the long-run command Phase 0 records (TXS-UP-001), `BYRO_VALIDATION=1`, streaming off and on | the game and cell Phase 0 records | zero "exceeds VkBuffer total size" messages in both runs |
| A6 | Floor first | `--bench-hold` on `--cell` FO4 `MedTekResearch01` and Starfield `citycydoniamainlevel`; Wave 2 adds FNV `GSProspectorSaloonInterior`, Skyrim `WhiterunBanneredMare`, Oblivion `AnvilHeinrichOakenHallsHouse` and FO3 `MegatonMoriartysSaloon`; then `byro-dbg` `tex.residency` | the six games named | floor-ready time ≤ control's full-chain flush time; zero **reserved** after the flush |
| A7 | Settle | A6's FO4 and Starfield scenes, pinned camera, `tex.residency` after settle; Wave 2 adds its FNV and Skyrim scenes | FO4, Starfield, FNV, Skyrim SE | zero deficits; zero churn; the `bench:` line's `textures=` equals control |
| A8 | Budget clamp | A6's scenes with the TXS-BUD-005 setting below the scene's streaming-on resident bytes and above its floors plus **whole** textures (`BYROREDUX_SETTINGS_PATH` isolated); where a scene leaves no such value, a denser cell replaces it and the design records the cell | the six games of A6 | resident within TXS-BUD-002's limit; `tex.missing` unique count equals control |
| A9 | Streaming soak | `docs/smoke-tests/m-exteriors.sh fo4 soak` (existing script) | FO4 Commonwealth | the whole script passes, #6632's `physics_bodies` failure not excepted; resident texture bytes pass TXS-TEL-003's growth check; zero validation errors under `BYRO_VALIDATION=1` |
| A10 | Long session | `docs/smoke-tests/p5-soak.sh fnv` (existing; FNV is the only game that declares the route) with its `tex.residency` probe before shutdown | FNV | passes as today, with the session-peak resident bytes within TXS-BUD-002's limit; the probe compares them with 1.03 times the budget. Runs and results: [design §12.6](../engine/texture-streaming.md#126-reads-in-flight-and-eviction-order-7417-2026-11-25-and--26) |
| A11 | Reflection A/B | `--bench-mode renderer-static` captures at the most reflective FO4 pose found, streaming on and off, at least three runs of each, every judged run at its own `--rt-test-seed-offset`; the design records the cell, camera pose, frame count and seeds before the judged runs | FO4 | the measure below |
| A12 | Moving frame time | the moving route with streaming off and on (derived budget), three runs each, alternating; TXS-TEL-005's figures | FO4, FNV | TXS-PERF-002 holds |
| A13 | Streaming CPU time | FO4's moving route with streaming on at the derived budget and at 340 MiB and 260 MiB (`BYROREDUX_SETTINGS_PATH` isolated), three runs each; TXS-TEL-005's figures | FO4 | TXS-PERF-001 holds |

**A11 measure.** The *reflection mask* is the set of pixels that, between a
streaming-off capture with `DBG_DISABLE_REFLECTION_GLASS_RAYS` set and one
without it, differ by more than the same pixel differs between any two
streaming-off captures without it. These mask captures share one seed offset
and are not judged runs. The flag covers reflection, glass,
fire-refraction and window-portal queries
(`crates/renderer/src/shader_constants_data.rs`). A pose qualifies when the
mask holds at least 1% of the frame's pixels. The difference of a pair of
captures over a pixel set is the mean absolute per-pixel difference on a
0–255 scale. Inside and outside the mask, the *excess* is the mean over all
on/off pairs less the mean over all pairs from the same setting. The *run
variation* is the largest less the smallest in-mask difference among the
same-setting pairs. A11 passes when the excess inside the mask less the
excess outside it is no larger than the run variation. Judged runs that
share a seed are correlated: run that way on 2026-12-07, a control with
streaming off in both arms failed. With a seed per judged run A11 passed the
same day
([design §12.7](../engine/texture-streaming.md#127-a11-under-the-prds-reflection-mask-measure-2026-12-07)).

---

## 8. Metrics

Definitions and granularity only. The current numbers, dated, live in
ROADMAP's [Texture streaming table](../../ROADMAP.md#texture-streaming-m39),
with their repro command in ROADMAP's repro table; the
[design](../engine/texture-streaming.md#12-measured-results-2026-11-04) links
to it and keeps the dated record of the Phase 2–4 runs. Measurements follow
[ROADMAP § How to run a bench](../../ROADMAP.md#how-to-run-a-bench), and the
constants live in [Memory Budget](../engine/memory-budget.md).

| Metric | Definition | Granularity |
|---|---|---|
| Floor-ready time | cell-load start → last texture of that load leaves **reserved** | per scene, streaming on vs the TXS-RES-008 control |
| Settle time | camera stop → no promotion queued or in flight | per scene, pinned pose |
| Deficit rate | textures with a deficit ÷ streamable textures with a holder, at settle | per scene |
| Resident texture bytes | sum of resident levels' allocation sizes, current and session peak | per scene, per soak cycle |
| Budget adherence | peak resident texture bytes ÷ budget; TXS-BUD-002 sets the limit | per scene, per budget setting |
| Churn | demotions within the hysteresis window of a promotion | per bench run |
| Promotion bandwidth | promotion upload bytes per frame, p99 | per bench run |
| Fallback whole-file reads | DX10 records read whole ÷ DX10 records resolved | per game |
| Streaming CPU time | §2; mean and p99 over steady frames | per moving route and budget setting |
| Frame period, streaming on against off | §2; p50 and p99 over steady frames, on ÷ off | per moving route |

---

## 9. Delivery sequence

M39 depends on no open milestone; M40 cell streaming (shipped) provides
the residency events it builds on. M82 depends on M39 and is not absorbed
([Asset Preprocessing PRD](asset-preprocessing.md)). The
[GPU-Driven Rendering PRD](gpu-driven-rendering.md) keeps the raster draw
list readable for TXS-WANT on its GPU paths
([GDR-IND-006](gpu-driven-rendering.md#54-gpu-written-draws-gdr-ind)); M39
does not wait for it. The [Memory Residency PRD](memory-residency.md)'s
Phase 7 waits on Starfield streaming (Phase 2 here).

Each phase's state is its tracking issue's (the **Tracking** line); this
section states the plan and the exits.

**Phase 0 — Survey, census and design (no engine code).** The results are
in the [design](../engine/texture-streaming.md#2-phase-0-measurements). The §10
decisions are taken at approval ([PRD standard § 3](README.md#3-lifecycle));
Phase 0 applies them. Write
`docs/engine/texture-streaming.md` (state machine, wanted-mip rule, budget
arithmetic, eviction order, each §10 answer applied) and register it. Run
the TXS-UP-001 long run at HEAD and record its command. Run the A4 census
over the vanilla FO4 and Starfield texture BA2s (an `examples/` binary, not
linked into the engine) and the existing
`crates/bsa/examples/dds_mip_scan.rs` over each BSA game's texture
archives, to size the floor rule and count single-mip files. Measure the
inflate cost of a whole-file read against a floor-only read on one BSA and
one BA2 game. Close every **Phase 0: verify** item.
Exit: the design and both census tables are checked in, and the BC2 Known
Issue is either struck citing #4512 with the clean command or carries the
failing command.

**Phase 1 — Upload correctness and residency plumbing.** TXS-UP-001…004,
TXS-RES-002…008, TXS-TEL-001. Streaming stays off by default; promotion is
exercised by forcing a floor-then-full sequence on every texture.
Exit: A1, A3 and A5 pass, the unit tests TXS-RES-003, TXS-RES-006 and
TXS-RES-007 name pass, and A9 runs validation-clean with the forced
sequence.

**Phase 2 — Wave 1: BA2 floor first and on-demand promotion.** TXS-SRC-001,
TXS-SRC-003, TXS-SRC-004, TXS-SRC-005, TXS-RES-001, TXS-RES-009,
TXS-WANT-001…005,
TXS-TEL-002. Exit: A2 passes, A6 and A7 pass on FO4 and Starfield, A11
passes on FO4, and the floor-ready and settle rows are published in
ROADMAP. With the exit met, streaming defaults on for BA2 DX10 sources (Q6).

**Phase 3 — Budget and eviction.** TXS-BUD-001…008, TXS-TEL-003, TXS-TEL-004.
Exit: A8 passes at two budget settings on FO4 and Starfield, A9 passes, and
the budget-adherence row is published.

**Phase 4 — Wave 2: BSA games.** TXS-SRC-002 for Oblivion, FO3, FNV and
Skyrim SE, per the Q2 (b) decision, with TXS-TEL-005, TXS-PERF-001 and
TXS-PERF-002. Exit: A6–A8 pass on FNV and Skyrim SE, A6 and A8 pass on
Oblivion and FO3, A10 passes on FNV, A12 and A13 pass and their figures are
published, and streaming is on by default for BSA and loose sources (Q6).

---

## 10. Decisions required

1. **Q1 — Residency mechanism.** Recommended: **reallocate on change** — on
   a promotion or a demotion create an image with the new level count, copy
   the levels both images share from the old image on the GPU, upload any
   new levels, rewrite the slot's descriptor, and retire the old image
   through `pending_destroy` (the path `update_rgba` already uses for held
   RGBA handles, §3.3 row 15). It needs no optional Vulkan feature and
   keeps every image fully bound. Its cost: every promotion and demotion
   holds a second image as a retiring image for `MAX_FRAMES_IN_FLIGHT`
   frames (counted by TXS-TEL-001; the promotion side is throttled by
   TXS-BUD-006's per-frame upload cap), plus one GPU copy of the shared
   levels. Alternative: **sparse residency** — images created with sparse
   residency, levels bound and unbound in place. No copy, no descriptor
   rewrite and no second image, but the engine then needs
   `sparseResidencyImage2D` on every supported card or keeps reallocation
   as a second path; the levels below the sparse block size form one mip
   tail that must be bound as an opaque region; and without
   `residencyNonResidentStrict` reads of unbound regions return undefined
   values (Khronos, *Vulkan Specification*, chapter "Sparse Resources",
   <https://docs.vulkan.org/spec/latest/chapters/sparsemem.html>). Choosing
   it makes the queue-side bind and driver support across the minimum-card
   class **Phase 0: verify** work. Alternative: **full allocation with a
   view clamp** (`VK_EXT_image_view_min_lod`, `VkImageViewMinLodCreateInfoEXT`,
   <https://docs.vulkan.org/refpages/latest/refpages/source/VK_EXT_image_view_min_lod.html>)
   — trivial and copy-free, but it saves no VRAM, so choosing it gives up
   TXS-G-002 and the budget requirements with it.
   **Decided** (2026-11-03): the recommendation — reallocate on change: a
   new image per promotion or demotion, shared levels copied on the GPU,
   the old image retired through `pending_destroy`. No optional Vulkan
   feature is required.
2. **Q2 — Wanted-mip signal and BSA promotion source.** Two independent
   parts; answer each.
   **(a) Signal.** Recommended: a CPU estimate from each referencing
   instance's world bounds, distance and a per-mesh UV texel density
   captured at NIF import (owner: [NIFAL](../engine/nifal.md)), in the
   manner Unreal documents ("world bounds and texel world sizes", "to get a
   good texel per pixel ratio", Epic Games, *Texture Streaming Overview*).
   It needs no shader change and no readback; its cost is that it is an
   estimate, so a surface seen at a grazing angle or through a reflection
   can be wanted finer or coarser than it is sampled, and the import gains
   one derived value per mesh. Alternative: a GPU feedback buffer the
   fragment and hit shaders write their sampled level into, read back a
   frame later. Exact for raster and rays, at the cost of shader work in
   `triangle.frag` and `ray_hit.glsl`, a readback each frame, and a wanted
   mip that always lags the camera by that frame.
   **(b) BSA promotion source.** Recommended: a promotion of a BSA texture
   re-extracts the file through the stream pool. It holds no host RAM
   between promotions; its cost is a second inflate of a compressed BSA
   texture for each promotion, which a bundle from the M82 bake removes
   ([BAKE-READ-006](asset-preprocessing.md#55-read-path-bake-read)).
   Alternative: keep the high-mip bytes in host RAM after the first
   extraction. Promotion needs no second inflate, at the cost of host RAM
   equal to the high mips of every streamed BSA texture with a holder,
   which then needs its own cap beside `STAGED_BYTE_CAP`.
   **Decided** (2026-11-03): the recommendation for both parts — (a) a CPU
   estimate from instance world bounds, distance and a per-mesh UV texel
   density captured at NIF import; (b) a BSA promotion re-extracts the file
   through the stream pool, holding no host RAM between promotions.
3. **Q3 — Floor rule.** Recommended: the floor is the last chunk of a BA2
   DX10 record, and for every other source the levels at or below the edge
   the A4 census finds that chunk tops out at, so the BSA and loose games
   share BA2's typical floor. A BA2 floor is then one chunk read, at the
   cost of a floor whose size is measured rather than chosen and varies with
   each record's chunking. Alternative: one fixed edge for every source,
   independent of the census. Simpler to state and the same for every
   texture, but on BA2 a floor that does not match a chunk boundary forces
   a read of the next chunk too.
   **Decided** (2026-11-03): the recommendation — the floor is the last
   chunk of a BA2 DX10 record, and for every other source the levels at or
   below the edge the A4 census finds that chunk tops out at.
4. **Q4 — Budget derivation.** Recommended: a fraction of the live
   `VK_EXT_memory_budget` DEVICE_LOCAL budget (already held in
   `GpuMemoryBudget`, §3.3 row 7) minus the non-texture rows the ledger
   already bounds, recomputed at the throttled telemetry sample, and on a
   driver without the extension the same fraction of the smallest
   DEVICE_LOCAL heap. The minimum card and the dev card get different
   budgets without a setting. Its cost: the budget moves during a session
   when another process takes or frees VRAM, so eviction can start with no
   change in the scene, and every bench and acceptance run pins the budget
   through the TXS-BUD-005 override to stay reproducible. Alternative: a
   fixed constant per preset, like `MAX_BLAS_BUDGET_BYTES` for BLAS, with
   the launcher's pre-flight heap reading picking the preset
   ([Launcher § 4.3](../engine/launcher.md#43-presets-and-hardware-pre-flight)).
   Predictable and testable, but a larger card is held to its preset's
   figure unless the user moves it.
   **Decided** (2026-11-03): the recommendation — a fraction of the live
   `VK_EXT_memory_budget` DEVICE_LOCAL budget minus the ledger's
   non-texture rows, recomputed at the throttled telemetry sample, falling
   back to the same fraction of the smallest DEVICE_LOCAL heap; benches pin
   it through the TXS-BUD-005 override.
   **Amended** (2026-11-25, owner): the reserve is measured instead of summed
   from ledger rows. It is the device-local bytes the process holds that are
   not texture images, plus the room static BLAS may still take under its own
   budget
   ([design §7.1](../engine/texture-streaming.md#71-budget)). The rest of the
   decision stands.
5. **Q5 — User-facing settings.** Depends on Q4. Recommended: two
   registered settings — the budget override (TXS-BUD-005), whose default
   means "use Q4's derivation", and the streaming on/off switch
   (TXS-RES-008) — with the shipped presets in
   `assets/graphics_presets.toml` leaving both at their defaults. A preset
   then never pins a byte figure on a card it was not measured on, and the
   minimum card can still be emulated by hand; the cost is that the presets
   gain no texture knob, so "Low" saves no texture memory beyond what the
   derivation gives. Alternative: each preset sets the budget to a byte
   figure (the natural pair for Q4's fixed-constant alternative). A
   visible quality ladder, at the cost of replacing the derivation on every
   card whose user picks a preset. Alternative: an `iTexMipMapSkip`-style
   global skip as a third setting for low-end cards. Familiar to Oblivion
   players, but it reintroduces the uniform reduction this PRD replaces
   (§6 row 1).
   **Decided** (2026-11-03): the recommendation — two registered settings,
   the budget override (default: Q4's derivation) and the streaming switch,
   with the shipped presets leaving both at their defaults.
   **Amended** (2026-12-07, owner): the switch is a choice of `off`, `auto`
   and `on`. `auto`, the default, streams BA2 DX10 sources (Q6); `on`
   streams every source, BSA and loose included, ahead of Phase 4's exit;
   a settings file holding the earlier `true` reads as `on`
   ([design §12.9](../engine/texture-streaming.md#129-the-default-auto-2026-12-07)).
   The rest of the decision stands.
6. **Q6 — When streaming defaults on for BA2 DX10 sources.** The
   [Memory Residency PRD](memory-residency.md) hands this question over
   (MRS-NG-001) from the superseded Starfield draft
   ([Starfield Memory](starfield-memory.md), its Q4). Recommended: on by
   default for textures read from BA2 DX10 records once Phase 2's exit
   passes (A6 and A7 on FO4 and Starfield, A11 on FO4), leaving BSA and
   loose textures to Phase 4. The default follows the kind of source, never
   the game, so it stays in the archive layer's terms (TXS-SRC-003). Its
   cost: the one switch of TXS-RES-008 and Q5 gains a default that depends on
   the source, Phase 4's exit becomes "on by default for BSA and loose
   sources", and BA2 games run streaming before the BSA wave has proved the
   budget on every game. It lets the Memory Residency PRD's Starfield phase
   proceed without waiting for Phase 4. Alternative: keep Phase 4 as
   written, one flip for every source. One default for every game, at the
   cost that FO4, Starfield and the Memory Residency PRD's Phase 7 wait for
   the BSA wave.
   **Decided** (2026-12-04): the recommendation — streaming defaults on for
   BA2 DX10 sources once Phase 2's exit passes; BSA and loose sources follow
   at Phase 4's exit.

---

## 11. Document map

| Need | Go to |
|---|---|
| Residency states, wanted-mip rule, budget arithmetic, eviction order, Phase 0 census, run records | [texture-streaming.md](../engine/texture-streaming.md) |
| VRAM targets, texture registry slots, staging pool, BLAS LRU precedent | [memory-budget.md](../engine/memory-budget.md) |
| Prefetch store and its cap | [memory-budget.md § Texture Prefetch Store](../engine/memory-budget.md#texture-prefetch-store-cpu-side), [archives.md § Texture prefetch](../engine/archives.md#texture-prefetch) |
| DX10 chunk record layout, DDS reconstruction | [archives.md](../engine/archives.md#dds-header-reconstruction) |
| Upload flow and bindless registry | [renderer.md § Texture upload](../engine/renderer.md#texture-upload) |
| Resolve and batched flush at cell load | [asset-pipeline.md § 12](../engine/asset-pipeline.md#12-texture-lookup-and-upload) |
| Per-game engine tiers | [game-compatibility.md](../engine/game-compatibility.md) |
| Settings registry, presets and GPU pre-flight | [launcher.md § 4](../engine/launcher.md#4-settings-one-model-two-skins), [§ 4.3](../engine/launcher.md#43-presets-and-hardware-pre-flight) |
| Console commands reached through `byro-dbg` | [debug-cli.md](../engine/debug-cli.md#commandregistry-dispatch-dotted-names) |
| Smoke scripts and how to run them | [docs/smoke-tests/README.md](../smoke-tests/README.md) |
| Per-mesh import data (Q2 (a)) | [nifal.md](../engine/nifal.md) |
| Bundle reads after M82, and the Q2 (b) inflate it removes | [Asset Preprocessing PRD](asset-preprocessing.md) |
| Raster draw list on GPU-driven paths (TXS-WANT) | [GPU-Driven Rendering PRD](gpu-driven-rendering.md) |
| Architecture invariants | [CLAUDE.md](../../CLAUDE.md#architecture-invariants) |
| Host-memory owners, the upload-queue bound, and what waits on Starfield streaming | [Memory Residency PRD](memory-residency.md) |
| Live milestone state, Known Issues and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: BC2 overrun premise (#4512), settings-registry and image-replacement HEAD claims, #2030 status, wanted-mip attribution and verbatim Unreal quotes, testable TXS-RES-003 / TXS-WANT-004, launcher and debug-CLI owners, prose numbers to links | claude: revise |
| 3 | 2026-11-03 | Review round 2 folded in: §3.3 re-verified at `8fb9b21d8` (row 3 line range, row 7 live-budget sample point, reserved-state redirect, closed state vocabulary), Gamebryo skip-level and Oblivion texture-quality citations, §6 row 2 re-sourced, retiring-image bytes (§2, TXS-TEL-001), testable TXS-WANT-002 / TXS-RES-006 / TXS-RES-007, TXS-G-002 aligned with TXS-BUD-002, A6 cell ids, A10 and phase exits matched to declared routes, Phase 0 applies decisions taken at approval, Q2 split into (a)/(b), Q4 fallback and drift consequence, Q5 made consistent with Q4, sibling PRD links | claude: revise |
| 4 | 2026-11-03 | Owner decisions Q1–Q5 recorded, every one the recommendation (Q2 both parts); status line and the NIFAL Related row updated | owner: approved |
| 5 | 2026-11-03 | → ACTIVE: parent #6626 and phase issues #6627–#6631 filed, `**Tracking**:` line added; the Phase 0 verify items are acceptance criteria of #6627 | — |
| 6 | 2026-11-03 | Phase 0 results folded in: TXS-UP-001 verified clean with its recorded command and the BC2 Known Issue closed (#4512); TXS-SRC-001's chunk census cited from the design; Phase 0 exit marked met | — |
| 7 | 2026-11-04 | Phases 2–4 built and measured (ROADMAP § Texture streaming): the budget derivation measures the non-texture reserve instead of summing ledger rows (design §7.1), the per-frame cap is 32 MiB and 64 changes, and a deferred-descriptor replay hazard that streaming exposed is fixed. Open gates, none waived: Starfield A6–A8 not run, A11's on/off delta exceeds the equal-arm noise, A9 on FO4 hard-fails on an unrelated owner, the default is not flipped | — |
| 8 | 2026-11-25 | Review round 3 folded in with the owner's answers of the same day: §3.3 and the claims about HEAD re-measured after the Phase 2–4 build; the Fallout: New Vegas texture-quality keys (§1, TXS-NG-006); budget limit of payload accounting and 1.03 times the budget (TXS-BUD-002, TXS-G-002, §8); eviction order, promotion victims and the window exception (TXS-BUD-003, -004, TXS-WANT-005), not yet met by the code; budget logging (TXS-BUD-001); soak growth rule with A9 still requiring the whole script (TXS-TEL-003, A9); Q4's measured reserve; A8 on all six games, the A10 limit and the A11 measure; TXS-RES-009 added; metric home, document map and links | claude: revise |
| 9 | 2026-11-25 | Revision 8's text approved: the reworded requirements, TXS-RES-009, the Q4 amendment, and the wording for the A11 measure and its 1% mask minimum, the hysteresis window against promotion victims, the order among eviction ties and the budget limit | owner: approved |
| 10 | 2026-11-25 | Owner choices after moving-camera measurements with temporary timers: reads in flight count against the budget (TXS-BUD-008, #7417); a streaming CPU ceiling of 2.0 ms mean and 4.0 ms p99 and a frame-period limit of 1.05 times streaming-off (TXS-PERF-001, -002, A12, A13), both due in Phase 4; the telemetry that makes them measurable (TXS-TEL-005); the moving-route terms; §1's verify item recorded as filed (#7418) | — |
| 11 | 2026-11-25 | Revision 10's text approved: TXS-BUD-008 and its place in Phase 3, TXS-TEL-005, TXS-PERF-001 and -002 with the reference machine and median-of-three rule, A12, A13, and the read-in-flight, moving-route, steady-frame, frame-period and streaming-CPU-time terms | owner: approved |
| 12 | 2026-11-26 | Claims about HEAD updated after #7417 (`612bb68a8`): TXS-BUD-003, -004 and -008 met; §3.3 row 8; A10's probe changed, A10 not passed. No requirement changed | — |
| 13 | 2026-11-28 | #7418: §1 records the shipped values of `iTexMipMapSkip` and `iTexMipMapMinimum`; `iTexMipMapSkip` is Fallout: New Vegas's texture-quality setting on third-party sources; what its number counts, and everything about `iTexMipMapMinimum`, are declared gaps, so §1 has no open **Phase 0: verify** item. TXS-NG-006 names the keys; no requirement changed in meaning | — |
| 14 | 2026-12-04 | Review round 4 folded in: A10's status replaced by a link to design §12.6 (it passed once on 2026-11-29); §3.3 line numbers replaced by files and symbols, every symbol re-checked at `eaf96f599`; stale "new" markers removed; one dated table of each requirement's state at HEAD (§5), recording TXS-TEL-004 and TXS-BUD-006 as met; the Starfield BA2 v2/v3 chunk codec cited to xEdit's `wbBSArchive.pas`; MUST NOT in TXS-RES-001 and -004; Fallout: New Vegas's key in §6 row 1; phase state left to the tracking issues; the status line cut to the current revision; §1's Fallout: New Vegas INI research moved to design §13. No requirement changed in meaning | claude: revise |
| 15 | 2026-12-04 | Revisions 12–14's text approved: the HEAD claims after #7417, §1's `iTexMipMapSkip` / `iTexMipMapMinimum` record and its move to design §13, TXS-NG-006's keys, the §5 state table, the xEdit codec citation, MUST NOT in TXS-RES-001 and -004, and phase state left to the tracking issues | owner: approved |
| 16 | 2026-12-04 | Review round 5 folded in: §3.3 row 14 and A7 name the `bench:` line's `textures=` (`app_events/harness.rs`, sampled in `app_events/telemetry.rs`); §3.3 re-checked at `4695315f2`; Q6 added for the BA2 DX10 default-on question handed over by the Memory Residency PRD (MRS-NG-001) and decided by the owner the same day (BA2 DX10 sources default on at Phase 2's exit, BSA and loose at Phase 4's), with both phase exits amended; §3.3 row 4 records the MRS-UPL-001 upload-queue bound; §9 and §11 link the Memory Residency PRD. No requirement changed in meaning | claude: revise |
| 17 | 2026-12-04 | Revision 16's text approved: §3.3 rows 4 and 14 and A7, the §3.3 re-check at `4695315f2`, Q6 with its decision (BA2 DX10 sources default on at Phase 2's exit, BSA and loose at Phase 4's) and both amended phase exits, the Memory Residency PRD links in §9 and §11 | owner: approved |
| 18 | 2026-12-05 | Review round 6 folded in: TXS-SRC-004 recorded not met (the whole-file floor count mixes single-chunk BA2 records with BSA and loose reads, and nothing counts DX10 records resolved, so §8's fallback metric cannot be read), TXS-UP-001's state, the named proofs of TXS-BUD-002 and TXS-RES-009, TXS-TEL-005's bench-line fields and §5.7 re-dated, the §5 table re-checked at `d852f5651`; the counter split filed as #7728. No requirement changed in meaning | claude: revise |
| 19 | 2026-12-05 | Revision 18's text approved: TXS-SRC-004 recorded not met with #7728 cited, TXS-UP-001's state, the named proofs of TXS-BUD-002 and TXS-RES-009, TXS-TEL-005 and §5.7 re-dated, and the §5 table re-checked at `d852f5651` | owner: approved |
| 20 | 2026-12-05 | TXS-SRC-004 recorded met with #7728: its §5 table row and HEAD note, including what a DX10 record resolved counts | — |
| 21 | 2026-12-05 | Revision 20's text approved: TXS-SRC-004 recorded met with #7728, its §5 table row and HEAD note, including what a DX10 record resolved counts | owner: approved |
| 22 | 2026-12-05 | TXS-SRC-004's HEAD note narrowed: a DX10 record resolved is a first upload queued by the texture resolve path; the synchronous sun-sprite and loading-art uploads are not counted | — |
| 23 | 2026-12-07 | A11 run under its measure for the first time (#6629): it fails, and a null control with streaming off in both arms fails it, so §7.2 records both and links design §12.7. The measure and the pass condition are unchanged | — |
| 24 | 2026-12-07 | A11: every judged run takes its own `--rt-test-seed-offset`, the mask captures share one, and the design records the seeds with the pose. Owner approved the per-run seed on 2026-12-07 after revision 23's null control; the statistic and the pass condition are unchanged | owner: approved |
| 25 | 2026-12-07 | A11 passed on FO4 under revision 24's runs (#6629): §7.2 and TXS-RES-009's row say so. No requirement changed | — |
| 26 | 2026-12-07 | Q6 applied with Phase 2's exit met (#6629): `render.texture_streaming` is now Auto / On / Off, defaulting to Auto, which streams BA2 DX10 sources (design §8, §12.9). The owner asked for that form on 2026-12-07. §1's HEAD note and TXS-RES-008's row updated; no requirement changed | — |
| 27 | 2026-12-08 | Review round 7 folded in: TXS-RES-005 and TXS-TEL-001 reworded to `tex.residency`'s three **whole** shape buckets (the owner's choice on 2026-12-08), with a bucket column in §3.2; §3.2 row for BSA and loose sources under `auto`; Q5 amended for Off / Auto / On; §3.3 intro and rows 7 and 14 under `auto`; the §5 table re-dated at `dcef344e6`; §6 row 8 for Q6's source-dependent default; TXS-SRC-003 names the DX10-record flag; status line cut to the current revision | claude: revise |
| 28 | 2026-12-08 | Revision 27's text approved: TXS-RES-005 and TXS-TEL-001 on the three **whole** shape buckets with §3.2's bucket column, §3.2's row for BSA and loose sources under `auto`, Q5's Off / Auto / On amendment, TXS-SRC-003's DX10-record flag and its MUST NOT on game or archive branches, §3.3 under `auto`, §6 row 8 | owner: approved |
