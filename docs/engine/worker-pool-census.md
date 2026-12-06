# Engine background work — census

**Status**: PARTIAL (2026-12-06). Phase 0 of the [Engine Worker Pool PRD](../prd/worker-pool.md)
(WKP-G-001, #7790): the site table and the findings from reading each site are done; the two
measurements (§4, §5) are filled in when their runs finish. Everything below is at HEAD on 2026-12-06
unless a cell says it is measured.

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

Pending: the sampler is `wkp_sample.sh` (scratchpad), which reads `/proc/<pid>/task/*/stat` every
50 ms during an FNV exterior grid load, cold and warm cache. Filled in below when the runs finish.

## 7. `frame_max_ms` noise floor

Pending: ten runs of one build on the Goodsprings bike pose, tier pinned, one machine, one at a time.
Filled in below when the runs finish.
