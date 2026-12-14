# Engine background work — census

**Status**: COMPLETE (2026-12-06). Phase 0 of the [Engine Worker Pool PRD](../prd/worker-pool.md)
(WKP-G-001, #7790): the site table, the findings from reading each site, and the two measurements
(§6 oversubscription, §7 `frame_max_ms` noise floor). Everything below is at HEAD on 2026-12-06 unless
a cell says it is measured.

Regenerate the site search with:

```bash
rg -n 'thread::scope|rayon::spawn|rayon::scope|std::thread::Builder|thread::Builder|ThreadPoolBuilder|thread::spawn|par_iter|into_par_iter|par_bridge|par_chunks' \
  --glob '*.rs' -g '!**/tests/**' -g '!*_tests.rs' -g '!*tests.rs' byroredux crates tools
```

then drop every hit below a `#[cfg(test)]` line in its file. The hits that survive are the rows of §1
to §3.

## 1. Pool and thread sites in the engine (what the pool takes in, WKP-POOL-001)

| # | Site | Threads | Where it is built | Apply point | Panic | Cancel |
|---|---|---|---|---|---|---|
| 1 | Cell pre-parse | Thread `byro-cell-stream` and rayon pool `byro-stream-parse-N`, N = half the available parallelism, at least 1 | `streaming/mod.rs` (`std::thread::Builder`), `streaming/pre_parse.rs::build_stream_parse_pool` | `payload_rx.try_recv` on the app driver, applied under a per-frame spawn budget (`streaming/mod.rs` head comment) | `catch_unwind` (#854) | cancel flag (`pre_parse.rs`, #5491) |
| 2 | Texture promotion reads | Rayon pool `texture-stream-{i}`, 2 | `texture_streamer.rs::TextureStreamer::new` | `TextureStreamer::step` drains `done_rx` each frame; at most `MAX_READS_IN_FLIGHT` (4) reads are started | `catch_unwind` (#6810) | none; the registry's queue orders requests |
| 3 | Terrain height maps | Rayon pool `byro-terrain-height-{i}`, `WORKER_THREADS` = 2 | `terrain_height.rs::TerrainHeightService::new` | `TerrainHeightService::drain`, called once per tick | `catch_unwind` (#6233) | none |
| 4 | Texture prefetch reads | None of its own: `prefetch_textures` spawns on row 1's pool | `asset_provider/texture_prefetch.rs` | A resolve takes the staged bytes (`PrefetchStore::take`), or waits for a read that is running | `catch_unwind` around the read | A resolve withdraws a read that is still queued |
| 5 | Tree growth, interior load | Thread `spt-grow`, one per interior load | `cell_loader/references/tree_geometry.rs::GrowingTrees::start` | The load polls `GrowingTrees::defers` and joins when it must (`stage` waits when the load has no frame budget) | `catch_unwind` per variant (#7756) | none |
| 5b | Tree growth, streamed cell | None of its own: `grow_cell_variants` runs inside row 1's `byro-cell-stream` worker | `tree_geometry.rs::grow_cell_variants` | The cell's payload (row 1) | as row 1 | as row 1 |
| 6 | Starfield CDB index | Thread `sf-cdb-index`, one per source, serialised by a build gate | `asset_provider/material/cdb.rs::prefetch_cdb_material_index` | None: a lookup parks on the `OnceLock` slot until the build ends | `catch_unwind` around the build | none |
| 7 | Legacy specular-mask derivation | Rayon pool `byro-legacy-mask-{i}`, `WORKER_THREADS` = 2 | `legacy_mask.rs::LegacyMaskWorker` (`85dfbb11b`) | The next app step uploads and binds the pair; the screenshot, linear-capture and material-dump gates wait while a job is pending | `catch_unwind` in `submit` | none |

Since this census, every row moved onto the engine pool: row 7 in Phase 1 (`465bde5ab`, #7792), rows 2 and 3
in Phase 2 (#7794), rows 1, 4, 5, 5b and 6 in Phase 3 (#7795). Their pools and threads are gone; the pool's
workers and its coordinator thread `byro-cell-stream` (`byroredux/src/worker_pool/`) are the sites, and
`scenario_6_nothing_else_builds_a_pool_or_a_background_thread` (`worker_pool/tests.rs`) fails on a new one.
The table above, §6 and §7 describe the engine before that; §8 has the streaming figure.

## 2. Threads that stay dedicated (WKP-NG-003)

| # | Site | Threads | Where | Why it stays |
|---|---|---|---|---|
| 9a | Movie decoder | Thread `movie-decode`; its Bink 2 decoder fans out to scoped threads, up to `BINK2_THREADS` (4) at a time, per frame wave | `crates/video/src/lib.rs::spawn_reader`, `crates/bink2/src/{lib,filters}.rs` (`std::thread::scope`) | Owns a decode loop and a bounded frame ring; the scoped threads are a fork-join inside one frame, not queued work |
| 9b | Debug server | Thread `byro-debug-listener` and a thread `byro-debug-client-<addr>` per connection | `crates/debug-server/src/listener.rs` | Owns a socket and blocks on it |

## 3. Global-pool and library threads (WKP-NG-001, out of the pool)

| # | Site | Where | Note |
|---|---|---|---|
| 8a | ECS scheduler stage fan-out | `crates/core/src/ecs/scheduler.rs` `par_iter_mut` | Rayon global pool |
| 8b | Render-data collection | `byroredux/src/render/mod.rs` `rayon::join` (four sites) | Rayon global pool |
| 8c | Physics sync | `crates/physics/src/sync.rs` `into_par_iter` | Rayon global pool; absent from the PRD's first draft of row 8 |
| 8d | Audio, GPU driver, window system | `kira` (`crates/audio`), the Vulkan driver, the windowing backend | Threads a library owns; the engine neither builds nor sizes them |

Sites the search finds and the census leaves out, with the reason:

| Site | Reason |
|---|---|
| `crates/spt/src/recon/fit.rs` (`std::thread::scope`, one thread per rival) | Behind the `recon` feature: a corpus tool whose rounds take minutes, not engine runtime |
| `tools/byro-dbg/src/tui.rs`, `tools/byro-launcher/src/engine.rs` | Separate binaries |
| `crates/renderer/src/vulkan/volumetrics/noise.rs::fill_volume` (`std::thread::scope`, one thread per run of z-slices; added after this census, #7977) | A fork-join that blocks its caller while a fog or cloud noise volume is generated, once per process; not queued work, and the renderer crate cannot reach the binary's pool |
| Every `std::thread::scope` and `std::thread::spawn` under a `#[cfg(test)]` line (`crates/bsa`, `crates/core`, `crates/ui`, `crates/plugin`, `crates/scripting`, `crates/papyrus`, `byroredux/src/streaming/pre_parse.rs`, `byroredux/src/asset_provider/terrain_height.rs`, `byroredux/src/asset_provider/texture_prefetch.rs`, `byroredux/src/cell_loader/references/tree_geometry.rs`) | Test code |

## 4. What each kind holds and how long it may wait

A kind's footprint (WKP-POOL-003) is declared in Phase 1 from a measurement; Phase 0 records what the
code already bounds and what it does not.

| # | Input and what a running job holds | Bound in the code today | Latency tolerance |
|---|---|---|---|
| 1 | One cell's NIFs, decoded: the parsed scenes of every model the cell names | None | A cell ahead of the camera: seconds |
| 2 | One archive read of a mip tail, then handed to the registry | `MAX_READS_IN_FLIGHT` = 4 reads | A texture on screen at a lower mip: a few frames |
| 3 | One layer texture, decoded, and the transform's buffers | None; the pool's 2 threads bound the count | A terrain layer renders without height until it lands |
| 4 | One staged texture read | `STAGED_BYTE_CAP` = 256 MiB of staged bytes (`texture_prefetch.rs`), not what a worker holds | None: a resolve reads for itself when the prefetch has not landed |
| 5 | One interior load's tree definitions and the grown meshes | None | The interior load waits for it (`stage`) |
| 6 | The inflated CDB blob and its index: about 105 MB per source (`cdb.rs` doc comment) | The build gate runs one build at a time | A material lookup parks on it |
| 7 | One normal map's bytes, decoded mip 0, and the two BC4 outputs | None | A surface keeps the neutral roughness and metalness until it lands |

## 5. Findings that change the PRD's wording

1. **Row 5 is two cases** (rows 5 and 5b): only an interior load has a thread of its own; a streamed
   cell grows its trees on the cell-stream worker. WKP-POOL-001's "rows 5 and 6 spawn their own
   threads" holds for the interior case and row 6 only.
2. **Rows 5 and 6 are waited on.** A consumer joins the interior growth, and a CDB lookup parks on
   a slot; neither is polled at an apply point. WKP-DEL-001 states an apply point for every kind. The
   design must say how a kind whose consumer blocks is promoted and applied (a blocked consumer raises
   the job to Visible, WKP-PRIO-003, and the result is applied in the waiting call).
3. **Texture promotion order is the registry's, not the pool's.** The pool is first in first out;
   `take_promotion_requests` hands the streamer requests in priority order and the streamer starts at
   most `MAX_READS_IN_FLIGHT` of them. WKP-PRIO-003's "Today" sentence says the streamer orders
   requests "inside its own pool"; it orders them in the registry's queue.
4. **The movie decoder is not one thread.** Its Bink 2 decoder adds scoped threads per frame wave.
   They sit under the dedicated-thread exception, but WKP-POOL-002's half-of-cores rule and the
   oversubscription figure (§6) should count them while a movie plays.
5. **Every panic guard exists** (rows 1 to 7), which is why WKP-DEL-004 can be a requirement on the
   pool rather than a repair of the services.

## 6. Oversubscription measured

**Phase 0: verify** (PRD §9), done. Method: `scripts/worker-pool-sample.sh` starts the engine headless
and reads `/proc/<pid>/task/*/stat` every 50 ms (a sample takes about 60 ms in practice: 2,419 samples
over 151 s cold, 2,410 over 150 s warm); `scripts/worker-pool-threads.py` classifies the threads in
state R. Conditions: build `byroredux-phase4b-worker` (the `85dfbb11b` tree), Fallout: New Vegas,
`--grid -17,0 --radius 6 --wrld WastelandNV`, ray tier 0, TAA, 120 frames, the 32-thread development
machine (`available_parallelism` 32, so the stream pool is 16 and the rule's `W` would be 16), every
service awake. Cold removes the cache directory first; warm reuses it. The run starts only when no
other `byroredux` process is live; other load on the machine was not controlled.

| Runnable threads at one sample | Cold | Warm |
|---|---|---|
| Largest, all threads | 27 | 17 |
| Largest, named background pools | **4** (`byro-legacy-mask` 2, `byro-terrain-height` 2) | **5** (those 4 and `byro-cell-stream` 1) |
| Largest, rayon global pool (unnamed threads, the frame's parallel stages) | 27, one sample | 17, one sample |
| Largest `byro-stream-parse` | 2 | 0 |
| Samples with two or more runnable | 181 of 2,419 | 163 of 2,410 |
| Mean runnable | 1.09 | 1.08 |

Reading:

1. **The figure the row 1 doc comment describes did not occur here.** The comment's `N + N/2`
   workers on `N` hardware threads would be 16 stream-parse threads runnable at once; the most seen was
   2. The initial `--grid` load is one blocking step (`frame_max_ms` 57.7 s cold, 59.6 s warm), and a
   process that is runnable on one thread for most of a minute is not oversubscribed; it is serial.
   The mean of 1.09 says the same for the whole run.
2. **The one large count is on unnamed threads**, not a named background service: 27 (cold) and 17
   (warm) runnable at a single sample, 72.0 s and 67.3 s into the run. The threads keep the binary's
   name, which is what the rayon global pool's workers do (it takes its threads from the frame's
   parallel stages, WKP-NG-001); a driver thread would look the same, and this run does not tell them
   apart. It stays out of the pool either way.
3. **The largest background figure is 5 of 32 hardware threads.** Oversubscription by background pools
   was not measured under a streaming workload: a bench that holds the camera still never streams. The
   pre-existing claim stays a claim for the steady state (a moving camera crossing grid boundaries);
   Phase 3 re-measures with a camera path that streams, using the same two scripts, and that figure is
   the one Phase 4 publishes (PRD §9).
4. **Sampling limit.** One snapshot every 60 ms misses bursts shorter than that; a figure here is a
   lower bound on the true peak.

## 7. `frame_max_ms` noise floor

Scenario 8 (PRD §7.2), done. Ten runs of one build (`byroredux-phase4b-worker`, `85dfbb11b`) on the
Goodsprings bike pose (`--grid -17,0 --radius 1`, camera -67920,8480,-2800, hour 14), ray tier pinned,
300 frames each, one at a time through `ab.sh`, on the 32-thread development machine. Each run started
when no other `byroredux` was live; other load was not controlled.

| Run | p50 ms | p95 ms | `frame_max_ms` |
|---|---|---|---|
| 1 | 50.90 | 54.63 | 206.83 |
| 2 | 39.54 | 45.00 | 203.47 |
| 3 | 51.01 | 54.50 | 211.55 |
| 4 | 49.43 | 54.09 | 227.86 |
| 5 | 38.51 | 41.02 | 182.37 |
| 6 | 38.06 | 41.29 | 187.38 |
| 7 | 38.04 | 41.42 | 228.83 |
| 8 | 37.67 | 41.13 | 217.88 |
| 9 | 38.17 | 40.56 | 236.69 |
| 10 | 37.97 | 40.20 | 196.12 |

- **Runs per build: 10.** Median `frame_max_ms` 209.2; range 182.4 to 236.7, a **spread of 54.3 ms**
  (26 % of the median; standard deviation 18.2 ms).
- **The gate figure for Phases 2 and 3** is therefore: a migrated build passes scenario 8 when its
  median over 10 interleaved runs is within 54.3 ms of the unmodified build's median taken in the same
  session. A migration that moves the worst frame by less than that is not measurable here.
- **The p50 is bimodal**: runs 1, 3 and 4 sat at about 50 ms against about 38 ms for seven others
  (run 2 between). The worst frame did not follow it (run 3's 211.6 is the median; run 9, at the
  lower p50, is the highest). Whatever slowed those three runs (another process, a GPU clock state) was
  not identified; they are kept, because a gate run will meet the same conditions. A gate run
  records its own p50 and discards nothing without naming why.
- **Cross-check against the 2026-12-06 Phase 4b A/B:** that A/B saw 164 to 396 ms for the same build
  while other sessions' engines ran. This table, whose runs were each gated to start with no other engine live, is the narrower floor.

## 8. Oversubscription on a streaming path (Phase 3)

The re-measurement §6 asked for, taken 2026-12-07 with `scripts/worker-pool-sample.sh <bin> <tag> 3 900
<cold|warm> stream` and `scripts/worker-pool-threads.py`: Fallout: New Vegas, `--grid 0,0 --radius 3 --wrld
WastelandNV`, the `grid-cross` camera path (three cell crossings), ray tier 0, TAA, texture streaming and the
tree preview on, 900 frames, the same 32-thread machine. "Before" is `71639fa78`, which has Phases 1 and 2;
"after" is that tree with Phase 3. One run per cell of the table; the load that precedes the path is in it.

| Runnable threads at one sample | Before, cold | Before, warm | After, cold | After, warm |
|---|---:|---:|---:|---:|
| Largest, named background threads (pool and coordinator) | 5 | 3 | 4 | 4 |
| Largest `byro-stream-parse` | 0 | 0 | — | — |
| Largest, rayon global pool (unnamed threads) | 4 | 23, one sample | 6 | 6 |
| Mean, all threads | 1.17 | 1.48 | 1.16 | 1.44 |
| Peak live threads | 80 | 80 | 64 | 64 |

- **No oversubscription was observed on either side.** The largest background figure is 5 of 32 hardware
  threads, and no stream-parse thread was sampled in state R: a crossing's parses take about 1 ms on average,
  well under the 50 to 60 ms sampling step. §6's limit holds: these are lower bounds.
- **What the migration removes is the threads themselves**: the 16 `byro-stream-parse` threads, from 80 live
  threads to 64.
- This is the streaming figure Phase 4 publishes (PRD §9).

