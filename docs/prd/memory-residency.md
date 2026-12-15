# Memory Residency — Product Requirements

**Status**: ACTIVE (2026-12-15). Revision 1 widened the
[Starfield Memory Efficiency PRD](starfield-memory.md) to every supported
title and superseded it. Revision 2 folds in review round 1 and adds session
growth. Revision 3 records the owner's decisions on §10, and the owner
approved it at revision 4. Revision 6 records what Phase 0 verified.
Revision 7 folds in review round 2. Revision 8 records that no source settles
§6 row 5. Revision 9 makes the allocator return opt-in after A11 failed. Revision 10
keeps texture streaming off in the reference configuration now that the
engine default streams BA2 textures. Revision 11 folds in review round 3. Revision 12 records that §3.1 row 12
now counts the emissive map. Revision 13 records the owner's Q9 decision
(process VRAM is NVML's figure) and closes Phase 1. Revision 14 records the
Phase 2 gate and A15. Revision 15 records the owner's rewording of
MRS-GRW-004 (a cache bounded by a constant needs no `mem:` field) and closes
Phase 2. Revision 16 records the Phase 3 digest and `PlacedRef`'s size. Revision 17 closes Phase 3. Revision 18 closes Phase 4. Revision 19 builds Phase 5's geometry pools; revision 20 closes Phase 5. Revision 21 builds Phase 6's locator. Revision 22
builds the release of unloaded cells' references. Revision 23 prints
MRS-G-007's `mem:` line. Revision 24 records the Phase 6 exit measurement.
Revision 25 records the owner's Q10 and Q11 decisions, rewords MRS-IDX-006 and
MRS-G-007 to admit pack-in template cells, and closes Phase 6. Revision 26
records the Phase 7 exit measurement and closes Phase 7.
Statements about how an original engine, format, tool or library behaves
cite external sources; a claim that could not be verified is marked
**Phase 0: verify** instead of being stated as fact.

**Tracking**: #7715 (parent). Phases: #7716 (0), #7717 (1), #7718 (2),
#7719 (3), #7720 (4), #7721 (5), #7722 (6), #7723 (7). Phase 0's verify items
are listed in #7716; the one under Q4's rejected alternative is moot.

**Scope**: the host RAM a loaded world costs, how that cost changes over a
long session, and the VRAM that moves with it. In scope: what the engine
returns to the operating system, growth across cell loads and unloads, the
plugin record index (placed references, terrain, navmeshes, the plugin bytes
held while parsing), the host copy of geometry already on the GPU, collision
shapes, texture bytes queued for upload, preloaded animation clips, texture
roles no shader reads, and the report that makes each owner visible. The
promise is that loaded worlds hold within the §4 budgets, and keep holding
them as the player moves, with what is drawn, what the player collides with
and what game systems read unchanged. Out of scope: texture streaming and its
budget, re-encoding textures, mesh level of detail, decoding packed Havok
collision, and load time except where a memory change moves it.

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism promised here has an owner in this table, or Phase 0
writes the missing design.

| Mechanism | Owning design |
|---|---|
| Memory ceilings, owner accounting, the `mem:` report, allocator trim | [Memory Budget § Memory report](../engine/memory-budget.md#memory-report) |
| Session growth and the caps of caches that survive a cell unload | [Memory Budget § Session growth](../engine/memory-budget.md#session-growth) |
| Record index residency, compact records, shared parse | [Memory Budget § ESM Index](../engine/memory-budget.md#esm-index-cpu-side), [ESM Records § `EsmIndex`](../engine/esm-records.md#esmindex) |
| On-demand reference locator | [ESM Records § Reference locator](../engine/esm-records.md#reference-locator) |
| Terrain data consumers | [EXAL](../engine/exal.md) |
| Navmesh consumers | [Navmesh Pathfinding](../engine/navmesh-pathfinding.md) |
| Global geometry pools and their rebuild | [Memory Budget § Mesh Registry](../engine/memory-budget.md#mesh-registry), [§ Global geometry SSBO rebuild](../engine/memory-budget.md#global-geometry-ssbo-rebuild-3298--3463), [§ Replacing the host pools](../engine/memory-budget.md#replacing-the-host-pools) |
| Collision shapes | [PHYSAL](../engine/physal.md), [Physics § Shape mapping](../engine/physics.md#shape-mapping), [§ Packed-Havok geometry fallbacks](../engine/physics.md#packed-havok-geometry-fallbacks) |
| Queued texture uploads | [Memory Budget § Texture Registry](../engine/memory-budget.md#texture-registry), [Texture Streaming](../engine/texture-streaming.md) |
| Animation clip lifetime | [Animation § Clip data model](../engine/animation.md#clip-data-model) |
| Material texture roles | [NIFAL](../engine/nifal.md), [Material Abstraction](../engine/material-abstraction.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `MRS-` prefix.

---

## 1. Product thesis

The owner's framing (2026-12-03): *"Games are using lots of conventional RAM
while VRAM is almost empty."* And, for Starfield (2026-11-03): *"We're eating
up insane amounts of both RAM and VRAM for interiors."* The owner confirmed
on 2026-12-03 that growth over a long session is part of this work.

The measurements in §3.2 confirm the symptom on three titles and show that
much of it is not data that belongs in VRAM. In the one interior profiled by
owner (Fallout 4), the largest owner is the record index: parsed records of
the whole plugin, which the CPU's game systems read and the GPU never does.
The index holds every cell's references, terrain and navmesh in a session
that loaded one cell. In the one exterior profiled (New Vegas), the largest
single movable owner is a host copy of geometry that is already in VRAM.
Smaller owners are memory the allocator keeps after a load, one collision
shape per placement, texture files queued for upload, and clips built before
any actor needs them. Soaks recorded before 2026-12-04 (§3.3) also showed
memory rising over a long session; the cause has since been found and fixed
(#7718).

The feature is for anyone running the engine on a machine near the
[Memory Budget](../engine/memory-budget.md) targets, and for every later
milestone that loads more world.

**Corollary:** memory is paid once per thing the player can reach, in one
place, and given back when they leave. Never once per placement for data
placements share, never for the whole plugin's world when a part of it is
loaded, never in RAM for a copy the GPU already holds, never for data nothing
reads, and never more on the hundredth visit than on the tenth. The engine
will not use VRAM as a store for data only the CPU reads, and will not trade
away what is drawn or collided with to meet a budget.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **RSS** | The engine process's resident set (`VmRSS`); **peak RSS** is `VmHWM` over a run; **RSS after load** is `VmRSS` at `bench-hold` |
| **Live heap** | Bytes allocated by the engine's Rust allocator and not yet freed; excludes driver and library allocations |
| **Allocator-held** | Memory the engine has freed that the allocator has not returned to the operating system |
| **Session growth** | The rise in resident plus swapped memory (`VmRSS + VmSwap`) between visits to the same place in one running process |
| **Process VRAM** | Device memory the engine process holds, as NVML reports it per process |
| **Memory owner** | One row of §3.1; every attributed byte is charged to exactly one |
| **Reference configuration** | The settings of §7.2 under which every budget and acceptance number is measured |
| **Record index** | `EsmIndex` and the per-cell tables built from a plugin set ([Memory Budget § ESM Index](../engine/memory-budget.md#esm-index-cpu-side)) |
| **Optional reference data** | Every `PlacedRef` field other than its form ids, transform, group type and flag booleans |
| **Locator** | What replaces other cells' placed references in a session: enough to load a cell's references, or one reference, on demand |
| **Whole-index walker** | A function that visits every cell of the record index |
| **Geometry pools** | The registry's global vertex and index pools (`pending_vertices`, `pending_indices`) |
| **Shape key** | The pair (source collision geometry, placement scale) that fully determines a collider's shape |
| **Dead role** | A texture role a material resolves and uploads although no shader reads it under that material's flags |

---

## 3. Core model

Every byte the memory report attributes belongs to one owner, and each owner
has one of three dispositions:

| Disposition | Meaning | Rule |
|---|---|---|
| **Needed** | Something reads it while the world is loaded | Held once, in the smallest form that keeps the values unchanged |
| **Deferrable** | Read only when a cell, actor or system that is not active becomes active | Built or loaded then, released with it |
| **Duplicate or dead** | Another copy serves the reader, or nothing reads it | Not held |

The report prints each owner's bytes and disposition, and the remainder it
cannot attribute. Session growth is not a fourth disposition: it is bytes of
an owner, or allocator-held or unattributed bytes, that a cell unload should
have released, and a soak measures it per owner.

### 3.1 Memory owners

The inventory below is the state at HEAD on 2026-12-03 (`a669dae7a`), except
rows 1, 2 and 10, which Phase 1 changed (`0def84e78`): their Today cells are
the state at HEAD on 2026-12-09 (`480aef153`).

| # | Owner | Disposition today → target | Today | Area |
|---|---|---|---|---|
| 1 | Allocator-held memory | duplicate or dead → returned after loads when turned on (off by default, MRS-ALC-001) | glibc `malloc`; `malloc_trim(0)` runs after an interior load and an exterior arrival only with `BYROREDUX_ALLOC_RETURN=1` (`byroredux/src/memory_report/allocator.rs`); the only engine global allocator is the optional `dhat` profiler (`byroredux/src/main.rs`) | ALC |
| 2 | Raw navmesh bodies | dead → not held | A default parse drops the undecoded body (`NavmRecord::packed_geometry`, `crates/plugin/src/esm/records/misc/world/navigation.rs`); `ParseOptions` keeps it for the `dump_navmesh` example (MRS-IDX-001). Fallout 4's body layout is undecoded ([Navmesh Pathfinding](../engine/navmesh-pathfinding.md)) | IDX |
| 3 | Placed references | needed + deferrable → compact, then on demand | Every cell's `PlacedRef`s for the session, each `Option` and `Vec` field inline; `LoadedCellIndex` retains the index (`cell_loader/load.rs`) and `SharedParseCache` shares it | IDX |
| 4 | Terrain records | deferrable → decoded per cell | `parse_land_record` decodes heights, normals, colours and texture layers for every cell during the parse (`crates/plugin/src/esm/cell/walkers.rs`) | IDX |
| 5 | Other records | needed | One map per record type ([Memory Budget § ESM Index](../engine/memory-budget.md#esm-index-cpu-side)); not broken down here | TEL |
| 6 | Plugin bytes during the parse | parse only → not held whole | Each plugin is read whole (`std::fs::read`, `cell_loader/load_order.rs`) | IDX |
| 7 | Tables built by whole-index walkers | deferrable | Described below the table; scene, package and linked-route tables among them walk every placed reference when a cell finishes (`populate_scene_runtime`) | IDX |
| 8 | Host geometry pools | duplicate → not held | Held only until the data is on the device: the registry keeps the *tail* (what the global buffers do not hold yet) and releases it at the first build or at a rebuild's swap, so it reads 0 once a load has flushed (MRS-GEO-001; `mesh.rs`, `mesh/geometry_ssbo.rs`). A rebuild copies the surviving ranges between device buffers and reads back only where both generations do not fit, or under `BYROREDUX_GEOMETRY_REBUILD_READBACK=1` (MRS-GEO-002, -003). Sharing and the duplicate census compare a SHA-256 record taken while the bytes are still in the tail (`mesh/geometry_sharing.rs`, `mesh/geometry_residency.rs`; MRS-GEO-004, -007). Before Phase 5 the pools were kept for the session | GEO |
| 9 | Collision shapes | duplicate → one per shape key | The component clones the shape, with its vertex and index vectors, per placement (`cell_loader/spawn.rs`; fallback trimeshes in `synthesize_static_trimesh`) and the physics crate builds a parry shape per body (`crates/physics/src/convert.rs`) | COL |
| 10 | Texture bytes queued for upload | needed → bounded | Every load path uploads the queue once it reaches `MAX_UPLOAD_BATCH_BYTES`, yielding or not (`bound_upload_queue`, `byroredux/src/asset_provider/texture.rs`; MRS-UPL-001) | UPL |
| 11 | Archetype idle clips | deferrable → on first need | Built when an actor first needs the clip, the archive reads and decodes on a worker (`archetype_idle` kind) and the conversion on the frame thread (MRS-ANM-001, -002); before Phase 4 `populate_archetype_idles` built the clip of every Havok `MT` entry of the load order at cell finish | ANM |
| 12 | Dead texture roles | dead → not uploaded | A spawn resolves none of the four roles whose sampling is static: `lighting` and `wrinkle` (no shader samples them, #2712), `flow` off mesh water, `greyscale_lut` without the palette flags. `map_secondary_texture_handles` (`byroredux/src/asset_provider/texture.rs`) asks `role_is_sampled`, the table behind this row's telemetry (`memory_report/dead_textures.rs`), and Starfield's emissive map is not bound while its settings are parked (`asset_provider/material/merge.rs`; MRS-TEX-001, -002). The row still counts `environment` at zero strength and `emissive` with no authored emission: a later write (an enchantment glow, an animated colour) can make those live, so they stay resolved. Before Phase 5 all of them were resolved and uploaded | TEX |
| 13 | Material index (Starfield) | needed | [Memory Budget § Starfield Component Database](../engine/memory-budget.md#starfield-component-database-cpu-side) | TEL |
| 14 | NIF import cache, ECS, audio, UI, archive tables | needed | Not broken down; the report sizes them | TEL |
| 15 | Texture levels in VRAM and the prefetch store | owned by [Texture Streaming](texture-streaming.md) | Not changed here ([Memory Budget § Texture Prefetch Store](../engine/memory-budget.md#texture-prefetch-store-cpu-side)) | — |

Phase 0 checked which whole-index walkers read placed references. Those that
do, and what each reads, are listed in
[ESM Records § Reference locator](../engine/esm-records.md#reference-locator).
Among them are walkers revision 5 did not list: scene alias stubs,
script-killed corpses, travel data, stocked inventory chests and
authored-disabled references. The location, encounter-level and ObScript tail
tables read cell fields only.

Single references are resolved by `locate_refr`
(`crates/plugin/src/esm/cell/index.rs`), a lazy reverse index built from every
cell's held references that returns borrows into them. Its callers include
cell transitions, relocation, interior spawn, enable state and tree LOD.

### 3.2 Measurements that motivate this PRD

Measured 2026-12-03 on the dev machine (RTX 4070 Ti 12 GB, 30 GB RAM):
release build of `a6375147b` plus replay edits since committed as
`c977e7914`, headless (`xvfb-run`), `--game <key>` with `--bench-frames 300
--bench-hold`. These runs loaded the owner's own settings file (TAA upscaler,
texture streaming off, 1280×720), so they are **not** in the reference
configuration and are not published numbers. Phase 0 re-measured them in it:
[ROADMAP § Memory residency](../../ROADMAP.md#memory-residency) and
[Memory Budget § Index by category](../engine/memory-budget.md#index-by-category).
VRAM is NVML per process.

| Scene | Peak RSS (`VmHWM`) | Process VRAM |
|---|---|---|
| FNV `GSProspectorSaloonInterior` | 1,749 MiB | 1,198 MiB |
| Skyrim SE `WhiterunBanneredMare` | 2,073 MiB | 1,619 MiB |
| FO4 `MedTekResearch01` | 3,232 MiB | 2,127 MiB |
| FNV `WastelandNV` 0,0, default radius | 4,427 MiB | 3,308 MiB |

Live heap by owner once the load finished, from a `dhat` build with an
uncommitted probe that writes the profile at `bench-hold`. The exterior row
set is radius 4: the default radius did not finish loading under the
profiler within 15 minutes.

| Owner (§3.1 row) | FO4 `MedTekResearch01` | FNV exterior, radius 4 |
|---|---|---|
| Placed references (3) | 584 MiB | 147 MiB |
| Terrain records (4) | 342 MiB | 354 MiB |
| Navmesh records (2, 5) | 144 MiB | 34 MiB |
| Other records and the SDK content catalog (5) | 388 MiB | 179 MiB |
| Host geometry pools (8) | 54 MiB | 429 MiB |
| Collision: physics shapes (9) | 207 MiB | 166 MiB |
| Collision: component copies (9) | 33 MiB | 14 MiB |
| Animation clips (11) | 116 MiB | 6 MiB |
| NIF import cache (14) | 75 MiB | 60 MiB |
| Everything else (14) | 238 MiB | 200 MiB |
| **Total live heap** | **2,181 MiB** | **1,589 MiB** |

| Observation | Value |
|---|---|
| Raw navmesh bodies within FO4's navmesh records | 126 MiB |
| FO4 interior: texture bytes queued for upload at the load's heap peak | 660 MiB |
| Returned by one `malloc_trim(0)` after load, FNV exterior default radius (allocator-held before: 588 MiB) | 499 MiB |
| Returned by one `malloc_trim(0)` after load, FO4 `MedTekResearch01` (allocator-held before: 110 MiB) | 75 MiB |
| `size_of::<PlacedRef>()` | 488 bytes |

| Master | Placed references | Their bytes | With no optional reference data |
|---|---|---|---|
| `Fallout4.esm` | 1,253,520 | 584 MiB | 76 % |
| `FalloutNV.esm` | 314,269 | 147 MiB | 88 % |
| `Skyrim.esm` | 704,214 | 329 MiB | 87 % |

Not measured: the live heap by owner on Oblivion, Fallout 3 and Skyrim, and
the split of collision between authored shapes and fallbacks. Phase 0
measured Oblivion's and Fallout 3's totals
([ROADMAP § Memory residency](../../ROADMAP.md#memory-residency)).

Starfield was not re-measured. The superseded draft's §3.2 records
`citycydoniamainlevel` killed during its load on 2026-11-03, with about 13 GB
of host RAM held by a tmpfs. A later run on 2026-11-05 loaded it, peaking at
about 16 GiB RSS
([Texture Streaming § Not met](../engine/texture-streaming.md#125-not-met)).

### 3.3 Session growth recorded so far

The 30-minute FNV `p5-soak.sh` quicksaves, quickloads and crosses a door each
cycle. Runs before 2026-12-04 grew with texture streaming off and on
([Texture Streaming § Soaks](../engine/texture-streaming.md#123-soaks-a9-a10),
[§ Reads in flight](../engine/texture-streaming.md#126-reads-in-flight-and-eviction-order-7417-2026-11-25-and--26),
[Memory Budget § Session growth](../engine/memory-budget.md#session-growth)).
Phase 0 also found the soak using up the bindless texture slots
(#7724, fixed in `35b314812`), which was not the cause of the growth.

The cause, found on 2026-12-04 (#7718), was three arrays that gain an entry
for every new id and never release one; `a3dd81d12` fixes it. With the fix
both arms of the soak meet the Q8 bound (MRS-G-006). Since Phase 1,
`p5-soak.sh` records the `mem:` fields of every cycle (MRS-GRW-001), and the
growth that remains is split by owner in
[Memory Budget § Session growth](../engine/memory-budget.md#session-growth)
(MRS-GRW-002).

---

## 4. Goals and non-goals

### 4.1 Goals

| Scene | Baseline peak RSS | Budget | Wave |
|---|---|---|---|
| FNV `GSProspectorSaloonInterior` | [ROADMAP § Memory residency](../../ROADMAP.md#memory-residency) | set per Q1 | 1 |
| Skyrim SE `WhiterunBanneredMare` | as above | set per Q1 | 1 |
| FO4 `MedTekResearch01` | as above | set per Q1 | 1 |
| FNV `WastelandNV` 0,0, default radius | as above | set per Q1 | 1 |
| Starfield `citycydoniamainlevel` | about 16 GiB (2026-11-05) | 8,192 MiB peak RSS; 4,096 MiB process VRAM | 2 |

- **MRS-G-001 — Wave 1 scenes hold within budget.** Each wave 1 scene's peak
  RSS and RSS after load are each at or under their Q1 figures.
- **MRS-G-002 — Nothing in RAM that the GPU already holds.** The host
  geometry pool bytes on the `mem:` line are zero after a load, on a device
  whose memory budget fits the rebuild.
- **MRS-G-003 — Collision is paid per shape.** On every acceptance scene the
  physics world holds exactly one shape per distinct shape key.
- **MRS-G-004 — Nothing seen, touched or read changes.** Record values,
  collision probes and images on the acceptance scenes match the HEAD
  control (§7.2).
- **MRS-G-005 — Cydonia fits.** Starfield `citycydoniamainlevel` reaches
  `bench-hold` within the RAM and VRAM budgets above (wave 2).
- **MRS-G-006 — A long session does not grow.** Over a 30-minute soak, the
  last ten cycles' mean memory (§2, resident plus swapped) is at most 1.10
  times that of cycles 11–20, with texture streaming off and on. Met at HEAD
  on 2026-12-09 under the MRS-GRW-003 gate, both arms
  ([ROADMAP § Memory residency](../../ROADMAP.md#memory-residency)).
- **MRS-G-007 — A session does not hold the world.** On FO4
  `MedTekResearch01`, and on Starfield `aaaMarkers` in wave 2, the `mem:`
  line prints the held placed references split into loaded-cell, persistent
  and pack-in template ones, a count of all others that reads zero, and the
  locator's bytes as their own field.

### 4.2 Non-goals

- **MRS-NG-001.** The texture streaming default, pool budget, eviction and
  prefetch store. The [Texture Streaming PRD](texture-streaming.md) owns
  them; the superseded draft's default-on question moves there.
- **MRS-NG-002.** Re-encoding textures. That is the
  [Asset Preprocessing PRD](asset-preprocessing.md)'s work.
- **MRS-NG-003.** Mesh level of detail and vertex compression, owned by the
  [Virtual Geometry PRD](virtual-geometry.md).
- **MRS-NG-004.** Moving CPU-read data into VRAM. No GPU pass consumes the
  record index, so VRAM headroom is not a place to put it.
- **MRS-NG-005.** Decoding packed Havok collision, which PHYSAL keeps out of
  scope (#6302), or Fallout 4's packed navmesh body.
- **MRS-NG-006.** Load time, except where a requirement bounds a stall it
  introduces (MRS-ALC-002, MRS-IDX-007, MRS-IDX-010, MRS-ANM-002).
- **MRS-NG-007.** Starfield exteriors and planets: no scene or budget here
  covers one. Exterior runtime completion is tracked under #2377.
- **MRS-NG-008.** Skipping environment cubemaps to save memory. Under ray
  tracing they still serve beyond ray reach and gate which surfaces trace
  reflection rays (`triangle.frag`).

---

## 5. Requirements by area

### 5.1 Memory report (`MRS-TEL`)

- **MRS-TEL-001.** A `mem:` bench line (new) MUST carry RSS, peak RSS,
  process VRAM, allocator-held bytes, and the bytes and §3 disposition of
  each §3.1 owner. Shipped in Phase 1 (`0def84e78`).
- **MRS-TEL-002.** Each cell load MUST log its RSS and process VRAM deltas
  beside the `Cell load phases` line (`cell_loader/load.rs`).
- **MRS-TEL-003.** The `mem:` line MUST print the unattributed share of RSS
  as its own field. In a `dhat-heap` build, which is where live heap is known,
  the attributed owners SHOULD come within 15 % of it on every §7.2 scene.
- **MRS-TEL-004.** A console command MUST report collider count, distinct
  shape keys, shapes held, authored versus fallback colliders, and the bytes
  of the engine's geometry copy.
- **MRS-TEL-005.** A `dhat-heap` build MUST write its heap profile when the
  run reaches `bench-hold`. Shipped in Phase 1 (`0def84e78`,
  `byroredux/src/memory_report/heap_profile.rs`).
- **MRS-TEL-006.** A console command (new) MUST print the `mem:` fields on
  demand in a running session.

### 5.2 Allocator (`MRS-ALC`)

- **MRS-ALC-001.** The allocator return MUST be off by default and turned on
  with `BYROREDUX_ALLOC_RETURN=1` (§6 row 8 says why).
- **MRS-ALC-002.** Each return call's duration MUST be logged. The return MAY
  be turned on by default only once, on A11's route (`m-exteriors.sh fnv
  soak`), the frame times with it on stay within the range of at least three
  clean control runs (§7.2). The
  call blocks allocation on the arena it is trimming: glibc 2.44's
  `__malloc_trim` holds each arena's lock while `mtrim` releases its pages
  with `madvise`
  ([glibc 2.44 source](https://ftp.gnu.org/gnu/glibc/glibc-2.44.tar.xz),
  `malloc/malloc.c`).
- **MRS-ALC-003.** When the return is on, the engine MUST ask the allocator to
  return free memory only after a completed interior load and after the
  blocking part of an exterior load (the arrival cell, or the whole radius for
  benches and replays), on the loading thread before the next frame, on
  platforms whose allocator offers it: the log's `Allocator return (<point>)`
  lines name only `interior load` and `exterior arrival`, and none appears
  while cells stream during play. On glibc the call is
  [`malloc_trim(3)`](https://man7.org/linux/man-pages/man3/malloc_trim.3.html),
  which since 2.8 covers all arenas.

### 5.3 Record index (`MRS-IDX`)

- **MRS-IDX-001.** A default parse MUST NOT retain an undecoded navmesh body
  after the record is parsed; the diagnostic example MUST be able to ask for
  it through `ParseOptions`.
- **MRS-IDX-002.** `size_of::<PlacedRef>()` MUST be at most 64 bytes, with
  optional reference data allocated only for references that carry it. A test
  (new, `placed_ref_inline_size_is_bounded`) pins it. It was 488 before Phase 3
  and is 56 since.
- **MRS-IDX-003.** Terrain data held for a cell that is not loaded MUST NOT
  exceed the size of that cell's `LAND` record payload as stored on disk.
  The stored sizes per master
  are in
  [Memory Budget § Index by category](../engine/memory-budget.md#index-by-category).
- **MRS-IDX-004.** A consumer of terrain data outside the loaded cells
  (terrain LOD, seam checks) MUST read the same heights, normals, vertex
  colours and texture layers as before MRS-IDX-003.
- **MRS-IDX-005.** A test or example (new) MUST digest every field of every
  placed reference, terrain record and decoded navmesh a master parses to,
  leaving out the undecoded navmesh bodies MRS-IDX-001 removes, and the
  digest MUST be equal before and after each change in this area.
- **MRS-IDX-006.** The record index MUST NOT hold the placed references of
  cells other than the loaded ones, the persistent references and the pack-in
  template cells (Q10); the locator stands in for the rest (Q2). A test (new,
  `session_index_holds_no_unloaded_cells_references`) pins it.
- **MRS-IDX-007.** A lookup that needs an unloaded reference (a quest alias, a
  package target, a linked route, a door's destination) MUST resolve it
  through the locator in at most 1 ms on the dev machine. A test (new,
  `unloaded_cell_reference_resolves_through_the_locator`) covers each kind.
  The locator is the one reverse index: it takes over from `locate_refr`'s
  held-references form rather than being added beside it.
- **MRS-IDX-008.** The parse MUST NOT hold a plugin's bytes whole: peak RSS
  during the parse minus RSS after it MUST be at most a quarter of the file
  size, as `esm_dim8_bench --memory` reports it (`PARSE_RSS`). The mode
  exists since `bacecf764`; at HEAD on 2026-12-04 the excess is about the
  whole file
  ([Memory Budget § Index by category](../engine/memory-budget.md#index-by-category)).
- **MRS-IDX-009.** A table a whole-index walker builds from placed references
  MUST be built from what the parse or the locator provides, not from
  references of unloaded cells held in memory, whatever its size.
- **MRS-IDX-010.** During exterior streaming, loading an incoming cell's
  references MUST NOT run on the frame thread. A test (new,
  `incoming_references_decode_off_the_frame_thread`) pins it.
- **MRS-IDX-011.** `esm_dim8_bench --memory` MUST publish the record index's
  bytes by category, placed references split by cell kind (interior,
  exterior, persistent). Shipped in Phase 0 (`bacecf764`).

### 5.4 Geometry pools (`MRS-GEO`)

- **MRS-GEO-001.** Once vertex and index data are in the global GPU buffers,
  the registry MUST NOT keep a host copy of them for the session.
- **MRS-GEO-002.** Growing and compacting the global buffers MUST copy the
  surviving ranges between device buffers where both generations fit the live
  memory budget. Each rebuild MUST log (new) whether it copied between device
  buffers or read back, with the bytes of each.
- **MRS-GEO-003.** Where both generations do not fit, the rebuild MUST read
  the surviving ranges back to host memory for that rebuild only and then
  free them (Q3), and the `mem:` line MUST report any host bytes it holds. A
  switch (new) forces that path for testing.
- **MRS-GEO-004.** Geometry sharing MUST NOT alias two meshes whose vertex or
  index bytes differ. Today it compares against the host pools; the existing
  `geometry_sharing` tests keep passing against the replacement, which Phase 0
  writes in Memory Budget.
- **MRS-GEO-005.** On the exterior boundary route, the 99th-percentile frame
  time SHOULD stay within the range of at least three control runs.
- **MRS-GEO-006.** `ownership_sample.rs` MUST sample host geometry pool bytes.
- **MRS-GEO-007.** The duplicate-geometry census MUST report the same counts
  as the HEAD control without a session-long host copy.

### 5.5 Collision shapes (`MRS-COL`)

- **MRS-COL-001.** Colliders with equal shape keys MUST share one physics
  shape, authored and fallback alike. A Vulkan-free test (new,
  `colliders_share_one_shape_per_key`) spawns two placements of one mesh at
  one scale and asserts both bodies reference the same shape.
- **MRS-COL-002.** `CollisionShape` MUST NOT own a per-placement copy of
  shared geometry.
- **MRS-COL-003.** A shared shape MUST be released when its last body is
  removed. `ownership_sample.rs` MUST sample collider bytes beside
  `physics_bodies`.
- **MRS-COL-004.** Every trimesh collider MUST keep today's build flags,
  `FIX_INTERNAL_EDGES | ORIENTED` with the `MERGE_DUPLICATE_VERTICES` the
  first implies (`ContactConfig::trimesh_flags`,
  `crates/physics/src/config.rs`; Q5), as the MRS-TEL-004 command prints
  them.
- **MRS-COL-005.** The `spawn-probe:` result, collider count and ground height
  on each §7.2 scene MUST equal the HEAD control.

### 5.6 Upload queue and clips (`MRS-UPL`, `MRS-ANM`)

- **MRS-UPL-001.** On every load path, texture bytes queued for upload MUST
  NOT exceed `MAX_UPLOAD_BATCH_BYTES` plus one texture, whether or not the
  load yields.
- **MRS-UPL-002.** The `mem:` line MUST report the session's peak queued
  bytes.
- **MRS-ANM-001.** An archetype idle clip SHOULD be built when an actor first
  needs it, not for every entry of the load order at cell finish.
- **MRS-ANM-002.** Building a clip on first need MUST NOT block the frame
  thread for more than 2 ms on the dev machine; a build that would exceed it
  runs off the frame thread and the actor takes the clip when it is ready.
  Each build MUST log (new) its duration and whether it ran on the frame
  thread.

### 5.7 Dead texture roles (`MRS-TEX`)

- **MRS-TEX-001.** A material MUST NOT resolve or upload a texture role no
  shader reads under its flags (Q6). A test (new, `dead_roles_are_not_resolved`)
  covers each role of §3.1 row 12 and fails if the shader side or the upload
  side moves without the other.
- **MRS-TEX-002.** A Starfield interior load MUST upload no emissive map while
  the emissive colour is parked (Q6). The Starfield emissive case of
  `dead_roles_are_not_resolved` covers it.

### 5.8 Session growth (`MRS-GRW`)

- **MRS-GRW-001.** `p5-soak.sh` MUST record the `mem:` fields of every cycle
  in `soak.csv`. Shipped in Phase 1 (`0def84e78`; the reply parse fixed in
  `15313481a`).
- **MRS-GRW-002.** The growth between the mean of cycles 11–20 and the mean of
  the last ten cycles of a 30-minute soak MUST be split into owners,
  allocator-held and unattributed bytes, and published in Memory Budget.
- **MRS-GRW-003.** The mean of `VmRSS + VmSwap` over the last ten cycles of a
  30-minute soak MUST NOT exceed 1.10 times its mean over cycles 11–20 (Q8).
  `p5-soak.sh` gates it (`f2cac5a04`).
- **MRS-GRW-004.** Every cache that outlives a cell unload MUST have, listed
  in [Memory Budget § Session growth](../engine/memory-budget.md#session-growth),
  a byte cap or a stated bound and why it holds (a content limit, or a cost
  per never-reused id). The `mem:` fields MUST report the size of each one
  whose bound moves with the session (a content limit or a cost per id). One
  bounded by a constant in the code (an entry count or a byte budget) needs no
  field, since a soak cannot show it grow.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Persistent references stay loaded and others unload ([CK: Persistence](https://ck.uesp.net/wiki/Persistence_(Papyrus)), [FO4 CK: Persistence](https://falloutck.uesp.net/wiki/Persistence_(Papyrus))); a script reading an unloaded cell finds only persistent references ([GECK](https://geckwiki.com/index.php?title=GetFirstRefInCell), [Oblivion CS wiki](https://cs.uesp.net/wiki/GetFirstRefInCell), where an unloaded exterior returns none) | Unloaded cells' references load on demand | Holding the world for one cell | A quest, package or door reads nothing → MRS-IDX-007, MRS-IDX-009; streaming hitches → MRS-IDX-010 |
| 2 | — | Terrain is decoded when a cell or LOD block needs it | Decoded terrain for every cell | LOD or seam code reads different values → MRS-IDX-004, MRS-IDX-005 |
| 3 | — | Optional reference data lives out of line | Inline `Option` and `Vec` fields | A converted accessor drops a value → MRS-IDX-005 |
| 4 | — | The GPU holds the only geometry copy | The host pools | A rebuild on a full card has no source → MRS-GEO-003; a hash-only share aliases different meshes → MRS-GEO-004; the census loses its input → MRS-GEO-007 |
| 5 | No source found: whether the original shares one shape between placements is not established, so one shape per shape key is an engine choice. Consulted and silent on the games' runtime instancing: the GECK, Creation Kit, Fallout 4 CK, Oblivion CS and UESP wiki dumps, the Gamebryo 3.2 documentation (PhysX integration only) and the Havok 2007-09-19 SDK. The SDK shows only that sharing is possible (`Physics/Collide/Shape/hkpShape.h`: shape instances "can be shared within or even between" bodies; `Physics/Utilities/Collide/ShapeUtils/ShapeSharing/hkpShapeSharingUtil.h`: cloned shapes become instanced ones). A vanilla capture would settle it: memory or shape-object count for many placements of one mesh against few (#7726) | One shape per shape key | Per-placement copies | A shared shape mutated for one placement moves every sharer → shapes are immutable after build, MRS-COL-002, MRS-COL-005 |
| 6 | — | Clips are built on first need | The load-order preload | An actor stands in the wrong pose for a moment → MRS-ANM-002 |
| 7 | — | Dead roles are not uploaded | Uploads nothing samples | A later shader reads a role and samples the fallback → MRS-TEX-001 |
| 8 | — | Freed memory is returned after loads, when turned on | Allocator retention | The return raises the worst frame: A11 failed at every placement measured ([Memory Budget § Memory report](../engine/memory-budget.md#memory-report)) → off by default (MRS-ALC-001) until MRS-ALC-002's bound holds |
| 9 | — | Caches that outlive a cell are capped | Unbounded retention | A cap evicts something needed again and the next visit hitches → MRS-GRW-004 names each cap |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

The mechanisms are shared engine and parser code and carry no per-game branch
past the translation boundary.

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes, wave 1 | Shares the record index, geometry pools, collision and upload paths |
| Fallout 3 | yes, wave 1 | As Oblivion |
| Fallout: New Vegas | yes, wave 1 | Measured; reference title, interior and exterior budgets, and the session soak |
| Skyrim (LE / SE / AE) | yes, wave 1 | Measured; interior budget on SE |
| Fallout 4 | yes, wave 1 | Measured; the largest peak RSS of the measured interiors |
| Fallout 76 | n/a | No cell loader ([Game Compatibility](../engine/game-compatibility.md)), so no loaded world to budget |
| Starfield | yes, wave 2 | Interiors only (MRS-NG-007); its performance runs wait for the owner (Q7) |

### 7.2 Acceptance

Every number is taken in the reference configuration:

| Setting | Value |
|---|---|
| Build | release; `--bench-frames 300 --bench-hold`, `BYRO_DEBUG_SERVER=1` |
| Settings | an isolated file through `BYROREDUX_SETTINGS_PATH` |
| Upscaler and window | `--upscaler fsr3`, 1280×720 (the defaults) |
| Ray quality tier | 3 (`--rt-test-ray-quality-tier 3`, pinned in `mem-residency.sh`) |
| Texture streaming | off, set in the isolated file (the engine default is Auto), except A10 and the streaming arm of A15 |
| Camera | pinned `--camera-pos` / `--camera-forward` |
| Control | the outgoing commit built and run in the same session ([ROADMAP § How to run a bench](../../ROADMAP.md#how-to-run-a-bench)) |
| Clean run | no other engine instance running, and the rest of the machine under three cores on average over the run, as A11's runs were ([Memory Budget § Memory report](../engine/memory-budget.md#memory-report)) |

The driver is [`mem-residency.sh`](../smoke-tests/mem-residency.sh), indexed
in the smoke-test README. No game data is checked in. A budget run (A1–A3,
A10) whose `VmSwap` is ever non-zero is not a pass, because its resident
figures read low; the soak counts swap in its sum instead (§2).

| # | Scenario | Data | Passes when |
|---|---|---|---|
| A1 | Interior budgets | FNV `GSProspectorSaloonInterior`, Skyrim SE `WhiterunBanneredMare`, FO4 `MedTekResearch01` | peak RSS and RSS after load at or under budget (MRS-G-001) |
| A2 | Exterior budget | FNV `WastelandNV` 0,0, default radius | as A1; host geometry pool bytes zero (MRS-G-002) |
| A3 | Other wave 1 titles | Oblivion `AnvilHeinrichOakenHallsHouse`, FO3 `MegatonPlayerHouse` | peak RSS no higher than the Phase 0 baseline; A6 and A7 pass |
| A4 | Unit contracts | `cargo test`: the tests named in §5 | all pass |
| A5 | Record parity | each wave 1 master | the MRS-IDX-005 digest equals the HEAD control |
| A6 | Collision parity | every A1–A3 scene, with the MRS-TEL-004 command | MRS-COL-004, MRS-COL-005 and MRS-G-003 hold |
| A7 | Image parity | every A1–A3 scene, `screenshot` on the change and twice on the control | pixel delta within the delta between the two control runs |
| A8 | Unload returns memory | `docs/smoke-tests/m-exteriors.sh fnv soak` and `fo4 soak`, on the change and the control | no owner fails that passes on the control; collider bytes and geometry pool bytes return to baseline each cycle |
| A9 | Doors and quests across unloaded cells | FNV: `docs/smoke-tests/door-runtime.sh fnv` and `fnv-vcg02-route.sh`, on the Phase 6 build and the control | no assertion fails that passes on the control |
| A10 | Cydonia (wave 2) | Starfield `citycydoniamainlevel`, texture streaming on | reaches `bench-hold`; peak RSS and process VRAM at or under budget (MRS-G-005) |
| A11 | Allocator return | `m-exteriors.sh fnv soak` with `BYROREDUX_ALLOC_RETURN=1` and without, at least three clean runs each | durations logged; the return is on by default only if frame times stay within the range of the control runs (MRS-ALC-001…003) |
| A12 | Record sizes | `esm_dim8_bench --memory` and `--land` on each wave 1 master, and a locator timing mode (new, Phase 6) | MRS-IDX-003, MRS-IDX-007 and MRS-IDX-008 hold; MRS-IDX-011's table is published |
| A13 | Geometry rebuild | `m-exteriors.sh fnv boundary`, once normally and once with the MRS-GEO-003 switch; the census on A2's scene | the rebuild log shows the device copy in the normal run and the read-back with the switch (MRS-GEO-002); MRS-GEO-003, MRS-GEO-005 and MRS-GEO-007 hold |
| A14 | Queue and clips | every A1–A3 scene | peak queued bytes within MRS-UPL-001; no logged frame-thread clip build over MRS-ANM-002's bound |
| A15 | Session growth | 30-minute `p5-soak.sh fnv`, streaming off and on | MRS-GRW-001 columns present; MRS-GRW-003 holds in both arms; every cache in the Memory Budget § Session growth table has a cap or bound, and a `mem:` column where MRS-GRW-004 requires one |
| A16 | No unloaded world | FO4 `MedTekResearch01`; Starfield `aaaMarkers` in wave 2 | MRS-G-007 holds |

---

## 8. Metrics

The per-scene headline numbers (peak RSS, RSS after load, process VRAM, soak
growth) are in
[ROADMAP § Memory residency](../../ROADMAP.md#memory-residency). The per-owner breakdown goes in
[Memory Budget](../engine/memory-budget.md). Each number carries its repro
command.

| Metric | Definition | Granularity |
|---|---|---|
| Peak RSS | `VmHWM` over the run | per scene |
| RSS after load | `VmRSS` at `bench-hold` | per scene |
| Process VRAM | NVML per-process used memory at `bench-hold` | per scene |
| Owner bytes | bytes charged to each §3.1 owner | per scene, per owner |
| Unattributed share | (RSS after load − Σ owner bytes) ÷ RSS after load | per scene |
| Owner coverage | Σ owner bytes ÷ live heap, in a `dhat-heap` build | per scene |
| Session growth ratio | mean `VmRSS + VmSwap` of the last ten soak cycles ÷ that of cycles 11–20 | per soak arm |
| Shape sharing ratio | physics shapes held ÷ distinct shape keys | per scene |
| Peak queued upload bytes | high-water of the texture upload queue | per scene |
| Parse peak | (peak RSS − RSS after parse) ÷ file size | per master |
| Locator lookup | maximum time to resolve one reference | per master |

---

## 9. Delivery sequence

Each phase is measured before the next starts.

**Phase 0 — Baseline and decide (no engine code).** Check in
`docs/smoke-tests/mem-residency.sh`; re-measure §3.2 on every wave 1 scene in
the reference configuration, Oblivion and Fallout 3 included; re-run the
30-minute soak with streaming off; add the census modes to `esm_dim8_bench`,
which is a measurement example and not engine code (MRS-IDX-011, the
`PlacedRef` census, stored `LAND` sizes); close the **Phase 0: verify** items;
the owner answers §10; write the design sections for the memory report,
session growth, the geometry-pool replacement and the locator. Exit: the
script, the baseline table and the four sections are checked in, and every §10
item is **Decided**.

**Open at HEAD (2026-12-04, `359e65b1c`).** The script, the baseline table and
the four design sections are checked in, and every §10 item is **Decided**.
§6 row 5 records that no source was found (revision 8, #7726): sharing is an
engine choice. #7716 is open.

**Phase 1 — Report, attribution and cheap returns.** MRS-TEL-001…006,
MRS-ALC-001…003, MRS-IDX-001, MRS-UPL-001/002, MRS-GRW-001/002. Exit: a `mem:`
line on every A1–A3 scene with the unattributed share published; per-owner
profiles from MRS-TEL-005; the growth split published; A11 passes. The wave 1
budgets are then added by revision, per Q1.

**Open at HEAD (2026-12-09, `480aef153`).** Every Phase 1 requirement is
built (`0def84e78`; the soak's growth split `15313481a`, the opt-in return
`b1641f516`). The exit's measurements are published in
[Memory Budget § Memory report](../engine/memory-budget.md#memory-report): the
`mem:` line and its unattributed share on every A1–A3 scene, the per-owner
profiles (MRS-TEL-003 met), and the growth split
([§ Session growth](../engine/memory-budget.md#session-growth)). A11 failed its
bound, and with the return off by default its pass rule holds. Row 12's report
counts the emissive map of a material that authors no emission, Starfield's
parked ones among them. Process VRAM is NVML's per-process figure (Q9), which
the `mem:` line and the per-load marks read since revision 13. The exit is met
and #7717 is closed; the next revision sets the wave 1 budgets (Q1).

**Phase 2 — Session growth.** MRS-GRW-003/004, with fixes for whatever Phase 1
attributes. Exit: A15 passes, or the remaining growth is published with the
owner that holds it.

**Met (2026-12-09, `f2cac5a04`).** The growth fix landed ahead of Phase 1
(#7718, `a3dd81d12`). MRS-GRW-003's gate is built and A15 passes: both arms
hold the Q8 bound, and the `mem:` columns are present
([Memory Budget § A15](../engine/memory-budget.md#a15-2026-12-09)). MRS-GRW-004
holds as revision 15 words it: every structure whose bound moves with the
session has its `mem:` field, and the five caches bounded by a constant have
their bound in the table. #7718 is closed.

**Phase 3 — Compact records.** MRS-IDX-002…005. Exit: A5 passes on every wave
1 master and the record-index owner bytes are published against Phase 1.

**Met (2026-12-09).** MRS-IDX-005's digest is built
(`ab9fcff28`, [Memory Budget § Record parity](../engine/memory-budget.md#record-parity-mrs-idx-005-a5)),
`PlacedRef` is 56 bytes (MRS-IDX-002) and terrain is held as the stored `LAND`
record, decoded on demand (MRS-IDX-003, -004): held terrain equals the stored
bytes on all five masters, and the record digest is equal to the control on all
five after each change (A5). The live heap after parse falls by 321 to 947 MiB
([Memory Budget § Index by category](../engine/memory-budget.md#index-by-category)).

**Phase 4 — Shared shapes and deferred clips.** MRS-COL-001…005,
MRS-ANM-001/002. Exit: A6 passes and the collision and clip owner bytes are
published against Phase 3.

**Met (2026-12-09).** Placements of one shape key share one set of physics
shapes (MRS-COL-001…003, `70251a454`), and A6 holds on all six scenes: the
`spawn-probe:` line, collider count and ground height equal the HEAD control,
the trimesh flags are unchanged, and the shapes the bodies hold equal the keys
the cache built ([Memory Budget § Collision parity](../engine/memory-budget.md#collision-parity-and-shapes-mrs-col-004--005-mrs-g-003-a6)).
An archetype idle clip is built when an actor first needs it (MRS-ANM-001): a
build's archive reads and decodes run on a worker and only the conversion runs
on the frame thread, which logs both durations (MRS-ANM-002; [Memory Budget §
Archetype idle clips](../engine/memory-budget.md#archetype-idle-clips-mrs-anm-001--002-a14)).
The owner bytes against Phase 3: collider bytes on FO4 `MedTekResearch01`
183.7 → 31.9 MiB, `idle_clips` 115.9 → 0.8 MiB.

**Phase 5 — Geometry and textures.** MRS-GEO-001…007, MRS-TEX-001. Exit: A1,
A2, A3, A7, A8, A13, A14 and A15 pass, or the shortfall per scene is
published with the owner that holds it.
Closed at revision 20: the geometry pools (MRS-GEO-001…007) and the dead
texture roles (MRS-TEX-001; MRS-TEX-002's emissive slot is not bound, its
measurement stays with Phase 7) are built, and the exit is met with the
shortfalls published with their owners
([Memory Budget § Phase 5 exit measurement](../engine/memory-budget.md#phase-5-exit-measurement-2026-12-09)).

**Phase 6 — Records on demand.** MRS-IDX-006…010, entered per Q2. Exit: A4,
A5, A9, A12 and A16's wave 1 scene pass.
Sliced as the owner chose (2026-12-09), the locator first. Slice 1 is built at
revision 21: the locator and its decode, proven on every wave 1 master and
Starfield before any cell releases a reference ([Memory Budget § Phase 6 slice
1](../engine/memory-budget.md#phase-6-slice-1-the-locator-2026-12-09)). Slice 2
moves the whole-index walkers off held references (MRS-IDX-009) and slice 3
releases the cells (MRS-IDX-006, -010, MRS-G-007) and measures the exit.
Revision 22 builds slice 2 and the release and off-thread decode of slice 3
([Memory Budget § Phase 6 slices 2 and
3](../engine/memory-budget.md#phase-6-slices-2-and-3-cells-release-2026-12-13));
Revision 23 prints MRS-G-007's `mem:` line ([Memory Budget § Memory
report](../engine/memory-budget.md#memory-report)). Revision 24 measures the
exit ([Memory Budget § Phase 6 exit
measurement](../engine/memory-budget.md#phase-6-exit-measurement-2026-12-14)):
A4, A5, A12 and A16's count pass, and A9 shows no failure the control does not
share.
Closed at revision 25: MRS-IDX-006…010 and MRS-G-007 are built, the owner
accepted pack-in template cells staying held (Q10) and approved `memmap2`
(Q11), and the exit is met. A9's quest route fails on the control too, before
it leaves the saloon, so it did not exercise the route beyond it.

**Phase 7 — Starfield (wave 2).** Follows Phases 4 and 6, and needs the
[Texture Streaming PRD](texture-streaming.md)'s streaming on Starfield for
A10. MRS-TEX-002. Exit: A10 and A16's Starfield scene are run and their
numbers published, passing or not.
Met (2026-12-15, #7723). Both scenes ran through `mem-residency.sh` at
`3ad59532e` and their numbers are published
([Memory Budget § Phase 7 exit measurement](../engine/memory-budget.md#phase-7-exit-measurement-2026-12-15)):
Cydonia reached `bench-hold` with streaming on at 5,443 MiB peak RSS and
3,858 MiB process VRAM against 8,192 / 4,096, swap 0 (MRS-G-005); MRS-TEX-002
holds (both named tests pass and both scenes read
`dead_texture_roles_mib=0.0`); and `aaaMarkers` reads `placed_refs_other=0`
with RSS after load 2,709 MiB, 988 MiB below the superseded draft's
3,697 MB baseline (A16). Phase 0's index table published no Starfield share,
so the older "Phase 0 share" wording names no published figure.

---

## 10. Decisions required

1. **Q1 — How and when budgets are set.** Recommended: set the wave 1 budgets
   after Phase 1, from the reference-configuration baseline and the per-owner
   profiles, as two figures per scene (peak RSS and RSS after load), added by
   a revision you approve; adopt the Starfield figures of §4.1 now. They leave
   a 16 GB machine room for the system and match the engine's VRAM budget in
   [Memory Budget](../engine/memory-budget.md). Alternative (a): adopt revision
   1's wave 1 targets now (1,280, 1,536, 2,304 and 3,072 MiB peak). Phases 1–2
   then have figures to aim at, but none is supported: two have no estimate,
   and without the allocator return, which cannot lower a peak already
   reached, the other two estimates land at 2,326 and 3,362 MiB. Alternative
   (b): set no RSS budgets and only publish numbers; MRS-G-001 is then
   withdrawn.
   **Decided** (2026-12-03): as recommended. Wave 1 figures follow Phase 1 by
   revision; the Starfield figures stand.

   What is known about each change's effect, estimated and not measured:

   | Change | FO4 interior | FNV exterior | Lowers RSS after load | Lowers load peak |
   |---|---|---|---|---|
   | Allocator return | 75 MiB | 500 MiB | yes | no |
   | Raw navmesh bodies | 126 MiB | not estimated | yes | yes |
   | Compact references | 390 MiB | 115 MiB | yes | yes |
   | Terrain on demand | under 342 MiB | under 354 MiB | yes | yes |
   | Host geometry pools | 50 MiB | 600 MiB | yes | depends on the design |
   | Bounded upload queue | none | not estimated | no | up to the 660 MiB queued on FO4 |
   | Shared collision, deferred clips | not estimated | not estimated | yes | yes |
2. **Q2 — When to stop holding unloaded cells' references.** Recommended:
   compact records first (Phase 3), then build the locator in Phase 6. It is
   the largest and riskiest change, and compaction removes much of its saving
   on wave 1. Alternative (a): build it only if a budget is missed.
   Alternative (b): never; MRS-IDX-006, MRS-IDX-007, MRS-IDX-009, MRS-IDX-010
   and MRS-G-007 are then withdrawn.
   **Decided** (2026-12-03): as recommended: compact first, the locator in
   Phase 6.
3. **Q3 — Geometry rebuild when both generations do not fit.** Recommended:
   read the surviving ranges back to host memory for that rebuild only, then
   free them. The path already stalls, and no card pays a permanent copy.
   Alternative (a): keep the host pools only on devices whose budget cannot
   fit the rebuild; those machines see no saving. Alternative (b): keep the
   host pools everywhere and withdraw MRS-GEO and MRS-G-002.
   **Decided** (2026-12-03): as recommended: read back for that rebuild only.
4. **Q4 — Allocator.** Recommended: keep the system allocator and return free
   memory after loads (MRS-ALC-001). Alternative: replace the global
   allocator. That adds a dependency, and its behaviour per supported platform
   (**Phase 0: verify** from its documentation) needs its own measurement
   before it can be chosen.
   **Decided** (2026-12-03): as recommended: keep the system allocator.
   Revised by the owner (2026-12-05, revision 9): the system allocator stays,
   and the return after loads is off by default because A11 failed
   (MRS-ALC-001).
5. **Q5 — Collision.** Recommended: share one shape per shape key and keep
   today's build flags, so collision is identical. Alternative (a): also drop
   `ORIENTED` and `FIX_INTERNAL_EDGES` on fallback trimeshes; parry builds
   pseudo-normals under either (parry3d 0.31.1,
   `src/shape/trimesh.rs:811-813`), and `crates/physics/src/config.rs` records
   why both are set. Alternative (b): build colliders only near the player and
   active bodies; memory then scales with what is near, but distant physics
   needs its own radius.
   **Decided** (2026-12-03): as recommended: share per shape key, build flags
   unchanged.
6. **Q6 — Textures for roles no shader reads.** Recommended: resolve and
   upload a role only while a shader reads it, Starfield emissive maps
   included. This revises the Fallout 4 upload decision recorded in
   `crates/renderer/src/vulkan/material.rs`, and the test
   `cdb_emissive_settings_are_parked_not_forwarded_raw`, which today asserts
   the emissive map stays bound. Alternative: wire the Starfield emissive
   colour now, a look change with its own calibration problem (#5283, #5503).
   **Decided** (2026-12-03): as recommended: a role is uploaded only while a
   shader reads it.
7. **Q7 — Starfield timing.** Recommended: wave 2, run only when you ask. On
   2026-11-26 you put Starfield compatibility ahead of its performance gates.
   Alternative: put Cydonia in wave 1, which moves Phase 6 ahead of Phase 3.
   **Decided** (2026-12-03): as recommended: wave 2, run only when the owner
   asks.
8. **Q8 — The session growth bound.** Recommended: the last ten cycles' mean
   RSS at most 1.10 times the mean of cycles 11–20. The 2026-11-29 run reads
   1.28, so it would fail today, and neighbouring ten-cycle means in that run
   differ by up to about 8 %. Alternative (a): keep `p5-soak.sh`'s 1.5 times a
   warm-up reading, which has passed runs that were still growing. Alternative
   (b): set the bound after Phase 1 has attributed the growth; MRS-G-006 has no
   pass rule until then.
   **Decided** (2026-12-03): as recommended: 1.10 times the mean of cycles
   11–20.
   **Restated** (2026-12-04, revision 7, review round 2): both means are of
   resident plus swapped memory (§2). A run before the #7718 fix passed the
   soak while part of the process was swapped out
   ([Memory Budget § Session growth](../engine/memory-budget.md#session-growth)).
9. **Q9 — Which reading is process VRAM.** Phase 1 recorded both on every
   acceptance scene, and they differ by a systematic margin
   ([Memory Budget § Memory report](../engine/memory-budget.md#memory-report)).
   Recommended: keep §2's definition, NVML's per-process used memory, and have
   the `mem:` line and the per-load marks read it in the engine; the published
   baselines were taken with it. Alternative: the engine's `VK_EXT_memory_budget`
   `heapUsage`, which every Vulkan device reports, but which is a device-wide
   figure, not the process's, and would restate every published VRAM number.
   **Decided** (2026-12-09): NVML is the definition.
10. **Q10 — Pack-in template cells.** Recommended: keep their references held
    and count them apart. A pack-in is instanced wherever a `PKIN` is placed,
    on the frame thread, so releasing them would read them back from the plugin
    at each placement; they take 2.0 MiB on FO4 `MedTekResearch01`.
    Alternative: release them like other cells and pay that read.
    **Decided** (2026-12-14): as recommended; MRS-IDX-006 and MRS-G-007 are
    reworded.
11. **Q11 — The memory-mapping dependency.** MRS-IDX-008 is met by mapping the
    plugin file and releasing the pages behind the walk, through `memmap2`
    (added in `8f082597c`; the lock file already carried it through other
    crates). Recommended: approve it. Alternative: remove it, and the parse
    holds the plugin whole again, about 1.0 times the file size above RSS after
    it against MRS-IDX-008's 0.25, until another reader replaces it.
    **Decided** (2026-12-14): `memmap2` is approved.

---

## 11. Document map

| Need | Go to |
|---|---|
| Ceilings and the per-subsystem ledger | [Memory Budget](../engine/memory-budget.md) |
| Record index sizes per master | [Memory Budget § ESM Index](../engine/memory-budget.md#esm-index-cpu-side), [ESM Records § `EsmIndex`](../engine/esm-records.md#esmindex) |
| Cell references and the reverse index | [ESM Records § Cell tier](../engine/esm-records.md#cell-tier) |
| Geometry pool caps and rebuild | [Memory Budget § Mesh Registry](../engine/memory-budget.md#mesh-registry), [§ Global geometry SSBO rebuild](../engine/memory-budget.md#global-geometry-ssbo-rebuild-3298--3463) |
| Collision policy and shape mapping | [PHYSAL](../engine/physal.md), [Physics § Shape mapping](../engine/physics.md#shape-mapping), [§ Packed-Havok geometry fallbacks](../engine/physics.md#packed-havok-geometry-fallbacks) |
| Terrain and navmesh consumers | [EXAL](../engine/exal.md), [Navmesh Pathfinding](../engine/navmesh-pathfinding.md) |
| Texture queue and streaming | [Memory Budget § Texture Registry](../engine/memory-budget.md#texture-registry), [Texture Streaming](../engine/texture-streaming.md) |
| Recorded soaks and the Cydonia run | [Texture Streaming § Soaks](../engine/texture-streaming.md#123-soaks-a9-a10), [§ Not met](../engine/texture-streaming.md#125-not-met) |
| Clips | [Animation § Clip data model](../engine/animation.md#clip-data-model) |
| Material roles | [NIFAL](../engine/nifal.md), [Material Abstraction](../engine/material-abstraction.md) |
| The earlier Starfield measurements | [Starfield Memory Efficiency PRD](starfield-memory.md) |
| Live milestone state | [ROADMAP.md](../../ROADMAP.md) |

Where the superseded draft's items went:

| Superseded | Here |
|---|---|
| SFM-G-001, -002 | MRS-G-005 |
| SFM-G-003, -005 | MRS-G-003, MRS-G-004 |
| SFM-G-004 | MRS-G-007, A16 |
| SFM-NG-005, -006 | MRS-NG-008, MRS-NG-007 |
| SFM-TEL-001…004 | MRS-TEL-001…004 |
| SFM-COL-001…005 | MRS-COL-001…005 (widened to authored shapes) |
| SFM-IDX-001 | MRS-IDX-011 |
| SFM-IDX-002…005 | MRS-IDX-006, -008, -007, -009 |
| SFM-IDX-006, -007 and its parse-peak scenario | §8, MRS-IDX-007, A12 |
| SFM-TEX-001, Q4 | Non-goal MRS-NG-001 |
| SFM-TEX-002, -003 | MRS-TEX-001, -002 |
| SFM-TEX-004 | Dropped; the Asset Preprocessing PRD measures its own input |
| SFM Q2 | Q5 alternative (b) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-03 | First draft: the Starfield draft widened to every title, with 2026-12-03 measurements | — |
| 2 | 2026-12-03 | Review round 1 folded in: budget basis, session growth (owner: in scope), Cydonia correction, HEAD claims, dropped Starfield items, acceptance coverage, testability | claude: revise |
| 3 | 2026-12-03 | Owner decided Q1–Q8, each as recommended | — |
| 4 | 2026-12-03 | PROPOSED → APPROVED | owner: approved |
| 5 | 2026-12-03 | APPROVED → ACTIVE: tracking #7715, phases #7716–#7723 | — |
| 6 | 2026-12-03 | Phase 0 results: verify items recorded (walkers, greyscale upload, allocator trim blocking, `LAND` sizes, §6 rows 1 and 5), walker list corrected, design links added, the Phase 0 soak added to §3.3; no requirement changed | — |
| 7 | 2026-12-04 | Review round 2 folded in: session-growth cause and fix, Phase 0 deliverables and baselines, §6 row 5 and glibc sourcing, MRS-G-007 and -GRW-004 restated, swap counted (§2, G-006, GRW-003, Q8), requirements stated outright, missing observables and acceptance checks, phase status, copied soak table replaced by links | claude: revise |
| 8 | 2026-12-04 | §6 row 5 (#7726): no source found for per-placement collision instancing, sharing recorded as an engine choice; no requirement changed | — |
| 9 | 2026-12-05 | A11 failed (the return raised the FNV soak's worst frame by 7–12 ms at every placement measured): MRS-ALC-001 makes the return opt-in and limits it to loads behind the cover, MRS-ALC-002 makes A11's bound the condition for turning it on by default; §3.1 row 1's disposition, §6 row 8, A11 and Q4 follow. The disposition change reopens review | claude: revise |
| 10 | 2026-12-07 | §7.2 reference configuration: texture streaming stays off but is no longer the engine default (Texture Streaming decision Q6 applied, #6629), so `mem-residency.sh` sets it. No requirement changed | — |
| 11 | 2026-12-09 | Review round 3 folded in: Phase 1 shipped state (MRS-TEL-001, -005, -GRW-001, §3.1 rows 1, 2 and 10, §3.3, §9 Phase 1 status), #6632 closed (§3.3, A8), MRS-ALC-001 split into ALC-001 and a new ALC-003 with the A11 result moved to §6 row 8 as a link, A11's route and the clean-run rule (§7.2), Phase 1 exit and the Q1 budget revision | claude: revise |
| 12 | 2026-12-09 | §9 Phase 1 status: row 12's report counts the emissive map of a material that authors no emission (#7717), which closes the Starfield item; no requirement changed | — |
| 13 | 2026-12-09 | Owner decided Q9 (added this revision): process VRAM is NVML's per-process figure, which the `mem:` line and per-load marks now read; §9 Phase 1 exit met, #7717 closed | — |
| 14 | 2026-12-09 | Phase 2 status: MRS-GRW-003 gate shipped, A15 run (both arms pass Q8), MRS-G-006 met under the gate; MRS-GRW-004 built except five constant-bounded caches' `mem:` fields (#7718); no requirement changed | — |
| 15 | 2026-12-09 | Owner reworded MRS-GRW-004: a cache bounded by a constant in the code needs no `mem:` field; A15's last condition follows. §9 Phase 2 exit met, #7718 closed | — |
| 16 | 2026-12-09 | Phase 3 status: MRS-IDX-005's digest built, MRS-IDX-002 met (`PlacedRef` 488 → 56 bytes, digest equal on all five masters); MRS-IDX-002's "Today it is 488" becomes the before/after; terrain (IDX-003, -004) open; no requirement changed | — |
| 17 | 2026-12-09 | Phase 3 exit met: MRS-IDX-003 and -004 (terrain held as the stored `LAND` record, equal to the stored bytes on all five masters, digest equal), MRS-IDX-005 and -002 as in revision 16, the owner bytes published; no requirement changed | — |
| 18 | 2026-12-09 | Phase 4 exit met: MRS-COL-001…005 and MRS-G-003 (one physics shape per shape key, `CollisionShape` holds shared buffers, a shared shape is released with its last body, trimesh flags and the `spawn-probe:` line equal the control on all six scenes, A6) and MRS-ANM-001/002 (an archetype idle clip is built when an actor first needs it, its reads and decodes on a worker, the frame thread's part logged; A14), the owner bytes published; §3.1 row 11 describes the built state; the rows 16 and 17 of this log, which sat in §3.1's table, are moved here; no requirement changed | — |
| 19 | 2026-12-09 | Phase 5 slice 1 (geometry pools, #7721) built: MRS-GEO-001…007 (the host holds only the unflushed tail; a rebuild copies between device buffers or, per Q3, reads back through one reused host buffer and logs `geometry rebuild: path=… device_copy_bytes=… host_upload_bytes=… readback_bytes=… host_bytes_held=…`; sharing and the census compare SHA-256 records taken in the tail, so the 64-bit fingerprint only nominates candidates). §3.1 row 8 describes the built state. Measured on FNV `WastelandNV` 0,0 against HEAD: host geometry pools 954.2 → 0.0 MiB, RSS after load 3408 → 2767 MiB, peak 3943 → 3285 MiB, VRAM, entities and textures equal, the 27 `geometry-census` lines identical. The boundary route (A13) in three control and three change runs: `frame_p50` 16.9–17.5 vs 17.1–17.3 ms, `frame_p95` 21.2–21.5 vs 20.5–20.9 ms; the engine prints p50, p95 and max, so MRS-GEO-005 is read on p95 (a p99 key is not added). The frame differs from the control by the ground-cover noise a control pair already shows (RMSE 0.026 against 0.025); the read-back switch run equals a device-copy run (RMSE 3e-4). Slice 2 (MRS-TEX-001) and the exit measurement are open; no requirement changed | — |
| 20 | 2026-12-09 | Phase 5 closed (#7721). MRS-TEX-001: a spawn resolves none of the four roles whose sampling is static; `map_secondary_texture_handles` asks `role_is_sampled`, the table §3.1 row 12 already counted with, so the gate and the telemetry cannot drift (test `dead_roles_are_not_resolved`). Starfield's emissive map is not bound while its settings are parked (test `cdb_emissive_settings_are_parked_not_forwarded_raw`); MRS-TEX-002's measurement stays with Phase 7. §3.1 row 12 describes the built state. A rebuild step now packs runs up to the chunk size: one step per surviving run held the FO4 soak's baseline 1 417 TLAS instances short and slowed the boundary settle by 40 ms (test `many_small_runs_share_steps`). Exit measured on six scenes against the parent commit: host geometry pools read 0.0 on all six (A2); FNV exterior RSS after load falls 577–599 MiB; A7 inside the control spread on every scene; A13 `frame_p95` 20.6–20.9 against 20.4–20.6 ms; A14 equal; A8 passes on FNV, FO4's `physics_bodies` growth fails the same way on the control; A15 streaming off passes (153 cycles, Q8 0.963). Shortfalls published with owners: FNV interior peak about 130 MiB and the A15 plateau 0.3–0.5 GiB above the control, both freed heap with the live heap equal (allocator return, MRS-ALC-001/002); A15 streaming on not measured under host load; A1 and A3 read as numbers until the Q1 budgets are set; no Starfield scene. No requirement changed | — |
| 21 | 2026-12-09 | Phase 6 slice 1 (#7722) built: the locator (MRS-IDX-007's one reverse index). A placed reference carries a `RefSource` (plugin index + record offset); `ParseOptions::backing` registers the plugin's decoder; `locate_refr` returns the reference borrowed while its cell holds it and decoded from the plugin file once the cell has released it (`release_cell_references`); the decode is the walker's own, extracted, plus Starfield's unit lift. Every placed reference of Oblivion, Fallout 3, New Vegas, Skyrim SE, Fallout 4 and Starfield (7.2 million) decodes again equal to the one the walk read (`esm_dim8_bench --locator`); a lookup on a released cell takes 6.5–7.8 µs on average and under 12 µs at p99 on every master, with a maximum under 0.76 ms in the reported runs (two earlier Starfield runs under heavier load had a few lookups up to 2.1 ms, and one record is slow on repeat); the locator holds 12–89 MiB. Nothing releases yet, so RSS is unchanged; MRS-IDX-006, -008, -009, -010 and MRS-G-007 are open. No requirement changed | — |
| 22 | 2026-12-13 | Phase 6 (#7722): MRS-IDX-009 (the walks over every cell read placement facts built at parse time), MRS-IDX-006 (the shared parse releases unloaded cells' references, and every cell load reads them back) and MRS-IDX-010 (the cell-stream worker decodes an incoming cell's references) built, fixing #8035, #8037 and #8040. Departure from MRS-IDX-006's wording: pack-in template cells stay held (prefabs; at most 2.2 MiB on FO4), as do load doors, map and audio markers, which are persistent on every wave 1 master. On FO4 `MedTekResearch01` the index's references go 206.6 → 37.2 MiB and, with the allocator return on, RSS after load falls about 150 MiB; with it off RSS does not move. MRS-G-007's `mem:` line, A16 and the Phase 6 exit are open. No requirement changed | — |
| 23 | 2026-12-14 | Phase 6 (#7722): MRS-G-007's `mem:` line built (#8048). The index's placed references print split per reference into persistent, pack-in prefab, other (bytes and a count, `placed_refs_other`) and released, with the locator's bytes as their own field; the loaded-cell share reads 0 because the shared index is immutable and a load reads its references into the job that spawns them. Wording to settle with the owner: the line shows pack-in template cells apart from the count MRS-G-007 wants at zero. A16 and the Phase 6 exit are open. No requirement changed | — |
| 24 | 2026-12-14 | Phase 6 (#7722) exit measured at `a2c606043` against `31f79854d`: A4, A5 (digests equal once two later, unrelated parser changes are taken out), A12 (MRS-IDX-003, -007, -008) and A16 (`placed_refs_other=0`) pass; A9's door gate passes and its quest route fails identically on both builds before it leaves the saloon. Open for the owner: pack-in template cells held against MRS-IDX-006 and MRS-G-007 as worded, and no recorded approval for `memmap2` (#8052). No requirement changed | — |
| 25 | 2026-12-14 | Owner decided Q10 and Q11 (added this revision): pack-in template cells stay held and are counted apart, and `memmap2` is approved (#8052). MRS-IDX-006 and MRS-G-007 are reworded to admit the template cells. §9 Phase 6 exit met, #7722 closed | owner: approved |
| 26 | 2026-12-15 | Phase 7 (#7723) exit measured at `3ad59532e`: Cydonia reaches `bench-hold` with streaming on at 5,443 MiB peak RSS and 3,858 MiB process VRAM against 8,192 / 4,096, swap 0 (MRS-G-005); MRS-TEX-002 holds (both named tests pass, `dead_texture_roles_mib=0.0`); and `aaaMarkers` reads `placed_refs_other=0` with RSS after load 2,709 MiB, 988 MiB below the superseded draft's 3,697 MB baseline (A16). The Phase 0 index table published no Starfield share. §9 Phase 7 exit met; no requirement changed | — |
