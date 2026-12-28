# Texture Streaming — Design

**Status**: IMPLEMENTED through Phase 3, Phase 4 in progress (2026-11-04); written in M39 Phase 0 (#6627). This is
the *how* behind the [Texture Streaming PRD](../prd/texture-streaming.md)
(ACTIVE, tracking #6626), which owns the promise and every `TXS-` requirement
cited here. It applies the owner's §10 decisions (2026-11-03): Q1 reallocate
on change, Q2 (a) a CPU wanted-mip estimate, Q2 (b) BSA promotions re-extract
through the stream pool, Q3 the last BA2 chunk as the floor, Q4 a budget
derived from the live device-local budget, Q5 two settings with the presets
at their defaults. The census and cost figures in §2 were measured for this
document; the commands that reproduce them are in §2.4.

---

## 1. Shape

```
                     NIF import ──► per-mesh UV texel density (§5.1)
                                            │
 build_render_data ──► DrawCommand list ────┤ (texture indices, model matrix,
                                            │  in_raster / in_tlas)
                                            ▼
                         wanted-mip pass (main thread, per frame, §5)
                                            │
                       promotion queue ◄────┴────► demotion / eviction (§7)
                                │                          │
       worker pool: source read (§4) ──► staged mip range  │
                                │                          │
         flush_pending_uploads: new image, GPU copy of shared levels,
         upload of new levels, descriptor rewrite, old image → pending_destroy (§3)
```

Everything per-game stays in the archive layer (TXS-SRC-003): the renderer
receives a parsed DDS header, a level range and bytes, never an archive.

---

## 2. Phase 0 measurements

### 2.1 BA2 DX10 chunk layout (TXS-SRC-001, A4)

`crates/bsa/examples/ba2_mip_chunk_census.rs` reads each DX10 record's chunk
table through `Ba2Archive::dx10_layout` (nothing extracted). Vanilla FO4 is
the nine `Fallout4 - Textures*.ba2`, `TexturesPatch` and the six DLC texture
archives; the free high-resolution pack is counted apart. Starfield is the
`Textures*`, `LODTextures*`, `GeneratedTextures`, `Constellation`, `OldMars`
and `ShatteredSpace` texture archives.

| Measure | FO4 | FO4 HD pack | Starfield |
|---|---|---|---|
| DX10 records | 41 077 | 36 821 | 129 491 |
| Cubemaps | 72 | 0 | 25 |
| 2D records | 41 005 | 36 821 | 129 466 |
| One chunk only | 2 500 (6.1 %) | 1 745 (4.7 %) | 63 363 (48.9 %) |
| … single-mip (**whole**) | 176 | 189 | 7 891 |
| … whole chain within 256 px (**whole**) | 1 736 | 1 376 | 51 066 |
| … chain above 256 px: whole-file fallback (TXS-SRC-004) | 588 (78.6 MiB) | 180 (23.0 MiB) | 4 406 (450.9 MiB) |
| Multi-chunk records | 38 505 | 35 076 | 66 103 |
| … whose head chunks each hold one level | all | all | all |
| … last chunk tops out at 256 px | 97.5 % | 90.6 % | 89.4 % |
| … at 512 px | 2.5 % | 9.2 % | 10.6 % |
| … at 1024 px | 13 | 67 | 2 |
| 2D bytes, whole chains (inflated) | 31 323 MiB | 96 489 MiB | 84 200 MiB |
| Floor (last chunk) share of multi-chunk bytes | 8.8 % | 3.2 % | 4.6 % |

Every multi-chunk record stores one level per head chunk and the rest of
the chain in the last one, which matches Archive2's documented rule of a
chunk per level of at least 512 × 512 (Fallout 4 CK wiki, *Archive2*). The
large Starfield single-chunk records are single-mip (`textures\actors`,
`textures\interface`), so they are **whole** by class, not fallbacks.

### 2.2 BSA mip chains against a 256-px floor (Q3, TXS-RES-005)

`crates/bsa/examples/dds_mip_scan.rs --floor-edge 256` over each game's
texture BSAs. "Floor share" is the bytes of the levels at or below 256 px in
the streamable files, from the level sizes the header implies.

| Measure | Oblivion (+SI) | FO3 | FNV | Skyrim SE |
|---|---|---|---|---|
| DDS files | 19 841 | 12 261 | 22 054 | 31 833 |
| Cubemaps (**whole**) | 0 | 4 | 5 | 57 (353 MiB) |
| Single-mip (**whole**) | 5 825 (210 MiB) | 1 166 (85 MiB) | 1 879 (161 MiB) | 204 (334 MiB) |
| Whole chain within 256 px (**whole**) | 8 209 (321 MiB) | 8 286 (302 MiB) | 14 918 (494 MiB) | 22 755 (4 063 MiB) |
| Streamable | 5 807 (1 854 MiB) | 2 805 (1 365 MiB) | 5 252 (2 685 MiB) | 8 817 (11 583 MiB) |
| Floor share of streamable bytes | 15.0 % | 12.6 % | 11.4 % | 5.6 % |

Skyrim SE's chains stop one level early (at 2 × 2), which the tool counts
as truncated in 31 726 files; that changes no floor.

### 2.3 Read cost of a floor against a whole file (Q2 (b))

`crates/bsa/examples/texture_read_cost.rs`, a deterministic sample of files
whose level 0 is above 256 px, timed on the second read (warm page cache,
so the figure is the inflate). Ryzen 9 7950X, one thread.

| Archive | Samples | Whole-file read | Floor-only read |
|---|---|---|---|
| FO4 BA2 (zlib) | 2 000 | 2.270 ms per texture (455 MiB/s) | 0.150 ms (last chunk only), 6.6 % of the whole |
| FNV BSA (zlib) | 735 | 1.288 ms (402 MiB/s) | same as whole: one deflate stream, level 0 first |
| Skyrim SE BSA (LZ4) | 1 256 | 0.661 ms (2 081 MiB/s) | same as whole |

So a BA2 floor costs a fifteenth of a whole read, and each BSA promotion
re-pays one whole inflate (~0.7–1.3 ms on a stream-pool thread), which is
the cost Q2 (b) accepted.

### 2.4 Reproduce

```bash
cargo run --release -p byroredux-bsa --example ba2_mip_chunk_census -- "<FO4 Data>/Fallout4 - Textures1.ba2" …
cargo run --release -p byroredux-bsa --example dds_mip_scan -- --floor-edge 256 "" "<FNV Data>/Fallout - Textures.bsa" "<FNV Data>/Fallout - Textures2.bsa"
cargo run --release -p byroredux-bsa --example texture_read_cost -- ba2 "<FO4 Data>/Fallout4 - Textures"[1-9].ba2
cargo run --release -p byroredux-bsa --example texture_read_cost -- bsa "<Skyrim SE Data>/Skyrim - Textures"[0-8].bsa
```

---

## 3. Residency (Q1, TXS-RES)

### 3.1 Entry state

`TextureEntry` (`crates/renderer/src/texture_registry/mod.rs`) gains, for a
streamable texture:

| Field | Meaning |
|---|---|
| `mip_count` | levels of the full chain, from the parsed header |
| `floor_first` | the first level of the floor (§3.3) |
| `first_resident` | the first resident level; `floor_first` in **floor**, 0 in **full** |
| `wanted` | the wanted mip this frame (§5) and the case that set it (drawn / TLAS only / neither) |
| `last_wanted_frame` | the last frame an instance referencing the texture was in the raster draw list or the TLAS, whatever level it wanted (eviction order, §7.2). A new stream source starts at the frame its floor was installed; PRD §2 defines the value by references only, and the start value never reaches eviction, because a texture nothing has referenced is at its floor. Only `tex.residency` shows it |
| `last_promoted_frame` | for the hysteresis rule (§6.3) |
| `source` | how to re-read the high mips: an opaque locator the host owns (archive + path, §4) |
| `class` | the §3.2 class of the PRD, for `tex.residency` |

A **whole** texture keeps today's fields only. The invariant
`texture.is_some() iff ref_count > 0` stands.

### 3.2 States and transitions

The PRD's §3.1 is the vocabulary. The first flush of a streamable texture
creates an image of `mip_count − floor_first` levels from the floor bytes
(TXS-RES-001), so the entry goes **reserved → floor**. A **whole** texture
goes **reserved → whole** with today's code.

A promotion from `first_resident = a` to `b < a`:

1. A pool worker reads levels `[b, a)` (§4); nothing on the GPU changes yet.
2. At the next `flush_pending_uploads`, in one command buffer of the
   batch: create image `I'` with `mip_count − b` levels; copy levels
   `[a, mip_count)` from the live image `I` into `I'` at their new indices
   (`vkCmdCopyImage`, both in `TRANSFER_SRC` / `TRANSFER_DST`, then back to
   `SHADER_READ_ONLY`); upload `[b, a)` from staging through the copy regions
   of §3.4.
3. After the batch's fence (the flush already waits on it), rewrite the
   slot's descriptor to `I'`'s view, push `I` onto `pending_destroy` with the
   current frame id, and set `first_resident = b` (TXS-RES-002, -004).

A demotion from `a` to `c > a` is the same without an upload: copy
`[c, mip_count)` into a new image and retire the old. Both keep the handle,
so `TextureRegistry::len()` never moves (TXS-G-004).

The image view always spans exactly the image's levels, so level 0 of the
view is `first_resident` of the chain and no sampler LOD, raster or RT,
can address a non-resident level (TXS-RES-003). `ray_hit.glsl`'s explicit
`textureLod(…, 0)` then reads the finest *resident* level, which is the
intended behaviour.

An explicit LOD *above* 0 that is counted from the full chain is not
view-relative: the roughness·8 reflection blur, the refraction mip floor and
the glass blurs (LOD 4 and 6) would read `first_resident` levels coarser than
the same texture fully resident. Each `Texture` records the chain level its
image starts at (`first_level`), and the registry keeps one `uint[max_textures]`
table per frame slot at set 0 binding 2, written in the same call as the slot's
descriptor, so a frame never sees a view with another image's level.
`residentLod(handle, lod)` (`bindings.glsl`) subtracts it and clamps at 0, so a
level the view holds is reached exactly and a finer one reads the finest
resident level. Implicit-derivative and size-relative LODs (`textureQueryLod`,
the cloud layers' `textureSize` term) are already view-relative and need no
table. `explicit_bindless_lods_are_view_relative_under_streaming` holds every
`textureLod` on `textures[]` in `ray_hit.glsl` and `triangle.frag` to LOD 0 or
`residentLod`.

### 3.3 Floor rule (Q3)

From §2.1–2.2 the last BA2 chunk tops out at **256 px** for 89–98 % of
multi-chunk records, so the floor edge is 256 px:

| Source | Floor |
|---|---|
| BA2 DX10, more than one chunk | the last chunk: `floor_first` is its `start_mip`, whatever edge that gives (256 px for most, 512 px for 2–11 %) |
| BA2 DX10, one chunk, chain above 256 px | whole-file read (TXS-SRC-004), floor = the levels at or below 256 px of it; counted on its own `tex.residency` line (TXS-SRC-004, §9) |
| BSA or loose | the levels whose larger edge is at most 256 px |
| Chain entirely at or below 256 px, single-mip, cubemap | **whole** (PRD §3.2) |

`avg_rgb` and `has_alpha` come from the floor upload: `average_rgb` already
reads the smallest level, and the floor always contains it (TXS-RES-006).
Its locator walks from the data offset over every larger level today; it
gains a variant that takes the first level present.

### 3.4 Upload path (TXS-UP)

- `build_dds_copy_regions` takes a first level and builds regions only for
  `[first, mip_count)`, returning the byte total of that same walk; the
  staging buffer is acquired at that total (TXS-UP-003).
- The region total against the buffer becomes an `ensure!` in
  `record_dds_upload`, a release-mode error (TXS-UP-002).
- A promotion's upload is a `PendingDdsUpload` with a level range and a
  target handle, queued like a first upload, so it shares the staging pool
  and the `MAX_UPLOAD_BATCH_BYTES` sub-batches (TXS-UP-004).

### 3.5 Release (TXS-RES-007)

`release_ref` already drops a queued first upload when the last holder goes
(#4879). It also drops a queued promotion for that handle, and a promotion
whose bytes arrive after the release is discarded on arrival. Every image
of the entry, live and retiring, goes through `pending_destroy` as today.

---

## 4. Source reads (Q2 (b), TXS-SRC)

| Source | First use (floor) | Promotion |
|---|---|---|
| BA2 DX10, multi-chunk | inflate the last chunk only | inflate the chunks covering `[b, a)` only |
| BA2 DX10, single chunk | inflate the chunk (the whole file) | inflate it again |
| BSA, compressed | inflate the whole file, keep the floor's bytes | re-extract and inflate the whole file on the worker pool, keep `[b, a)` |
| BSA raw, loose | read the floor's byte range | read `[b, a)`'s byte range |

`Ba2Archive` gains `extract_dx10_mips(path, first_mip) -> (Dx10Layout, Vec<u8>)`,
the bytes of every chunk whose range intersects `[first_mip, num_mips)`
in level order (TXS-SRC-001); `dx10_layout` (added in Phase 0) already
exposes the ranges. The provider (`byroredux/src/asset_provider/`) turns
a source into the renderer's input (parsed header of the full chain, first
level, bytes). Promotion reads and the texture prefetch (`prefetch_textures`)
are jobs on the same [worker pool](worker-pool.md) (`texture_read`,
`texture_prefetch`); a prefetched floor counts against `STAGED_BYTE_CAP` like
any prefetched file (TXS-SRC-005). No high-mip bytes are kept in host RAM
between promotions.

---

## 5. Wanted mip (Q2 (a), TXS-WANT)

### 5.1 Per-mesh texel density

Each mesh records `world_per_uv`: the square root of the sum of its
triangles' object-space areas over the sum of their UV-space areas (UV
channel 0). It is the object-space length one UV unit covers, the
quantity Unreal's overview calls a "texel world size". It is computed
where every scene mesh is registered (`MeshRegistry`'s scene-upload
paths, `mesh::uv_texel_density`), from the same positions and UVs NIF
import produced, so terrain, water, distant LOD and Starfield `.mesh`
geometry carry it without a field per import path; decision Q2 (a)'s
"captured at NIF import" is met at that boundary. The same paths record
the mesh's object-space bounding sphere (`mesh::bounding_sphere`).
Degenerate UVs (zero UV area) give `None`, and such a mesh wants the floor.

### 5.2 Per-instance estimate

For each `DrawCommand` and each texture index it carries:

```
scale     = the largest axis scale of model_matrix
distance  = max(|camera − bound centre| − bound radius, near plane)
px_per_uv = (render_height / (2 · tan(fov_y / 2))) · world_per_uv · scale / distance
wanted    = clamp(floor(log2(texture_width / px_per_uv) + mip_bias), 0, floor_first)
```

`render_height` and `mip_bias` are what the raster pass samples with: the
internal render extent, and the material samplers' bias
(`TextureRegistry::material_mip_bias`; `log2(render / output) − 1` under FSR,
0 under TAA). Until #6629 the pass used the output height and no bias, which
under FSR kept every drawn texture one level coarser than it was sampled while
reporting no deficit.

A texture's wanted mip is the finest over its instances. The bound is the
mesh's object-space bounding sphere transformed by the draw's model
matrix (no `DrawCommand` field needed). A texture's width is its level-0
width (the larger edge for non-square). A drawn terrain tile wants its
layer textures at level 0: their UVs tile by a per-layer scale the
estimate does not model yet, so terrain trades no memory for no blur.
The pass is `texture_streamer::compute_wanted`; `apply_wanted` in the
registry turns its result into requests and demotions.

### 5.3 Cases (TXS-WANT-002, -003)

| Case | Wanted |
|---|---|
| Any instance has `in_raster` | §5.2 over the raster instances |
| Only `in_tlas` instances | §5.2 over them, plus one level (coarser), never past `floor_first` |
| Neither | `floor_first` |

The one-level bias for TLAS-only textures is the secondary-ray rule: a
reflected or bounced ray samples a surface at the footprint of a longer
path than the camera distance, so the camera-distance estimate is the
finest it could need. A11 (the PRD's reflection A/B) is the measurement
that holds or rejects it.

### 5.4 Cadence

The pass runs every frame after `build_render_data`, over the draw list it
already built. It is O(draws × texture slots per draw) with no allocation in
steady state.

---

## 6. Promotion queue

### 6.1 Order (TXS-WANT-004)

The queue is rebuilt each frame from the textures whose `wanted` is finer
than `first_resident`, sorted by:

1. drawn (any `in_raster`) before TLAS-only before neither;
2. larger deficit (`first_resident − wanted`) first;
3. nearer distance first.

### 6.2 Per-frame cap (TXS-BUD-006)

Each frame `flush_pending_promotions` takes queued changes in order until
their staged bytes reach `MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME` (32 MiB) or
their count reaches `MAX_RESIDENCY_CHANGES_PER_FRAME` (64); the remainder
waits for the next frame, and the first change always goes (it cannot be
split). The count cap exists because a demotion stages nothing but still
allocates an image and copies the levels it keeps, so a budget drop would
otherwise land thousands of replacements in one frame. Both are in
[Memory Budget](memory-budget.md) § Texture Registry with ledger tests. The
values are starting points set from the size of a 4096² BC7 chain (~21 MiB)
and a frame's copy-queue stall, not from a p99 sweep of the A9 soak; the
streaming-on frame time on the FO4 soak is the check on them.

### 6.3 Hysteresis (TXS-WANT-005)

A texture is demoted only when its `wanted` has been coarser than
`first_resident` for `DEMOTE_AFTER_FRAMES` consecutive frames **and** at
least that many frames have passed since `last_promoted_frame`. It starts
at 120 frames (2 s at 60 fps); Phase 2 sets the value as the smallest
window that gives zero churn on the A7 pinned-camera benches and the A6
fresh-cell loads, and `tex.residency` prints it.

---

## 7. Budget and eviction (Q4, TXS-BUD)

### 7.1 Budget

```
texture_budget = max(F × capacity − reserve, 128 MiB)
capacity       = GpuMemoryBudget live DEVICE_LOCAL budget (VK_EXT_memory_budget),
                 else the smallest DEVICE_LOCAL heap
reserve        = (device-local bytes this process holds − texture-image bytes)
                 + (static-BLAS budget − static-BLAS bytes in use)
F              = 0.80
```

- `capacity` is what `VulkanContext::live_memory_budget` reports; without the
  extension it is `smallest_device_local_heap_bytes`, and the process's usage
  comes from the allocator's own report instead of the extension.
- The reserve is **measured, not summed from the ledger**: everything the
  process holds on the device that is not a texture image (live or retiring)
  is by definition what the budget must leave, and the one term the ledger
  bounds but the process has not yet taken — the static BLAS growing to its
  own budget — is added as headroom. This replaces the first sketch's
  "sum of the ledger's non-texture rows at the current resolution": it
  follows the resolution, FSR's SDK memory and whatever else is resident
  without a second place that lists them. The ledger stays the home of the
  constants it does state (the cap, the fraction, the minimum).
- `F` = 0.80 is the engine's existing "approaching OOM" line
  (`allocator::approaching_oom_line`), so a texture budget never plans past
  the point the allocator already warns at. It is a policy choice. A8's
  minimum-card emulation (the override at that card's budget) is the check on
  it; the sweep that would pick a larger value was not run.
- The 128 MiB floor stops a transiently large non-texture figure (a cell
  load's staging, a BLAS build's scratch) from collapsing the budget to
  zero. Below it the over-budget warning (TXS-BUD-002) names the shortfall.

`texture_registry::derive_budget` is the pure function; the override
(`render.texture_budget_mib`, §8), when non-zero, replaces the whole
expression unclamped. `VulkanContext::refresh_texture_budget` re-derives it
twice a second while streaming is on, logs the first derivation with its
terms (TXS-BUD-001), and `tex.residency` prints the current one. The host
sets it (`prepare_texture_streaming`) **before** the wanted pass, from the
first streaming frame. Until #7417 it was set afterwards, so the first pass
asked for every promotion with no budget, and the four reads the host took
from it landed unchecked: Skyrim `WhiterunBanneredMare` at 30 MiB peaked at
1.06 times the budget in six runs of six, then evicted back under it.

### 7.2 Eviction (TXS-BUD-002…004, -007)

`apply_wanted` spends the budget in payload bytes (the DDS header's level
sizes for streamed textures, the allocation size for **whole** ones; the
allocation of a streamed image runs ~2 % above its payload, so the
resident figure `tex.residency` prints can sit that far over the budget).
Queued changes count at the level they will leave resident. So does a
promotion the host is still reading, from the moment
`take_promotion_requests` hands it over (TXS-BUD-008): the registry holds
its target in `reads_in_flight` until `queue_promotion_bytes` or
`note_promotion_read_failed` reports it back, or the texture's last release
drops it. Either kind of texture is locked: it is not requested again,
demoted or evicted while the change is on its way. Without this a read
landed unchecked bytes: it arrives frames after the pass that asked for it,
and after that frame's budget step.

A **whole** texture the host is still making counts too
(`expect_whole_bytes`, ended by `settle_expected_whole` when the job reports
back). The derived specular-mask pair of FO3 and FNV materials is registered
this way when its derivation is submitted, at the size its source's header
gives. Without it, a pair landing after a pass had filled the budget took
Moriarty's Saloon to 1.10 × a 15 MiB budget (#7417). A terrain layer's
height map arrives late in the same way and is registered when its job is
submitted (#7798). The job reads its own source, so each pending map counts
as the largest one generation writes (1024² BC4 with mips, 699 064 bytes)
until the job reports, with or without a map.

If the derived budget shrinks while reads are in flight, the pass takes the
room from other textures. When only the reads, queued changes, floors and
**whole** textures are left, the plan stays over until the reads land; a
landing adds nothing the plan did not already count, and the next pass can
demote the landed texture.

Both passes below take **one level at a time** in one order
(`EvictionCursor`, TXS-BUD-003), never below a floor:

- textures outside the hysteresis window (§6.3) before those promoted
  inside it, so TXS-WANT-005 holds under pressure unless nothing else is
  left;
- within each group, the oldest `last_wanted_frame` first;
- textures equal on both give up their levels finer than wanted first, then
  wanted ones, and in each of those two stages each gives up one level
  before any gives up a second;
- the PRD leaves the order among otherwise equal textures open; it is the
  handle order.

The levels planned for one texture are applied as one image replacement.
"Inside the window" is judged from the last promotion that **landed**.

1. **Over budget**, take levels until the plan fits.
2. **Each promotion**, in queue order (§6.1): kept if it fits; otherwise made
   to fit by taking, in the same order, from textures outside the window
   that were last wanted **strictly before** the promoted one; otherwise
   **declined** (TXS-BUD-004): it leaves the queue, evicts nothing, the
   texture keeps its image, and the decline is counted once per episode
   (until the texture's wanted level changes). A second promotion funded in
   the same pass continues where the first stopped. Every promotion
   candidate is wanted in the current frame, so only textures nothing
   references this frame can pay for one: a texture in view never gives up
   levels for another's promotion, even surplus ones, and two wanted
   textures cannot swap levels frame after frame. Surplus in view is freed
   by the hysteresis demotion (§6.3) or by the over-budget pass, and the
   candidates are rebuilt every frame, so a declined promotion can succeed
   later.
3. Floors, **whole** textures, queued changes and reads in flight are never
   evicted; if they alone exceed the budget one warning names the totals
   (TXS-BUD-002). So the order above holds only among the textures that can
   move: one with a change on its way cannot be reordered, and a texture
   inside the window can give up a level while a locked one outside it is
   still above its floor.
4. A promotion whose image allocation fails (TXS-BUD-007) is counted as a
   decline, leaves the entry exactly as it was (the old image retires only
   after the new one is installed), and is not requested again for
   `DEMOTE_AFTER_FRAMES` frames.

Retiring images (PRD §2) are counted apart and do not count against the
budget.

A budget below the wanted set binds permanently: the wanted textures that do
not fit are declined each episode and the scene sits at the budget. A scene
that keeps gaining floors while the budget is tight (an interior's actors
arriving after its architecture) can promote a texture and then evict it
when the next floors land; the recent-promotion ordering above narrows this
but does not remove it (Skyrim `WhiterunBanneredMare` at 30 MiB: 12
promotions and 5 evictions before the ordering was added, 5 promotions and 0
evictions after, three runs, 2026-11-04, under the earlier eviction code;
§12.6 has the current figures).

## 8. Settings (Q5, TXS-BUD-005, TXS-RES-008)

| Key | Type | Default | Meaning |
|---|---|---|---|
| `render.texture_streaming` | `auto` / `on` / `off` | `auto` (Q6) | `off` restores today's full-chain upload (the same-binary control of every A/B); `on` streams every streamable texture; `auto` streams those read from a BA2 DX10 record |
| `render.texture_budget_mib` | integer | 0 | 0 uses §7.1; any other value is the budget in MiB |

Both are registered in `core::settings::builtin` beside the existing
`render.*` keys. `assets/graphics_presets.toml` sets neither (Q5).

`TextureStreamingMode` is the setting's type. Under `auto` the host asks for
floor reads as it does under `on` (only a BA2 DX10 record answers with less
than the whole file), and the registry floors a first upload only if the host
marked it a DX10 record (`TextureRegistry::first_upload_floor`), so it still
sees no archive type (TXS-SRC-003). The streamer, its archive provider and the
wanted-mip pass start with the first floored texture, so a game with none pays
for none of them. A settings file from before the choice, holding `true` or
`false`, loads as `on` or `off`. Phase 4 moves BSA and loose sources into
`auto`.

---

## 9. Telemetry (TXS-TEL)

- `tex.residency` prints one line per state and per class (count, bytes),
  then current and peak resident bytes, retiring bytes, budget, floor bytes,
  deficits, declines, fallback reads, `DEMOTE_AFTER_FRAMES` and the per-frame
  cap. `tex.residency <path>` prints the entry's state, resident range,
  wanted mip with its case, `last_wanted_frame` and `last_promoted_frame`.
- The fallback reads are two lines of session totals, counted when a first
  upload installs. `floor reads: N tail-only, N whole-file (BSA, loose)` holds
  the floor installs outside the fallback. `BA2 DX10: N records resolved, N
  read whole for the floor` holds TXS-SRC-004's count: *resolved* is every
  first upload that the texture resolve path
  (`asset_provider/texture.rs`) queues from a DX10 record while streaming is
  on, cubemaps and textures with no level above the floor included; the second
  number is those whose floor needed the whole file. The sun sprite and
  loading-screen art are uploaded synchronously and whole, read no floor and
  are not counted. The renderer sees no archive type (TXS-SRC-003), so the
  host marks the queued upload (`TextureRegistry::mark_queued_dx10_record`).
- The `tex-stream:` bench line (`texture_streamer::tex_stream_bench_line`),
  printed with streaming off too so one binary yields both arms:
  `streaming` (the mode) `resident_bytes peak_bytes floor_bytes promotions demotions
  evictions declines churn hysteresis_frames cell_loads floor_ready_ms
  reserved deficits settled settle_ms settle_restarts`.
  - **Floor-ready** runs from the cell's record parse done (an interior
    apply job's `begin`, an exterior job's `begin` once the cell is found)
    to its last texture flush, recorded only when nothing is left queued
    (`TextureRegistry::record_cell_load_ready`). Each job owns its clock, so
    overlapping or cancelled loads cannot skew another's. The record parse is
    excluded: it reads no texture and costs the same in both arms.
  - **Churn** is a promotion and a demotion of one texture landing within
    `DEMOTE_AFTER_FRAMES` of each other, either order. §6.3 never demotes
    inside the window after a promotion, so in practice it counts a demotion
    promoted back inside the window.
  - **Settle** runs from the last camera stop (or the last cell load's
    textures landing) to the first frame with no promotion requested,
    queued or being read. A stop tolerates 1 unit of travel and 0.1° of turn
    against the clock's start pose: the pinned MedTekResearch01 bench camera
    wobbles 0.0016 units in Y on alternate frames, which restarted an
    exact-match clock every frame. `settle_restarts` near the frame count
    means the camera never stopped.
  - **Evictions** (demotions the budget ordered) and **declines** (promotions
    it refused, or whose allocation failed) read 0 while the budget is not
    exceeded. `budget_bytes` and `peak_above_floor_bytes` (session peak of
    resident less floors and whole textures, the quantity A8 and A10 hold
    to the budget) close the line.
- `ownership_sample.rs` samples every texture image's bytes (live and
  retiring) as the `texture_resident_bytes` class beside `texture_live_slots`
  (TXS-TEL-003). It is an `Occupancy` class: with streaming the bytes follow
  the camera, so the soak holds it to the growth check (no strictly rising
  series beyond 1 %), not to an exact return.

---

## 10. Threading

| Work | Thread |
|---|---|
| Wanted-mip pass, queue build, eviction choice | main, after `build_render_data` |
| Source reads and inflate | the engine worker pool |
| Image creation, copies, uploads, descriptor writes | main, inside `flush_pending_uploads` at frame begin |
| Retiring image destruction | main, the existing `pending_destroy` drain |

No path calls `device_wait_idle` (TXS-RES-004).

---

## 11. Left open

| Item | State |
|---|---|
| `MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME` / `MAX_RESIDENCY_CHANGES_PER_FRAME` | set at 32 MiB / 64 (§6.2); not swept against frame-time p99 |
| `DEMOTE_AFTER_FRAMES` | 120 (2 s at 60 fps): zero churn on the unpinned-budget benches of every game run so far |
| `F` | 0.80, the engine's OOM line (§7.1); not swept |
| TLAS-only one-level bias | A11 (see the PRD's Phase 2 exit) |

---

## 12. Measured results (2026-11-04)

The current summary and its repro command are in
[ROADMAP § Texture streaming](../../ROADMAP.md#texture-streaming-m39); this
section is the dated record of the runs.

Measured on the 4070 Ti dev box (desktop resident; the driver reported 9–10
GiB of device-local budget), release build, free camera at each cell's
default pose, one run per arm unless stated (the FO4 arms were repeated three
times at `93a0071b6` with the same shape). Control = `render.texture_streaming`
off in the same binary, with an isolated `BYROREDUX_SETTINGS_PATH`. Each row is
`target/release/byroredux --game <g> --cell <cell> --bench-frames 300
--bench-hold`, then `tex.residency` and `tex.missing` through `byro-dbg` and
the `tex-stream:` bench line.

### 12.1 Floor first, settle (A6, A7)

| Scene | Resident MiB, off → on | Floor-ready ms, off → on | Settle ms | Promotions | Deficits / churn / reserved | `textures=` / missing |
|---|---:|---:|---:|---:|---|---|
| FO4 MedTekResearch01 | 766.2 → 135.9 | 3 825 → 1 433 | 1 053 | 90 | 0 / 0 / 0 | 920 = 920 / none |
| FNV GSProspectorSaloonInterior | 76.7 → 38.5 | 595 → 440 | 315 | 64 | 0 / 0 / 0 | 345 = 345 / none |
| Skyrim SE WhiterunBanneredMare | 399.0 → 54.8 | 1 787 → 1 309 | 268 | 50 | 0 / 0 / 0 | 352 = 352 / none |
| Oblivion AnvilHeinrichOakenHallsHouse | 15.9 → 10.5 | 467 → 403 | 57 | 22 | 0 / 0 / 0 | 251 = 251 / none |
| FO3 MegatonMoriartysSaloon | 36.8 → 17.3 | 414 → 341 | 225 | 26 | 0 / 0 / 0 | 195 = 195 / none |
| Starfield citycydoniamainlevel | 1 370.8 → 116.4 | 10 754 → 9 580 | 3 512 | 53 | 0 / 0 / 0 | 898 = 898 / 9 = 9 |

### 12.2 Budget adherence (A8)

`render.texture_budget_mib` pinned below each scene's streaming-on working
set. "Above" is resident less floors and **whole** textures (PRD §8).

| Scene | Budget MiB | Resident MiB | Above floors+whole, MiB | Evictions / declines | `tex.missing` |
|---|---:|---:|---:|---|---|
| FO4 MedTek | 120 / 100 | 121.7 / 101.7 | 46.7 / 26.7 | 0 / 49, 0 / 65 | none (control: none) |
| FNV Prospector | 30 / 24 | 30.4 / 24.4 | 12.1 / 6.1 | 0 / 42, 0 / 54 | none |
| Skyrim SE Bannered Mare | 40 / 30 | 40.5 / 30.5 | 19.8 / 9.9 | 0 / 39, 0 / 45 | none |
| Starfield cydonia main level | 100 / 85 | 101.8 / 86.8 | 31.3 / 16.3 | 0 / 37, 0 / 48 | 9 (control: 9) |

Resident runs about 1.7 % over the budget figure because the budget counts
payload bytes and the allocation rounds up (§7.2). The Skyrim 30 MiB row
first read 12 promotions, 5 evictions and churn 5; see §7.2 for what changed.

### 12.3 Soaks (A9, A10)

- **FO4 Commonwealth 0,0 `grid-soak`** (1 800 frames, five cycles,
  `BYRO_VALIDATION=1`, streaming on at a pinned 400 MiB): zero `VUID-` or
  `SYNC-HAZARD` messages; `texture_resident_bytes` flat across the cycles
  (406 → 417 MiB, against 2 810 MiB with streaming off); the same 151 942
  entities, 14 286 draws and 8 unique missing textures as the control. The
  `m-exteriors.sh fo4 soak` script still hard-fails on `physics_bodies`
  (+17 after five cycles) in both arms, and identically (9 232 → 9 249) on
  the session's starting commit `022d692bd` built separately, so that owner
  is not the texture work's and the A9 criterion ("passes with the new
  owner") is met for the owner and open for the script.
- **FO4 A9 passes** (`59fc63a87`, 2026-12-26): `BYRO_VALIDATION=1
  docs/smoke-tests/m-exteriors.sh fo4 soak`, the whole script, on a release
  build with no settings file (streaming `auto`, derived budget 3 964 MiB).
  Zero `VUID-` or `SYNC-HAZARD` messages; ownership reclaimed over five
  cycles, `physics_bodies` included (#6632 is fixed). `texture_resident_bytes`
  read 589 688 320, 595 282 944, 597 902 336, 596 419 072 and 597 814 784:
  1.4 % above the first sample at the end, but not rising on every cycle, so
  TXS-TEL-003's check passes. 3 513 promotions, 2 373 demotions, 0 evictions,
  0 declines. The 11-04 failure recorded above is superseded.
- **FNV `p5-soak.sh`** (A10), 30 minutes, streaming on at a pinned 96 MiB:
  105 cycles, no crash, stuck transition or control loss; session-peak 16.6
  MiB above floors+whole against the 96 MiB budget; 2 150 promotions, 0
  demotions, 0 evictions, 0 declines, 0 churn. Engine RSS drifts upward over
  the run (2 954 → 4 134 MiB at cycle 77, 3 809 MiB at cycle 105, under the
  script's 1.5× gate); the same soak with streaming off drifts the same way
  (2 661 → 3 836 MiB by cycle 50, against 2 954 → 3 718 on), so the drift is
  not streaming's.

### 12.4 Cost and a defect found

- The wanted-mip pass costs 0.52 ms a frame on FO4 MedTek (7 983 draws) and
  0.14 ms on FNV Prospector, measured with a temporary timer around the pass.
  It was 1.5 ms before the per-slot lookups became a dense table and the
  per-frame maps used FxHash.
- The first A10 runs crashed: `SIGSEGV` in the NVIDIA driver under
  `TextureRegistry::begin_frame`, 3 of 3 within three cycles of the
  exterior→interior quickload, with streaming on and not with it off.
  Validation named it: `vkUpdateDescriptorSets` on an invalid `VkImageView`.
  A queued bindless descriptor write kept the view that was current when it
  was queued, and the deferred-destroy ring (aged by frames begun) could free
  that view before the slot replayed its queue. Replay now resolves each
  `(handle, binding)` against the live entry (`23f4aeee3`); the same soak then
  passes 25–27 cycles in three minutes and is validation-clean.

### 12.5 Not met

- **Starfield `citycydoniamainlevel`** (A6–A8) ran on 2026-11-05 once the box had
  the RAM (323 314 entities, 6 837 meshes; the engine peaks at ~16 GiB RSS and
  the host dipped to 1.6–2.0 GiB available, so run it with nothing else open and
  a memory guard). Same shape as the other games: 898 `textures=` in both arms,
  9 unique missing textures in every arm (control and both budgets), 874
  tail-only against 2 whole-file floor reads, one settle restart. The
  "Above floors+whole" figure at budget 100 is 31.3 MiB and at 85 it is 16.3;
  the 37 and 48 declines are the budget refusing promotions, which `tex.residency`
  also counts as deficits while a budget is pinned.
- **A11 passed on 2026-12-07 (§12.7);** this bullet and the two under it are
  the earlier attempts.
- **A11** (reflection A/B, FO4 MedTek at its default pose, 400-frame stepped
  captures, three per arm): on-versus-off mean absolute difference 0.083–0.099
  of 255 against 0.063–0.073 between equal arms; p99 of the per-pixel channel
  maximum 2 against 1. The difference is not the wanted-mip choice: with every
  texture forced to level 0 under streaming it is 0.087, and biasing the
  wanted level one or two levels finer leaves it at about 0.09. Shifting one
  capture by 4 frames moves the same pose by 1.1–1.8, so the scene is
  timing-sensitive and the arms differ in load time; the residue sits at
  edges of small props and specular glints, half of it on the same pixels as
  the forced-level-0 run. A time-pinned capture is needed before A11 can be
  called met or failed; the pose also is not mirror-like, so it does not test
  the secondary-ray bias this requirement exists for.
  **Repeat, 2026-11-05, time-pinned** (`--bench-mode renderer-static`, so the
  clock is frozen, 400 frames, same MedTek cell, camera at (-1536, 70, -768)
  pitched down 0.2, two captures per arm): equal arms still differ by mean 0.133
  (~200 000 pixels, p99 2), on-versus-off by 0.195–0.207 (p99 3), so freezing
  time did not remove the arm-to-arm noise or the residue above it. The
  Laplacian variance of the frames is the same in both arms (259.1 / 259.3 off,
  258.4 / 258.2 on), so nothing got blurrier. The pose is still not mirror-like:
  `render.debug material_lobe` shows every visible surface dielectric except a
  few papers, so no reflected texture is on screen. A mirror pose has to be found
  in another FO4 cell, with a metal or glass surface facing a texture-rich wall.
- **A11's real subject, fixed by reading, not yet measured (2026-11-14).** A
  reflected ray samples with the explicit LOD `mipBias` (`raytrace.glsl`,
  `sampleRayHitBase`), the roughness-scaled blur level counted from the *full*
  chain. On a texture whose top `k` levels are not resident the view starts at
  chain level `k`, so a rough reflection read chain level `mipBias + k`, `k`
  levels too coarse. The refraction mip floor and the three glass blurs in
  `triangle.frag` had the same defect. All now go through `residentLod` (§3.2).
  Checked on FO4 MedTek with validation on and streaming on at a pinned
  100 MiB (757 tail-only floors, 24 promotions, 66 declines), including two
  live upscaler switches that recreate the bindless sets: no `VUID-` or
  `SYNC-HAZARD` message, frame intact. The visual A/B still needs the mirror
  pose above, so A11 stays open.
- **Streaming on by default** (the Phase 4 switch flip) is withheld until the
  gates above close.

### 12.6 Reads in flight and eviction order (#7417, 2026-11-25 and -26)

Release builds on the same RTX 4070 Ti. Three changes: reads in flight count
against the budget (`78c95f40c`), eviction follows TXS-BUD-003 and -004
(`3f2bed575`), and the budget is set before the first wanted pass
(`612bb68a8`, §7.1).

**Moving route.** FO4 `--wrld Commonwealth --grid 0,0 --radius 1
--bench-frames 1800 --bench-mode renderer-stepped --bench-camera grid-soak
--fly --upscaler taa` with `BYROREDUX_PRESENT_MODE=immediate`, three runs at
each pinned budget, alternating. Medians from the `tex-stream:` line; the
peak ratio is the worst of the three.

| At 340 MiB | Reservation only (`78c95f40c`) | With eviction order (`3f2bed575`) | Final (`612bb68a8`) |
|---|---:|---:|---:|
| Peak resident ÷ budget | 1.0136 | 1.0137 | 1.0137 |
| Churn | 5 832 | 237 | 247 |
| Evictions | 4 518 | 460 | 447 |
| Declines | 4 029 | 6 583 | 6 594 |
| Promotions | 4 166 | 1 059 | 1 048 |
| Textures short of detail, last frame | 53 | 34 | 35 |

| At 260 MiB | Reservation only (`78c95f40c`) | With eviction order (`3f2bed575`) | Final (`612bb68a8`) |
|---|---:|---:|---:|
| Peak resident ÷ budget | 1.0179 | 1.0179 | 1.0179 |
| Churn | 1 658 | 28 | 29 |
| Evictions | 1 497 | 425 | 434 |
| Declines | 8 011 | 8 229 | 8 205 |
| Promotions | 1 359 | 311 | 329 |
| Textures short of detail, last frame | 116 | 151 | 146 |

Before the reservation the same route peaked at 1.045 and 1.035 times the two
budgets (#7417: `22fbbad43`, an instrumented binary, separate runs). The
eviction order removes most of the churn and the evictions. It also applies
about three quarters fewer promotions, because surplus on textures in view no
longer pays for them (§7.2). "Short of detail" here is the last frame only,
which is all the line carries; it is not the per-frame mean in #7417's table,
and image quality was not compared. At 260 MiB it ends higher than with the
reservation alone.

**Cost of the pass.** A temporary registry test (3 000 streamed textures,
release, median of 301 passes) timed `apply_wanted` before and after the
eviction change: 2.39 → 0.18 ms with the budget tight and nothing over,
1.60 → 0.26 ms with a quarter over budget. The old pass added up the
evictable bytes again for every promotion it considered. This is synthetic:
§12.4's scene figure was not re-measured.

**A7** (`612bb68a8`, `--cell … --bench-frames 300 --bench-hold`, streaming
off → on at the derived budget): zero deficits, zero churn, and `textures=`
equal to the control on FO4 MedTek (775.0 → 136.6 MiB, 930 textures), FNV
Prospector (76.7 → 39.1, 345) and Skyrim SE Bannered Mare (401.6 → 56.3, 354).

**A8** (`612bb68a8`, same command, budget pinned). Each budget is above the
scene's floors plus **whole** textures and below its streaming-on resident
bytes. No run had a missing texture, as in each control.

| Scene | Floors + whole, MiB | Budget MiB → session-peak MiB (peak ÷ budget) | Declines |
|---|---:|---|---|
| FO4 MedTekResearch01 | 75.7 | 120 → 121.7 (1.014); 100 → 101.7 (1.017) | 49; 66 |
| FNV GSProspectorSaloonInterior | 18.3 | 30 → 30.4 (1.013); 24 → 24.4 (1.017) | 45; 57 |
| Skyrim SE WhiterunBanneredMare | 22.0 | 40 → 40.5 (1.013); 30 → 30.5 (1.017) | 41; 46 |
| Oblivion AnvilHeinrichOakenHallsHouse | 6.5 | 9 → 9.1 (1.011); 8 → 8.1 (1.013) | 23; 29 |
| FO3 MegatonMoriartysSaloon | 10.6 | 15 → 15.1 (1.007); 13 → 13.1 (1.008) | 19; 23 |

None of these still scenes evicted anything (FO3 at 15 MiB made one hysteresis
demotion), so A8 checks the limit and the declines here; the moving route is
what exercises the eviction order. At `3f2bed575`, Skyrim at 30 MiB failed
with a peak of 31.8 MiB (1.06) in all six runs, three of them with the
reservation alone (`78c95f40c`): the unbudgeted first pass of §7.1.

**A10** was not met on 2026-11-26. `p5-soak.sh fnv`, streaming on at a pinned
96 MiB, with the probe now on peak resident bytes:

- First 30-minute run: stopped at cycle 2, "door prompt missing", with the
  restored view pitched down at another body.
- Second: failed the script's memory gate at cycle 54 (RSS 3 084 MiB, 1.51
  times the 2 037 MiB read at the cycle-3 warm-up).
- Control, streaming off, same binary: failed the same gate at cycle 80
  (3 532 MiB against a 2 347 MiB warm-up). At cycle 54 it read 3 095 MiB, so
  the two arms stood together there. From cycle 30 to 47 RSS grew faster with
  streaming on (286 and 200 MiB in two runs, 131 in the control); why was not
  investigated, and the pre-change build was not soaked beside them.
- A 10-minute run with streaming on passed (47 cycles, 2 941 promotions):
  session-peak resident 38.0 MiB against the 96 MiB budget, no eviction and
  no decline. The pin does not bind on this route, so the probe checks the
  limit without pressure. A short run is not the gate of record.

**A10** passed on 2026-11-29: the same soak, release build of `042bdf374` plus
the changes later committed as `a906dbdea`, `5bde9f0db` and `04cb836a6`.
30 minutes, 70 cycles, 70 quicksaves and door transitions, session-peak
resident 40.9 MiB on the 96 MiB budget. It is one run, with no streaming-off
control beside it, and why 2026-11-26 differed was not investigated.

- The memory gate was lenient in this run. The cycle-3 warm-up read
  (2 333 MiB) fell on an early plateau, so the limit was 3 499 MiB. The peak,
  2 387 MiB at cycle 1, is also under the 3 055 MiB limit of the failed run.
- RSS still rose later. It fell to 1 354 MiB at cycle 6. Ten-cycle means were
  1 634 MiB (cycles 11-20), 1 828, 1 999, 1 855, 1 943 and 2 099 (cycles
  61-70), and the last cycle read 2 168 MiB, 1.60 times the cycle-6 reading.

**Not run** at the time: Starfield A7 and A8. Both passed later (§12.8, §12.10).

### 12.7 A11 under the PRD's reflection-mask measure (2026-12-07)

Recorded before the judged runs, as A11 requires.

- Cell: FO4 `InstituteAdvSystems`.
- Camera: `--camera-pos 100,6755,-1500 --camera-forward
  0.6916,-0.2079,-0.6916`.
- Frames: 400, `--bench-mode renderer-static`, then `--screenshot`.
- Pinned: `--window-size 1280x720 --no-auto-exposure
  --rt-test-ray-quality-tier 3`, release build of `a15c222cc`, isolated
  `BYROREDUX_SETTINGS_PATH`; streaming on uses the derived budget.
- Runs: three per setting, alternating, plus one streaming-off capture with
  `BYROREDUX_RENDER_DEBUG=0x20000000` to build the mask.
- Per-pixel difference: the mean over R, G and B of the absolute difference.
  The mask is taken against the first streaming-off capture.
- Pose choice: of two headings from this position, the one with the larger
  reflection mask (59.7 % of the frame against 59.2 %) and the larger flag
  difference inside it, from separate streaming-off captures.

**Result: A11 fails as written.** "Gap" is the excess inside the mask less the
excess outside it; the pass condition is gap ≤ run variation.

| On arm, against streaming off | Gap | Run variation |
|---|---:|---:|
| `a15c222cc` | +0.079 | 0.050 |
| with the §5.2 render-extent and mip-bias fix | +0.074 | 0.043 |

**Why the failure does not measure texture residency.** Runs of one setting
share a noise seed, so they are correlated; runs across settings need not be.
A null control with streaming **off in both arms**, one arm at
`--rt-test-seed-offset 1`, scores a gap of +1.049 against a run variation of
0.041. Diagnostic builds (temporary hooks, not committed) showed the same on
the streaming side: with every streamed texture at level 0 (resident bytes
equal to streaming off, byte for byte) and temporal history reset after
settle, the gap is +0.126 and the raw-indirect view is identical to streaming
off in every pixel. With every drawn or TLAS texture at level 0, the normals
view (after the reset) and the material-lobe view are identical too. The
direct-light view does differ, and it differs between two streaming-off runs
as well. Reflection and volumetric terms were not viewed alone, and why the
streaming load path moves the noise was not traced.

**A proposed change to the runs, not approved and not counted:** give each of
the six judged runs its own `--rt-test-seed-offset`, so same-setting and
cross-setting pairs are equally uncorrelated. The statistic and the mask stay
as they are (the mask still from same-seed streaming-off captures). With it,
streaming against off scores a gap of −0.0002 against a run variation of
0.019, and a positive control that holds every texture at its floor
(`render.texture_budget_mib = 1`) scores +1.205 against 0.078.

**The change was approved by the owner on 2026-12-07** (PRD revision 24). The
setup of the judged runs, recorded before them:

- Cell, camera, frames, pins and statistic: as above. The build is a release
  build of `dbccb92ae`.
- Mask: one streaming-off capture with `BYROREDUX_RENDER_DEBUG=0x20000000` and
  three without it, all at `--rt-test-seed-offset 0`.
- Judged runs, alternating: streaming off at seed offsets 101, 102 and 103;
  streaming on at 201, 202 and 203.
- Positive control, not part of the pass condition: every texture held at its
  floor (`render.texture_budget_mib = 1`) at 301, 302 and 303.

**Result: A11 passes** (2026-12-07). The mask holds 59.50 % of the frame.

| Against streaming off | Excess in mask | Excess outside | Gap | Run variation | |
|---|---:|---:|---:|---:|---|
| Streaming on | −0.0026 | +0.0004 | −0.0031 | 0.0184 | pass |
| Floor-only control | +2.134 | +0.923 | +1.211 | 0.077 | fail, as intended |

All 13 runs reported ray tier 3 and `textures=297`. Resident texture bytes were
310.6 MiB off, 95.0 MiB on and 28.1 MiB at floor.

**What it does not show.** The pose was chosen by mask size; no mirror-like FO4
surface has been found, so this covers rough reflections. The floor-only
control degrades raster textures as well as ray hits, so it does not show that
a loss confined to reflected texels would be caught.

### 12.8 Wanted level against what the sampler reads (#6629, 2026-12-07)

**On screen.** FO4 MedTek at its default pose, normals debug view, 400 frames
`renderer-static`, temporal history reset at frame 250 through a temporary
hook, FSR at 853×480 → 1280×720. Two streaming-off captures are identical.

| Streaming on, wanted pass | Pixels unlike streaming off | Largest difference | Resident MiB |
|---|---:|---:|---:|
| output height, no bias (before) | 22 760 | 35 | 137.0 |
| render height plus sampler bias (§5.2) | 725 | 5 | 189.9 |

The 725 left were not traced; the estimate is isotropic and the samplers are
anisotropic.

**A6 and A7** were re-run on the five non-Starfield scenes with ROADMAP's
command less `--bench-hold`, one run per arm: floor-ready below the control,
zero reserved, deficits and churn. `textures=` equals the control on FO4,
Skyrim SE, Oblivion and FO3. FNV Prospector read 482 or 483 in **both**
settings over four runs of each, so its count varies by run, not by streaming.
The current figures are in
[ROADMAP](../../ROADMAP.md#texture-streaming-m39). `tex.missing` was not read
on these five.

**Starfield A6 and A7 pass** (`dbccb92ae`, `citycydoniamainlevel`, ROADMAP's
command with `--bench-hold`, two runs per arm, alternating, off first):

| Run | Floor-ready ms | Settle ms | Resident MiB | Peak RSS MiB |
|---|---:|---:|---:|---:|
| off 1 / 2 | 12 190 / 11 999 | — | 2 031.9 | 14 833 / 15 754 |
| on 1 / 2 | 8 427 / 7 814 | 17 906 / 18 128 | 199.7 | 15 768 / 15 815 |

All four runs: zero reserved, deficits and churn, `textures=` 1495, and the same
16 missing textures. The on arm read 1 455 floors tail-only, resolved 1 489 DX10
records and read 2 whole. Frame period was 519–532 ms at p50 in **both**
settings, so settle is about 33 frames. Why settle rose from 11-05's 3.5 s was
not traced: the cell now has 1 495 textures against 898, and the wanted pass
changed. The lowest host memory available was 1.5 GiB with 15 GiB free at the
start.

### 12.9 The default: Auto (2026-12-07)

With §12.8's runs the Phase 2 exit was met, and the default became `auto` (Q6).
Checked on a release build of that change, 300 frames, with no settings file:

| Scene | Promotions | Resident MiB | Against §12.8's runs |
|---|---:|---:|---|
| FO4 MedTekResearch01 | 209 | 189.9 | streaming on |
| FNV GSProspectorSaloonInterior | 0 | 96.1 | streaming off |
| Skyrim SE WhiterunBanneredMare | 0 | 399.0 | streaming off |
| Oblivion AnvilHeinrichOakenHallsHouse | 0 | 14.4 | streaming off |
| FO3 MegatonMoriartysSaloon | 0 | 40.0 | streaming off |

All five: zero reserved, deficits and churn. FNV with a settings file holding
the old `true` ran as `on` (83 promotions). Starfield was not re-run: its
textures are BA2 DX10 records, which `auto` treats as `on` does.

### 12.10 Starfield A8 (#7417, 2026-12-27)

`d4078ddf5`, release build, `--game starfield --cell citycydoniamainlevel
--bench-frames 300 --bench-hold`, isolated `BYROREDUX_SETTINGS_PATH`. The
control is streaming off; the run without a pin streams at the derived budget
(2 955.3 MiB) and reads 209.2 MiB resident, 102.9 MiB of it floors and whole
textures, so both budgets are valid A8 values.

| Budget MiB | Session-peak MiB (peak ÷ budget) | Declines | Evictions | Churn |
|---:|---:|---:|---:|---:|
| 140 | 143.3 (1.024) | 124 | 0 | 0 |
| 115 | 118.3 (1.029) | 130 | 0 | 0 |

**A8 passes at both.** The 115 MiB run was made twice, with the same resident
bytes; its margin under the 1.03 limit is 0.1 MiB, because the allocation
rounding (§7.2) is a near-constant 3.3 MiB and weighs more on a small budget.
The set of 11 unique missing textures is the same in the control and every
streaming run. All runs: 327 233 entities, 138 661 draws, `textures=` 1581,
so A7's zero churn and equal `textures=` still hold here. Peak engine RSS was
5.4–5.5 GiB (§12.8 read 14.8–15.8 GiB). Validation layers were not on.

---

## 13. Original texture-quality keys (TXS-NG-006, #7418)

Moved here from PRD §1 in its revision 14; the PRD keeps a two-sentence
summary. Redux reads none of these keys (TXS-NG-006): the budget setting
replaces them (TXS-BUD-005).

The GECK wiki's INI list for Fallout: New Vegas, which covers used and unused
properties, lists `iTexMipMapSkip` and `iTexMipMapMinimum` in `[Display]`,
each with default 0 and neither with a description (*INI Settings*, local
dump `geckwiki/(main)/INI Settings.wiki`). The Steam installation ships these
`[Display]` values (read 2026-11-28; a shipped value does not show that the
game reads it):

| File in the game directory | `iTexMipMapSkip` | `iTexMipMapMinimum` |
|---|---|---|
| `Fallout_default.ini` | not present | 0 |
| `low.ini` | 1 | 4 |
| `medium.ini`, `high.ini`, `VeryHigh.ini` | 0 | 4 |

Both are among the game's own `[Display]` settings in two script extender
sources (JIP LN NVSE, `internal/settings_enum.h` at `b30c335e060d`;
JohnnyGuitar NVSE,
`JG/internal/Game/Bethesda/RendererSettingCollection.hpp` at
`129a2d9c5792`), which say nothing about their effect.

**`iTexMipMapSkip` is Fallout: New Vegas's texture-quality setting**, on
third-party sources. The graphics settings tool of Fallout Mod Manager,
which its New Vegas mode uses, reads and writes `[Display] iTexMipMapSkip`
in `FalloutPrefs.ini` as its texture quality choice (`foesmm/fomm`,
`flmm/Games/Fallout3/Tools/GraphicsSettings/GraphicsSettings.cs` at
`bea948a01578`):

| Fallout Mod Manager choice | `iTexMipMapSkip` |
|---|---|
| High | 0 |
| Medium | 1 |
| Low | 2 |

The *Viva New Vegas* guide sets the key to 0 to force the highest texture
quality (`ModdingLinked/Viva-New-Vegas`, `utilities.html` at
`83f452f8c67b`). For the launcher's own Texture Quality option, which offers
the same three choices, Koroush Ghazi's *Fallout: New Vegas Tweak Guide*
says "As the setting is lowered, the resolution of the textures used falls,
resulting in a loss of detail", with a screenshot comparison; it names no
INI key (nvidia.com, `en-us/geforce/news/new-vegas-tweak-guide`, read
2026-11-28). That the launcher's option writes this key is an inference
from those sources. A STEP administrator states it for the Skyrim launcher,
with the same three values (STEP forum topic 9349, 2015). Which control
applies the four preset files is not established: `low.ini` holds 1, not the
table's Low.

Two things stay unverified, a declared gap rather than a **Phase 0: verify**
item (#7418):

- **What the number counts.** No first-party document and no capture shows
  that a value of *n* leaves out the *n* largest mip levels, as the key's
  name and Gamebryo's skip level suggest.
- **`iTexMipMapMinimum`.** Whether Fallout: New Vegas reads it, what its
  number measures and what it changes are all unknown. The only descriptions
  found are about Skyrim, both in STEP forum topic 9349 (2015): a quoted
  STEP wiki line, that it "sets the minimum mipmap for textures to be used",
  and an administrator who doubted that reading, had not at first found when
  the key made a difference, and then reported one observation without
  images.

Tried: the local GECK, CS, UESP and CK wiki dumps; the shipped INI files; a
search of public source code, script extenders and mod tools included; web
searches; the tweak guide; and the STEP thread (UESP's online *Oblivion.ini*
page refused automated fetching, so its local dump was used). Not tried:
captures of the original game with one value changed at a time, which would
settle both points. The game executable was not examined.
