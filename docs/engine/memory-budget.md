# Memory Budget

Where VRAM and RAM go, what the ceilings are, and how each subsystem
handles overflow. The dev GPU is an RTX 4070 Ti (12 GB); the RT-minimum
target is 6 GB. Constants are verified against source; byte math is shown.

---

## Memory report

**Built** ([Memory Residency PRD](../prd/memory-residency.md) Phase 1, #7717):
`byroredux/src/memory_report/`.

**Line.** One `mem:` line, printed after the `bench:` summary of every
`--bench-frames` run and on demand by the `mem` console command, from one
formatter (`MemoryReport::line`). In order:

```text
mem: rss_mib peak_rss_mib swap_mib vram_mib vram_heap_usage_mib alloc_free_mib alloc_in_use_mib
     unattributed_mib unattributed_share last_return_ms last_return_drop_mib
     live_heap_mib peak_upload_queue_mib placed_refs_other owner_coverage
     <owner>_mib=…:<disposition> …
```

(one line in the output, each field `key=value`). A value nobody measured prints
`?`. `<disposition>` is `needed`, `deferrable` or `dupdead`, the three of the
PRD's §3. The owners are the rows of its §3.1, in row order: `navmesh_bodies`,
`placed_refs_loaded`, `_persistent`, `_prefab`, `_other`, `_released`,
`record_locator`, `terrain_records`, `other_records`, `plugin_bytes`,
`walker_tables`, `geometry_pools`, `collision`, `upload_queue`, `idle_clips`,
`dead_texture_roles`, `material_index`, `other`. The one field before them that
is a count, not a byte figure, is `placed_refs_other` (below). `p5-soak.sh`
writes the same keys, without the disposition, as `soak.csv` columns
(MRS-GRW-001).

Two continuation lines follow the `mem:` line in the bench output and in the
`mem` command's reply, and the soak turns their fields into columns too.
`mem.other:` gives row 14's parts in MiB: `ecs_storage`, `nif_import_cache`,
`scene_import_cache`, `audio_caches`, `archive_tables`, `string_pool` and
`handle_slot_tables`. `mem.caches:` gives entry counts, not bytes, for the four
caches keyed by content whose values carry no heap accounting:
`actor_graph_entries`, `object_graph_entries`, `decompiled_pex_entries` and
`object_sequence_entries` (MRS-GRW-004, § Session growth).

**Collection** walks the index and the world, so it runs only for the line and
the command, never on the per-frame telemetry cadence. With no renderer (a
console command before the device exists), the GPU-side readings come from the
last `OwnershipTelemetry` snapshot, which gained `geometry_pool_bytes` and
`upload_queue_bytes`.

**Placed references and the locator** (MRS-G-007, Phase 6). The index's
references are split per reference, not per cell kind:

| Field | What it counts |
|---|---|
| `placed_refs_loaded_mib` | 0 by design. The index is immutable once shared, so a cell load reads its references into the job that spawns them and the index never holds them |
| `placed_refs_persistent_mib` | Persistent references wherever they are, and everything in a worldspace's persistent cell |
| `placed_refs_prefab_mib` | Non-persistent references of pack-in template cells |
| `placed_refs_other_mib`, `placed_refs_other` | Non-persistent references held for any other reason, as bytes and as a count. MRS-G-007 wants the count at zero |
| `placed_refs_released_mib` | The 16-byte `ReleasedRef` entries a release leaves behind |
| `record_locator_mib` | The locator's own heap (`EsmCellIndex::locator_heap_bytes`) |

A load door, map marker or audio marker that a mod places as non-persistent is
kept by the release and counts in `placed_refs_other`.

| Owner (§3.1 row) | How it is sized |
|---|---|
| Allocator-held (1) | glibc `mallinfo2().fordblks`, which sums every arena (`__libc_mallinfo2`, glibc 2.44). It counts free chunk space whether or not its pages were already released, so after a trim it overstates resident bytes; the line therefore also reports the RSS drop of the last trim. `alloc_in_use_mib` is `uordblks + hblkhd`. Absent on other platforms |
| Raw navmesh bodies (2), placed references (3), terrain (4) | `EsmIndex::heap_bytes_by_owner()` (`crates/plugin/src/esm/heap_bytes.rs`): capacities, not lengths. Row 2 reads 0 since MRS-IDX-001 (below); row 3's fields are the table above |
| Other records (5) | The record index total less rows 2–4, where the total is the allocator's in-use bytes read before and after the parse and exterior processing in `SharedParseCache`. Anything another thread allocates during the parse is counted here. A `dhat-heap` build differences the profiler's live heap instead (`allocator::retained_by`): the profiler's bookkeeping goes through `malloc` too, and the in-use delta read about twice the retained bytes there |
| Plugin bytes (6) | 0: the plugin's bytes are dropped once the parse returns, and the line is never printed during one |
| Walker tables (7) | The allocator's in-use delta across `populate_scene_runtime`, which runs every whole-index walker but the per-cell ones (corpse forms, travel data, pack-ins). Summed over every build: a rebuild replaces the tables it installs, so the sum stays the current size. An estimate, like row 5 (`memory_report::measure_walker_tables`) |
| Host geometry pools (8) | `MeshRegistry::host_geometry_pool_bytes()`: the host tail's vertex and index capacity × element size. The tail is only what the device does not hold yet, so it reads 0 once a load has flushed (MRS-GEO-001, § Replacing the host pools) |
| Collision (9) | `CollisionCensus` (`memory_report/collision.rs`): the geometry only a placement holds (`CollisionShape::visit_heap`, each shared buffer once, and not the buffers the NIF import cache holds, which its row counts) plus `PhysicsWorld::shape_census()`, the parry shapes' vertices, indices, BVH nodes, pseudo-normals and topology, each shared shape once. A convex hull's edge and adjacency tables are not reachable and not counted. `phys.shapes` prints the census |
| Upload queue (10) | `TextureRegistry::pending_dds_upload_bytes()` now; `peak_upload_queue_mib` is its high water since start (MRS-UPL-002) |
| Clips (11), material index (13) | `AnimationClipRegistry::heap_bytes()`; `MaterialIndex::heap_bytes()` of each resident Starfield component database, each `Arc` once |
| Dead texture roles (12) | **VRAM**, not RAM, and left out of the host sum: `TextureRegistry::texture_bytes` of every texture whose every binding is a dead role (`memory_report/dead_textures.rs`). Since Phase 5 a spawn resolves none of the four static ones (`lighting`, `wrinkle`, `flow` off mesh water, `greyscale_lut` without the palette flags: `map_secondary_texture_handles` asks the same `role_is_sampled` table, test `dead_roles_are_not_resolved`), and a Starfield material's emissive map is not bound while its settings are parked (MRS-TEX-002), so the row counts what a later write can still make live and what another path binds. The rule: `lighting` and `wrinkle` always (#2712), `flow` off mesh water, `greyscale_lut` without the palette flags, `environment` when the material's `env_map_scale` is 0 (except MultiLayerParallax and EyeEnvmap, whose strength comes from elsewhere), `emissive` when the material authors no emission (a black colour or a zero multiplier) and no `AnimatedEmissiveColor`, `AnimatedShaderColor` or `AnimatedShaderFloat` is on the entity: every read of the map is a product with the material's colour and multiplier (`triangle.frag`, `rayHitEmission`), and Starfield's parked emissive settings leave the colour black. The rule reads the values at the report's instant, so an enchantment glow written later (`magic_shader.rs`) makes the map live. `tex.missing` lists unresolved textures in these roles apart from its count. Needs the device, so the console `mem` prints `?` |
| Other (14) | `OtherParts` (`memory_report/other.rs`): ECS storage arrays by capacity (`World::storage_heap_bytes`), the NIF import and scene import caches (`heap_bytes()` on the imported types), the sound and voice caches' `bytes_estimate()`, and the opened archives' file tables. `mem` and the bench print the parts as a `mem.other:` line. `StringPool::heap_bytes`, a lower bound (the interned text plus an end offset and a symbol per entry; the allocator's slack and the dedup table's control bytes are not reachable); and the mesh and static BLAS slot tables (`MeshRegistry::slot_table_bytes`, `AccelerationManager::blas_slot_table_bytes`: spine by capacity plus a box per live entry), read from the last ownership sample, which is why the console has them. UI allocations (Ruffle, egui) are not reachable and stay unattributed |

`unattributed = rss − (Σ host owners + alloc_free)`, signed, and
`unattributed_share` is it over RSS. It includes driver mappings, code and
stacks, so MRS-TEL-003's 15 % applies to the owners against *live heap* in a
`dhat-heap` build, where live heap is known (`live_heap_mib`, `?` in other
builds). `owner_coverage` is Σ host owners over live heap, printed only with a
live heap.

**VRAM.** Process VRAM is NVML's per-process used memory (PRD §2; the owner
kept that definition on 2026-12-09, PRD Q9). `vram_mib` reads it in the engine
(`memory_report::process::process_vram`, the per-process lists of every device,
one entry per device for a process that both draws and computes), the same
figure `docs/smoke-tests/mem-residency.sh` reads from outside with
`nvidia-smi -q -d PIDS`. It prints `?` without NVML, and on Windows under WDDM,
which reports no per-process figure. `vram_heap_usage_mib` is the device-local
`heapUsage` of `VK_EXT_memory_budget` (`query_live_memory_budget`,
`crates/renderer/src/vulkan/allocator.rs`), the engine's own view, kept beside
it for devices without NVML.

**Per cell load** (MRS-TEL-002): `MemoryMark` reads RSS and process VRAM at the
start and end of the load. An interior load logs `Cell load memory: rss_mib=…
rss_delta_mib=… vram_mib=… vram_delta_mib=…` after `Cell load phases`. An
exterior session logs the same fields when its initial radius has applied
(`Exterior initial radius applied around (x, y); memory: …`, measured from
the session's assembly, after the parse) and when each boundary's full
detail settles.

**Heap profile** (MRS-TEL-005): the `dhat-heap` build keeps its `dhat::Profiler`
in a static. The bench summary writes it, before `bench-hold:`, and
`bench: dhat heap profile written` says so; a run that never reaches the
summary writes it at exit.

**Allocator return** (MRS-ALC-001/002). Off by default since 2026-12-05;
`BYROREDUX_ALLOC_RETURN=1` turns it on. Every variant measured below raised the
FNV soak's worst frame by 7–12 ms, for about 60 MiB of RSS still saved at the
end of a run. The PRD keeps it off by default (MRS-ALC-001, revision 9) until
MRS-ALC-002's bound holds.

When on, `malloc_trim(0)` runs only after loads the player does not play
through: an interior load (`interior load`) and the blocking part of an exterior
load (`exterior arrival`: the arrival cell, or the whole radius for benches and
replays), both behind the loading cover or before the first boot frame. It logs
`Allocator return (<point>): <ms> ms, released=…, rss_drop_mib=…`, and the
`mem:` line repeats the last one (`?` when none has run). It never runs under
`dhat-heap` or off glibc. It runs on the loading thread, which waits for it, so
the load absorbs it before the next frame. A worker thread would not hide it:
glibc 2.44's `__malloc_trim` takes each arena's lock in turn and calls `madvise`
while holding it, and `malloc` waits on the calling thread's own arena rather
than moving to another, so frames drawn while the trim runs stall on it.

**A11 (2026-12-05): failed.** The first build
also trimmed after the streamed initial radius and after each settled streaming
batch. `m-exteriors.sh fnv soak`, eight clean runs per arm (no other engine
running, the rest of the machine under three cores on average), release build
at `0f670092a`:

| Arm | p50 frame ms (mean) | p95 frame ms (mean) | Worst frame ms (range) | Worst frame ms (mean) |
|---|---:|---:|---|---:|
| Control (return off) | 36.20 | 50.84 | 118.8–130.8 | 123.2 |
| Return on | 36.33 | 50.84 | 128.7–134.6 | 131.9 |

The worst frame rose by about 9 ms (Mann-Whitney U = 2 of 64, p ≈ 0.0006),
which is the length of the longest trim (7.5–10.3 ms, the one after the
initial radius); p50 and p95 did not move. The return released 349–443 MiB per
run over 25 calls, 24 of them during play, so most of that saving is given up
here. MRS-ALC-001, which asks for a return after each settled streaming batch,
goes back to the owner.

A first fallback kept only the arrival trim but still ran it on a worker thread.
Five clean runs per arm on one binary (`248b43b2f` plus the change): control
worst frame 118.6–127.3 ms (mean 121.6), return 125.0–130.0 ms (mean 128.2;
U = 1 of 25, p ≈ 0.016), the single 10.3–12.0 ms trim overlapping the first
frames after the load. Run on the loading thread instead (five runs per arm,
`20779bb1f` plus the change), the same trim did no better: control 123.1–128.4 ms
(mean 125.3), return 127.2–154.7 ms (mean 137.1; U = 2 of 25, p ≈ 0.03).

Three more runs per arm on that binary sampled the engine's page faults each
second. Every run takes about 600k minor faults, nearly all in the first 30 s,
then stays flat. Two of the three return runs took 4k–17k more than the
controls (15–65 MiB), all inside those 30 s, so about half of the ~120 MiB the
trim releases is faulted back in by the first crossings. End-of-run RSS splits
into two groups (about 1.79 and 2.15 GiB) on both arms; within the lower group
the return saved about 57 MiB. The third return run took fewer faults (469k)
and had the worst frame of all (178 ms), unexplained. The harness keeps no
per-frame times, so the worst frame is not tied to the faults directly. That
is why the return is now off by default.

**Phase 1 readings (2026-12-04, `mem-residency.sh`, one run per scene, release
build with rows 2–14 sized, process swap 0 on every scene).** The share is
`unattributed_share` over RSS; it has no `dhat-heap` live heap behind it yet, so
it is not MRS-TEL-003's coverage figure.

| Scene | RSS MiB | Peak MiB | Unattributed share | alloc free MiB | Last return | Upload peak MiB | `vram_mib` (heapUsage) | NVML MiB |
|---|---:|---:|---:|---:|---|---:|---:|---:|
| FNV interior | 1623.5 | 1623.5 | 0.448 | 126.2 | 9.01 ms / 107.5 MiB | 69.8 | 913.8 | 989 |
| Skyrim interior | 2004.5 | 2004.5 | 0.382 | 107.2 | 4.33 ms / 37.9 MiB | 132.3 | 1334.8 | 1410 |
| FO4 interior | 2918.3 | 2920.3 | 0.318 | 102.9 | 3.93 ms / 47.8 MiB | 128.6 | 1804.6 | 1886 |
| FNV exterior | 4184.9 | 4342.2 | 0.128 | 589.7 | 10.28 ms / 91.3 MiB | 128.2 | 2974.0 | 3083 |
| Oblivion | 2415.9 | 2415.9 | 0.335 | 118.5 | 6.24 ms / 73.0 MiB | 13.3 | 768.6 | 844 |
| FO3 | 1760.8 | 1760.8 | 0.412 | 93.1 | 3.45 ms / 35.8 MiB | 19.5 | 781.2 | 856 |

- **VRAM definition.** NVML reads 75.2, 75.2, 81.4, 109.0, 75.4 and 74.8 MiB
  above `heapUsage`, in the table's order. An earlier run of the same six scenes
  on a build without rows 7, 12 and 14 gave the same two VRAM columns to the MiB,
  so the gap is systematic, not run-to-run noise. Its cause is not
  investigated. The owner kept NVML as the definition (2026-12-09, PRD Q9), and
  the `mem:` line has read it since; this table's `vram_mib` column is the
  `heapUsage` the line printed then.
- **Unattributed.** Five of six scenes leave 0.32–0.45 of RSS unattributed
  after every row is sized. Only the FNV exterior is below it, at 0.128, because
  its geometry pools (954.2 MiB) and collision (918.6 MiB) are large owners.
  Which part is driver mappings, code and stacks, and which is an unsized heap
  owner, needs the `dhat-heap` profiles (MRS-TEL-003), which this table does
  not replace.
- **Return.** Every scene's allocator return completed in 3.5–10.3 ms and
  dropped 36–108 MiB. The FNV exterior figure is the trim after the streamed
  initial radius, which A11 later removed (above).

**Owner coverage (2026-12-04, MRS-TEL-003).** The same six scenes run with a
`dhat-heap` build (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, its own
target directory, one run each) through `mem-residency.sh`. The harness keeps
each scene's profile as `<scene>.<run>.dhat-heap.json`. The FNV exterior uses
radius 4 (`BYROREDUX_MEM_ARGS="--radius 4"`), because the default radius does
not finish loading under the profiler. `scripts/dhat-live-heap.py` charges each
live site to the innermost frame in this repository's sources, and attributes
all but 0.2–1.2 MiB per scene that way. Σ owners is `owner_coverage` × live
heap; RSS is not compared here, because the profiler slows and enlarges the
process (Skyrim's run was also 126 MiB into swap).

| Scene | Live heap MiB | Σ owners MiB | `owner_coverage` | Not covered MiB |
|---|---:|---:|---:|---:|
| FNV interior | 829.1 | 757.8 | 0.914 | 71 |
| Skyrim interior | 1201.6 | 1103.1 | 0.918 | 99 |
| FO4 interior | 2027.2 | 1850.8 | 0.913 | 176 |
| FNV exterior, radius 4 | 1572.9 | 1453.4 | 0.924 | 120 |
| Oblivion | 1549.4 | 1462.6 | 0.944 | 87 |
| FO3 | 983.1 | 928.0 | 0.944 | 55 |

- **TEL-003 is met:** the owners come within 15 % of live heap on every scene.
- **What is not covered** has not been matched to sites. In FO4, the largest
  remainder, the profile's candidates are BA2 file maps (`ba2.rs`, about 62
  MiB live against 33.8 MiB of `archive_tables_mib` for every archive, and
  `heap_bytes` sizes a `HashMap` by `capacity()`, without bucket rounding and
  control bytes), the precombine mesh clones (`precombine.rs`, 45 MiB), the
  synthesized static trimeshes (`spawn.rs`, 33 MiB), the SDK content catalog
  (23 MiB) and Papyrus decompilation (`pex`, about 56 MiB). Some of these may
  already be inside a row.
- **Most of the unattributed share of RSS is not Rust heap.** glibc's in-use
  bytes in the normal build exceed the dhat build's live heap by 450, 455, 540,
  521 and 432 MiB on the five interiors. dhat sees only Rust's allocations, so
  that is `malloc` from C and C++ code in the process; which library has not
  been measured. The rest of the RSS gap is outside the heap (code, mappings,
  stacks). The `LD_PRELOAD` sampler used for #7718 can attribute it.

---

## Session growth

**The growth is fixed** (#7718, below). `p5-soak.sh` records the `mem:` fields
of every cycle in `soak.csv` (MRS-GRW-001, Phase 1), the split of MRS-GRW-002
is published for the streaming-off arm (§ Split, below), and the soak gates the
Q8 bound itself (MRS-GRW-003, § Gate). Each structure that outlives a cell
unload has its bound in § What can grow (MRS-GRW-004), and a `mem:` field
where that bound moves with the session. Runs from before the
fix are also in [Texture Streaming § Soaks](texture-streaming.md#123-soaks-a9-a10) and
[§ Reads in flight](texture-streaming.md#126-reads-in-flight-and-eviction-order-7417-2026-11-25-and--26).

**Measured 2026-12-03** (Phase 0, #7716): FNV `p5-soak.sh`, streaming off,
release build with the engine code of `9a2f2518c`. It failed the 1.5× bound at
cycle 79, after 1 759 s. No 10-second sample showed the process using swap, so
the RSS curve is its whole footprint.

| Reading | MiB |
|---|---|
| Cycle 3 (warm-up) | 2 328 |
| Cycle 10 | 2 330 |
| Cycle 30 | 2 729 |
| Cycle 79 | 3 498 |
| Mean of cycles 11–20 | 2 443 |
| Mean of the last ten cycles | 3 434 |

The ratio of those two means is **1.41**, against Q8's 1.10. From cycle 30 on,
RSS rose 15.7 MiB a cycle.

The run also used up all 32 767 bindless texture slots, after the 59th of its
158 quickloads (about cycle 30). At the 90 % warning, 169 slots were live and
29 322 dead (#7724, since fixed; § Texture Registry). From then on a texture that needs a new slot
fails to load and draws the checkerboard, so the later part of the curve does not
include those textures, and the soak does not fail on it. The 2026-11-29
streaming-on run ran out after the same 59th quickload, of 140.

An earlier run the same day stopped at cycle 13 on a race in the harness, fixed
in `p5-soak.sh`.

**With the #7724 fix** (same day, release build of `bacecf764` plus the fix),
texture slots read 772 in every cycle of both arms, and neither logged a full
registry. Both still failed the 1.5× bound, and neither used swap:

| MiB | Streaming off | Streaming on |
|---|---:|---:|
| Cycle 3 (warm-up) | 2 051 | 2 353 |
| Cycle 10 | 2 183 | 2 355 |
| Cycle 30 | 2 565 | 2 594 |
| At the failure | 3 089 (cycle 60, 1 003 s) | 3 533 (cycle 82, 1 374 s) |
| Mean of cycles 11–20 | 2 301 | 2 428 |
| Mean of the last ten cycles | 3 013 | 3 433 |
| Ratio of the two means (Q8: 1.10) | 1.31 | 1.41 |

The growth is there with every texture loading, so the exhausted slots were not
its cause. The off arm's warm-up read was low (cycle 1 read 2 335), so it
reached the bound sooner.

### Cause (2026-12-04, #7718)

A 91-cycle streaming-off run at `4b41d298a` under a byte-sampled live-heap probe
(an `LD_PRELOAD` shim recording allocation call stacks). Between its dumps, all
net growth in live heap was in three arrays that gain an entry for every new id
and never give one back; everything else netted to −5 MiB.

| Array | Per cycle | Size of a dead entry then |
|---|---|---|
| `MeshRegistry::meshes` | about 1 474 slots (134 384 at cycle 91, 380 live) | 3 248 B (`Option<GpuMesh>`) |
| `AccelerationManager::blas_entries`, indexed by mesh handle | the same slots | 1 672 B (`Option<BlasEntry>`) |
| `SparseSetStorage` index, addressed by entity id | about 11 000 ids | 4 B in each storage that reached them (89 over 1 MiB) |

A `GpuBuffer` is large because it clones `ash::Device`, whose function-pointer
tables are inline. The run reported a pass only because up to 737 MiB of it was
swapped out and the gate read RSS alone; resident plus swapped went from 2 427
to 3 375 MiB between minutes 8 and 29.

**Fix.** Both slot tables box their entries, so a dead one is 8 bytes (handles
are still never reused). The sparse index is paged (1 024 ids, 4 KiB), and a
page with nothing live is freed at the load boundary. The soak now counts swap.

### With the fix

The same day, release build of `a9e8aa41a` plus the fix, no probe, 30 minutes
each. Resident plus swapped, MiB; neither run used swap.

| | Streaming off | Streaming on |
|---|---:|---:|
| Cycles | 103 | 107 |
| Cycle 3 (warm-up) | 2 453 | 2 321 |
| Cycle 30 | 2 433 | 2 322 |
| Cycle 60 | 2 369 | 2 324 |
| Last cycle | 2 370 | 2 324 |
| Mean of cycles 11–20 | 2 431 | 2 323 |
| Mean of the last ten cycles | 2 370 | 2 324 |
| Ratio of the two means (Q8: 1.10) | **0.975** | **1.001** |

Both arms meet Q8 (MRS-G-006). Slot and entity ids still climb (157 934 mesh
slots and 1.18 M ids at the end of the streaming-on run); they now cost a few
MiB, not gigabytes. An earlier streaming-on attempt was lost to an outside
`SIGKILL` at cycle 11, with no engine error and no OOM-killer record.

### Split (MRS-GRW-002, 2026-12-05)

`p5-soak.sh` sends `mem` once per cycle and appends the line's fields to
`soak.csv` as columns. RSS is the sum of the owners, the allocator's free bytes
and the unattributed rest (`memory_report::MemoryReport::unattributed`), so the
growth splits column by column.

FNV, streaming off, release build of `59e1490fa`, 30 minutes: 108 cycles, no
swap, texture slots 772 throughout, **PASS** with a ratio of **0.953**.

| MiB | Cycles 11–20 | Last ten (99–108) | Change |
|---|---:|---:|---:|
| RSS | 2 416.7 | 2 304.1 | **−112.6** |
| Owners | 1 257.6 | 1 279.8 | +22.2 |
| … walker tables (row 7) | 19.6 | 40.7 | +21.1 |
| … other (row 14; ECS storage +1.0) | 57.5 | 58.6 | +1.1 |
| … every other owner | | | 0.0 |
| Allocator free | 804.6 | 799.1 | −5.5 |
| Unattributed | 354.5 | 225.2 | −129.2 |
| Process VRAM (device, not in RSS) | 1 463.0 | 1 493.8 | +30.8 |

- **RSS fell in one step.** It held at about 2 416 MiB to cycle 37 and at about
  2 303 MiB from cycle 43 on; the 113 MiB left the unattributed share. The line
  has no anonymous / file-backed split of RSS, so what was released is **not
  known**.
- **Walker tables is the one owner that climbs**, linearly, 0.24 MiB a cycle.
  Row 7 is an estimate: the allocator's in-use delta across each rebuild,
  summed, which also counts what other threads allocate meanwhile. Over the
  same cycles the allocator's whole in-use count rose 7.2 MiB, so most of the
  21 MiB is likely the estimate drifting, not tables growing (not verified).
- The streaming-on arm has not been split.

### Gate (MRS-GRW-003)

`p5-soak.sh` fails when the last ten cycles' mean RSS plus swap exceeds 1.10 ×
that of cycles 11–20 (Q8), beside its 1.5× warm-up bound. It needs
`BYROREDUX_SOAK_MIN_CYCLES` (30) cycles to judge: a run of 30 minutes or more
with fewer fails as unmeasured, so windows on a slow machine cannot overlap, and
a shortened run prints the ratio without judging it. The ratio is on the PASS
line. Both streaming arms are run, one invocation each
(`BYROREDUX_SOAK_TEXTURE_STREAMING=0` and `1`).

### What can grow (MRS-GRW-004)

These outlive a cell unload. Each has a cap, or a stated bound and why it holds
(a content limit, or a cost per never-reused id), and the `mem:` field that
reports it. The state is HEAD on 2026-12-09 (bounds checked against the code:
`STUCK_PRUNE_THRESHOLD`, `MAX_CACHE_BYTES`, `MAX_CACHE_ENTRIES`,
`DEFAULT_MAX_ENTRIES`, `DEFAULT_STAGING_BUDGET_BYTES`, `VOICE_NEGATIVE_CAP`).
Which of them grows in a soak is read from the `soak.csv` columns; the probe run
above saw no net growth in any.

| Structure | Cap, or bound and why it holds | `mem:` field |
|---|---|---|
| `SparseSetStorage` index (`crates/core/src/ecs/sparse_set.rs`) | Cost per never-reused entity id: 4 KiB a page with a live entry, freed at load boundaries once empty, plus 8 B of page table per 1 024 ids ever spawned, in each storage (#7718) | `ecs_storage_mib` |
| Mesh and static BLAS slot tables | Cost per never-reused mesh handle (#372): 8 B in each table plus a box per live entry, the spines growing by capacity doubling. 1.9 → 5.9 MiB over the FNV soak's 103 cycles, about 40 KiB a cycle (§ A15) | `handle_slot_tables_mib` |
| `AnimationClipRegistry` | Cost per released clip, never reused: one `AnimationClip` header stays as a stub (`stub_slot_count` in `stats`). Live clips are bounded by the load order's models, memoised by path (#790) | `idle_clips_mib` (row 11, the whole registry by capacity) |
| `StringPool` | No cap and it never forgets: bounded by the distinct case-folded strings the content interns (names, EDIDs, paths), each stored once, so a cost per distinct string and not per load | `string_pool_mib` (lower bound) |
| `ActorGraphCache`, `ObjectGraphCache`, `DecompiledPexCache`, `ObjectSequenceStore` | Keyed by content (project path, script name, model key), each decoded once and a failure remembered once: bounded by the distinct keys the load order holds. `ObjectGraphCache`'s stuck table is keyed by entity id instead, and is pruned of despawned entities whenever it reaches 256 entries, so it holds at most 256 plus the entities still stuck | `actor_graph_entries`, `object_graph_entries`, `decompiled_pex_entries`, `object_sequence_entries` (`mem.caches:`, entries not bytes) |
| Physics world | Bodies are removed with their cell; the FO4 exterior soak's 17 stranded bodies were #6632, fixed in `dcef344e6` | `collision_mib` (row 9); `physics_bodies` in the ownership gate |
| Physics shape cache (`ShapeCache`, `crates/physics/src/world/shape_cache.rs`) | Weak entries, one per distinct shape key (geometry, scale, trimesh flags) that a body held when it was built. The shapes belong to the bodies and are counted in `collision_mib`; an entry keeps only an allocation header and a short parts list. `register_newcomers` sweeps the entries whose last body went before it builds anything, so the map holds the live keys plus those that died since the last registration batch (#7720) | none: `phys.shapes` reads the live keys as `cached_keys` |
| `NifImportRegistry` | 2 048 entries, a count and not a byte cap (`BYRO_NIF_CACHE_MAX` overrides; § NIF Import Cache) | `nif_import_cache_mib` |
| `SceneImportCache` | 300 entries, a count (`DEFAULT_MAX_ENTRIES`) | `scene_import_cache_mib` |
| `SoundCache` / `VoiceSoundCache` | Closed key space / byte budget (`DEFAULT_BUDGET_BYTES`); the voice cache's negative entries are capped at 4 096 (`VOICE_NEGATIVE_CAP`) | `audio_caches_mib` |
| Geometry host tail | The unflushed tail only: released at every flush (MRS-GEO-001), so its high water is one streaming batch's appends, or a read-back rebuild's survivors while that rebuild runs (§ Replacing the host pools) | `geometry_pools_mib` |
| Material / BGSM caches | Entry caps with half-eviction: 1 024 BGEM entries, 1 024 failed paths, 256 template chains (§ Material / BGSM Cache) | none |
| `SharedToneCache` | 32 MiB and 256 entries (`npc_spawn/seam_blend/tone.rs`) | none |
| CSG `ChunkCache` | Fixed entry count, FIFO, 64 KiB chunks (`crates/bsa/src/csg.rs`) | none |
| Staging pools | 128 MiB each (`DEFAULT_STAGING_BUDGET_BYTES`; § Mesh Registry, § Texture Registry) | none |
| Texture prefetch store | 256 MiB of ready bytes (`STAGED_BYTE_CAP`; § Texture Prefetch Store) | none |

The five rows with no `mem:` field are bounded by a constant that does not move
with the session, so a soak could not show them grow. MRS-GRW-004 asks for no
field on them (revision 15). The shape cache row has none either, though its
keys follow the session: the sweep bounds it, and `phys.shapes` is where a soak
would read it.

### A15 (2026-12-09)

FNV `p5-soak.sh`, 30 minutes each arm, release build of `f2cac5a04` in a clean
worktree, both arms **PASS** the Q8 gate, no swap in any cycle. Means of the
cycles named, MiB unless marked.

| | Streaming off | Streaming on |
|---|---:|---:|
| Cycles | 103 | 102 |
| Q8 ratio (last ten / cycles 11–20, RSS+swap) | **1.008** | **1.008** |
| Peak RSS+swap | 2 577 | 2 605 |
| `handle_slot_tables`, cycles 11–20 → last ten | 2.37 → 5.90 | 2.37 → 6.03 |
| `ecs_storage`, first → last cycle | 7.6 → 8.7 | 7.6 → 8.7 |
| `idle_clips` | 5.6 flat | 5.6 flat |
| `string_pool` | 0.1 flat | 0.1 flat |
| `object_sequence_entries` | 45 flat | 45 flat |
| `actor_graph_entries`, `object_graph_entries`, `decompiled_pex_entries` | 0 | 0 |

- **The two that climb do so by design**, as costs per never-reused id: the
  handle slot tables and the sparse index's page table. Together about 5 MiB
  over 30 minutes.
- **The graph and script caches read 0**: New Vegas loads no behavior graphs
  and no `.pex` scripts, so this soak does not exercise them. A Skyrim or FO4
  soak would; none is run.

---

## Starfield Component Database (CPU-side)

The Starfield `materialsbeta.cdb` is 105,037,616 B on disk. The production
presence path uses `probe_header` and retains only a bounded, 128-entry cache
of header results; it does not retain inflated CDB blobs. A full generic
`ComponentDatabaseFile::parse` materialises 1,438,780 dynamic instances and
measured **9,188,720 KB peak RSS** on the vanilla database (2026-08-18). Tools
that need the full tree must call `parse_with_limits` with an explicit
instance budget; the default `parse` remains the compatibility/unbounded path
for offline tooling while Phase 2 develops an indexed material lookup.

**Material index (#3398 Phase 2, #5291).** `.mat` lookups go through a
`MaterialIndex` per discovered CDB (`asset_provider/material/cdb.rs`), cached
for the process (`sf_cdb_index_cache`, 128-slot cap, single-flight per CDB).
Measured with `crates/sfmaterial/tests/real_cdb.rs`
(`material_index_resolves_a_vanilla_material`, release, 2026-10-11): building
the vanilla base CDB takes **1.6 s** and peaks at **247 MB** RSS (HWM, with
the 105 MB inflated blob alive); the retained index is **~115 MB** resident
once the blob is dropped (an upper bound — it is what the allocator still
holds). The "~470 MB" the Phase 2 commit recorded is stale. Every discovered
CDB ends up built, not just the base: lookups walk sources
last-registered-first, so a base-only material misses each DLC/Creation
index before it hits the base, and DLC CDBs are near-copies (SFBGS007 keys
500,385 vs 500,403). Budget one ~115 MB index per CDB in the session.
Builds run on a background thread started at discovery (so they overlap the
ESM parse instead of stalling the first `.mat` merge) and are serialised
process-wide so concurrent builds never stack their ~247 MB peaks; a lookup
that arrives mid-build parks on that build rather than starting a second.

---

## ESM Index (CPU-side)

`EsmIndex` (`crates/plugin/src/esm/records/index.rs`) is one session-lifetime
`HashMap` per record category (#4083 — the count drifts as record types land;
re-derive with `awk '/pub struct EsmIndex/,/^}/' crates/plugin/src/esm/records/index.rs
| grep -c 'pub [a-z_0-9]*: HashMap<'` rather than trusting a transcribed
number, the same treatment CLAUDE.md prescribes for the debug-server
component count), populated by `parse_esm_with_load_order` and accumulated
across a load order via `merge_from` (vanilla FO4 is base + 7 DLC masters).
Nothing evicts these maps; they are held for the whole session. This is the
largest single CPU-side allocation in a normal run and, unlike every other
subsystem on this page, was previously undocumented here.

One index per session, not one per door: the interior apply job and the
exterior world context take the parse from `SharedParseCache`
(`cell_loader/load_order.rs`, #6123), which hands back the resident `Arc` while
the plugin set (paths, lengths, mtimes) is unchanged. A door transition
therefore costs no parse and no second index; only a different plugin set holds
two at once, for the duration of the new parse. The one exception is an
Oblivion interior session entering an exterior, which parses once more for the
landscape inheritance only an exterior needs. The lazily built reverse indexes
beside the maps (`cell_by_form_id`, `locate_refr`, #6125) cost about 13 bytes
per placed REFR once a lookup first needs them.

Measured with `crates/plugin/examples/esm_dim8_bench` under
`/usr/bin/time -f %M`, release build (refreshed 2026-11-08, #6804 — the
2026-09-09 table had drifted 6–11% low as PERK entries, EXPL/PROJ, REGN
polygons, BPTD parts, CRVA and story-manager fields landed; re-run whenever the
crate's decoder count moves rather than trusting either table). Sizes are MiB.
Oblivion, Fallout 3, New Vegas and Fallout 4 are direct `%M` readings; Skyrim,
SeventySix and Starfield were read as rounded GB by the audit and converted, so
treat those three RSS figures as ±2%. Parse times were taken on a host running
other builds (load average ≈ 7) and are upper bounds:

| Master | File size | Parse time | Peak RSS | Index ≈ RSS − file |
|---|---|---|---|---|
| `Oblivion.esm`   | 265 MB  | ≤ 2.31 s | 1 608 MB | ~1.31 GB |
| `Fallout3.esm`   | 275 MB  | ≤ 1.77 s | 1 126 MB | ~0.83 GB |
| `FalloutNV.esm`  | 234 MB  | ≤ 1.53 s |   915 MB | ~0.67 GB |
| `Skyrim.esm`     | 238 MB  | ≤ 1.76 s | ~1 049 MB | ~0.79 GB |
| `Fallout4.esm`   | 315 MB  | ≤ 2.41 s | 1 631 MB | ~1.28 GB |
| `SeventySix.esm` | 880 MB  | ≤ 6.45 s | ~3 996 MB | ~3.04 GB |
| `Starfield.esm`  | 1 390 MB | ≤ 7.15 s | ~3 729 MB | ~2.28 GB |

Starfield was first measured on 2026-09-09 (3.35 GiB then, ~3.64 GiB on 2026-11-08), under a hard `ulimit -v
12000000` cap rather than left unrun: 3.35 GiB peak RSS on a 1.36 GiB file,
close to (slightly better than) the 2026-08-30 extrapolation's "near 4 GB".
The ~2.5× file→RSS multiplier is stable across the whole lineage.

<details>
<summary>2026-08-30 figures (superseded, kept for the drift comparison above)</summary>

| Master | File size | Parse time | Peak RSS | Index ≈ RSS − file |
|---|---|---|---|---|
| `Oblivion.esm`   | 265 MB  | 1.41 s | 1 441 MB | ~1.18 GB |
| `Fallout3.esm`   | 275 MB  | 1.23 s | 1 059 MB | ~0.78 GB |
| `FalloutNV.esm`  | 234 MB  | 1.17 s |   861 MB | ~0.63 GB |
| `Skyrim.esm`     | 238 MB  | 1.27 s |   980 MB | ~0.74 GB |
| `Fallout4.esm`   | 315 MB  | 1.69 s | 1 440 MB | ~1.13 GB |
| `SeventySix.esm` | 880 MB  | 3.41 s | 3 509 MB | ~2.63 GB |
| `Starfield.esm`  | 1.39 GB | not run — no safe headroom on this host; extrapolating the FO76 ratio puts it near 4 GB | | |

</details>

Survivable on a 12 GB+ dev box; not necessarily on a 16 GB machine with a
modded FO76/Starfield load order, especially once other subsystems' RAM
residency (streaming caches, asset-provider archive index) is added on top.

**Whole load orders (#3813).** `parse_record_indexes_in_load_order` walks a
load order's plugins in parallel and folds them in load order, so the merged
index is identical but the largest plugin's file bytes stay resident while
the other plugins' indexes finish: the parse-time peak rises by about that
file's size. Measured 2026-09-28, release, vanilla load orders, headless
`--list-cells` on a non-matching filter, median of 3 interleaved runs against
the serial build (wall is the whole process):

| Load order | Plugins | Wall, serial → parallel | Peak RSS, serial → parallel |
|---|---|---|---|
| Oblivion + DLC `.esp`s | 11 | 2.32 → 2.37 s | 1 583 → 1 542 MB |
| FO3 + DLC | 6 | 2.04 → 1.86 s | 1 186 → 1 274 MB |
| FNV + DLC | 10 | 1.93 → 1.63 s | 939 → 1 120 MB |
| Skyrim SE + DLC | 5 | 3.00 → 2.08 s | 1 468 → 1 667 MB |
| FO4 + DLC | 8 | 3.69 → 2.85 s | 1 780 → 2 020 MB |
| FO76 (`SeventySix` + `NW`) | 2 | 6.44 → 6.79 s | 3 778 → 3 895 MB |
| Starfield + DLC | 14 | 11.85 → 7.72 s | 4 366 → 5 314 MB |

The rows with nothing to overlap (Oblivion's DLC are ~5 MB of `.esp`s,
FO76's second plugin 27 MB) gain nothing, and FO76 reads ~5% slower only
because the serial `--list-cells` process parsed single-threaded, where
glibc malloc skips its locking. The engine is multi-threaded by the time it
loads ESMs, and inside a multi-threaded process the two schedules time the
same on `Starfield.esm` alone (5.57–5.78 s either way) while FO76's pair favours the
parallel walk (4.89–5.89 s vs 5.05–6.05 s). The per-thread malloc arenas
also retain about 0.1 GB after the parse (steady RSS with the index alive:
FO4 1 763 → ~1 865 MB, Starfield ~4 000 → ~4 120 MB).

Most of the maps are lean, but a meaningful fraction — `camera_shots`,
`menu_icons`, `voice_types`, and the ~30 `MinimalEsmRecord` stub maps — are
`EDID`-only stubs with no consumer, each retaining a `String` per record.
Trimming or lazily-populating those is a separate, unscoped follow-up.

---

### Index by category

Base masters, measured 2026-12-03.

Heap bytes the index holds after parsing one master, in MiB: bytes requested
from the allocator, read back as each part is dropped, so allocator overhead is
not included. Release build at `9a2f2518c`
([PRD](../prd/memory-residency.md) Phase 0, MRS-IDX-011). Repro, one master per
process:

```bash
cargo run --release -p byroredux-plugin --example esm_dim8_bench -- <master.esm> --memory --loaded-cell <cell>
cargo run --release -p byroredux-plugin --example esm_dim8_bench -- <master.esm> --land
```

| Category | Oblivion | Fallout 3 | New Vegas | Skyrim SE | Fallout 4 |
|---|---:|---:|---:|---:|---:|
| **Live heap after parse** | **1 357** | **855** | **686** | **839** | **1 345** |
| Placed refs: interior, temporary | 145 | 104 | 64 | 180 | 236 |
| Placed refs: exterior, temporary | 327 | 157 | 75 | 132 | 323 |
| Placed refs: persistent (all cells) | 8 | 7 | 7 | 21 | 30 |
| Placed refs: unused vector capacity | 1 | 1 | 1 | 2 | 1 |
| Terrain (decoded `LAND`) | 681 | 376 | 354 | 250 | 342 |
| Navmesh raw bodies | 0 | 0 | 0 | 0 | 136 |
| Navmeshes, decoded | 0 | 80 | 30 | 99 | 4 |
| Emptied per-cell navmesh vectors | 0 | 4 | 3 | 8 | 4 |
| Path grids | 50 | 0 | 0 | 0 | 0 |
| Other cell data | 62 | 65 | 54 | 24 | 71 |
| Dialogue | 27 | 33 | 44 | 48 | 100 |
| Everything else | 58 | 28 | 51 | 76 | 98 |

"Persistent" is `PlacedRef::is_persistent`, wherever the cell is. The emptied
per-cell vectors are dead bytes: the parse `drain`s each cell's navmeshes into
the index's map, which leaves their capacity allocated.

**Raw navmesh bodies are dropped** since Phase 1 (MRS-IDX-001, #7717): a
default parse discards `NavmRecord::packed_geometry` once the record is parsed,
on both the cell-walker and top-level paths (`parse_navm_for_index`), so the
Fallout 4 row above reads 0. `ParseOptions::keep_navmesh_bodies` keeps them;
the `dump_navmesh` example sets it.

The `mem:` line's record rows agree with this table. On the FNV scenes of
2026-12-04, `terrain_records_mib` read 354.4 and `placed_refs_mib` 147.9,
against 354 and 64 + 75 + 7 + 1 = 147 above.

**Parse peak.** On all five masters the parse's RSS peak exceeds RSS after it by
0.99–1.00 × the file size, the plugin's bytes held whole (MRS-IDX-008 asks for
at most 0.25).

**`PlacedRef`** was 488 bytes with its optional data inline; it is 56 since
Phase 3 (MRS-IDX-002, pinned by `placed_ref_inline_size_is_bounded`). "Optional
data" is every field but the form ids, transform, group type and flag booleans,
and lives in a `PlacedRefExtra` (448 bytes at Phase 3, 416 since #7944) boxed only for a reference that
carries any: `placed.teleport` reads the box through `Deref` and reads an empty
shared value when there is none; writing one goes through `extra_mut()`, so a
pass over every reference allocates no box. The census below is unchanged, since
it counts the same fields.

| | Oblivion | Fallout 3 | New Vegas | Skyrim SE | Fallout 4 |
|---|---:|---:|---:|---:|---:|
| Placed references | 1 029 280 | 573 960 | 314 269 | 704 214 | 1 253 520 |
| With no optional data | 98.2 % | 91.4 % | 88.2 % | 86.7 % | 75.6 % |
| Most common optional field | `enable_parent` 9 661 | `emissive_light_ref` 18 013 | `emissive_light_ref` 11 592 | `enable_parent` 23 566 | `material_swap_ref` 154 155 |

**Live heap after parse, before and after Phase 3**, MiB (`esm_dim8_bench
<master> --memory`, release, `ab9fcff28` plus the change; the record digest is
equal on all five, § Record parity):

| | Oblivion | Fallout 3 | New Vegas | Skyrim SE | Fallout 4 |
|---|---:|---:|---:|---:|---:|
| Before (table above) | 1 357 | 855 | 686 | 839 | 1 345 |
| After MRS-IDX-002 (placed references) | 941 | 639 | 571 | 589 | 824 |
| Saved | 416 | 216 | 115 | 250 | 521 |
| Temporary references, all cells, after | 59 | 48 | 29 | 68 | 187 |
| After MRS-IDX-003 (terrain stored) | 410 | 407 | 365 | 422 | 545 |
| Saved in all | 947 | 448 | 321 | 417 | 800 |

**Unloaded cells' references.** On Fallout 4, the temporary references of every
cell but `MedTekResearch01` take 557 MiB, 17 % of that scene's 3 210 MiB RSS
after load. Phase 6 stops holding them (MRS-G-007).

**Stored `LAND` payloads**, in bytes per record as on disk (compressed), the
bound of MRS-IDX-003:

| | Oblivion | Fallout 3 | New Vegas | Skyrim SE | Fallout 4 |
|---|---:|---:|---:|---:|---:|
| Records | 31 823 | 40 256 | 29 363 | 15 564 | 37 020 |
| Compressed | 31 083 | 40 256 | 29 363 | 15 563 | 37 019 |
| Median | 4 058 | 3 498 | 4 449 | 5 355 | 92 |
| 90th percentile | 12 171 | 4 007 | 11 618 | 10 891 | 4 867 |
| 99th percentile | 18 983 | 15 688 | 21 699 | 14 124 | 10 156 |
| Largest | 27 466 | 20 823 | 35 804 | 22 511 | 20 205 |
| Total stored, MiB | 160 | 155 | 157 | 88 | 73 |
| Total decompressed, MiB | 310 | 213 | 238 | 137 | 196 |

Decoded terrain is 2 to 5 times the stored bytes.

**Terrain is held as the stored record** since Phase 3 (MRS-IDX-003, -004).
`CellData::landscape` is a `StoredLandscape`: the `LAND` record's data section
exactly as the plugin stores it (zlib stream included), decoded when a consumer
asks (`CellData::terrain()`, `StoredLandscape::get`). The decoder is the parse's
own (`decode_land_subs`, with the plugin's FormID remap kept by `Arc`), the
parse decodes each record once to reject a bad one, and the record digest of
§ Record parity is equal before and after on all five masters, so every height,
normal, vertex colour and texture layer reads as it did. Held terrain equals the
stored total to the byte (`esm_dim8_bench --memory` against `--land`):

| MiB | Oblivion | Fallout 3 | New Vegas | Skyrim SE | Fallout 4 |
|---|---:|---:|---:|---:|---:|
| Decoded terrain (table above) | 681 | 376 | 354 | 250 | 342 |
| Stored `LAND` payloads | 160.2 | 155.3 | 157.2 | 87.7 | 73.3 |
| Held terrain | 160.2 | 155.3 | 157.2 | 87.7 | 73.3 |

Consumers decode once per use: a cell's spawn once, a LOD block once per cell of
the block (not per vertex), a seam check twice a pair, and
`distant_water_cells` once a worldspace for each cell's lowest height. A cell
that inherits its parent's terrain (`Use Land Data`) copies the bytes.

### Record parity (MRS-IDX-005, A5)

Phase 3 changes how the index holds records, not what it holds. The digest says
so: [`record_digest`](../../crates/plugin/src/esm/record_digest.rs) hashes every
placed reference, every terrain record and every decoded navmesh a default parse
builds, one hash per family, and `esm_dim8_bench <master> --digest` prints them.
It hashes a view that destructures each record with no `..` and names each field
once, so a layout change keeps the digest and a changed value moves it; a field
added to `PlacedRef` or `LandscapeData` stops the build until the view lists it.
The navmesh bodies MRS-IDX-001 drops are not in a default parse, so they are not
in the digest.

Control, taken at `2264d66eb` plus the digest alone (equal across two processes
on each master):

| Master | `placed_refs` | `terrain` | `navmeshes` |
|---|---|---|---|
| Oblivion | `99979a2827d10e95` | `201076b4b55c7f31` | `81a4527165f343af` |
| Fallout 3 | `4138b8134708d14a` | `0d30d4629b00b376` | `8ab226813dc3e174` |
| New Vegas | `8a407a8b929f2609` | `f736f1f25d73982b` | `8e7d43be9d4aa078` |
| Skyrim SE | `66d8df5f36924fb3` | `9408011ba9e476ef` | `d6ce30710829a21c` |
| Fallout 4 | `0254ea2387a7b9b7` | `1008c855566faf37` | `10f108759c616a8e` |

A control is good only for the parser it was taken on: a commit that changes what
a record parses to (a new sub-record decoded) moves it legitimately. Take a fresh
control at the parent of a layout change (`git worktree add`, run `--digest`), run
it again after the change, and compare those two. The table is the control for the
Phase 3 slices that follow, until the parser moves.

## Collision Shapes (CPU-side)

Placements of one mesh share one set of parry shapes, and their engine-side
geometry is the importer's `Arc`'d buffers (Memory Residency MRS-COL-001…003;
[PHYSAL § Shared shapes](physal.md)). Collision is the `phys.shapes` census
(`memory_report/collision.rs`) and the `collider_bytes` owner class.

### Collision parity and shapes (MRS-COL-004, -005, MRS-G-003, A6)

Measured 2026-12-09 on the six wave 1 scenes with `mem-residency.sh`
(`collision.tsv`): the HEAD control (`b4c1a16cc` plus the checkout's other
uncommitted work, built and run in the same session) against the change, each
run once, texture streaming off, process swap 0.

| Scene | `spawn-probe:` line, control vs change | Colliders after load | Shapes held | Shape builds / placements | Physics shapes MiB | Engine copy MiB |
|---|---|---|---|---|---:|---:|
| FNV `GSProspectorSaloonInterior` | identical (`colliders=201`, `spawn_y=3524.0`) | 389 → 389 | 389 → 205 | 199 / 375 | 0.8 → 0.4 | 0.2 → 0.0 |
| Skyrim SE `WhiterunBanneredMare` | identical (`colliders=384`, `spawn_y=136.0`) | 1008 → 1008 | 1008 → 361 | 271 / 756 | 2.5 → 0.8 | 0.6 → 0.1 |
| FO4 `MedTekResearch01` | identical (`colliders=5436`, `spawn_y=68.0`) | 5650 → 5650 | 5650 → 867 | 849 / 5633 | 183.7 → 31.9 | 32.8 → 0.0 |
| Oblivion `AnvilHeinrichOakenHallsHouse` | identical (`colliders=38`, `spawn_y=66.1`) | 191 → 191 | 191 → 130 | 100 / 163 | 0.4 → 0.3 | 0.1 → 0.0 |
| FO3 `MegatonPlayerHouse` | identical (`colliders=79`, `spawn_y=7488.0`) | 140 → 140 | 140 → 90 | 82 / 128 | 0.3 → 0.2 | 0.1 → 0.0 |
| FNV `WastelandNV` 0,0 | identical (`colliders=27424`, `spawn_y=8275.3`) | 41584 → 41566 | 41584 → 6190 | 5015 / 41183 | 794.7 → 290.0 | 123.8 → 24.6 |

- **Parity (MRS-COL-005) holds:** the `spawn-probe:` line (result, collider count,
  `surface_y`, `spawn_y`) is byte-identical to the control on all six scenes.
- **Build flags (MRS-COL-004) hold:** every scene's `trimesh_flags` reads
  `FIX_INTERNAL_EDGES|ORIENTED|MERGE_DUPLICATE_VERTICES`, as the control's.
- **One shape per key (MRS-G-003) holds:** on every scene the shapes the bodies of `CollisionShape`
  rows hold (`row_shapes_held`) equal the shapes the shape cache built for the
  keys still held (`shapes_cached`): 205, 361, 849, 130, 90 and 5062. Shapes
  held in all (the table) also count bodies with no row: 18 on FO4 and 1128 on
  the exterior. In production code only `build_ragdoll` inserts colliders
  outside registration, so these are ragdoll bones, built without the cache. `shapes_expected`, the distinct keys read from the components'
  current scales, equals the cached figure on four scenes and reads 2 and 50
  above it on Skyrim and the exterior: those bodies were registered at a scale
  their transform no longer has, so they fall under another key now.
- **The exterior's collider count moves by streaming, not by the change.** At
  the end of the run the control read 41584 and 41584 (a second control run),
  the change 41566 and 41602 in its two runs; the second control run's authored
  count moved by 35.
- **What is left in the engine copy.** The 24.6 MiB on the exterior is geometry
  only a placement holds, terrain tiles being the bulk; the model cache's
  buffers are counted by its own row, and a placement's `CollisionShape` is a
  handle to them.

### Archetype idle clips (MRS-ANM-001, -002, A14)

`populate_archetype_idles` used to build the idle clip of every Havok `MT` entry of the load order
when a cell finished. [`prepare_archetype_idles`](../../byroredux/src/asset_provider/archetype_idle.rs)
now only readies `ArchetypeIdleClips`; `archetype_idle_system` asks for the entry an actor matches,
and the frame's actor-graph step builds it. The behavior graph, the rig and the clip are read and
decoded by a job of the `archetype_idle` kind (Streaming, cap 1, 16 MiB footprint; the graph and rig
are cached after the first build of a project), and the frame thread converts the decoded clip, which
interns bone names in the `StringPool`. The actor keeps its pose until the clip lands, and the idle
pass reopens when it does.

Each build logs one line:
`archetype idle build: '<path>' worker_ms=<n> frame_thread_ms=<n> on_frame_thread=false`, and a
conversion over 2 ms (MRS-ANM-002's bound, `FRAME_THREAD_BUILD_BUDGET_MS`) logs a warning.

Measured 2026-12-09 with `mem-residency.sh`, texture streaming off, the HEAD control against the change:

| Scene | `idle_clips_mib`, control → change | Builds | `worker_ms` | `frame_thread_ms` |
|---|---:|---:|---|---|
| FO4 `MedTekResearch01` | 115.9 → 0.8 | 0 (its actors match no `MT` entry) | — | — |
| FO4 `DmndDugoutInn01` | not measured | 3 | 1.50, 3.15, 3.56 | 0.18, 0.24, 0.39 |

- **A14's clip condition holds:** no logged frame-thread build is over 2 ms, the largest being 0.39 ms.
  Done on the frame thread, the same three builds would have held it 1.7 to 4.0 ms each (the worker and
  frame figures added), so the worker is what keeps them under the bound.
- **`peak_upload_queue_mib` is 128.6 in both builds** on `MedTekResearch01`: the queue is
  MRS-UPL-001's, which this phase does not change.
- **What was measured is one run each**, on a scene whose actors need no clip and one whose actors need
  three; the headline figure is the first row's, and the second row shows the build's cost.

## Texture Prefetch Store (CPU-side)

[`byroredux/src/asset_provider/texture_prefetch.rs`](../../byroredux/src/asset_provider/texture_prefetch.rs)
(`a3632909a`, #4963). Host RAM, not VRAM. While a streamed cell applies,
`texture_prefetch` jobs on the [worker pool](worker-pool.md) read and inflate its
NIFs' texture paths ahead of the resolves that need them. `PrefetchStore` holds the extracted DDS bytes until a resolve
takes them. Taken bytes leave this store and move into the texture
registry's pending-upload queue until the cell's batched flush.

| Item | Value |
|---|---|
| `STAGED_BYTE_CAP` | 256 MiB (`256 << 20`) of ready bytes: extracted, not yet taken |
| Past the cap | `reserve` queues no new key, and `finish` drops a read that would cross the cap (counted in `tex_prefetch_dropped`). Their resolves read inline |
| Cleared | by `end_apply_texture_prefetch` when the cell's apply ends: completed (with or without anything to spawn), failed, cancelled, or superseded as stale. Freed with its owning `TextureProvider` |
| Measured peak | 111 MiB staged on an FO4 Commonwealth 0,0 r1 grid-cross (`a3632909a`) |

**The cap counts ready bytes only.** A read in flight (`Slot::Running`) holds
its whole extracted `Vec<u8>` on a worker until `finish`. A read that would
cross the cap is fully extracted before it is dropped. Each job declares twice
the size the archive index gives the file, and the pool's Background byte budget
(256 MiB) bounds what the running ones declare, at most `W / 2` of them at once
(8 on the 32-thread dev box); a single larger read runs alone. Queued keys hold
no bytes.

Telemetry is on the `streaming:` bench line. `tex_prefetch_peak_mib` is the
session high of ready bytes, so it does not see in-flight reads either.
`tex_prefetch_dropped` counts cap drops, and `tex_prefetch_unused` counts
entries no resolve took before their clear. `tex_prefetch_queued` and
`tex_prefetch_withdrawn` count reads queued ahead and reads a resolve pulled
back to run inline.

---

## Scene Buffers (per-frame SSBOs / UBOs)

Resident for the lifetime of `VulkanContext`. Double-buffered
(`MAX_FRAMES_IN_FLIGHT` = 2) — two live copies, two in-flight frames.
Constants in [`scene_buffer/constants.rs`](../../crates/renderer/src/vulkan/scene_buffer/constants.rs).
All MB/KB figures on this page are decimal (1 MB = 10⁶ B) — stated once
here per #4200; parenthesised MiB figures are the binary equivalents of
measured allocations.

| Buffer | Constant | Entries | Entry size | Per-frame | × 2 FIF |
|---|---|---|---|---|---|
| Light SSBO | `MAX_LIGHTS` = 1023 (`RESERVOIR_LIGHT_MASK`, #8e7582ed — not 512, that's `MAX_LIGHTS_PER_CLUSTER`) | 1023 | 64 B + 4 112 B header ⁴ | 70 KB | **139 KB** |
| Instance SSBO ² | `INITIAL_INSTANCE_CAPACITY` = 65 536, grows to `MAX_INSTANCES` = 262 144 | 65 536 | 160 B (#3231) | 10.5 MB | **21.0 MB** (≤ 83.9 MB) |
| Previous-model SSBO (`33d9a468`) ² | same | 65 536 | 64 B (`mat4`) | 4.2 MB | **8.4 MB** (≤ 33.6 MB) |
| Indirect draw SSBO ³ | `MAX_INDIRECT_DRAWS` = 262 144 | 262 144 | 20 B | 5.2 MB | **10.5 MB** |
| Material SSBO | `MAX_MATERIALS` = 16 384 | 16 384 | 448 B | 7.3 MB | **14.7 MB** |
| Terrain tile SSBO | `MAX_TERRAIN_TILES` = 1 024 | 1 024 | 240 B (`GpuTerrainTile`: 3× `[u32; 8]` texture indices + #4057's two `[f32; 4]` cover-affinity rows, `cell_origin_xz`, `water_y`, `canopy_height`, #4056's ground-cover detail-atlas `uvec4`, #4903/#4907's `base_cover_affinity` + `base_diffuse_index`, and #6195's `base_height_index` + `[u32; 8]` layer height handles, #6196's `height_blend_band`, #6197's three parallax settings + the LOD-soften lane, and TSD-4.3's four patch-geometry lanes; pinned by `gpu_terrain_tile_is_240_bytes`) | — | **~240 KB** (single shared buffer, NOT FIF-doubled) |
| Terrain-patch readback (TSD-4.1, host-visible, one per frame in flight) | `TERRAIN_PATCH_SLOTS` = 24 × `TERRAIN_PATCH_READBACK_WORDS` = 524 words (2 × `TERRAIN_PATCH_EDGE_SAMPLES` 260 + 4) | 24 | 2 096 B (524 × 4 B) | 50 304 B | **100 608 B** |
| Bone buffers ¹ | `MAX_TOTAL_BONES` = 196 608 | 196 608 | 64 B | 12.6 MB/buffer | **100.6 MB** |
| Camera UBO | — | 1 | 384 B (#3323, RLT-IBL-006) | 384 B | **768 B** |
| Environment BRDF table (binding 26, RLT-IBL-003) | `ENV_BRDF_LUT_SIZE` = 32 | 32 × 32 | 8 B (two `f32`) | — | **8.2 KB** (single shared buffer, written once, NOT FIF-doubled) |
| Sky aperture planes (binding 27, RLT-IBL-006) | `MAX_COMPOSITE_SKY_APERTURES` = 256 | 256 | 48 B (`GpuSkyAperturePlane`) + 16 B header | 12.3 KB | **24.6 KB** |

¹ Eight 12.6 MB bone-sized allocations, not one: palette (`bone_device`),
`bone_world` staging, and `bone_world` device-copy are each FIF-doubled
(3 families × 2 FIF = 6 × 12.6 MB ≈ 75.5 MB), plus two single (non-FIF)
buffers — `bind_inverses_persistent` and the `bind_inverse_upload_staging`
scratch (`MAX_SKIN_SLOTS` = 1 364 × `MAX_BONES_PER_MESH` (144) × 64 B ≈ 12.6 MB,
M29.6). The first-sight upload cap equals the slot pool capacity by construction.
Total ≈ 75.5 + 12.6 + 12.6 ≈ **100.6 MB**. See
[`scene_buffer/buffers.rs`](../../crates/renderer/src/vulkan/scene_buffer/buffers.rs)
`allocate_scene_render_buffers`.

² Allocated at `INITIAL_INSTANCE_CAPACITY` since #4199, not at
`MAX_INSTANCES`. The eager ceiling-sized pair was 117.5 MB — about half of
every scene buffer combined — for a limit sized with ~5× headroom over the
densest city cells, while measured scenes stay far below it (MedTek renders
~13.5 K instances). `SceneBuffers::ensure_instance_capacity` doubles a single
slot's pair, capped at `MAX_INSTANCES`, when a frame needs more: it runs after
that slot's fence wait, rewrites the slot's scene-set bindings 4 and 18 (and
the caustic set's binding 5), and retires the old pair through the
deferred-destroy countdown. The parenthesised figures are the ceiling a grown
slot pair can reach. Authored ground-cover models can drive each slot from
65,536 to 131,072 or 262,144 entries, adding **0, 14, or 28 MiB per slot**
(0, 28, or 56 MiB across two FIF), depending on the highest capacity reached.
The previous fixed 14 MiB model-tail estimate missed growth of the entire
instance pair. Measured on MedTek, GPU memory allocated fell by the computed
88.1 MB (84.0 MiB).

³ Allocated at the full `MAX_INDIRECT_DRAWS` at init, on purpose (#4615). It
holds one 20-byte `VkDrawIndexedIndirectCommand` per post-merge batch, and
almost none of it is ever written: the runtime baselines peak at 196 batches
(FO4 InstituteBioScience; 283 raster commands at most, FNV
FreesideAtomicWrangler) and the stepped-camera bench of record at 1 281
(MedTek, `13545/1281b/29c`) — under 0.5 % of the 262 144 entries. Starting at
`INITIAL_INSTANCE_CAPACITY` (65 536 entries) would hold 2.6 MB instead of
10.5 MB, so ≈ 7.9 MB (about 5 % of the scene-buffer total below) is avoidable.

It stays eager because the cost is residency only — `upload_indirect_draws` is
`O(live)` and content-hash-gated (#1809), so there is no frame-time cost — and
because sizing it to `MAX_INSTANCES` is what lets the worst case of one batch
per instance always take the indirect path; `should_use_indirect_draws` only
falls back to direct draws past `MAX_INDIRECT_DRAWS` batches in one frame.

The alternative is a grow path riding `SceneBuffers::ensure_instance_capacity`
(batches ≤ instances, so the two can grow together; the buffer is bound only
through `cmd_draw_indexed_indirect`, so no descriptor rewrite). It would need
`should_use_indirect_draws`' ceiling (#2751) and `upload_indirect_draws`'
overflow cap to read the live capacity rather than `MAX_INDIRECT_DRAWS`, and
the replaced buffers retired through the deferred-destroy countdown. Not done:
revisit if VRAM headroom becomes the constraint.

⁴ Each slot is `size_of::<LightHeader>() + size_of::<GpuLight>() * MAX_LIGHTS`
= 4 112 + 1 023 × 64 = 69 584 B (`scene_buffer/buffers.rs`, 64 B since #5055). The header is the
`u32` count, three pad words, and the `previous_to_current` remap of
`MAX_LIGHTS + 1` = 1 024 `u32`s, so `lights[]` starts at offset 4 112, not 16
(#4952). The row billed 64 B lights and no remap before that.

**Total resident scene buffers:** ≈ **155 MB** across all copies at the
starting capacity (≈ 243 MB if both instance pairs grow to the ceiling) —
the sum of the rows above, in decimal MB like them. The ≈ 225 MB this line
carried before #4199 was already ~18 MB below that sum, and the 137 MB #4199
derived from it inherited the gap (#4114).

Exceeding `MAX_INSTANCES` logs a one-shot `warn!` and clamps to
`MAX_INSTANCES` (#956/#992) — it is no longer a `debug_assert`. Exceeding
`MAX_MATERIALS` is **not** silent: `MaterialTable::intern_by_hash` bumps
`overflow_count`, fires a one-shot `warn!` (a `Once` latch, so no per-overflow
log spam), and over-cap entries share the neutral-default material slot 0 for
the rest of the session. The per-frame overflow count is exposed through the
`ctx.scratch` console command (#797 / SAFE-22 + #807). It is also no longer a
`debug_assert` — `app_frame.rs` carried one until #2795, which panicked a
debug build on this exact supported degrade (reachable per the code's own
recorded Skyrim radius-3 measurement, 4000+ unique materials).

---

## ReSTIR Reservoirs

[`restir.rs`](../../crates/renderer/src/vulkan/restir.rs) — screen-sized,
double-buffered (`MAX_FRAMES_IN_FLIGHT` = 2) STORAGE buffers for ReSTIR-DI
temporal reservoir reuse (Session 49 denoiser overhaul). Unlike every other
entry on this page, size scales with **swapchain resolution**, not a fixed
constant — recreated on every resize.

Formula: `width × height × RESERVOIR_BYTES_PER_PIXEL_PER_SLOT` bytes per FIF
slot, where `RESERVOIR_BYTES_PER_PIXEL_PER_SLOT` = `RESERVOIR_STRIDE` (36 B, one
[`Reservoir`] per pixel — 32 B until #6250 added the recorded blocker's stable
surface ID for the mover taint) + `CLAIM_STRIDE` (the 4 B ownership-claim word)
+ `UNSHADOWED_STRIDE` (8 B of unshadowed direct radiance) = **48 B/px**. #5765
put the two tails in the same buffer, each at a 256-aligned offset; the
alignment padding (under 512 B per slot) is not billed. This page said
`RESERVOIR_STRIDE + 4` until #6035, which also added the tails to the BLAS
residency reservation (`render_extent_bytes_per_pixel_x1024`).

| Resolution | Per-slot | × 2 FIF |
|---|---|---|
| 1920×1080 | 99.5 MB | **199.1 MB** |
| 2560×1440 | 176.9 MB | **353.9 MB** |
| 3840×2160 | 398.1 MB | **796.3 MB** |

This was the largest single VRAM addition of the denoiser overhaul (PERF-D5-NEW-04
/ #1814) — at 4K it is over 13% of the ~4 GB engine budget target below — but
had no ledger entry here and no attributing telemetry until #1814 added a
`log::info!` at both `ReservoirBuffers::new` and `recreate_on_resize` reporting
the computed size.

No leak: create-once + recreate-on-resize with a fenced destroy
(`recreate_swapchain` waits both frames-in-flight before dropping the old
buffers). Stale reservoir contents across a resize are harmless — the
final visibility ray re-validates every shaded sample.

---

## RT-Denoiser & Post-Process Screen-Sized Resources

Like the ReSTIR reservoirs above, every one of these scales with
resolution, not a fixed constant, and every one of them
had **no ledger entry here** before #1872 (a sibling finding from #1814's
ReSTIR audit, which found no mention of SVGF, Bloom, SSAO, TAA,
Volumetrics, Water or Caustic anywhere on this page at that time). Those
entries exist now — several have since grown their own subsections below,
including `Volumetrics (M55)` and `Glass + Water Caustics` — so read this
paragraph as the history of the section, not a description of its current
contents. (#3832)

The resolution that matters is `frame_extents.render`, **not** the output /
swapchain extent: `context/mod.rs` and the resize path both pass
`render_extent.width/height` to every constructor on this page. Under the
shipped FSR 3.1 Quality default that is 1/1.5 of output per axis, so the
per-resolution rows below are upper bounds labelled by render resolution —
a 4K *output* frame allocates the 2560×1440 row, not the 3840×2160 one.
`presentation` and the upscaler's own output images are the exception; they
are output-sized.

### SVGF (indirect-lighting denoiser)

[`svgf.rs`](../../crates/renderer/src/vulkan/svgf.rs) — **four** screen-sized
images per frame-in-flight (`MAX_FRAMES_IN_FLIGHT` = 2), all allocated in the
same per-FIF loop in `SvgfPipeline::new_inner`:

| Image | Format | B/px |
|---|---|---|
| `indirect_history` | RGBA32F | 16 |
| `moments_history` | RGBA16F | 8 |
| `atrous_color` ×2 (à-trous ping-pong, consumed by the `ATROUS_ITERATIONS` = 3 spatial pass) | RGBA16F | 8 each |

40 B/px/slot × 2 FIF = **80 B/px** total. The à-trous pair was missing from
this ledger until #2679 (PERF-D3-03), and stayed billed at 4 B each after #8014
widened it to RGBA16F, until #8099. #8014 then widened the temporal history
from RGBA16F to RGBA32F because the parked 1/N accumulation step (alpha down
to 1/256) rounded the converged indirect light ~2.4 % low by frame 2048 even
in RGBA16F; the spatial-only à-trous pair stays RGBA16F. `svgf.rs`'s
`SVGF_BYTES_PER_PIXEL` derives the number from the live formats and
`bytes_per_pixel_matches_documented_memory_budget` pins the table below
against it; `SvgfPipeline::new_inner` / `recreate_on_resize` log it.

| Resolution | Total (4 images, 2 FIF) |
|---|---|
| 1920×1080 | ~165.9 MB |
| 2560×1440 | ~294.9 MB |
| 3840×2160 | ~663.6 MB |

### Shadow filter

[`shadow_filter.rs`](../../crates/renderer/src/vulkan/shadow_filter.rs) —
three RGBA16F (8 B/px) images per frame-in-flight: the à-trous ratio
ping-pong pair and the correction image composite samples.
`SHADOW_FILTER_BYTES_PER_PIXEL` = 24 B/px/slot × 2 FIF = **48 B/px**. It had
no ledger entry and no term in the BLAS residency reservation until #6035.

| Resolution | Total (3 images, 2 FIF) |
|---|---|
| 1920×1080 | ~99.5 MB |
| 2560×1440 | ~176.9 MB |
| 3840×2160 | ~398.1 MB |

### TAA

[`taa.rs`](../../crates/renderer/src/vulkan/taa.rs) — one RGBA16F
(8 B/px) history image per frame-in-flight, ping-ponged the same way
as SVGF (current frame writes one slot, reads the other as history).

| Resolution | Total (2 FIF) |
|---|---|
| 1920×1080 | ~33.2 MB |
| 2560×1440 | ~59.0 MB |
| 3840×2160 | ~132.7 MB |

### Glass + Water Caustics

[`caustic.rs`](../../crates/renderer/src/vulkan/caustic.rs) (glass-side)
and [`water_caustic.rs`](../../crates/renderer/src/vulkan/water_caustic.rs)
(water-side) each own a full-resolution R32_UINT atomic accumulator image,
double-buffered per FIF. They are **not** the same size: the glass side is a
three-layer array (`CAUSTIC_COLOR_LAYERS` = 3) so RGB radiance survives the
scalar image atomics, while the water side stays at `.array_layers(1)`.

| Accumulator | Layers | B/px (2 FIF) |
|---|---|---|
| Glass (`caustic.rs`) | 3 | 24 |
| Water (`water_caustic.rs`) | 1 | 8 |

**32 B/px** combined. This ledger said 16 B/px until #2679 (PERF-D3-03) —
the RGB conversion (`610cb170`, 2026-08-11) tripled the glass side and the
doc did not follow. `caustic.rs`'s `CAUSTIC_BYTES_PER_PIXEL` derives the
glass half from `CAUSTIC_COLOR_LAYERS` and
`caustic_bytes_per_pixel_matches_documented_memory_budget` pins both halves
against the table below; `CausticPipeline::new` / `recreate_on_resize` log it.

| Resolution | Glass | Total (both accumulators, 2 FIF) |
|---|---|---|
| 1920×1080 | ~49.8 MB | ~66.4 MB |
| 2560×1440 | ~88.5 MB | ~118.0 MB |
| 3840×2160 | ~199.1 MB | ~265.4 MB |

**Compute cost of carrying them (#6341).** `composite.frag` fetches the glass accumulator's three layers
and the water accumulator once per geometry pixel whenever the water accumulator exists, and the water
accumulator is cleared every frame. Both are scene-independent, so the whole `gpu_composite` of the
bench-of-record's interior scenes bounds them: 0.051-0.097 ms at 1280x720 on an RTX 4070 Ti (Cornell
0.051, Prospector 0.055, MedTek 0.078, Whiterun 0.089, Dugout 0.097; `BENCH_stepped-camera_d9a201c71.tsv`,
TAA, 3 runs each), with the four fetches a small part of that pass. The issue's own gate for a change
(an A/B showing at least 0.1 ms) cannot be met at that size, and the water clear is 3.7 MB at 720p. No
`caustic_content_live` flag or latch was added. Scaled by pixels the whole pass is at most about 0.22 ms at
1080p; re-open if a bench at 1440p or above shows the fetches, with no water or glass in the cell,
costing 0.1 ms or more.

### SSAO

[`ssao.rs`](../../crates/renderer/src/vulkan/ssao.rs) — one R8_UNORM
(1 B/px) image per frame-in-flight (no ping-pong; computed after the
main render pass, read the following frame).

| Resolution | Total (2 FIF) |
|---|---|
| 1920×1080 | ~4.1 MB |
| 2560×1440 | ~7.4 MB |
| 3840×2160 | ~16.6 MB |

### Bloom

[`bloom.rs`](../../crates/renderer/src/vulkan/bloom.rs) — a mip pyramid
(5 down-levels + 4 up-levels, B10G11R11_UFLOAT_PACK32, 4 B/px) seeded
from a **half-resolution** base. The pyramid carries no history across
frames, but it **is** FIF-doubled like everything else on this page:
`BloomPipeline` owns one independent `BloomFrame` per frame-in-flight,
each with its own down and up images.

That is a requirement, not an oversight. `dispatch()` rewrites
`down_descriptor_sets[0]` binding 0 every frame and writes every mip with
no pre-barrier — sound only because each slot's images are exclusive to
that slot and gated by the frame fence (the #931 barrier-reduction
rationale). Collapsing `frames` to a single shared pyramid would
reintroduce the cross-frame WAR that argument depends on being absent.

Extents follow the **render** extent (`frame_extents.render`), so every
figure below shrinks under any FSR preset.

| Resolution | Per frame-in-flight | Total (2 FIF) |
|---|---|---|
| 1920×1080 | ~5.5 MB | ~11.0 MB |
| 2560×1440 | ~9.8 MB | ~19.6 MB |
| 3840×2160 | ~22.1 MB | ~44.1 MB |

### Composite HDR intermediates + depth (#3993)

[`composite.rs`](../../crates/renderer/src/vulkan/composite.rs) and
[`context/helpers.rs`](../../crates/renderer/src/vulkan/context/helpers.rs)'s
`create_depth_resources`. Unconditional render-extent VRAM that had **no row
anywhere on this page** until #3993 — the G-buffer roll-up row's "not counting
the separate HDR colour, depth, or depth-history attachments" clause pointed at
a section that did not exist.

`CompositePipeline` owns two independent screen-sized image families, not one:

| Resource | Format | B/px | Count | Total B/px |
|---|---|---:|---:|---:|
| `hdr_images` (main HDR attachment) | `R16G16B16A16_SFLOAT` | 8 | 2 FIF | 16 |
| `scene_images` (the image FSR or the native bridge consumes) | `R16G16B16A16_SFLOAT` | 8 | 2 FIF | 16 |
| `depth_image` | `D32_SFLOAT` | 4 | 1 | 4 |
| `depth_history_image` | `D32_SFLOAT` | 4 | 1 | 4 |
| **Total** | | | | **40** |

The two colour families must stay distinct — `scene_images` arrived with the FSR
tail precisely so the reconstruction input is not the same image the main pass
writes — so this is 4 images, not 2. Depth is single-buffered at both slots;
`find_depth_format` selects `D32_SFLOAT` and `depth_capture_record_copy` has
refused anything else since #3570.

| Resolution | Total (40 B/px) |
|---|---|
| 1920×1080 | ~83.0 MB |
| 2560×1440 | ~147.5 MB |
| 3840×2160 | ~331.8 MB |

That is more than the TAA, Bloom and SSAO rows combined. The 32 B/px colour half is published as
`COMPOSITE_BYTES_PER_PIXEL` in `composite.rs` and pinned against this section by
`composite_bytes_per_pixel_matches_the_memory_budget_ledger`, so a third image
family fails a test rather than drifting off this page.

### Cluster light-index buffers (#3993)

[`compute.rs`](../../crates/renderer/src/vulkan/compute.rs)'s
`ClusterCullPipeline`. Fixed-size, **not** resolution-scaled, and likewise
unledgered before #3993: `TOTAL_CLUSTERS` (16×9×24 = 3,456) ×
`MAX_LIGHTS_PER_CLUSTER` (512) × 4 B ≈ **7.1 MB per frame-in-flight**, ~14.2 MB
total. Small enough not to move the roll-up materially; recorded so a future
cluster-grid or per-cluster-light-budget change has a baseline to move from.

### FSR 3.1 Upscaler (default, `5c7acfe2`)

[`frame_upscaler.rs`](../../crates/renderer/src/vulkan/frame_upscaler.rs),
`presentation.rs`, `exposure.rs`, `crates/fsr3-sys` — plus the Stage-1
exposure meter (`exposure_meter.rs` + `exposure_meter.comp`): 2 per-FIF
1×1 R32F exposure texels (~8 B), 2 per-FIF 32 B MeterParams UBOs, one
compute pipeline and descriptor pool — negligible next to every neighbour,
ledgered for completeness. Unlike every other entry
in this section, FSR 3.1 Quality (the shipped default) renders at a **lower
internal resolution** and upscales to the swapchain's **output resolution** —
the two axes are no longer the same, so figures below are split accordingly.
Leak-free and FIF-correct (verified 2026-07-25 sweep); reactive/transparency
masks are G-buffer attachments (see [Shader Pipeline](shader-pipeline.md)'s
G-Buffer table), not counted again here. They are allocated and written
(main pass and composite pass) under `--upscaler taa` too, including the
FSR-construction-failure fallback (#2480), where nothing reads them: 2 B/px ×
2 FIF, ≈ 14.1 MB at 2560×1440. Kept deliberately — see `FSR_MASK_FORMAT` in
`gbuffer.rs` (#4203).

| Resource | Resolution axis | Notes |
|---|---|---|
| Upscaler output image | Output | One per FIF, consumed by `presentation.frag` |
| FSR 3.1 SDK working memory | Internal (per-preset scratch, driver-managed) | Allocated by the vendored FidelityFX SDK context, not a `GpuBuffer`/`Attachment` this doc otherwise tracks |
| Native-blit fallback (`--upscaler taa`) | Output | No SDK context; a plain blit, no extra resident memory beyond the existing TAA history above |

Quality-preset internal-resolution scale factor and the four-preset (Quality/
Balanced/Performance/Ultra Performance) breakdown are tracked in ROADMAP.md's
Session 60 closeout, not duplicated here.

### Volumetrics (M55) — resolution-scaled since Session 62

[`volumetrics.rs`](../../crates/renderer/src/vulkan/volumetrics.rs) — like
every other entry in this section, the froxel grid scales with the
**render** resolution (`froxel_extent`, deliberately downstream of the FSR
preset query — using the final output resolution here would silently
overspend whenever FSR Quality/Balanced/Performance is active). One froxel
column per `froxel_xy_divisor` (default **8**, Frostbite's own density) render
pixels in X/Y, `froxel_z_slices` (default 64) depth slices.

**Six volumes per frame-in-flight slot**, not two — `44 B/froxel/slot`
(`FROXEL_VOLUMES_PER_SLOT` / `FROXEL_BYTES_PER_SLOT` in `volumetrics.rs`,
which the boot log and a regression test both read):

| Volume | Format | B/froxel | Carries |
|---|---|---:|---|
| `lighting_volumes` | RGBA16F | 8 | scattering + transmittance (V-buffer) |
| `integrated_volumes` | RGBA16F | 8 | ray-marched integral |
| `combustion_state_volumes` | RGBA16F | 8 | fuel, temperature K, σ_t (total extinction), radiance calibration |
| `combustion_dynamics_volumes` | RGBA16F | 8 | velocity xyz + specific overpressure (m²/s²) |
| `combustion_optical_volumes` | RGBA16F | 8 | spectral scattering σ_s.rgb + reserved |
| `emission_history_volumes` | R32F | 4 | deterministic-emission fraction (#2809) |
| **Total** | | **44** | × `MAX_FRAMES_IN_FLIGHT` (2) = **88 B/froxel** |

Formula: `ceil(width / 8) × ceil(height / 8) × 64 froxels × 44 B × 2 FIF`

The pipeline also owns a private 64³ + 32³ R8 density-noise texture pair
(`volumetrics_base_noise` and `volumetrics_detail_noise`), **294,912 B
(288 KiB)** total. This is a second copy of the texels held by the shared
SKYAL `CloudNoiseVolumes` pair; both are resident and must be counted.

**World-space combustion local grid (#6533)** —
[`volumetrics/local_grid.rs`](../../crates/renderer/src/vulkan/volumetrics/local_grid.rs).
Not resolution-scaled: three RGBA16F atlas volumes (`state`, `dynamics`,
`optical`; 8 B per cell each) of `LOCAL_GRID_DIM`³ = 64³ cells × `LOCAL_GRID_MAX_BOXES`
= 4 boxes stacked along Z (64 × 64 × 256), per frame-in-flight slot:
`64³ × 4 × 8 B × 3 × 2 FIF` = **48 MiB resident** whenever the pipeline exists,
live boxes or not (`local_grid_resident_bytes()`). Plus, per slot, a 64 B host-readback
stats buffer, a 144 B parameter UBO, an 8 KiB device-local occupancy-brick buffer
(`BRICK_BUFFER_BYTES` = 4 boxes × 512 bricks × 4 B), and a **froxel-resolution
irradiance field** (RGBA16F, 8 B per texel: the sun-visibility and local-light radiance
the close-range fire march lights itself with; the image is **twice the froxel width**
— radiance and mean light direction side by side, `irradiance_extent` — so
320×90×64 × 8 B × 2 FIF ≈ 28 MiB at 1280×720, scaling with the render resolution
like the rest of the froxel set; `irradiance_resident_bytes()`). One more fixed
8 KiB: the baked species phase table (`combustion_phase_table`, 512×2 RGBA16F, one
image, not per slot). The grid is transient (not saved).

**Per-slot host-visible buffers** (#5208 — these rows were missing until
the 2026-10-03 audit; sizes derive from the named constants and are pinned
by `volumetrics_host_buffer_ledger_matches_the_code` in
`volumetrics.rs`). Unlike every volume above they are **fixed-size** —
they key on the 16³ fog-cluster grid and the `MAX_*` caps, never on render
resolution:

| Buffer (per frame-in-flight slot) | Size/slot | × 2 FIF | Memory |
|---|---:|---:|---|
| `fog_cluster_index_buffers` — 4096 clusters × (64 volume + 128 portal) refs × 4 B | 3,145,728 B (3 MiB) | 6,291,456 B | CpuToGpu |
| `fog_cluster_buffers` — 4096 × `GpuFogClusterEntry` (4 × u32) | 65,536 B | 131,072 B | CpuToGpu |
| `fog_volume_buffers` — `GpuFogVolumeUpload` (16 B header + 512 × 96 B) | 49,168 B | 98,336 B | CpuToGpu |
| `combustion_occupancy_buffers` (#4784) — 4096 × u32 | 16,384 B | 32,768 B | CpuToGpu |
| `combustion_light_moment_buffers` — 256 × `GpuCombustionLightMoment` (8 × u32) | 8,192 B | 16,384 B | GpuToCpu readback |
| `param_buffers` — `VolumetricsParams` UBO (2 × mat4 + 13 × vec4) | 336 B | 672 B | CpuToGpu |
| `integration_param_buffers` (#5953) — `IntegrationParams` UBO (1 × vec4) | 16 B | 32 B | CpuToGpu |
| **Total** (`volumetrics_host_buffer_bytes`) | **3,285,360 B** | **6,570,720 B** (~6.27 MiB) | |

All but the moment readback are BAR-eligible CpuToGpu, and the index lists
alone are the bulk — the exact pressure class #4889 had to degrade around.

One device-limit wrinkle (#4781): the grid's X/Y are 3D-image dimensions,
bounded by `maxImageDimension3D` (2048 on Mesa ANV and lavapipe), not by the
2D limit the render extent itself is checked against. When an explicit
`--froxel-xy-divisor` below what fits would create an over-limit image,
`fit_froxel_divisor_to_device` raises the divisor to the smallest value whose
grid fits (with a warning), so the tables above are ceilings on such devices.
The local-grid irradiance image is twice the froxel width (#6827), so the
froxel width must fit half the limit: the default 8 covers an 8192-wide render
at a 2048 limit, and a 16384-wide one is raised to 16.

| Render extent | Grid (W×H×64) | Froxels | Total (6 volumes, 2 FIF) |
|---|---|---:|---:|
| 1920×1080 | 240×135×64 | 2 073 600 | **~183 MB** |
| 2560×1440 | 320×180×64 | 3 686 400 | **~324 MB** |
| 3840×2160 | 480×270×64 | 8 294 400 | **~730 MB** |

**This is still the largest resolution-scaled allocation in the engine.** The
grid keys on *render* extent, so an FSR preset shrinks it quadratically — FSR
Quality (1.5×) at 1080p output renders 1280×720 for **~81 MB**, and at 4K
output renders 2560×1440 for **~324 MB**.

Budget per preset rather than against one ceiling — a single number is true for
the default and false for a mode nobody targets:

| Configuration | Volumetrics (6 volumes) | + local grid (irradiance field + atlas, #6837) | Fixed floor (all resolution-scaled rows + scene SSBOs) |
|---|---:|---:|---:|
| 1080p native | ~183 MB | ~117 MB | ~1.22 GB |
| 4K output, FSR Quality (renders 1440p) | ~324 MB | ~168 MB | ~1.72 GB |
| **4K native** (`--upscaler taa`) | ~730 MB | ~316 MB | **~2.64 GB** |

The local-grid column is the froxel-resolution irradiance image (16 B per froxel
per slot: radiance and mean light direction side by side, 2 FIF) plus the fixed
48 MiB of atlas volumes, `local_grid_reservation_bytes`. It is resident whenever
the pipeline exists, and the BLAS residency reservation bills it
(`screen_scaled_reservation_bytes`) — until #6837 the reservation carried only
the six-volume column, so the table's floor and the budget both understated the
grid by this much. The floor column above is those rows plus this one.

Native 4K leaves ~1.36 GB for vertices, textures, BLAS and TLAS against a
~0.97 GB typical FNV interior, so the `< 4 GB` target still holds there. It
was **~4.51 GB — over the ceiling before any content loaded** — at the previous
`froxel_xy_divisor` of 4.

Four of the six volumes — the three combustion transport fields and the
emission-history sidecar — are allocated unconditionally with the pipeline
(`context/mod.rs`), so they are resident in every session including scenes that
never light a fire. That is 28 B of the 44 B/froxel/slot that fog alone does
not need: **~116 MB of the 183 MB at 1080p, ~464 MB of the 730 MB at native
4K.**

The end state is to move them into local high-density volumes attached to the
effect, which is where compact fire belongs anyway — advection is numerically
diffusive, so a coarser global grid roughly doubles smear per step and fire
degrades at `/8` in a way fog does not.

**Measured, not assumed** (2026-08-21, one binary, `--froxel-xy-divisor 4` vs
`8`, fixed camera, `--upscaler taa`, capture at a fixed frame):

| Scene | mean \|Δ\| per channel | where the difference is |
|---|---:|---|
| `--combustion-lab` (fire + fog) | 2.79 / 255 | flame region mean **7.18**, max **188**; rest of frame mean 2.59 |
| FNV exterior `--grid 0,0` (fog, no fire) | **0.03 / 255** | 0.01 % of pixels differ by more than 8 |

At `/4` the flame is a coherent tapered plume; at `/8` it breaks into two or
three blocky columns with a squared top — the exact failure `0ff7b537` raised
the density to avoid. The fog path is essentially insensitive to the divisor.
So the divisor's whole perceptual cost is combustion, which is the argument for
moving combustion local rather than for paying 4x globally. Note that neither a
bilateral composite upsample nor a blue-noise march offset recovers this: both
address sampling artifacts in the fog read, while this is advection diffusion in
the transported field. The 2026-09-21 single-pass BFECC error correction
reduced that per-step diffusion (cooled-smoke gradient energy +24% at `/8` at
flat cost — see `procedural-volumetric-fog.md`), which relieves the symptom but
does not change the argument. Once they are local, the global grid is
two volumes at 24 B/froxel (~199 MB at native 4K) and its density stops being a
fire question at all. Runtime work, tracked separately.

Note the inject and integrate dispatches are *already* skipped in a fogless
frame — `requires_dispatch` falls back to `record_neutral_frame`, a single clear
to `(0,0,0,1)` that composite applies as an exact no-op. The unconditional cost
is residency, not bandwidth.

Prior to Session 62 (2026-07-26→2026-08-01) the grid was a **fixed**
160×90×128 volume regardless of resolution (≈59.0 MB total, the flat
`56 MB` figure this section previously documented at every resolution —
that older figure used a binary-MiB basis rather than this doc's
decimal-MB convention elsewhere).

The old claim here — "understating peak 4K VRAM by almost exactly 2× (118.0 MB
vs. 59.0 MB)" — was **circular**: it checked the pre-Session-62 grid against the
bad summary row rather than against the code. That `~29.5 MB` row was the fixed
160×90×128 grid counted at half its multiplicity, with a 4× resolution scale
bolted onto a grid that by definition did not scale — wrong three ways at once.
The real understatement was ~18×.

The grid then grew along **two independent axes** without either reaching
this ledger (#3117): `froxel_xy_divisor` went 8 → 4 in `0ff7b537`
(2026-08-17), quadrupling the froxel count, and the per-slot volume set went
2 → 6 across `0ff7b537`→`4a35819e`. That `/4` default was denser so compact
fire and smoke did not collapse to one blocky ray column, at the price of 4×
the VRAM and 4× the inject dispatch. It no longer ships: the default has been
**8** since the #3611-era retreat (`VolumetricsConfig::default` in
`upscaling.rs`, with a comment on why), and every figure in this section is
stated at `/8`. `/4` remains reachable as an explicit `--froxel-xy-divisor 4`
and costs what the paragraph above measured.

---

## Acceleration Structures (BLAS / TLAS)

[`acceleration/constants.rs`](../../crates/renderer/src/vulkan/acceleration/constants.rs)

### CPU instance identity storage

TLAS canonicalization sorts by `(BLAS address, full EntityId)` so raster draw
reordering cannot exchange distant transforms between refit leaves sharing a
mesh. It retains one SSBO-indexed entity-ID lookup and one canonical ID vector
per live frame-in-flight slot. With the current 4-byte `EntityId`, the logical
storage is `4 × (draw count + TLAS count × 2)` bytes, about **3.15 MB** when all
three counts reach the 262,144-instance ceiling. Vec capacity can exceed the
logical length. All three buffers reuse capacity and shrink above
`2 × max(working set, 512)` entries; per-slot caches shrink when that slot next
records successfully. `ctx.scratch` exposes the lookup as
`tlas_entity_ids_scratch` and the aggregate slot caches as
`tlas_entity_ids_cache`. This is host memory, not additional VRAM.

### Scratch buffers

| Constant | Value | Role |
|---|---|---|
| `BLAS_REBUILD_SLACK_BYTES` | 16 MB | Retained headroom above peak before BLAS-scratch shrink |
| `TLAS_SCRATCH_SLACK_BYTES` | 256 KB | Retained headroom above peak before TLAS-scratch shrink |
| `TLAS_REBUILD_SLACK_BYTES` | 1 MB | Retained headroom above peak before TLAS instance-buffer shrink |

`shrink_blas_scratch_to_fit` runs at cell-unload
([`unload.rs`](../../byroredux/src/cell_loader/unload.rs)) and on swapchain
recreate ([`resize.rs`](../../crates/renderer/src/vulkan/context/resize.rs))
to reclaim VRAM after a peak scene is evicted or the swapchain resizes.

`shrink_tlas_to_fit` and `shrink_tlas_scratch_to_fit` (#1911 / REN-D1-01) are a
**different** call site with a stricter precondition: they run at the end of
every `draw_frame`
([`draw.rs`](../../crates/renderer/src/vulkan/context/draw.rs), post
`current_frame` increment), targeting the FIF slot whose fence was just
waited at this frame's start — not cell-unload. A future teardown path
copying the "runs at cell-unload" placement for these two would hit the
#1782 class of bug: destroying TLAS/instance buffers that an in-flight
command buffer still references.

### Reserve floors

| Constant | Value | Role |
|---|---|---|
| `MIN_TLAS_INSTANCE_RESERVE` | 8 192 instances | Never shrink the TLAS instance buffer below this |
| `WORKING_SET_FLOOR` | 8 192 instances | Post-shrink TLAS capacity floor |
| `MIN_BLAS_BUDGET_BYTES` | 256 MB | BLAS-budget floor after `(compatible allocation heap − screen-scaled pass reservation) / 3` |
| `MAX_BLAS_BUDGET_BYTES` | 1 GiB | BLAS-budget ceiling; prevents DEVICE_LOCAL system-memory heaps from authorizing multi-GiB process residency |

### Build flags (split post #1196)

| Constant | Value | Applies to |
|---|---|---|
| `UPDATABLE_AS_FLAGS` | `PREFER_FAST_TRACE \| ALLOW_UPDATE` | TLAS (refit on static-layout frames) |
| `SKINNED_BLAS_FLAGS` | `PREFER_FAST_BUILD \| ALLOW_UPDATE` | Skinned BLAS (refits >> builds at steady state) |
| `STATIC_BLAS_FLAGS` | `PREFER_FAST_TRACE \| ALLOW_COMPACTION` | Static mesh BLAS (compact after build) |

`SKINNED_BLAS_FLAGS` deliberately uses `FAST_BUILD` not `FAST_TRACE`:
empirically on RTX 4070 Ti, small skinned-mesh BVHs (~5K–15K triangles)
produced worse total GPU cost with `FAST_TRACE` (wider tree adds refit
overhead that exceeds the traversal saving). Switching back recovered
+15.8 FPS on Prospector (R6a-prospector-regress, 2026-05-16).

### LRU eviction

`AccelerationManager::evict_unused_blas` runs at **four** points inside
`build_blas_batched`: pre-batch, mid-batch (triggered at 90% of BLAS budget),
per mesh at the admission step once residency plus the batch crosses the
budget (#4196), and once at the head of the compaction phase (`alloc_compact`,
#2927 / `PERF-D3-03`). The admission pass runs regardless of loop index —
per-reference batches are a handful of meshes and never reach the mid-batch
interval — and a pass that reclaims nothing declines the rest of the batch.
The compaction pass passes the exact `total_before + total_after` peak
rather than `0`, because it is the only site that sees a batch's real
residency peak — the compaction destinations are allocated while every Phase-1
original is still live. Mid-batch check interval:
`BATCH_EVICTION_CHECK_INTERVAL` = 64 BLAS builds. `StaticBlasWorkingSet::can_evict`
protects entries required by the current working set; among eligible victims,
LRU chooses the BLAS with the smallest last-used frame tick.

One more call site (#1911 / REN-D1-01), with `pending_bytes = 0` (#1792 —
it has no in-flight batch context to report on top of): a per-frame call at
the tail of `draw_frame`'s TLAS-build block, which since `7463204e` ("split
`draw_frame` into phase helpers") lives in
[`dispatch_skin_and_cluster.rs`](../../crates/renderer/src/vulkan/context/dispatch_skin_and_cluster.rs),
not `draw.rs` — the behaviour is unchanged, only the file. Note the split
separated it from its end-of-frame neighbours: `shrink_tlas_to_fit` and
`shrink_tlas_scratch_to_fit` **are** still in `draw.rs`, so adjacent work
described in the same breath now lives in two files (#3997).

#2914 — this paragraph used to name a third site, "a single-shot guard
inside `build_blas` itself … for the ad-hoc / UI-quad / lazy-upload path".
That was wrong twice over: the single-shot `build_blas` /
`build_blas_for_mesh` pair had **no caller anywhere in the workspace**, and
the UI quad is uploaded with `for_rt = false`, so it never had a BLAS to
guard. Both functions were deleted under #2914, following the #1141
precedent that removed the skinned sibling `build_skinned_blas`. Every
static BLAS is now built through `build_blas_batched` (the M40 cell-loader
path), which carries its own pre-batch and mid-batch eviction guards.

BLAS refit count before a forced rebuild: `SKINNED_BLAS_REFIT_THRESHOLD`
= 600 frames (~10 seconds at 60 FPS), **plus a stable per-entity offset** of
`entity_id % SKINNED_BLAS_REFIT_JITTER` with `SKINNED_BLAS_REFIT_JITTER` = 60
— an effective limit of **600–659**, computed by
`predicates.rs::skinned_blas_refit_limit`. Past that the BLAS is rebuilt from
scratch to prevent BVH quality decay.

The offset is deliberate (#3669): without it a continuously animated cohort
that started together drops and rebuilds in the same frame, turning a smooth
cost into a spike. It is derived from the entity id rather than randomised, so
a given entity's rebuild cadence is stable across runs. An operator measuring
a rebuild at frame 641 is seeing the stagger, not a bug — this paragraph read
a flat "after 600 refits" until #3995's batch, with no way to tell the two
apart.

### Per-frame BLAS recovery

`restore_missing_static_blas_for_draws` rebuilds static BLAS that LRU eviction
reclaimed while their meshes were off-screen. Since #4180 it runs between
frames (`App::step_static_blas_restore`, after `step_streaming`) rather than
inside the render driver, and it is bounded three times (#3540, #4180):

| Bound | Constant / symbol | Value | What it stops |
|---|---|---|---|
| Required residency | `predicates.rs::plan_static_blas_restore` | — | Declines the pass when already-resident BLAS required by the upcoming TLAS consume the budget. It does **not** project the size of the missing visible set. The builder admits actual allocations under the budget; the current working set is protected from eviction. |
| Per-frame cap | `MAX_STATIC_BLAS_RESTORES_PER_FRAME` | 256 | Bounds how many rebuilds one frame may issue. Without it, Starfield's `citycydoniamainlevel` sat single-threaded on frame 0 for ~10 minutes with RSS oscillating 12 → 20.6 GB. |
| Time bound | the caller's `deadline` (`step_streaming`'s, else `STREAMING_APPLY_BUDGET`) | 16 ms allowance, shared | Rebuilds in chunks of 1, 2, 4, … and stops between chunks once the deadline passes; the first chunk is always admitted. A count cap alone admitted ~100 ms stalls: restores measured ~0.2–0.5 ms per mesh on the FNV `grid-soak` (#4180). |

Both are in `acceleration/constants.rs` / `acceleration/predicates.rs` and had
no row here until #3998.

The required-residency policy replaced the mean-size fit projection in
`b9e961eeb`. It allows small missing meshes to be restored even when large
unused meshes inflate the resident average. As the camera moves, handles can
leave the protected working set, become idle eviction candidates, and later
need restoration again. The count/deadline limits bound each recovery slice;
they do not prove that sustained eviction/rebuild churn is absent. #4795 still
requires an old/new moving-camera comparison under a constrained BLAS budget,
including restore/eviction counts, RT completeness and frame-time percentiles,
before selecting any re-admission hysteresis.

---

## Texture Registry

[`crates/renderer/src/texture_registry/`](../../crates/renderer/src/texture_registry/)

| Item | Value |
|---|---|
| Bindless slot capacity (`max_textures`) | `min(device.maxPerStageDescriptorUpdateAfterBindSampledImages, 65 535) / 2` = **32,767** on a device reporting ≥ 65,535. `device.rs` computes the per-stage ceiling; `context/init.rs` halves it per binding so the 2D and cube arrays together stay inside the per-stage limit. Handles share one index space across both arrays, so this is the real slot budget: the ceiling on distinct texture keys in a session (below) |
| Descriptor pool | `max_textures × 2 × MAX_FRAMES_IN_FLIGHT` combined image sampler descriptors — each per-frame set carries **two** `max_textures`-sized bindings — plus one storage-buffer descriptor per set for the first-level table |
| First-level table (M39) | one host-visible `u32[max_textures]` per frame slot (set 0 binding 2) = **128 KiB × 2** at 32,767 slots: the chain level each 2D slot's image starts at, read by `residentLod` (`texture-streaming.md` §3.2). Allocated whether or not streaming is on |
| Staging pool cap | 128 MB (retained after upload flush, #239) |
| Upload sub-batch bound | `MAX_UPLOAD_BATCH_BYTES` = the 128 MiB staging retention budget: `flush_pending_uploads` submits at most this many staged bytes per fence wait (one larger texture goes alone, #4197) |
| Promotion upload cap | `MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME` = **32 MiB**: `flush_pending_promotions` takes queued streaming promotions in order until their staged bytes reach this in one frame (one larger change goes alone), and at most `MAX_RESIDENCY_CHANGES_PER_FRAME` = **64** changes: a demotion stages nothing, so a budget drop would otherwise land thousands of image replacements in one frame. It rides the same staging pool and sub-batch path as a cell-load flush (TXS-UP-004), so it adds no second retention budget |
| Texture pool budget | `texture_registry::derive_budget`: `F × capacity − reserve`, floored at `MIN_DERIVED_BUDGET_BYTES` = **128 MiB**. `F` = `BUDGET_FRACTION_PERMILLE` = **800** ‰ (the engine's 80 % "approaching OOM" line); `capacity` = the live `VK_EXT_memory_budget` DEVICE_LOCAL budget, else the smallest DEVICE_LOCAL heap; `reserve` = the process's device-local bytes in use less texture-image bytes (live and retiring), plus the static BLAS's remaining headroom under its own budget. Re-derived twice a second while streaming is on; `render.texture_budget_mib` (default 0 = derive) replaces the whole expression |
| Deferred-destroy countdown | `MAX_FRAMES_IN_FLIGHT` = 2 frames |

**Texture pool and eviction (M39, textures that stream).** A
streamable 2D DDS keeps its **floor** (the levels at or below 256 px, or a BA2
record's last chunk) resident while it has a holder; the levels above are
promoted on demand and demoted under pressure. The pool is every streamed
texture's resident levels plus the **whole** textures (cubemaps, single-level
and within-floor chains, RGBA uploads). `apply_wanted` spends the budget in
payload bytes, counting a queued change, and a promotion the host is still
reading, at the level it will leave resident (TXS-BUD-008). Over budget it
takes one level at a time, never below a floor: from textures outside the
120-frame hysteresis window before those promoted inside it, oldest
last-wanted frame first, and among equals the levels finer than wanted before
wanted ones, one level each (TXS-BUD-003). A promotion that does not fit first
evicts in that order, only from textures outside the window that were last
wanted strictly before it; if that cannot make room it is declined and
counted, evicts nothing, and the texture keeps the image it has
(TXS-BUD-004/007). So a texture wanted this frame is never evicted to fund
another's promotion. A texture with a change on its way is not moved until it
lands. Floors and **whole** textures are never evicted: when they alone
exceed the budget one warning names both totals (TXS-BUD-002). Retiring
images (replaced by a promotion or demotion, waiting `MAX_FRAMES_IN_FLIGHT`
frames in `pending_destroy`) are counted apart and do not count against the
budget; `tex.residency` prints their bytes. `tex.residency` prints the budget with its derivation, the resident,
peak, floor and retiring bytes, and the eviction and decline counts; the
`tex-stream:` bench line carries the same counters. With streaming off there
is no budget and no eviction: every texture uploads its full chain and stays
until its last holder drops.

When the bindless array fills, new uploads are rejected with an error and the
caller (`asset_provider::resolve_texture`) falls back to the checkerboard
handle — degrades gracefully, no crash/corruption. A budget overrun never
does this: it demotes or declines a promotion instead.

**A slot belongs to its texture (#7724).** A slot is taken the first time a
cache key (path, clamp mode, 2D or cube, colour space) is registered, and stays
with that key for the registry's life. When the last holder releases it, the
image is destroyed through the deferred-destroy ring and the slot draws the
fallback; loading the key again uploads into the same slot. No other key is ever
given it, so a dangling `GpuInstance.texture_index` can name only the texture it
meant or the fallback (#372). Lookups (`acquire_by_path`, `get_by_path`,
`has_any_view_of_path`) treat a released slot as not loaded, and a streaming
read overtaken by a release is discarded when it lands.

Slots therefore count the distinct textures a session has seen, not its loads.
Before #7724 every reload took a new slot, and the FNV soak ran out at about
cycle 30 (§ Session growth). Two things still consume the array:

- more than 32 767 distinct keys in one session;
- `register_rgba` textures, which have no key (the two HUDs, the `--menu` /
  `--swf` overlay, the video overlay, the ground-cover detail atlas): each
  registration takes a new slot, and each of these registers once and then keeps
  or updates its handle. A texture that is released and registered again is
  keyed (`register_rgba_keyed`): a MenuXml document's canvas (the loading menu
  reopens on every load), a movie menu's canvas, and the Oblivion tree-LOD
  billboard atlas (#7730).

`TextureRegistry::live_slot_count()` / `dead_slot_count()` split held slots from
released ones, `stats` prints the total, `p5-soak.sh` records it per cycle and
fails on a full registry, and `check_slot_available` logs a one-time warning at
90 % capacity.

### Terrain per-layer height maps (#6195, #6314)

[`crates/terrain-height/`](../../crates/terrain-height/) /
[`asset_provider/terrain_height.rs`](../../byroredux/src/asset_provider/terrain_height.rs)

| Item | Value |
|---|---|
| Resident map (one per distinct terrain layer) | BC4 `.dds` (0.5 B/texel) with a full mip chain, edge capped at `MAX_EDGE` = 1 024: 1 024² × 0.5 B × 4/3 = **0.67 MiB** |
| Resident total | a resident exterior carries a few dozen distinct layers → **~20–30 MiB** VRAM, one bindless texture slot each (the `base_height_index` + 8 layer handles of `GpuTerrainTile`) |
| Disk cache | `terrain-height/` next to the executable (`BYRO_CACHE_DIR` overrides the parent), one `.dds` + `.json` per source, keyed on the generator version, tier, green convention and the raw source bytes |
| Transient decode (cache **miss** only) | at most two `terrain_height` jobs run at once on the [engine worker pool](worker-pool.md). Each decodes its source to RGBA8 (up to 2 048² × 4 B = 16 MiB) and holds more while generating: **72 MiB** measured peak growth per job, declared to the pool as 96 MiB. A warm-cache job returns before the decode (#6314) |

The maps are a texture class of their own, separate from the authored
terrain diffuse/normal layers they are derived from.

---

## Mesh Registry

[`crates/renderer/src/mesh.rs`](../../crates/renderer/src/mesh.rs)

| Constant | Value | VRAM |
|---|---|---|
| `MAX_MESH_SLOTS` | 16 777 216 (1 << 24) | handle-table slots only (not VRAM) |
| `VERTEX_POOL_SOFT_CAP` | 7 M vertices | ~728 MB (104 B/vertex) |
| `VERTEX_POOL_HARD_CAP` | 7 M vertices | ~728 MB (same as the admission threshold) |
| `INDEX_POOL_SOFT_CAP` | 28 M indices | ~112 MB (4 B/index) |
| `INDEX_POOL_HARD_CAP` | 28 M indices | ~112 MB (same as the admission threshold) |
| `DEAD_SPAN_CREDIT_PERCENT` (`pool_ceiling`) | 25 % over the hard caps: 8.75 M vertices, 35 M indices in the global pools (the bound buffer plus the host tail) | host RAM only: up to ~210 MB (+182 MB vertices, +28 MB indices) above the cap figures between a scene-mesh drop and the compaction in `rebuild_geometry_ssbo`, all of it in the host tail, since the bound buffer was built from a compacted pool. Admission tests *live* geometry (the pool less the dead spans, #6106), and the rebuilt SSBO is always the compacted pool, so VRAM stays at the caps |
| Terrain-patch pool (TSD-4, reserved once at init) | 24 fine (4 225 vertices, 24 576 indices) + 24 coarse (1 089 vertices, 6 144 indices) = 127 536 vertices, 737 280 indices | ~13.3 MB + ~2.9 MB = ~16.2 MB of the global pools, permanent: uploaded global-only as the registry's first handles, admitted as Essential and never dropped (~1.8 % of the vertex cap) |

The vertex stride is 104 B (20 × f32 + 4 × u32 + 8 × u8 — position,
colour (widened `vec3`→`vec4`, `cd2b5fe4`), normal, UV, bone
indices/weights, splat channels, tangent); test-pinned
(`assert_eq!(size_of::<Vertex>(), 104)`, `crates/renderer/src/vertex.rs`).
The historic soft thresholds are now strict admission caps: hard caps return
an error and the loader skips subsequent meshes. This bounds the global
source geometry before duplicate mesh uploads and BLAS allocations can turn
it into a host-memory OOM. `check_pool_growth()` is called at every upload.

The caps were raised from 4 M / 16 M to 5 M / 20 M (+104 MB vertices, +16 MB
indices at the caps) after the FO4 `grid-cross` boundary gate measured the old
ceiling refusing real content: at 4 M a Commonwealth traversal from (0, 0) at
radius 1 peaked at 3 997 683 vertices, closed admission, refused 37 meshes
(including terrain cells (4, 0) and (4, 1), which draw as a void with no ground
or water) and starved the LOD ring (`lod_starved=1`). At 5 M the same route
settles with ~10 % more resident entities. The `BYROREDUX_GEOMETRY_CENSUS=1`
census attributes the pool: at radius 4 around the river fixture it held
4.95 M vertices, 4 603 of 5 315 meshes being full-detail cell props (terrain 81,
water 12, LOD 192) — so FO4 beyond radius ~3 exceeded even 5 M / 20 M, and the caps were raised again to 7 M / 28 M (+208 MB vertices, +32 MB indices at the caps) so FO4 radius 4's distant object LOD (686 quads held back at 5 M) fits.

**Admission tiers** (`GeometryAdmissionClass`, `PoolReserve`): the caps are
not shared equally. There are three tiers, in priority order ground > actors >
props, and each stops short of the cap by what the tiers above it have **not yet
used** of their reserves. The ceiling is tested against the whole live pool,
which already holds those tiers' geometry:

| Tier (`GeometryAdmissionClass`) | Who | Ceiling | Refusal latch |
|---|---|---|---|
| `Essential` | terrain, water, terrain LOD, the terrain-patch pool | the full cap | global (`scene_geometry_admission_open`) |
| `Actor` | the player and NPC bodies | cap less the unused ground reserve | actor (`actor_geometry_admission_open`) |
| `Prop` | placed statics, object / tree / placement LOD | cap less the unused ground *and* actor reserves | prop (`prop_geometry_admission_open`) |

A prop refused at its ceiling can therefore never close admission for the
ground. Every latch reopens with the compaction a cell unload triggers.

The reserve (`PoolReserve`: ground and actor, vertices and indices) defaults to
`DEFAULT_GROUND_RESERVE_PERCENT` = 3 % and `DEFAULT_ACTOR_RESERVE_PERCENT` = 2 %
of each cap (props get 95 %, as the first version of the reserve did) until the
host sizes it for the real exterior radius with `MeshRegistry::set_pool_reserve`
(`streaming_helpers::exterior_pool_reserve`: the ground's need grows with the
radius, plus a bounded terrain-LOD ring, the terrain-patch pool and room for
actors). The reserve is the ground's whole guarantee against props, so it has to
count everything admitted as `Essential`. The host's request
is clamped so props and actors keep at least half of each pool. Measured at FO4
radius 4 around the river fixture before the split: the pool reached its cap,
the player's head and hair were refused, and terrain could be; after it, only
two distant Object-LOD meshes were refused and every terrain, water and actor
upload succeeded. The reserve is carved out of the existing caps, so it adds no
memory.

Until #7433 each reserve was held back in full even after its own tier had
loaded into it, which charged the ground twice. At FO3 Wasteland's default
radius that refused props at 5 061 175 live vertices and held back 60
distant-LOD quads, about 1.9 M below the cap. Measured on 2026-11-27 after the
fix, at the default radius (`--grid 0,0`, FO4 `-21,21`, Skyrim `5,-3`), each
run `held_back=0 verdict=PASS` with no refused upload, against a ground reserve
of 1 466 361 vertices / 6 783 672 indices:

| Game | Live vertices | Ground vertices / indices | Actor vertices |
|---|---|---|---|
| FO3 `Wasteland` | 5 319 100 | 1 211 939 / 6 309 234 | 177 042 |
| FNV `WastelandNV` | 5 587 796 | 1 079 608 / 6 110 787 | 460 865 |
| Skyrim SE `Tamriel` | 3 371 431 | 1 049 687 / 5 447 670 | 221 734 |
| FO4 `Commonwealth` | 6 364 702 | 1 042 516 / 5 306 061 | 411 664 |

The `geometry-census-tiers:` line (`BYROREDUX_GEOMETRY_CENSUS=1`) prints these
figures and the two reduced ceilings at each geometry SSBO build.

**Registry overflow guard** (`667d1a28`): `NifImportRegistry` now defaults
to a 2 048-entry LRU cap (configurable via `BYRO_NIF_CACHE_MAX=N`; `=0`
disables the LRU). Before this guard, unbounded cell loads could silently
exhaust the `MAX_MESH_SLOTS` table.

### Global geometry SSBO rebuild (#3298 / #3463)

The pool rows above are **single-generation** figures. Growing the global
geometry SSBO takes one of two paths, and one of them is transiently
double-buffered:

| Path | Gate (`geometry_rebuild_needs_idle`) | Resident generations | Extra peak |
|---|---|---|---|
| Resumable (`GeometryRebuildInProgress`) | the duplicate fits: device-local usage plus the projected size stays at or under 80% of the live `VK_EXT_memory_budget` budget. Without a budget reading: projected < `GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES` (256 MiB). Fills the new buffers by buffer-to-buffer copies of the survivors and an upload of the host tail | 2 | the projected size, admitted only below the 80% line (≤ 256 MiB without a reading) |
| Atomic idle-reclaim (read-back) | the duplicate does not fit, or its allocation failed, or `BYROREDUX_GEOMETRY_REBUILD_READBACK=1`; existing buffers present. Reads the survivors back to host memory first | 1 | — (old released before new is allocated); host RAM holds the survivors until the new buffers are built |

The resumable path allocates the full-size replacement **while the old
generation is still bound and serving draws**, and swaps only when both
targets are fully copied — an accepted trade (#3298) that turns a
multi-hundred-ms atomic stall into bounded per-frame chunks. `#3443`
restored the idle gate; it now measures the headroom instead of assuming
it. The 80% line is the same "approaching OOM" fraction the allocator's
usage warning uses (`allocator::approaching_oom_line`), and `heapUsage`
counts every generation still allocated, so stacked generations push a
later rebuild onto the atomic path. With a budget reading the doubling is
**headroom-bounded, not size-bounded**: on a card with room it can reach
2× the `VERTEX_POOL_HARD_CAP` + `INDEX_POOL_HARD_CAP` figures, so budget
arithmetic from this page must use the 80% line, not the 256 MiB constant.
Without a reading (no `VK_EXT_memory_budget`) the 256 MiB ceiling still
bounds it. FO4 Commonwealth grid-cross on a 12 GB card: the per-crossing
374–432 MiB rebuilds moved from the idle path (210–310 ms frames) to the
resumable one.

**Compaction on the host tail.** After cell unloads leave holes,
`compute_compaction_plan` works out the compacted layout without changing
anything, and the survivors in the host tail are then moved down with
`copy_within` (`commit_compaction_layout`). Survivors the device already
holds are not moved on the host at all: they become buffer-to-buffer copy
ranges in the rebuild (§ Replacing the host pools). The layout must have
survivors ascending and disjoint in slot order with none straddling the tail's
origin, which uploads produce and compaction preserves. It is checked each
time; any other layout is left uncompacted and logged once, where it used to
take the allocating copy.

**Plus a second, distinct retained staging pool — the mesh side.** This is
separate from `TextureRegistry::staging_pool` (the "Staging pool cap" row in
the [Texture Registry](#texture-registry) section above); `MeshRegistry`
builds its own `geometry_staging_pool`, also at `DEFAULT_STAGING_BUDGET_BYTES`
(128 MiB), via the same `StagingPool::new`. A chunked rebuild's host-tail upload acquires
`GEOMETRY_REBUILD_CHUNK_BYTES` (64 MiB) once for the vertex chunk and once
for the index chunk — up to 128 MiB total, i.e. the *entire* budget, not
just one chunk (its buffer-to-buffer copies stage nothing, and a rebuild with
no tail touches the pool not at all). Because both entries sit inside the retained budget,
`release` keeps them rather than evicting them, and there is no production
`trim_to(0)` caller anywhere in the workspace for either staging pool — so
this stays resident for the process lifetime after the first chunked
rebuild. This is new steady-state residency, not pre-existing: the
pre-#3298 atomic path staged the *whole* vertex/index buffer in one
`acquire` (commonly 600+ MiB for a large scene), which immediately blew
the 128 MiB budget and was evicted largest-first, leaving the pool near
empty — #3298 changed the mesh pool's steady state, not its cap.

Source of truth for the doubling is `GeometryRebuildInProgress`'s own doc
comment (`crates/renderer/src/mesh/geometry_ssbo.rs` since #3451); this row
exists so a budget decision made from this page does not silently assume one
generation.

### Replacing the host pools

**Built** ([Memory Residency PRD](../prd/memory-residency.md) Phase 5,
MRS-GEO-001…007). `MeshRegistry` kept `pending_vertices` / `pending_indices`
for the session so that the next rebuild had a source to copy from; they were
the registry's whole pool, a second copy of what the global buffers hold. They
are now `tail_vertices` / `tail_indices`, with `tail_origin_vertices` /
`tail_origin_indices` the global position of their first element.

**Host side: a tail, not a pool** (MRS-GEO-001). The vectors hold only what has
been appended since the last flush. A mesh's offset is its global position:
`tail_origin + position in the tail`. The first build and every rebuild's swap
copy the tail to the device and release it (`release_flushed_tail`); what was
appended while a chunked rebuild ran stays. Admission, the pool caps and the
census read `pool_vertices()` / `pool_indices()`, the origin plus the tail.
`rollback_global_geometry` and `abandon_scene_geometry_group` truncate the
tail, so a flush must not run between a mark and its rollback; both are
synchronous and a flush only runs from the frame driver
(`rollback_and_group_abandon_work_behind_a_flush`).

**Growth and compaction are device copies** (MRS-GEO-002). A rebuild
allocates the new buffers and fills them with `vkCmdCopyBuffer`: each surviving
device-resident range copied from the bound buffer (`GpuBuffer::copy_ranges_from`;
the global buffers carry `TRANSFER_SRC`), then the host tail uploaded behind
them. `plan_rebuild_steps` orders the work as a queue of steps of at most
`GEOMETRY_REBUILD_CHUNK_BYTES`, one per frame as before. A step packs as many
surviving runs as fit the chunk into one `vkCmdCopyBuffer` of several regions
(`pack_runs`), so the number of steps follows the bytes moved and not the
number of runs: cut one step per run, a compaction that left many small
survivors held the rebuild, and the streaming settle behind it, for a frame per
run (the FO4 soak's baseline sample caught the world 1,417 TLAS instances short
until this was fixed). A compaction is the
same rebuild with fewer, adjacent survivors joined into one run
(`compute_compaction_plan`), its offsets published at the swap (#3372). The
plan changes nothing; the host tail rearranges only when it is committed, so a
read-back that fails leaves the pools as they were. Each rebuild logs one line:

```
geometry rebuild: path=device_copy|readback|build device_copy_bytes=N host_upload_bytes=N readback_bytes=N host_bytes_held=N
```

**When both generations do not fit** (MRS-GEO-003, Q3): the surviving ranges
are read back into the host tail (`GpuBuffer::read_range_to_host`, through one
reused host-readback buffer of at most one chunk), the device is idled, the old
generation is freed, the new one is built from the host copy, and the host copy
is released. The host holds the survivors for that rebuild only; the line above
reports them as `readback_bytes`. It is the same path a failed second allocation
falls back to. `BYROREDUX_GEOMETRY_REBUILD_READBACK=1` forces it for any rebuild
that has an old generation, so A13 can run it on a card with room.
`host_geometry_pool_bytes()` counts the held tail, but a `mem:` sample cannot
land inside the synchronous rebuild, so the line above is where the figure is
published.

**Sharing without the bytes** (MRS-GEO-004). Registering a mesh for sharing
records a `GeometryRecord`: a SHA-256 of the RT flag, both counts and the
sanitised vertex and index bytes, with the counts and the flag. A lookup still
finds candidates by the 64-bit fingerprint, which is an accelerator and cannot
decide; two meshes share only when digest, counts and RT flag are all equal.
This replaces a byte proof with a digest proof: content crafted or accidental
cannot collide a SHA-256 in practice. The digest is taken from the bytes while
they are still in the tail, at registration, and for a lookup only when a
candidate exists, so a fresh mesh pays for one. A mesh already flushed cannot
be registered (there is nothing left to hash). Sharing no longer reads the
pools, so a rebuild in flight no longer stops a lookup. `sha2` is a
dependency of `byroredux-renderer` for this, already in the workspace through
`crates/xwma`. The `geometry_sharing` tests pass unchanged.

**Census** (MRS-GEO-007). With `BYROREDUX_GEOMETRY_CENSUS=1` each flush records
a `GeometryRecord` (digest, counts, RT flag, skinned flag) for the meshes it is
about to release; a mesh still in the tail is read in place. The census groups
by digest and needs no vertex data after a flush. A mesh that flushed with the
census off cannot be counted, and the census says so instead of reporting part
of a scene. Tied groups now report in digest order, so two runs over the same
scene print the same list.

**Not affected:** meshes with dedicated vertex and index buffers keep them; UI
meshes never entered the pools.

### Phase 5 exit measurement (2026-12-09)

Release builds in two clean worktrees of one commit (`8dd168b0f`): the control as
is, the change with the geometry pool, dead-role and run-packing edits applied.
`mem-residency.sh` with `BYROREDUX_MEM_SCREENSHOT=1`, ray quality tier 3, texture
streaming off; control twice or more, change once or more per scene. RSS in MiB.
The Q1 budgets are not set yet, so A1 and A3 read as numbers, not as a pass.

| Scene | Peak RSS, control (runs) → change (runs) | RSS after load, control → change | Host geometry pools | Dead roles | Process VRAM, control → change |
|---|---|---|---:|---:|---|
| FNV `GSProspectorSaloonInterior` | 1 581–1 716 (4) → 1 697–1 840 (3) | 1 579–1 707 (3 clean) → 1 692–1 828 (3) | 32.8 → 0.0 | 1.2 → 1.2 | 1 421 → 1 421 |
| Skyrim SE `WhiterunBanneredMare` | 1 689–1 690 (2) → 1 657 (1) | 1 689–1 690 → 1 657 | 59.6 → 0.0 | 0.0 → 0.0 | 1 474 → 1 474 |
| FO4 `MedTekResearch01` | 2 067–2 085 (2) → 2 031 (1) | 2 067–2 085 → 2 031 | 65.6 → 0.0 | 6.7 → 5.3 | 1 952 → 1 952 |
| FNV `WastelandNV` 0,0 | 4 561–4 583 (2) → 4 069 (1) | 4 500–4 522 → 3 923 | 954.2 → 0.0 | 6.7 → 6.7 | 5 607–5 623 → 5 639 |
| Oblivion `AnvilHeinrichOakenHallsHouse` | 1 554–1 555 (2) → 1 531 (1) | 1 554–1 555 → 1 531 | 32.8 → 0.0 | 0.0 → 0.0 | 908 → 908 |
| FO3 `MegatonPlayerHouse` | 1 499–1 685 (4) → 1 493–1 659 (3) | 1 499–1 685 → 1 493–1 659 | 32.8 → 0.0 | 0.4 → 0.4 | 920 → 920 |

- **The pools are gone.** Host geometry pool bytes read 0.0 on all six scenes
  (MRS-G-002, A2). On the exterior the drop is the 954.2 MiB the pools held; RSS
  after load falls 577–599 MiB and the peak 492–514 MiB. VRAM, entity and
  texture counts are equal; FO4's texture count is 3 lower (937 → 934) from the
  dead roles.
- **The small scenes show no RSS gain, and FNV's interior reads higher.** Their
  pools were 33–66 MiB, inside the run-to-run spread of 80–130 MiB. FNV
  interior is about 130 MiB above the control on the peak (change mean 1 765,
  control 1 631). The owner is the allocator: `alloc_free_mib` is 364–500 in
  the change against 227–346 in the control, while `alloc_in_use_mib` is equal or
  lower. The tail is freed after the flush and glibc keeps the freed memory
  (owner row 1; the return is off by default, MRS-ALC-001). A scene whose pool is
  under about 100 MiB therefore gains nothing until the allocator return is on.
- **Dead roles are worth little where measured.** The row falls only on FO4
  (6.7 → 5.3 MiB): what remains is `environment` at zero strength and `emissive`
  with no authored emission, both of which a later write can make live and so
  stay resolved. No Starfield scene was run (wave 2).
- **A7, image parity.** Pixel RMSE of the change against the control, set
  against the delta between two control runs: FNV interior 0.0001–0.0021 against
  0.0016–0.0023; Skyrim 0.0118–0.0135 against 0.0137; FO4 0.0068–0.0100 against
  0.0110; FNV exterior 0.075–0.102 against 0.105; FO3 0.020–0.098 against
  0.049–0.097 (four controls). Oblivion and Skyrim, whose first pair sat at the
  control's edge, were repeated with two more runs of each build: Oblivion
  0.023–0.046 against 0.013–0.042 (three controls), Skyrim 0.015–0.019 against
  0.015–0.020. The change is inside the control spread on every scene. On the boundary route each change frame equals a
  control frame exactly (RMSE 0.0222 and 0.0258 against the first control, the
  two values the controls themselves show), and the read-back switch run is the
  same frame again.
- **A13, rebuild.** `m-exteriors.sh fnv boundary`, three control and three change
  runs interleaved: `frame_p50` 17.0–17.4 against 17.0–17.3 ms, `frame_p95`
  20.4–20.6 against 20.6–20.9 ms, full-detail settle (`full_max_ms`) 261–295
  against 251–290, mean rebuild cost per frame (`geom_rebuild`) 0.20–0.21
  against 0.43–0.50 ms. The log shows `path=device_copy` with
  `readback_bytes=0` and `host_bytes_held=0` in the normal runs, and
  `path=readback` with `readback_bytes=335 688 476` and `host_bytes_held` equal to
  the rebuilt pool with `BYROREDUX_GEOMETRY_REBUILD_READBACK=1` (MRS-GEO-002,
  -003). The engine prints p50, p95 and the maximum, so MRS-GEO-005 is read on
  p95. The census on A2's scene prints the same 27 `geometry-census` lines as
  the control (MRS-GEO-007).
- **A14.** Peak queued upload bytes are equal to the control on every scene
  (128–144 MiB, `MAX_UPLOAD_BATCH_BYTES` plus one texture); no archetype clip
  build ran on the frame thread in any scene.
- **A8, unload returns memory.** `m-exteriors.sh fnv soak`: the change passes
  (`PASS ownership reclaimed over 5 cycles`) and so does a clean control; the
  first control run was starved of the machine (p50 1 001 ms) and leaked two
  classes, which is not a result. `fo4 soak`: the only failing class on the
  change is `physics_bodies` (+40 over five cycles), which fails the same way on
  three control runs; `geometry_pool_bytes` reads 0 each cycle.
- **A real regression found and fixed on the way.** The first change build cut
  one rebuild step per surviving run, so a compaction with many small survivors
  held the rebuild, and the streaming settle behind it, for a frame per run: the
  FO4 soak's baseline sample caught the world 1 417 TLAS instances short on
  three runs of three, and the boundary settle was 40 ms slower. Steps are now
  packed to the chunk size (`pack_runs`, `GpuBuffer::copy_ranges_from`; test
  `many_small_runs_share_steps`); both read as the control afterwards.
- **A15, the soak.** `p5-soak.sh fnv` with texture streaming off passes on the
  change: 153 cycles in 30 minutes, Q8 ratio 0.963 (bound 1.10), peak RSS+swap
  3 385 MiB. The streaming-on arm is not measured: both attempts ran while other
  work held the machine (cycles of 270–400 s, swap above 1 GiB) and reached 24
  cycles of the 30 Q8 needs. The peak is above the control's: over the cycles
  both runs reached, the change's quiet run climbs to 3.0–3.3 GiB by cycle 10,
  while three control runs stay at 2.4–2.85 GiB. At cycle 10 the two `mem:`
  lines show where it sits: `alloc_in_use_mib` 1 355 against 1 374,
  `alloc_free_mib` 1 371 against 1 174, `unattributed_mib` 1 100 against 548.
  The live heap is equal; the change holds more freed heap. The geometry tails
  are allocated and freed on every load, where the control kept its pools, and
  glibc keeps what is freed (owner row 1). A change run with
  `BYROREDUX_ALLOC_RETURN=1` to confirm it was swapped out by the same load
  (RSS 950 MiB, 620 MiB in swap) and settles nothing.

**Shortfalls and owners.** Phase 5's exit holds with these published:

| Scene | Shortfall | Owner |
|---|---|---|
| FNV `GSProspectorSaloonInterior` | Peak RSS about 130 MiB above the control; freed heap, live heap equal | Allocator return, MRS-ALC-001/002 (off by default) |
| FNV soak (A15), streaming off | Plateau 0.3–0.5 GiB above the control; freed heap, live heap equal | Allocator return, MRS-ALC-001/002; re-run A15 with it on, on a quiet machine |
| FNV soak (A15), streaming on | Not measured: too few cycles under host load | Re-run on a quiet machine |
| FO4 `MedTekResearch01` soak (A8) | `physics_bodies` grows by 40 over five cycles | Pre-existing: fails the same way on the control |
| All scenes (A1, A3) | Read as numbers, not pass or fail | Q1 budgets, not set |
| Starfield | No scene run; the emissive slot is parked, so its role reads dead | Wave 2 |

### Phase 6 slice 1: the locator (2026-12-09)

Slice 1 of [Phase 6](../prd/memory-residency.md) (#7722) builds the locator and
proves it on every wave 1 master before any cell lets go of its references. It
changes what a lookup can reach, not what the index holds: the index still
holds every placed reference, so RSS is unchanged until slice 3.

What it is. Every placed reference carries a `RefSource` (the plugin's
load-order index and the record's byte offset, six bytes; `PlacedRef` is still
64 bytes, the MRS-IDX-002 bound). A parse given `ParseOptions::backing` stamps
it and registers a `PluginDecoder` in `EsmCellIndex::plugin_sources`: the
plugin's file (each read opens it, reads the one record and closes it, so no
handle is held per plugin), its dialect, game and FormID remap. The decode is
the walker's own, extracted to `decode_placed_ref`, plus Starfield's unit lift
(`spatial_units::lift_placement`), so a reference read late is the reference
read at parse time. `locate_refr` is the one locator: it returns the reference
borrowed from its cell while the cell holds it and decoded from the plugin when
the cell has released it (`CellData::references_released`,
`EsmCellIndex::release_cell_references`); a reference no decoder backs is never
released. The engine's plugin walk passes the plugin's file as the backing.

Measured with `esm_dim8_bench <master> --locator` (release, one master per
process, the dev machine under other sessions' load): every placed reference is
decoded again from the file and compared by the record digest's view with the
one the walk read, then every cell is released and `locate_refr` is timed on a
sample of released references (one in 97).

| | Oblivion | Fallout 3 | New Vegas | Skyrim SE | Fallout 4 | Starfield |
|---|---:|---:|---:|---:|---:|---:|
| Placed references decoded again | 1 029 280 | 573 960 | 314 269 | 704 214 | 1 253 520 | 3 303 017 |
| Differ from the walk's | 0 | 0 | 0 | 0 | 0 | 0 |
| Fail to decode | 0 | 0 | 0 | 0 | 0 | 0 |
| Still held after releasing every cell (persistent) | 4 913 | 6 974 | 7 655 | 18 846 | 33 930 | 16 172 |
| Locator build, ms (first lookup) | 109 | 50 | 35 | 72 | 123 | 562 |
| Lookups timed | 10 560 | 5 845 | 3 160 | 7 065 | 12 573 | 33 885 |
| Lookup mean / p99 / max, µs | 6.5 / 8.6 / 38.9 | 6.7 / 8.8 / 28.8 | 7.3 / 10.0 / 502 | 7.1 / 10.3 / 50.6 | 6.6 / 8.5 / 372 | 7.8 / 11.4 / 756 |
| Locator heap bytes, MiB | 46.1 | 24.2 | 12.3 | 23.0 | 46.2 | 89.3 |

- **Parity holds on 7.2 million placements.** Not one differs, so the decode
  can stand in for the held copy (MRS-IDX-007's premise, and what slice 3's
  release rests on).
- **The 1 ms bound holds at p99, and at the maximum in the table's runs.**
  The slowest lookup in each table run was under 0.76 ms. Two earlier Starfield
  runs, under heavier load from other sessions, had two and four lookups over
  1 ms (the slowest 2.1 ms); timed a second time, the three that were logged
  took 40 µs, 468 µs and 1.7 ms. Most were load spikes, and one record
  (`00256F83`) is slow on every repeat, so a rare large record can exceed 1 ms.
- **The locator costs 12–89 MiB** (41–45 bytes a reference on the four
  smaller masters, 27 on Starfield). Against the 557 MiB Fallout 4's unloaded
  cells' references take it is under a tenth; slice 3 prices it exactly on the
  `mem:` line (MRS-G-007) and may pack it tighter.
- **Left for slices 2 and 3.** The whole-index walkers still read held
  references (MRS-IDX-009), so no cell releases yet; the parse still reads the
  plugin whole (MRS-IDX-008); and exterior streaming's decode is not yet off the
  frame thread (MRS-IDX-010).

### Phase 6 slices 2 and 3: cells release (2026-12-13)

The index now lets go of unloaded cells' references. `SharedParseCache` calls
`EsmIndex::release_unloaded_references` once, on the index it has just parsed
and not yet shared, so nothing needs to mutate the shared index later (#8040:
the release on cell unload never ran, because the session holds a second `Arc`).
The tools' and tests' direct parse releases nothing.

- **What stays held.** Persistent references; references no plugin backs; load
  doors, map markers and audio markers, which are persistent on all five wave 1
  masters and are kept in case a mod places one otherwise; worldspace persistent
  cells; and pack-in template cells, which are prefabs instanced wherever a
  `PKIN` is placed. The owner accepted holding these on 2026-12-14
  (PRD Q10).
- **What a release leaves behind.** A 16-byte `ReleasedRef` per reference: its
  FormID, its position in the cell, and where it is stored.
- **A cell load reads its references back** through
  `EsmCellIndex::references_of` (#8035), with one open file per plugin. An
  exterior cell streaming in is read by the cell-stream worker (MRS-IDX-010).
- **Walks over every cell** read `PlacementFacts` (MRS-IDX-009, #8037): one
  table per fact, built from the held references just before the release.

Measured on FO4 `MedTekResearch01` against the parent commit (`a19fc580c`) with
`mem-residency.sh`, three warm runs a side with the allocator return on:

| | Before | After |
|---|---:|---:|
| Placed references the index holds (`mem:` rows), MiB | 206.6 | 37.2 |
| Heap in use after load (`alloc_in_use_mib`) | 1 706–1 722 | 1 518–1 526 |
| RSS after load (`rss_mib`), MiB | 2 101–2 112 | 1 954–1 960 |
| Cell load, total, s | 7.48–7.65 | 5.71–5.88 |
| of which finalization (the walks), s | 2.59–2.65 | 0.65–0.68 |
| of which the parse, s | 2.15–2.21 | 2.35–2.47 |

- **The default run's RSS does not move** (two runs a side: 2 134 and 2 152 MiB
  before, 2 119 and 2 179 MiB after). The freed pages stay with the allocator
  (`alloc_free_mib` rises by about 190), and MRS-ALC-001 keeps the return off.
- **What the release costs.** About 140 ms in the parse (building the facts
  110 ms, releasing 30 ms); the facts hold 7 MiB and the locator 28.5 MiB
  (46.2 MiB in slice 1's table: its entries are smaller now). Reading a cell's
  references back is inside the `references` phase's run-to-run spread.
- **Parity.** Entities (21 860), textures, VRAM, colliders and the
  `spawn-probe:` line equal the parent's, as do the walks' installed counts
  (2 024 activate-parent edges, 81 vendors, 1 028 scene PACK references, 63 975
  linked routes over 77 274 references).
- **The `mem:` line** splits the held references and prints the locator
  (§ Memory report; added 2026-12-14). Pack-in template cells have their own
  field, so `placed_refs_other` counts only what is neither persistent nor a
  template.

### Phase 6 exit measurement (2026-12-14)

Release builds at `a2c606043`. The control is `31f79854d`, the parent of the
first Phase 6 commit.

| Check | Result |
|---|---|
| A4, unit contracts | Pass: `session_index_holds_no_unloaded_cells_references`, `unloaded_cell_reference_resolves_through_the_locator`, `incoming_references_decode_off_the_frame_thread`, `placed_ref_inline_size_is_bounded` |
| A5, record parity | Pass: all 15 digests of the five wave 1 masters equal the control's, with two later changes that are not Phase 6 taken out of the build: `texture_set_ref` left out of the digest's view (`d271e8fb6` added the field) and the Fallout 4 `NVNM` decode reverted (#7797) |
| A9, doors and quests | `door-runtime.sh fnv` passes. `fnv-vcg02-route.sh` fails the same way on the build and on the control, both running the current script: `bMetSunny` reads 0, and with that check skipped Sunny stays at (462, 3460, -337) instead of routing to a door. The route beyond the saloon is therefore not exercised |
| A12, record sizes | Pass: the table below. Held terrain equals the stored `LAND` total on each master (MRS-IDX-003) |
| A16, no unloaded world | FO4 `MedTekResearch01`, `mem:` line: `placed_refs_other=0`; MiB: loaded 0.0, persistent 17.3, pack-in prefab 2.0, other 0.0, released 18.0, locator 25.2 |

| | Oblivion | Fallout 3 | New Vegas | Skyrim SE | Fallout 4 |
|---|---:|---:|---:|---:|---:|
| References decoded again, none differing | 1 029 280 | 573 960 | 314 269 | 704 214 | 1 253 520 |
| Slowest lookup, µs (bound 1 ms) | 30.3 | 39.8 | 29.4 | 36.6 | 29.1 |
| Locator, MiB | 25.1 | 13.7 | 7.1 | 12.5 | 25.2 |
| Parse peak less RSS after, × file size (bound 0.25) | 0.00 | 0.00 | 0.00 | 0.02 | 0.01 |

**Phase closed.** The same day the owner accepted pack-in template cells
staying held (PRD Q10; MRS-IDX-006 and MRS-G-007 reworded) and approved
`memmap2`, which MRS-IDX-008 is met through (Q11, #8052).

### Phase 7 exit measurement (2026-12-15)

Release build at `3ad59532e`, with no engine source changed in this phase;
`mem-residency.sh` and its README gain the two scenes. Both scenes ran
through that driver in the reference configuration (`--upscaler fsr3
--window-size 1280x720 --rt-test-ray-quality-tier 3 --bench-frames 300
--bench-hold`), with texture streaming set in the isolated settings file: on
for `starfield-cydonia` (A10), off for `starfield-markers` (A16). Repro:

```bash
BYRO_BIN="$PWD/target/release/byroredux" BYRO_DBG_BIN="$PWD/target/release/byro-dbg" \
  BYROREDUX_MEM_OUT=/tmp/mem7723 docs/smoke-tests/mem-residency.sh starfield-cydonia
BYRO_BIN="$PWD/target/release/byroredux" BYRO_DBG_BIN="$PWD/target/release/byro-dbg" \
  BYROREDUX_MEM_OUT=/tmp/mem7723 docs/smoke-tests/mem-residency.sh starfield-markers
cargo test -q -p byroredux --bin byroredux dead_roles_are_not_resolved
cargo test -q -p byroredux --bin byroredux cdb_emissive_settings_are_parked_not_forwarded_raw
```

Cydonia's 300 frames ran at 0.3 wall fps on the loaded host, so its A10 run
used `BYROREDUX_SMOKE_TIMEOUT=2400` and reached `bench-hold` after 1,049 s.

| Check | Result |
|---|---|
| A10, Cydonia (`citycydoniamainlevel`, streaming on) | Pass: reached `bench-hold`; peak RSS 5,443 MiB and process VRAM 3,858 MiB against 8,192 / 4,096, swap 0 (MRS-G-005) |
| MRS-TEX-002, Starfield emissive | Pass: `dead_roles_are_not_resolved` and `cdb_emissive_settings_are_parked_not_forwarded_raw` pass; both Starfield scenes read `dead_texture_roles_mib=0.0`; Cydonia's `tex.missing` lists 11 unique missing maps and no unsampled-role entries |
| A16, `aaaMarkers` (streaming off) | Pass under MRS-G-007: `placed_refs_other=0`, loaded 0.0, persistent 8.8, pack-in prefab 97.0, other 0.0, released 42.5, locator 47.3 MiB; RSS after load 2,709 MiB, down 988 MiB from the superseded draft's 3,697 MB baseline |

| Scene | Streaming | Peak RSS MiB | RSS after load MiB | Swap MiB | Process VRAM MiB | Launch to `bench-hold` s | Entities | Textures |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| `citycydoniamainlevel` | on | 5,443 | 5,399 | 0 | 3,858 | 1,049 | 324,209 | 1,581 |
| `aaaMarkers` | off | 2,709 | 2,709 | 0 | 1,003 | 21 | 9,704 | 47 |

- **Reading the two RSS columns.** `results.tsv` reads `VmHWM` and `VmRSS`
  three seconds after `bench-hold`; the `mem:` line printed just before it
  reads peak / after load 5,443.6 / 5,394.3 MiB on Cydonia and 2,628.5 /
  2,628.5 MiB on `aaaMarkers`.
- **Owners on the `mem:` line** (MiB; dead roles are VRAM, outside the host
  sum):

| Field | Cydonia | `aaaMarkers` |
|---|---:|---:|
| `alloc_in_use` / `alloc_free` / `unattributed` (share) | 4,102.0 / 1,272.3 / 761.7 (0.141) | 1,593.6 / 797.3 / 670.9 (0.255) |
| placed refs: persistent / prefab / other / released | 8.8 / 97.0 / 0.0 / 42.5 | 8.8 / 97.0 / 0.0 / 42.5 |
| `record_locator` | 47.3 | 47.3 |
| `other_records` / `walker_tables` / `collision` | 574.5 / 157.1 / 905.9 | 574.5 / 157.0 / 11.2 |
| `material_index` / `other` | 94.6 / 1,432.5 | 94.6 / 127.3 |
| `geometry_pools` / `upload_queue` / `idle_clips` / `dead_texture_roles` | 0.0 / 0.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 / 0.0 |
| `peak_upload_queue` | 132.3 | 35.1 |

- **A10's streaming.** Cydonia's `tex-stream:` line reads `streaming=on`,
  resident 211,783,680 B (202.0 MiB), floor 85,856,520 B (81.9 MiB), 143
  promotions, 0 demotions, 0 evictions, 0 declines, 0 deficits, settled, budget
  3,876,221,312 B and peak above floor 103,846,136 B (99.0 MiB).
- **A16's share.** The Phase 0 share named by the superseded SFM-G-004 was
  never published: Phase 0's `Index by category` table covers the five wave 1
  masters. The current build's `esm_dim8_bench Starfield.esm --memory
  --loaded-cell aaaMarkers` reads `temporary_refs_outside_loaded_cell`
  630.2 MiB (`live_heap_after_parse` 1,060.7 MiB; interior temporary 411.1,
  exterior 219.1, worldspace persistent 3.7). RSS after load falls 988 MiB
  from the superseded draft's 3,697 MB baseline; the drop is larger than that
  current share, but the two are not the same measurement. MRS-G-007 holds on
  the `mem:` line's split and `placed_refs_other=0`.
- **Not budget shortfalls.** Cydonia's `tex.missing` names 11 unique missing
  maps (beard, mosslichen and medicalpod decal textures); `aaaMarkers` has none.
  The `collision.tsv` rows are recorded: `aaaMarkers` `spawn-probe:` reports
  `no-floor colliders=843`, its Phase 0 collider count, with 117 shapes held
  and 11.2 MiB of physics shapes.

**Phase closed.** A10, MRS-TEX-002 and A16's current MRS-G-007 hold, and the
Phase 7 exit's measurements are published (#7723).

---

## NIF Import Cache

[`byroredux/src/cell_loader/nif_import_registry.rs`](../../byroredux/src/cell_loader/nif_import_registry.rs)

Caches parsed + imported `NifScene` objects to avoid re-parsing the same
NIF when multiple REFRs reference it.

| Item | Value |
|---|---|
| Default cap | 2 048 entries |
| Override | `BYRO_NIF_CACHE_MAX=N` env var (`=0` disables LRU entirely) |
| Eviction strategy | LRU by last-access tick; smallest tick = victim on overflow; per-cell FO4 `_oc.nif` precombines go first (#6114) |
| Streaming deferral | While a cell load is queued, parsing or applying, eviction waits: the registry may hold up to 8x the cap (`DEFERRED_EVICTION_HEADROOM`) and trims back to the cap when the batch settles (#6114) |

The pre-parse worker skips a model as already cached (the request's
`cached_keys` snapshot, the dispatch-batch memo) on the premise it is resident
when a later cell of the batch applies; evicting mid-batch turned those skips
into main-thread re-parses (Fallout 4's default radius peaks near 9,700 distinct
models against a 2,048 cap). The deferral is a transient peak, not a larger
steady cap: per-entry RAM at the peak is **not measured** (check
`mesh.cache` entries and process RSS during an FO4 boot before raising the
headroom).

The cap bounds *scene count*, not VRAM. Each cached entry holds
`ImportedScene` in CPU RAM (vertex data, block tree); the GPU resources
reside in `MeshRegistry` and are keyed separately.

---

## Material / BGSM Cache

[`byroredux/src/asset_provider/material/provider.rs`](../../byroredux/src/asset_provider/material/provider.rs)

| Constant | Value | Eviction |
|---|---|---|
| `MAX_BGEM_CACHE_ENTRIES` | 1 024 | Half-evict (remove oldest 512) on overflow |
| `MAX_FAILED_PATHS` | 1 024 | Half-evict (remove oldest 512) on overflow |
| `TemplateCache` cap | 256 entries | BGSM chain templates; LRU |

**Half-eviction** (`797424e4`, #1430): both maps use a companion
`VecDeque<String>` as an insertion-order tracker. When the map reaches
its ceiling, the oldest `N/2` keys are drained from the deque and
removed from the map. This keeps the recent working-set resident and
eliminates the cold-restart thundering-herd that a full flush caused.

---

## Deferred-Destroy Queue

[`crates/renderer/src/deferred_destroy.rs`](../../crates/renderer/src/deferred_destroy.rs)

GPU resources (textures, buffers, BLAS handles) cannot be freed
immediately after an ECS component drops them — the GPU may still be
reading them from an in-flight frame.

| Item | Value |
|---|---|
| Countdown depth | `DEFAULT_COUNTDOWN` = `MAX_FRAMES_IN_FLIGHT` = 2 frames |
| Implementation | `DeferredDestroyQueue<T>` stores `Vec<(T, u32)>` countdown entries; the texture registry separately uses a per-entry `VecDeque<(frame_id, T)>` |
| Users of `DeferredDestroyQueue<T>` | `MeshRegistry::deferred_destroy` (vertex / index buffer pairs from `drop_mesh`), `AccelerationManager::pending_destroy_blas` (`drop_blas`), `AccelerationManager::pending_destroy_scratch` (retired shared BLAS-build scratch, #1782), `SceneBuffers::retired_instance_buffers` (replaced instance / previous-model SSBO pairs, #4199) |
| Tick site | `draw_frame()` step 4 — after the in-flight fence wait, before recording |

Queued resources are destroyed after their countdown reaches zero, on the
`DEFAULT_COUNTDOWN + 1`th tick (pinned by
`default_countdown_survives_max_frames_in_flight_ticks`). The fence wait in
step 1 of `draw_frame` guarantees that slot's GPU work is complete before the
tick runs (#418).

## Morph-target GPU resources — #3661

The immutable morph delta buffer is cached by `MeshHandle` and shared by all
live entity slots for that mesh. Each entity keeps its own host-visible weight
buffer because animation changes those weights independently.

| Row | Count | Bytes |
|---|---:|---:|
| `morph_slots` | active skinned entities with morph targets | unique live mesh deltas + one weight buffer per entity |

The exact live values are exposed by `SkinCoverageStats` and the
`skin.coverage` command as `morph_slots` and `morph_bytes`. The byte total is
the logical Vulkan buffer sizes: the sum of
`vertex_count × target_count × 16` once per live mesh delta, plus
`target_count × 4` once per entity weight buffer. Allocator
page/granularity overhead is not included.

---

## Scaleform UI (Ruffle / wgpu) — #3431

[`crates/ui/src/player.rs`](../../crates/ui/src/player.rs)

The SWF menu layer runs Ruffle on its **own wgpu device**, separate from the
engine's `VulkanContext`. That is a second `VkInstance` / `VkDevice` /
`VkQueue` plus every Ruffle pipeline object, and it is **process-lifetime**:
`shared_descriptors()` parks the `Arc<Descriptors>` in a `static OnceLock`
(#2733), which is never dropped, so it is released by the OS at exit rather
than by wgpu. The singleton's own doc comment says "one idle logical device
is retained after the last menu's player is dropped"; in practice the
`OnceLock` never releases it at all.

| Allocation | Owner | 1920×1080 |
|---|---|---|
| `TextureTarget` render texture (`Rgba8Unorm`) | Ruffle wgpu device | ~8.3 MB |
| `TextureTarget` `MAP_READ` readback buffer (`padded_bytes_per_row × height`) | Ruffle wgpu device | ~8.3 MB |
| `SwfPlayer::pixel_buffer` | host RAM, not VRAM | ~8.3 MB |
| Engine-side UI `VkImage` + view | `TextureRegistry` | ~8.3 MB |
| Queued pixel copy (`DynamicRgbaUploads::updates` entry for the handle) | host RAM, retained after submission | ~8.3 MB |
| Per-frame-slot staging for the copy | shared registry arenas — see [Dynamic RGBA staging arenas](#dynamic-rgba-staging-arenas-dynamicrgbauploads-e2f99ad55) | — |

≈25 MB of device memory per live menu (the two Ruffle rows and the engine
image) and ≈17 MB of host RAM, **plus one whole extra logical device**. The
rows are per `SwfPlayer`; the device is shared across all of them.

Since `e2f99ad55`, `TextureRegistry::update_rgba` updates a matching image in
place: whenever `can_update_rgba(w, h)` holds (same extent, single-mip
`R8G8B8A8_SRGB`) it only queues the pixels (`dynamic_rgba.queue`), and the
copy is recorded into the next frame's command buffer. So an animating
Scaleform HUD (`scaleform_hud.rs` — one `register_rgba` handle at launch,
then `update_rgba` per `UiFrame::Fresh` frame) allocates nothing per frame.
Only an extent or format change — a window resize — recreates the image,
parking the old one on the texture registry's deferred-destroy queue for
`MAX_FRAMES_IN_FLIGHT` frames (one more ~8.3 MB image, transiently).

### MenuXml HUD overlay texture (1 × swapchain extent, #4892)

[`byroredux/src/hud.rs`](../../byroredux/src/hud.rs) — the MenuXml driver
(Oblivion / FO3 / FNV `--hud`) registers **one** full-viewport RGBA8
overlay texture at launch (`R8G8B8A8_SRGB`, 4 B/px, via `register_rgba` at
the swapchain extent) and never allocates again: each rasterized HUD frame
is queued into it through `write_rgba_inplace`.

The copy runs in the frame's own command buffer, behind a barrier that waits
for every earlier submission's readers, so overwriting the one image in place
is safe — callers need no rotation or fence protocol. `dc306a6a0` shipped a
three-texture rotation (`MAX_FRAMES_IN_FLIGHT + 1`) because the upload was
then a one-shot submit ordered against nothing else; #4892 collapsed it to
one once the queued-copy model (`e2f99ad55`) made the rotation pure residency
(two extra swapchain-extent images plus their retained CPU pixel copies). The
fixed handle also means zero bindless descriptor writes after launch.

Formula: `width × height × 4 B`, plus the same again in host RAM for the
queued pixel copy.

| Resolution | Texture |
|---|---|
| 1920×1080 | **~8.3 MB** |
| 2560×1440 | **~14.7 MB** |
| 3840×2160 | **~33.2 MB** |

### Dynamic RGBA staging arenas (`DynamicRgbaUploads`, `e2f99ad55`)

[`crates/renderer/src/texture_registry/dynamic_rgba.rs`](../../crates/renderer/src/texture_registry/dynamic_rgba.rs)
— every in-place RGBA replacement (`update_rgba` on a matching image,
`write_rgba_inplace`) is staged through
`DynamicRgbaUploads::staging: [Option<GpuBuffer>; MAX_FRAMES_IN_FLIGHT]`:
one host-visible (`CpuToGpu`) `TRANSFER_SRC` arena per frame slot, sized to
the sum of the dirty updates recorded into that slot's frame. It is
**grow-only** — replaced only when a frame needs more — and lives until
registry teardown. The consumers are the two HUD drivers (mutually exclusive
per run), `--menu` Scaleform menus, the ground-cover atlas, and the movie
player (see [Movie overlay texture](#movie-overlay-texture-videoplayertexture-7030)).

Formula: per slot, `Σ width × height × 4 B` over the updates dirty in one
frame; × `MAX_FRAMES_IN_FLIGHT` (2) once both slots have seen a frame that
large. One full-viewport overlay:

| Resolution | Per slot | Resident (2 slots) |
|---|---|---|
| 1920×1080 | 8,294,400 B | **~16.6 MB** |
| 3840×2160 | 33,177,600 B | **~66.4 MB** |

Two overlays dirty in the same frame double it. The arenas are not a
`*_scratch` field, so the #4610 scratch-telemetry guard does not see them;
this row is their only ledger.

### Movie overlay texture (`VideoPlayer::texture`, #7030)

[`byroredux/src/video.rs`](../../byroredux/src/video.rs) — the Bink movie
player (`VideoPlayer::tick`) registers **one** RGBA8 overlay texture through
`register_rgba` on the first decoded frame, at the *movie's* frame size (not
the swapchain extent), and keeps the handle for the rest of the session so
later movies reuse it: every new frame goes through `update_rgba`, which
queues into the dynamic-RGBA path above while the size still matches (a movie
of a different size takes the replace path, not a second texture). The handle
is never released — `VideoPlayer::finish` leaves it in place.

Formula: `width × height × 4 B` for the image, plus the same again in host RAM
(the queued pixel copy in `DynamicRgbaUploads::updates`), plus the grow-only
staging arena, which is two slots of one frame each:

| Movie frame | Image | Host copy | Staging arena (2 slots) |
|---|---|---|---|
| 1920×1080 | ~8.3 MB | ~8.3 MB | up to ~16.6 MB (the shared arena above, sized to the sum of the updates dirty in one frame — the movie's frame is the only one while no HUD overlay is dirty) |

The row is not in the estimated totals: a movie plays only over the start
sequence and menu intros, and the HUD overlay and the movie rarely coexist.

### egui debug overlay (`EguiPass`) — #4986

[`crates/renderer/src/vulkan/egui_pass.rs`](../../crates/renderer/src/vulkan/egui_pass.rs)
— egui-ash-renderer owns one GPU image per egui-managed texture, mainly the
font atlas, which egui grows as glyph coverage grows. Since #4986 the pass
also keeps a host-RAM `Color32` mirror of every such image
(`EguiPass::image_mirrors`), because egui-ash-renderer 0.11/0.13's
partial-delta path discards the texels outside the patch.
`promote_partial_deltas` applies each partial delta to the mirror and
uploads the whole image instead, so **every atlas growth or glyph addition
is a full re-upload**: inside that one `Renderer::set_texture` call
egui-ash-renderer creates the replacement image and descriptor set, then
destroys the previous image and frees its set before returning (the
all-slots fence wait is what retires frame N-1's reads of it; `sync.rs`
rider 14). `pending_free` carries only egui's own `TexturesDelta.free` ids,
never a replaced image (#5569).

| Allocation | Owner | Size |
|---|---|---|
| Atlas / egui texture `VkImage` | egui-ash-renderer | `width × height × 4 B` per texture |
| Replaced image during a full re-upload | egui-ash-renderer | transient: the old image is destroyed inside `set_texture` once the replacement exists (peak = 2 images during the call, 1 in steady state) |
| `image_mirrors` entry (`Arc<ColorImage>`, `Color32`) | host RAM, not VRAM | `width × height × 4 B` — equal to the GPU image, lives as long as it |

Typically a few MiB each for the atlas. Entries leave with the texture's
deferred free.

## Sky and Ground Cover (fixed-size)

Resolution-independent resources the SKYAL sky and EXAL ground-cover
layers allocate at renderer init. Each figure is the exact requested size,
computed by the function named in the row — the same numbers the
allocation code uses — and held to this table by
`memory_budget_ledgers_the_sky_and_ground_cover_owners` (#4300).

| Owner | Function | Resident | What it is |
|---|---|---|---|
| EXAL ground cover | `groundcover::groundcover_resident_bytes` | **134,868,356 B** (128.6 MiB) | Allocated on every RT device whether or not the scene has ground cover. 134,217,728 B of it is the device-local blade arena (`GROUNDCOVER_MAX_CHUNKS` 512 × `GROUNDCOVER_MAX_BLADES_PER_CHUNK` 16,384 × 16 B `GpuGroundCoverBlade`), sized for the VIEW WEDGE's chunks at the 8000-unit reach (only chunks in front of the camera are resident; a full disc would need ~830 slots), not today's visible set; 524,288 B the §12.4 interaction field (256² × 4 B × 2 halves); 24,576 B the indirect buffer (512 chunks × 16 B × 3 LOD streams); 2,156 B the counters. The per-slot host-visible chunk / cell / species / table / field-state / disturber buffers and counter readback add 49,804 B × 2 FIF |
| EXAL ground-cover model tier | `groundcover_models::groundcover_model_resident_bytes` | **17,418,288 B** (16.6 MiB) | §12.12 Phase C's authored-model tier (#4413), allocated beside the blade pipeline. 16,777,216 B is the device-local placement slab (`GROUNDCOVER_MAX_CHUNKS` 512 × `GROUNDCOVER_MODEL_POINTS_PER_CHUNK` 1,024 × 32 B points); 528,400 B the counters (per-chunk × per-record counts and bases, chunk totals, per-shape layout, stats); 5,120 B the per-shape indexed indirect draws. The per-slot host-visible record / selection (per-record weights and each resident cell's per-lane record masks, #4906) / shape uploads and stats readback add 53,776 B × 2 FIF. Authored instances can also grow the separate instance pair by 0, 14, or 28 MiB per slot; see Scene Buffers. |
| SKYAL sky bake | `sky_cube::sky_bake_resident_bytes` | **3,146,688 B** (3.0 MiB) | Per FIF slot: the RGBA16F 128² cubemap with its full GGX mip chain (`sky_cube_bytes_per_frame`, 1,048,560 B), the 144 B SH irradiance buffer (Set 1 binding 21), the R16F 512² cloud-shadow map (`cloud_shadow_bytes_per_frame`, 524,288 B, Set 1 binding 24) and the param UBO. The shadow map's 16 B host readback is host memory. Absent when `SkyCubePipeline` fails to initialise |
| SKYAL cloud noise | `cloud_noise::cloud_noise_bytes` | **8,519,680 B** (8.1 MiB) | The cloud deck's own 128³ + 32³ RGBA8 volumes (`CloudNoiseVolumes`), one pair, not per FIF. Fog's R8 volumes are separate; see the volumetrics section |

About 154.6 MB (~147.5 MiB) together, flat across resolutions.

### Diagnostic capture staging (host, on demand) — #6745

Three `GpuToCpu` readback buffers, none of them allocated until the matching
debug request arrives, grown (never shrunk) to the largest request, and freed at
teardown (`destroy_screenshot_staging`, `destroy_depth_capture_staging`,
`destroy_linear_capture_staging`, one shared `destroy_staging_buffer` contract).
They are host memory, outside the VRAM budget:

| Staging buffer | Sized as | At 1920×1080 |
|---|---|---:|
| screenshot (`ensure_screenshot_staging`) | swapchain extent × 4 B (B8G8R8A8) | ~8.3 MB |
| depth capture (`ensure_depth_capture_staging`) | render extent × 4 B (`D32_SFLOAT`) | ~8.3 MB |
| scene-linear capture (`ensure_linear_capture_staging`, `SCENE_TEXEL_BYTES` = 8) | render extent × 8 B (RGBA16F) | ~16.6 MB |

### Not yet ledgered

A grep of this page for the owning subsystem name is the cheapest way to
find a gap in it. These are known and not yet folded into the rough budget:

- **Terrain-patch BLAS set (TSD-4.2, #7221).** `TerrainPatchBlasSet` owns one acceleration
  structure per reserved patch mesh (24 fine + 24 coarse = 48) and one scratch buffer for
  every build and refit of a frame. Both are permanent: the ASes live for the session
  (`destroy_terrain_patch_blas` runs only from `AccelerationManager::destroy`), and the
  scratch grows monotonically in `record_patch_blas_frame` with no shrink path
  (`shrink_blas_scratch_to_fit` does not reach it). `total_blas_bytes` includes the AS
  buffers (`create_patch_blas_entry`) but not the scratch, and `blas_budget_for_heap`
  does not bill either, so this is VRAM the reservation does not see. Neither is measured:
  `terrain.patches` prints the AS bytes (`TerrainPatchBlasStats::bytes`) from a live
  exterior, and the scratch size is not exposed. The pool slice and readback are ledgered
  above.
- **Per-mesh scene vertex / index buffers.** `upload_scene_mesh` and
  `upload_scene_meshes_batched` give every scene mesh its own device-local
  vertex + index buffer (the per-mesh draw fallback, and the BLAS build input
  with RT on). They hold the same bytes as that mesh's span of the global
  pools, and they stay resident until `drop_mesh`. The rough-budget "Vertex /
  index pools" row counts the global generation only. Global-only uploads
  (distant terrain and object LOD, #1370) carry none.
- **`StagingPool` retained capacity** beyond the geometry rebuild's 64 MiB
  above. The pool's budget is a *retention* bound (128 MiB default), not an
  in-flight bound, and texture uploads share it. It bounds real bytes because
  each retained entry is labelled with its `VkBuffer` create size, carried by
  the `StagingGuard` (#4881); before that, a reused buffer was relabelled at
  the smaller request it served, labels only decayed, and the eviction trim
  never saw the true total. Texture uploads' in-flight
  staging is bounded separately since #4197: `flush_pending_uploads` drains
  its queue in sub-batches of at most `MAX_UPLOAD_BATCH_BYTES` (= the 128 MiB
  retention budget) of DDS bytes, or one larger texture alone, so one submit
  never stages more than that.
- **GPU pre-skinning output buffers.** Each live `SkinSlot` owns a
  device-local `output_buffer` of `vertex_count × SKIN_OUTPUT_STRIDE_BYTES`
  (12 B: three floats per vertex) — the BLAS refit's vertex input — for up to
  `SKIN_MAX_SLOTS` (1,364) slots, allocated lazily per `create_slot`. The
  total follows the resident skinned vertex count, so it is scene-dependent.
- **Water parameter SSBOs.** `WaterPipeline::param_buffers` holds one
  host-visible buffer per frame slot, starting at
  `INITIAL_WATER_DRAW_CAPACITY` (8) × 400 B `GpuWaterParams` = 3,200 B and
  growing to the next power of two of the frame's water draw count. Small in
  practice (kilobytes), but unbounded by any constant.

It is listed rather than estimated on purpose: a fabricated number on
this page is worse than an acknowledged hole, because the page is cited as
authoritative rather than re-derived.

---

## Radiance Cache (RCG-MEM-001)

The world-space hash-grid radiance cache of the [Radiance Cache and GI Coverage PRD](../prd/radiance-cache-gi-coverage.md).
`RadianceCachePipeline` (`crates/renderer/src/vulkan/radiance_cache.rs`) allocates one device-local SSBO at
renderer init. The update and resolve compute dispatches are gated behind
`renderer_config.rt_test_lod_telemetry` while the resolve pass does not yet
accumulate (RCG-UPD-002), so a default frame pays no dispatch. One copy is shared across frames in
flight: the passes are ordered on the graphics queue, so there is no per-frame
duplicate.

| Item | Rule |
|---|---|
| Size | Fixed at renderer init and independent of the framebuffer and of the exterior grid radius (RCG-MEM-003): the cache is world-space, so the 1..=12 radius clamp changes how much of it is occupied, not how much is allocated |
| Byte math | `cache_buffer_size_bytes()`: a 32 B header (six `u32`s rounded up to the entry alignment) plus `CACHE_ENTRY_COUNT` = 2^20 entries × `CACHE_ENTRY_STRIDE` = 64 B, one copy: **64 MiB** (67.1 MB). Both shader copies of the entry are 64 B under std430 since `ea7aee07e` (#7893; they had been 48 B, a quarter of the buffer unused), and `radiance_cache_entry_glsl_is_the_host_stride` pins them to `CACHE_ENTRY_STRIDE`. Plus an 8 B host-visible telemetry readback |
| Scale, not this engine's figure | NVIDIA's published description of a cache of this kind quotes 40 bytes per entry (8 + 16 + 16) and 2^22 entries, 160 MiB ([SHaRC Integration guide](https://github.com/NVIDIA-RTX/SHARC/blob/main/docs/Integration.md), "Memory Usage") |
| Overflow | A full table degrades to cache misses for that frame and never to wrong radiance or a device fault (RCG-MEM-002). The pass reports occupancy, evictions and overflowed inserts through `gi.cache` (RCG-DBG-003) |
| Ceiling | Together with every row below it, inside the 6 GB RT-minimum and 4 GB whole-renderer design targets; the estimated totals below include it |

---

## VRAM Rough Budget (RTX 4070 Ti, typical FNV interior)

| Subsystem | Typical | Peak |
|---|---|---|
| G-buffer (five attachments at 4 B/px, FSR reactive at 1 B/px and transparency/sun at 8 B/px, 2 FIF) | ~120 MB (1080p) | ~481 MB (4K) |
| Composite HDR pair + depth / depth-history (40 B/px, #3993) | ~83 MB (1080p) | ~332 MB (4K) |
| Far-field sun occlusion (RGBA16F, 2 FIF) | ~33 MB (1080p) | ~133 MB (4K) |
| Cluster light-index buffers (fixed size, 2 FIF, #3993) | ~14 MB | ~14 MB |
| Volumetric medium + sun-aperture cluster buffers (16³ clusters × (64 density + 128 aperture) indices × 4 B, 16 B entries, 512 × 96 B volumes, 2 FIF) | ~6.5 MB | ~6.5 MB |
| Scene SSBOs (see [Scene Buffers](#scene-buffers-per-frame-ssbos--ubos); instance pair at starting capacity, peak = grown to `MAX_INSTANCES`) | ~155 MB | ~243 MB |
| ReSTIR reservoirs + claim + unshadowed tails (48 B/px, 2 FIF, #6035, #7968) | ~199 MB (1080p) | ~796 MB (4K) |
| Shadow filter (3 × RGBA16F, 2 FIF, #6035) | ~100 MB (1080p) | ~398 MB (4K) |
| SVGF history + à-trous pair (2 FIF) | ~166 MB (1080p) | ~664 MB (4K) |
| TAA history (2 FIF) | ~33 MB (1080p) | ~133 MB (4K) |
| Glass + water caustics (2 FIF) | ~66 MB (1080p) | ~265 MB (4K) |
| SSAO (2 FIF) | ~4 MB (1080p) | ~17 MB (4K) |
| Bloom pyramid (2 FIF) | ~11 MB (1080p) | ~44 MB (4K) |
| Volumetrics froxel grid (6 volumes, 44 B/froxel/slot, 2 FIF) | ~183 MB (1080p native) | **~730 MB (4K native)** — ~81 MB at 1080p / ~324 MB at 4K with FSR Quality |
| World-space combustion local grid (froxel-resolution irradiance field, 16 B/froxel/slot × 2 FIF, + 48 MiB atlas; #6837) | ~117 MB (1080p native) | ~316 MB (4K native) — ~168 MB at 4K with FSR Quality |
| FSR 3.1 upscaler output (2 FIF, output resolution) | ~33 MB (1080p) | ~133 MB (4K). Both this row and the SDK's own working memory are now billed to the BLAS residency reservation (#3988); the SDK figure is still allocated outside `gpu-allocator` and so does not appear in `ctx.memory` |
| Vertex / index pools (one global geometry SSBO generation) | ~208 MB | ~840 MB cap (`VERTEX_POOL_HARD_CAP` 7 M × 104 B + `INDEX_POOL_HARD_CAP` 28 M × 4 B, see [Mesh Registry](#mesh-registry)) |
| Global geometry SSBO rebuild (#3298 / #3443) | — (idle) | +1× projected — the replacement generation, allocated while the old one still serves draws, so up to ~840 MB at the pool caps (~1.7 GB with the old one). Admitted only while device-local usage stays at or under 80% of the live `VK_EXT_memory_budget` budget, and under 256 MiB without a reading; see [the rebuild section](#global-geometry-ssbo-rebuild-3298--3463). Plus up to 128 MiB retained mesh-side staging (one 64 MiB vertex-chunk entry + one 64 MiB index-chunk entry, #3298's chunked path) |
| Sky bake + cloud noise + ground cover (fixed size, see [Sky and Ground Cover](#sky-and-ground-cover-fixed-size)) | ~163 MB | ~163 MB |
| Radiance cache (world-space hash grid, fixed size, RCG-MEM-001; see [its section](#radiance-cache-rcg-mem-001)) | ~67 MB | ~67 MB |
| Scaleform UI (Ruffle wgpu device + target + readback + engine image) | ~25 MB (one menu) | ~33 MB during a resize (one deferred-destroy copy of the engine image) + a second logical device |
| MenuXml HUD overlay texture (1 × swapchain extent, RGBA8, see [its section](#menuxml-hud-overlay-texture-1--swapchain-extent-4892)) | ~8.3 MB (1080p) | ~33 MB (4K) |
| Dynamic RGBA staging arenas (2 slots × one dirty full-viewport overlay, see [its section](#dynamic-rgba-staging-arenas-dynamicrgbauploads-e2f99ad55)) | ~16.6 MB (1080p) | ~66 MB (4K) |
| Movie overlay texture (movie-frame-sized RGBA8 + host copy, only after a movie has played; not in the totals, see [its section](#movie-overlay-texture-videoplayertexture-7030)) | ~16.6 MB (1080p movie) | ~66 MB (4K movie) |
| Textures (BC compressed) | ~400 MB | ~2 GB |
| BLAS structures | ~300 MB | ~1 GB (heavy scene) |
| TLAS + scratch | ~50 MB | ~256 MB |
| Pipeline cache blob | < 10 MB | — |
| **Estimated total** | **~2.53 GB** | **~5.99 GB at native 4K** — #8014 raised the SVGF row to its 80 B/px (+33 / +133 MB, from ~2.50 / ~5.86 GB); #8099 had raised it to 64 B/px (+50 / +199 MB, from ~2.45 / ~5.66 GB); the row had still read 40 B/px. #7968 re-summed both totals from the rows (from ~2.37 / ~5.35 GB). The ReSTIR row now bills its 48 B/px slot (+17 / +66 MB): #6250 grew the reservoir to 36 B and only the formula section followed. Three row changes had never reached the totals: `ea979a6f7` grew the G-buffer row (+29 / +116 MB) and added the far-field sun occlusion row (+33 / +133 MB), and `3592dd30c` grew the sky / cloud-noise / ground-cover row (+8 / +8 MB). #7894 added the radiance-cache row (+67 / +67 MB, from ~2.30 / ~5.28 GB): it was allocated with #7072 while this table still said it was not. #6837 added the local-grid row above (+117 / +316 MB, from ~2.18 / ~4.96 GB) and bills it to the BLAS reservation. #6035 corrected the ReSTIR row to its 44 B/px slot (+49 / +199 MB) and added the shadow-filter row (+100 / +398 MB). every resolution-scaled row at 4K, the fixed-size rows and the scene-SSBO peak, plus the content rows (vertex / index pools, textures, BLAS, TLAS) at their *typical* figures: a typical FNV interior rendered at 4K, not every cap at once. Neither total counts the geometry-rebuild transient or the Scaleform rows. So the pools row's cap correction (~1.66 GB → ~480 MB, #4961; later ~840 MB, below) moved neither total. Includes the fixed volumetric medium/aperture index budget (~6.5 MB). #4300 corrected the scene-SSBO row to its section's own sum (~155 / ~243 MB, from a flat ~223 MB) and added the ~20 MB fixed-size sky / ground-cover row. #3993 added the previously-unledgered composite/depth (~83 MB / ~332 MB) and cluster light-index (~14 MB) rows, and the 4K native peak crosses the < 4 GB target as a result. It was only ever inside that target here by omission; FSR Quality, the shipped default, brings it back well under — see the per-preset table in the Volumetrics section. The MenuXml HUD overlay row (~25 / ~100 MB, REN-D5-2026-09-20-04) was added 2026-09-20 and moved both totals by its own amount. #4892 then collapsed that overlay to one texture (−16.6 / −66.4 MB) and ledgered the dynamic-RGBA staging arenas (+16.6 / +66.4 MB), so neither total moved. #4413 corrected the fixed-size sky / ground-cover row from ~20 MB to its section's own sum (~79 MB): the blade arena had grown to 64 MiB in `7996edf61` without it, and the authored-model tier adds 8.3 MiB. While a worldspace has authored cover the scene-SSBO row also grows by the tier's 14 MiB instance tail |

The 6 GB RT-minimum and 4 GB whole-renderer target remain design targets.
Static BLAS residency is separately enforced at 1 GiB, so a Vulkan driver
that exposes system RAM as DEVICE_LOCAL cannot authorize multi-GiB BLAS
allocation and provoke the Linux OOM killer. The RTX 4070 Ti (12 GB) still
has headroom for all known scene sizes. The renderer samples the allocator at
startup and after completed streaming, debug-load, and interior-cell
transactions. A warning fires when total allocated bytes exceed 80% of the
smallest DEVICE_LOCAL heap (`(heap / 5) * 4`, with a 2 GB fallback when no
DEVICE_LOCAL heap is reported); the warning is latched once per renderer
context, while each sample still records the INFO allocation report.

---

## See Also

- [`constants.rs`](../../crates/renderer/src/vulkan/scene_buffer/constants.rs) — all `MAX_*` values
- [`acceleration/constants.rs`](../../crates/renderer/src/vulkan/acceleration/constants.rs) — BLAS/TLAS slack + eviction thresholds
- [Shader Pipeline](shader-pipeline.md) — SSBO sizes in context of descriptor sets
- [Vulkan Renderer](renderer.md) — BLAS/TLAS lifecycle, LRU eviction, compaction
