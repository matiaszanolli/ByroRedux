# Engine Worker Pool — design

**Status**: SHIPPED (2026-12-07); Phases 1 to 4 built. Phase 0 deliverable of the [Engine Worker Pool PRD](../prd/worker-pool.md)
(#7790). It owns the *how* of WKP-POOL, WKP-PRIO, WKP-RES, WKP-DEL and WKP-OBS; the PRD owns the promise.
The sites it replaces are in the [census](worker-pool-census.md). Phase 1 (#7792) built the pool and its
first kind. §14 to §17 record each phase and where the build differs from this text. Every "today" in §1 to
§13 names its site at HEAD on 2026-12-06, before Phase 1.

## 1. Why a scheduler of our own

Rayon is the pool every service builds today, and it cannot carry the PRD: `spawn` takes no class,
a pool cannot reserve a worker for one kind of job, and nothing counts bytes. The pool is therefore a
small scheduler over `std::thread` workers (named `byro-worker-{i}`), with one lock and one condition
variable; its queue is short (tens of jobs) and its jobs run for milliseconds to seconds, so the lock is
not a hot path. Rayon's global pool stays the scheduler's (WKP-POOL-004, WKP-NG-001).

| Part | What it is |
|---|---|
| `WorkerPool` | An ECS resource in `byroredux` (Q7). Owns the workers, the queues and the counters |
| `JobKind` | Declared once in a static table: name, default class, kind cap, footprint rule, apply budget, apply site, and whether its consumer may block on it |
| `Job` | `FnOnce(&JobCtx) -> R + Send + 'static` plus its input by value. No `&World`, no borrow of engine state: the bound is what WKP-DEL-006 checks |
| `JobId` | The handle returned by `submit`: `cancel`, `promote`, `wait` |
| `Finished<R>` | A result parked in the kind's finished queue until its apply site takes it |

## 2. Threads and the reserve (WKP-POOL-002, WKP-RES-001)

`W = max(1, available_parallelism / 2)`. When `W >= 2` worker 0 only takes Visible jobs and idles
otherwise; the others take any class. When `W = 1` there is no reserve (a single worker cannot be
both); priority order alone applies, and scenario 2 of the PRD is a test for `W >= 2`. The pool reports
`W` and the rule (WKP-POOL-002).

## 3. Admission (WKP-PRIO-002, WKP-RES-002, WKP-RES-003)

Three queues, one per class, each in submit order, plus an index from `JobId` to its place so promote
and cancel do not scan. When a worker is free it takes the first job, scanning Visible, then Streaming,
then Background (worker 0: Visible only), that passes all three tests:

| Test | Passes when |
|---|---|
| Kind cap | `running(kind) < kind.cap` |
| Class cap | `running(class) < class.cap` |
| Bytes | `held(class) + footprint <= class.budget`, or `held(class) = 0` |

A job that fails a test stays where it is, keeping its place, and the scan goes on: a lower class
starts only when every queued job of the higher classes is blocked by one of these tests, which is the
exception WKP-PRIO-002 allows. The `held = 0` clause lets a job larger than its class budget run alone,
so a big input cannot wait forever; it is reported (WKP-OBS-001).

Defaults are proposals that Phase 1 turns into settings (WKP-RES-005) and checks against the bench:

| Setting | Proposed default |
|---|---|
| Visible class cap | `W` |
| Streaming class cap | `W` |
| Background class cap | `max(1, W / 2)` |
| Kind cap | The thread count the service has today (`texture promotion` 2, `terrain height` 2, `mask` 2, `cdb index` 1), so a migration changes ordering and reporting, not concurrency |
| Class byte budgets | Derived from the ceilings named in §9 |

## 4. Footprints (WKP-POOL-003, WKP-RES-003)

A kind gives a footprint rule: a constant, or a function of the input, evaluated at submit. The rule is
already half-built: `ParseInputBudget` (`streaming/pre_parse.rs`) admits one NIF parse by its
`declared_bytes` under a task count and a byte count, with a condition variable; the pool takes that over
and the budget struct goes. Phase 1 declares a footprint for every kind from a measurement (a heap probe
over one job), because the code bounds only rows 2, 4 and 6 ([census](worker-pool-census.md) §4).

## 5. Cancel, promote, coalesce (WKP-PRIO-003, WKP-PRIO-004)

- `submit_keyed(kind, key, ..)` returns the job already queued under that key, raised to the new class,
  instead of queueing a second. The texture prefetch's reserve/withdraw (`PrefetchStore`) and the
  promotion registry's per-handle dedup (`in_flight`) become uses of it.
- `promote(id, class)` moves a job that has not started to a higher class and keeps its age within the
  new class. A lower class is refused.
- `cancel(id)` removes a queued job and counts it cancelled. A running job gets its flag set
  (`JobCtx::cancelled()`); it may stop early, and either way its result is dropped at the apply site.
  The cell-stream cancel flag (`pre_parse.rs`) is this flag for kind `nif_parse`.

## 6. Applying results (WKP-DEL-001 to -006)

There is no new frame step. Each kind declares the call site that applies it, and that site calls
`pool.apply::<K>(budget, |result| ..)` on the owning thread. The sites today, and the orderings tests pin,
stay where they are:

| Kind | Apply site at HEAD | Ordering that stays |
|---|---|---|
| Cell payload (rows 1, 5b) | `step_streaming` → `app_step.rs::step_streaming_session`, post-scheduler phase of `app_events.rs` | After the scheduler, before `step_legacy_mask` |
| Specular-mask pair (row 7) | `step_legacy_mask` → `legacy_mask::poll_legacy_mask`, same phase | After `step_streaming` |
| Texture promotion read (row 2) | `TextureStreamer::step`, `app_frame.rs` | Before `ctx.flush_texture_streaming` (asserted by the `app_frame.rs` order test) |
| Terrain height (row 3) | `apply_ready_heights`, `app_frame.rs` | Unchanged |

`apply` takes at most the kind's apply budget of finished results per call (WKP-DEL-002) and, before
each, asks the job's `still_wanted` closure (set at submit; for example "this cell is still loaded"). A
result that is no longer wanted is dropped and counted (WKP-DEL-005). A panic inside a job is caught on
the worker, reported as a failed result and counted; the worker takes its next job (WKP-DEL-004).

A capture gate asks `pool.pending(kind)` or `pool.pending_any()` and waits for zero, which replaces the
private pending check in `legacy_mask.rs` (WKP-DEL-003).

## 7. Consumers that block (census §5, finding 2)

Interior tree growth (row 5), the CDB index (row 6) and a prefetched texture resolve (row 4) wait for a
result instead of polling for it. The pool gives them one rule so a blocked consumer never sits behind a
lower class:

`JobId::wait()` raises the job to Visible and then does one of two things: if the job has not started,
it runs on the waiting thread (counted as `inline`); if it is running, the caller blocks on its
condition. The result is returned to the caller, not parked in a finished queue. The waiting thread is
never a pool worker, so the wait cannot occupy a worker the job needs.

## 8. The cell-stream worker (Q6)

The thread `byro-cell-stream` takes a cell request, then fans its NIFs out as per-model tasks and joins
them (`parse_nif_pipeline`, `in_place_scope_fifo`). It is deliberately off the pool: waiting inside a
pool worker for its own children would deadlock a one-worker pool, which is why the scope is "in place".
A pool job cannot wait on child jobs the same way.

So the migration splits the loop in two, and this refines the PRD's Q6 wording ("becomes a job kind"):

| Part | Becomes |
|---|---|
| Per-model parse (`pre_parse_one`) | Kind `nif_parse`, class Streaming, footprint `declared_bytes`, `W` workers |
| The loop that takes a cell request and submits and joins its parses | A coordinator lane: one thread the pool owns, counted and reported like a worker, not counted in `W`. It calls `wait` (§7) on its children |

The coordinator lane keeps what Q6 asked for (the pool schedules it and reports it) and the property
the in-place scope has today. The owner confirmed the split on 2026-12-06 (PRD Q6). As built, the
coordinator does not use §7's `wait`, which would raise every cell parse to Visible: it waits on its jobs'
channel, so their class stays Streaming (§16).

## 9. Reporting (WKP-OBS-001 to -003)

`workers.status` prints one line per class and one per kind:

| Field | Source |
|---|---|
| queued, running, finished, cancelled, failed, dropped, inline | Counters bumped under the pool's lock |
| wait p50, wait max | Per kind, the last 256 waits in a ring, submit → start |
| run max | Per kind, longest run so far, with the running job's age while it runs (WKP-PRIO-005) |
| bytes held, bytes held max | Per class |
| workers, rule | `W` and "half the available parallelism, at least one" |

The bench line gains `workers=<W> wait_max_ms=<n>`. The first wait over the `workers.wait_warn_ms`
setting logs once per kind (WKP-OBS-003).

## 10. Not saved (WKP-POOL-005)

`WorkerPool` is a transient resource: it holds threads and closures. It gets an entry in the save
registry's completeness list (`save_io/registry_completeness_tests.rs`) saying so, as `PendingLegacyMask`
does there today.

## 11. Memory ceilings (WKP-RES-004)

[Memory Budget](memory-budget.md) holds no single host-RAM ceiling. What bounds host memory is a
per-game peak-RSS and RSS-after-load budget, which [Memory Residency — PRD](../prd/memory-residency.md)
sets (MRS-G-001, scenario A1 for the interiors; the published numbers are in ROADMAP's Memory residency
table), and a ledger of per-subsystem caps that its MRS-GRW-004 requires. The class byte budgets sit under
the first and add to the second:

| Ceiling | Where | What the pool does with it |
|---|---|---|
| Per-game peak RSS and RSS after load | MRS-G-001; ROADMAP, Memory residency | The sum of the class budgets MUST leave the rest of the process its share: Phase 1 sets each budget so that peak held bytes plus the measured RSS after load stay under the game's figure |
| Texture prefetch store, `STAGED_BYTE_CAP` 256 MiB | [Memory Budget § Texture Prefetch Store](memory-budget.md#texture-prefetch-store-cpu-side) | Stays the store's cap on ready bytes. Memory Budget records that it does not count a read in flight, which can exceed it by up to one texture per stream thread; the pool's Background byte budget counts exactly those in-flight bytes, which closes that gap |
| Starfield CDB build, about 105 MB per source | [Memory Budget § Starfield Component Database](memory-budget.md#starfield-component-database-cpu-side); `cdb.rs` | The kind's footprint, with a kind cap of 1 (the build gate today) |
| Mesh registry host pools, ESM index, NIF import cache | [Memory Budget](memory-budget.md) sections of those names | Not pool jobs: they are what jobs of kinds `nif_parse` and the cell payload fill. Their caps stay theirs |

The budgets restate none of these numbers.

## 12. Migration notes by row

| Row | Change | Risk the phase's A/B watches |
|---|---|---|
| 7 | `LegacyMaskWorker`'s pool goes; `submit` becomes `submit_keyed`; `poll_legacy_mask` becomes an `apply` call | Capture equality (scenario 7) |
| 2 | The streamer keeps the registry's priority queue and submits at most `MAX_READS_IN_FLIGHT` (4) reads; the kind cap (2) is how many run, as the private pool ran them | Promotion latency |
| 3 | `TerrainHeightService`'s pool goes; `drain` becomes `apply` | First-visit height latency |
| 1, 4, 5b | `nif_parse` kind and the coordinator lane (§8); prefetch reads become Background jobs, keyed | Exterior load time; staged bytes |
| 5, 6 | Blocking kinds (§7) | Interior load time; first Starfield material lookup |

## 13. Open points for the phases

| # | Point | Where it is settled |
|---|---|---|
| 1 | The coordinator's wait must not raise its parses to Visible (§8; the Q6 split is confirmed) | Settled in Phase 3: it waits on a channel (§16) |
| 2 | One-worker machines have no reserve (§2) | Phase 1 reports `W` and the rule; no gate depends on it |
| 3 | Footprints, kind caps and class budgets are proposals | Phase 1, from the heap probe and the noise floor |
| 4 | Whether `wait` running a job inline can hold a lock the job also wants | Settled in Phase 3: there is no pool-level `wait`, and the one blocking consumer that holds a world takes it mutably (§16) |

## 14. Phase 1 as built (`byroredux/src/worker_pool/`)

Built: the pool, the three classes, the reserved worker, kind and class caps, class byte budgets,
promote, cancel, keyed submit, the apply contract with a budget and a `wanted` check, the panic guard,
`workers.status` and the bench tokens. The first kind is `legacy_mask`. Where it differs from the text
above:

| Design text | As built |
|---|---|
| `submit_keyed(kind, key, ..)` | `submit(kind, JobSpec::new(bytes).keyed(key), job)`; `holds(kind, key)` answers the question the caller asks before it pays to build the input |
| `pool.apply::<K>(budget, ..)` | `pool.apply::<R>(kind, ..)`; the budget is the kind's `apply_budget` |
| An index from `JobId` to its queue place | A scan of the three short queues; the queues hold tens of jobs |
| `still_wanted` set at submit | `JobSpec::wanted(..)`, asked on the owning thread when the result arrives. The mask kind sets none: a result with no waiting material binds nothing, as before |
| `JobId::wait()`, the `inline` counter | Not built: no Phase 1 consumer blocks. Phase 3 adds it with its first blocking consumer, and §13 point 4's test moves with it |
| Footprint rule per kind | `JobSpec::new(bytes)` at submit. The mask's is the file plus 14 bytes per source texel, measured at 11.1 (49 MiB peak growth on a 2048 x 2048 source) by `footprint_bytes_per_texel_matches_the_measured_peak`. Since #7848 the job reads its source from the archive pool itself (`texture_archive_snapshot`, as `terrain_height` does), so the texels are taken from the declared entry size: every masked normal map in vanilla Fallout 3 and New Vegas is DXT5 or DXT3, 4/3 of a byte per texel with its chain |
| Class caps and byte budgets | Constants in `worker_pool/mod.rs` (`engine_class_caps`, `ENGINE_CLASS_BUDGETS`: 256, 512 and 256 MiB). Only the Visible row is exercised; Phases 2 and 3 measure the others. Phase 4 makes them settings |
| `W` | `half_parallelism()`, which `build_stream_parse_pool` now calls too, so the rule is written once |
| Wait warning | A constant (1 s) until Phase 4's setting; no wait has been measured over 26 ms |


## 15. Phase 2 as built (texture promotion and terrain heights, #7794)

Rows 2 and 3 run on the pool as `texture_read` and `terrain_height`, both Streaming with a cap of 2
and no apply budget. Their private rayon pools, channels and panic guards are gone.

| Point | As built |
|---|---|
| Submit bound | `TextureStreamer` still starts at most `MAX_READS_IN_FLIGHT` (4) reads, keyed by texture handle; the kind cap decides that 2 run |
| Raise to Visible | `TextureStreamer::raise_drawn` raises a queued read once the frame draws its texture. A texture only rays reach stays in Streaming |
| Texture footprint | 2 bytes per byte of the mip chain (`PromotionRequest::chain_bytes`), measured at 1.08 to 1.87 over the largest Fallout: New Vegas entries; `read_footprint_covers_the_measured_peak` re-measures the highest of them |
| Height footprint | 96 MiB flat, measured at 72 MiB on a 2048 x 2048 normal-map source by `height_footprint_covers_the_measured_peak` |
| Height apply | One frame took 76 terrain lanes from 12 maps in 2.79 ms, so the kind sets no budget |
| Capture gates | `pending_jobs` asks for every kind at once and replaces the mask's own count (WKP-DEL-003) |

Measured on the Goodsprings bike pose (32 hardware threads, 16 workers, texture streaming on, height
cache removed, 2026-12-06), from `workers.status`:

| Kind | Jobs | Largest wait | Longest run | Most bytes held |
|---|---:|---:|---:|---:|
| `legacy_mask` | 69 | 7.4 ms | 60.2 ms | not recorded |
| `texture_read` | 54 | 4.3 ms | 5.7 ms | 6.7 MiB |
| `terrain_height` | 12 | 112.5 ms | 38.6 ms | 192 MiB |

The height maps wait because 12 arrive together and 2 run at a time, as on the private pool. No job
failed, was cancelled or was dropped.

Scenario 8, 10 interleaved runs per build, ray tier pinned, medians:

| | Before (`0d194557b`) | Phase 2 |
|---|---:|---:|
| `frame_max_ms` (allowance +54.3) | 212.8 | 235.3 |
| `frame_p50_ms` | 38.4 | 37.8 |
| `frame_p95_ms` | 42.1 | 41.6 |
| Texture `settle_ms` | 795 | 905 |

The settle difference is not resolved by these runs: the candidate was slower in 6 pairs and faster
in 4, and single runs span 665 to 2141 ms.

On a 2-frame run with all three captures requested, the build before wrote the material dump before
frame 2 and the screenshot near frame 4, with promotions still landing; Phase 2 wrote them after the
last read, and the two material dumps are identical. The height maps had landed before frame 2, so
that run exercises the texture wait only.

## 16. Phase 3 as built (cell stream, tree growth and the CDB index, #7795)

Rows 1, 4, 5, 5b and 6 run on the pool. The `byro-stream-parse` pool, `ParseInputBudget`, and the
`spt-grow` and `sf-cdb-index` threads are gone; `byro-cell-stream` is a coordinator the pool owns, lists in
`workers.status` and does not count in `W`.

These four kinds use `PoolHandle::spawn`: the job delivers its own result and leaves the pool when it ends,
so nothing is parked for `apply` and `workers.status` shows `applied=0` for them.

| Kind | Class and cap | Footprint | Where its owner takes the result |
|---|---|---|---|
| `nif_parse` | Streaming, the class cap | The model's declared size | The coordinator receives each model on a channel, restores input order and sends the cell payload |
| `texture_prefetch` | Background, the class cap | 2 bytes per declared byte, §15's texture rule | `PrefetchStore`, from the resolve |
| `tree_growth` | Streaming, 2; Visible for an interior load | 4 MiB per variant, **an estimate** from the generator's limits (TREE PRD §8.1), not a measured peak | The coordinator waits; an interior load polls `GrowingTrees::defers` and takes it in `stage` |
| `cdb_index` | Background, 1 | 256 MiB (#5291: about 247 MB peak) | The source's `OnceLock` slot, from a lookup |

One kind outside the migration, `archetype_idle`, is parked and applied: Streaming, cap 1, a 16 MiB footprint
(an estimate: a humanoid's behavior graph, rig and clip). `submit_archetype_idles` queues a job per `MT` subgraph
entry an actor asked for, and `deliver_archetype_idles` takes the finished ones through `PoolHandle::apply` from
`step_actor_graphs`; the frame thread converts the decoded clip and registers it. Added by Memory Residency
Phase 4 (MRS-ANM-002), not by a worker-pool phase.

Where it differs from the text above:

| Design text | As built |
|---|---|
| `JobId::wait()`, the `inline` counter (§7) | Not built. The blocking consumers already had the rule: a resolve withdraws a queued prefetch and a CDB lookup builds an unbuilt index, each on its own thread, and both wait for one that is running. An interior load raises its tree job to Visible and blocks on the channel. `GrowingTrees::stage` takes `&mut World`, so no ECS lock is held across that wait (§13 point 4) |
| The coordinator "calls `wait`" (§8) | It waits on the parse jobs' channel, so they stay Streaming. A pool being dropped drops queued closures, which disconnects the channel and ends the wait |
| `ParseInputBudget`: 64 MiB of input and a task count | The Streaming byte budget (512 MiB, shared with the other Streaming kinds) and the class cap |
| Fewer than 8 models parsed serially on the stream thread | Removed: every model is a job |
| `submit_keyed` for prefetch reads (§12) | Not keyed: `PrefetchStore` already dedupes and withdraws |

Two consequences:

- A resolve or lookup that arrives before its job starts still does that work on the calling thread, which
  can be the main thread, as before this phase. WKP-G-004 holds for the jobs and excepts these two on-demand
  paths (PRD revision 11).
- The CDB footprint fills the Background budget, so no prefetch read starts while an index builds. A
  resolve then reads for itself.

A capture gate now also waits while one of these kinds is queued or running.

The engine's one submit site with no world in reach, the CDB prefetch, uses the pool registered at boot
(`register_engine_pool`). A tool or test that boots no engine has none, and the first lookup builds.

Measured on 2026-12-07 (32 hardware threads, 16 workers), from `workers.status`. Fallout: New Vegas
`grid-cross` run of the census §8 conditions; `cdb_index` from a Starfield studio load:

| Kind | Jobs | Largest wait | Longest run | Most bytes held |
|---|---:|---:|---:|---:|
| `nif_parse` | 299 | 1.8 ms | 13.6 ms | 8.1 MiB |
| `texture_prefetch` | 81 | 0.2 ms | 3.9 ms | 6.7 MiB |
| `tree_growth` | 46 | under 0.1 ms | 1.1 ms | 4 MiB |
| `cdb_index` | 1 | under 0.1 ms | 1758 ms | 256 MiB |
| `legacy_mask` | 115 | 31.8 ms | 69.7 ms | 30.7 MiB |
| `texture_read` | 54 | 8.2 ms | 8.2 ms | 10.7 MiB |
| `terrain_height` | 24 | 73.7 ms | 37.5 ms | 192 MiB |

No job failed, was cancelled or was dropped.

Scenario 8 on the exterior stream: the same New Vegas path, radius 3, 900 frames, three crossings, warm
pipeline cache, 10 interleaved runs per build, none overlapped by another engine. Medians:

| | Before (`71639fa78`) | Phase 3 |
|---|---:|---:|
| `frame_max_ms` (allowance +54.3) | 313.7 | 324.5 |
| `frame_p50_ms` | 54.6 | 54.1 |
| `frame_p95_ms` | 72.1 | 73.5 |
| Full-detail crossing, average | 536.9 ms | 557.3 ms |
| Longest worker queue | 22.0 ms | 16.5 ms |
| Main-thread apply, largest | 27.0 ms | 30.3 ms |

The worst frame's spread on this path is 50.6 ms for the unmodified build, near the 54.3 ms the allowance
was taken from. The crossing time and the largest apply rose in 6 and 7 of 10 pairs; these runs do not
resolve either. Payload and prefetch counts are the same in both builds.

## 17. Phase 4 as built (settings and the §8 figures, #7796)

`worker_pool/settings.rs` registers eight entries under "Performance", each marked restart-required:

| Setting | Default | Range |
|---|---|---|
| `workers.threads` | 0: half the available parallelism, at least one | 0 to that half (WKP-POOL-002) |
| `workers.visible_cap`, `workers.streaming_cap`, `workers.background_cap` | 0: §3's rule | 0 to the half; held to the worker count |
| `workers.visible_budget_mib`, `workers.streaming_budget_mib`, `workers.background_budget_mib` | 256, 512, 256 | 16 to 1024 MiB, an engine choice |
| `workers.wait_warn_ms` | 1000 | 10 to 10000 |

Boot builds the pool with the defaults, loads the settings, and rebuilds it if a stored value differs, before
anything is submitted; the engine's pool is registered after that. A change made in a menu therefore takes
effect at the next start. Nothing is reconfigured while jobs run. Kind caps stay constants.

The budgets' range lets the owner exceed §11's reasoning about the memory ceilings; the defaults do not.

`workers.status` adds a run-time p50 beside each longest run, and on each class line its cap, `busy_mean`
(running jobs of the class over the workers, averaged over the frames sampled) and `busy_max`. The sample is
one per rendered frame (`sample_frame`), so a job that starts and ends between two frames is not counted in
either, and work done before the first frame is not sampled.
