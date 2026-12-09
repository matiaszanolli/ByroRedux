# Engine Worker Pool — Product Requirements

**Status**: SHIPPED (2026-12-07). Revision 14 records the acceptance re-run and ships it. Revision 13 records Phase 4. Revision 12 files Phase 4. Revision 11 names the two on-demand paths WKP-G-004 excepts (approved by the owner). Revision 10 records Phase 3: the "Today" claims it changed. Revision 9 records the owner's refinement of Q6 (the cell-stream worker is split) and files Phase 3. Revision 8 records Phase 2: the "Today" claims it changed. Revision 7 rewords acceptance scenario 7 (approved by the owner), records Phase 1 and files Phase 2. Revision 6 corrects two "Today" claims the Phase 0 census found and links the design and the census. Revision 5 files the tracking issues. Revision 4: the owner approved revision 3 unchanged (2026-12-06). Revision 3 folded in review round 1 (12 findings, `claude: revise`); revision 2 recorded the owner's answers to Q1 to Q7, as recommended. Revision 1 was the first draft, from the owner's instruction of 2026-12-06 to move Phase 4b's derivation to a worker and to design the pool it runs on. Nothing in it describes an original engine, so it cites no external source; every claim about the engine is at HEAD on 2026-12-06 and names its site.

**Tracking**: #7789 (parent). Phases: #7790 (0), #7792 (1), #7794 (2), #7795 (3), #7796 (4). Verify items: the Phase 0 oversubscription figure is in #7790.

**Scope**: One engine-owned pool for the background CPU work the engine does for itself (parsing, decoding, deriving, growing, indexing), with a priority class on every job, a thread and byte allocation per class, a single place where finished work is applied on the thread that owns the target state, and telemetry that shows what ran and what waited. Outside it: the ECS scheduler's own parallelism, GPU queues, and the threads that own a device or a socket (§4.2).

**Related**: this document states the *promise*; the designs below own the *how*. Every mechanism promised here has an owner in this table, or Phase 0 writes the missing design.

| Mechanism | Owning design |
|---|---|
| Cell pre-parse and the stream pool | [Exterior Grid Streaming](../engine/exterior-grid-streaming.md) |
| Texture promotion and eviction | [Texture Streaming — PRD](texture-streaming.md), [Texture Streaming design](../engine/texture-streaming.md) |
| Terrain height maps built off thread | [EXAL — Terrain height maps](../engine/exal-terrain-height.md) |
| Tree growth off thread | [EXAL — SpeedTree generator and rendering](../engine/exal-trees.md) |
| Host RAM ceilings the byte budgets sit under | [Memory Residency — PRD](memory-residency.md), [Memory Budget](../engine/memory-budget.md) |
| The scheduler's stage parallelism | [ECS](../engine/ecs.md) |
| Legacy specular-mask derivation, the first client | [Reference Lighting — PRD](reference-lighting.md) |
| The pool's queue, admission, byte accounting, the apply point's place in the frame and `workers.status` | [Engine Worker Pool design](../engine/worker-pool.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings, as in the related designs. Requirement IDs use the `WKP-` prefix.

---

## 1. Product thesis

The engine already does its background work in several unrelated places. Each service builds its own thread pool, picks its own thread count, and decides for itself how much memory it may hold and what runs first. Nothing arbitrates between them, so a load that wakes several at once puts more runnable threads on the machine than it has cores, and nothing says which of them the player is waiting for.

The owner's framing, on moving Phase 4b's mask derivation off the thread that records frames (2026-12-06): "Move it to a worker pool. We'll need to design a worker pool anyway, with priorities and resource allocation."

It is for the engine's own services first (the loaders, the streamers, the derivations), and through them for the player, who sees a hitch when background work lands on the wrong thread or a texture arriving late because something less urgent held the workers.

The corollary that shapes every requirement: **a job is admitted by what it is for, never by who submitted it.** A job names its kind and its class; the pool decides when it runs and how much of the machine it may use. The pool does not run jobs it cannot account for, and it does not run on the thread that records frames.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Job** | One unit of off-thread work with an input, a result and a kind. |
| **Job kind** | A named category of job, declared once, that carries the job's class, its concurrency cap and its byte footprint (§3). |
| **Class** | A job's urgency: who is waiting for its result (§3). A closed set. |
| **Worker** | One OS thread owned by the pool. |
| **Apply point** | The place in the frame where a finished job's result is handed to the thread that owns the target state. |
| **Footprint** | The most host RAM a running job of a kind is declared to hold. |
| **Pending** | A job that is queued or running and whose result has not been applied. |
| **Apply budget** | The most finished jobs of one kind whose results are applied in one frame (WKP-DEL-002). |
| **Cell-stream worker** | The thread `byro-cell-stream` that takes cell requests and fans their parsing out (`cell_pre_parse_worker`). |

---

## 3. Core model

A job has one class, one kind and one apply point. It starts at the class its kind declares and WKP-PRIO-003 is the only way the class changes. The classes are the vocabulary of §5.2 and §5.3.

| Class | Who waits for it | Reported as |
|---|---|---|
| **Visible** | Something on the screen now draws without the result (a material on the neutral scalars, a texture at a lower mip) | `visible` |
| **Streaming** | The world ahead of the camera (a cell, a terrain patch, a tree) | `streaming` |
| **Background** | Nobody yet (a prefetch, an index, a cache fill) | `background` |

The classes and their count are decided (Q2).

The inventory below is the state at HEAD on 2026-12-06. It lists every place the engine builds its own background threads and was found by searching the production sources for `ThreadPoolBuilder`, `thread::Builder` and `thread::spawn`; Phase 0 replaces it with a checked census.

| # | Job | Threads today | Class (proposed) | Today |
|---|---|---|---|---|
| 1 | Cell pre-parse | None of its own since Phase 3 (#7795): the engine pool, and the coordinator thread `byro-cell-stream` the pool owns (Q6) | Streaming | The `nif_parse` kind (`byroredux/src/streaming/pre_parse.rs`): `cell_pre_parse_worker` takes a cell request, `parse_nif_pipeline` submits a job per model and waits for them, and the app driver applies the cell's payload |
| 2 | Texture promotion | None of its own since Phase 2 (#7794): the engine pool | Streaming, raised to Visible (WKP-PRIO-003) | The `texture_read` kind (`byroredux/src/texture_streamer.rs`): `TextureStreamer::step` submits at most `MAX_READS_IN_FLIGHT` reads and applies the finished ones each frame |
| 3 | Terrain height maps | None of its own since Phase 2 (#7794): the engine pool | Streaming | The `terrain_height` kind (`byroredux/src/terrain_height.rs`): `TerrainHeightService` submits a job per missing map, and `apply_ready_heights` patches the finished ones |
| 4 | Texture prefetch reads | None of its own: the engine pool | Background | The `texture_prefetch` kind: `prefetch_textures` submits a job per key (`byroredux/src/asset_provider/texture_prefetch.rs`, called from `byroredux/src/streaming_helpers.rs`); `PrefetchStore` stages the bytes under `STAGED_BYTE_CAP`, and a resolve withdraws a read that is still queued and reads it itself |
| 5 | Tree growth | None of its own since Phase 3 (#7795): the engine pool | Streaming, raised to Visible for an interior load | The `tree_growth` kind (`byroredux/src/cell_loader/references/tree_geometry.rs`): an interior load submits one job and waits for it before its reference pass (`GrowingTrees`); for a streamed cell the coordinator submits and waits (`grow_cell_variants`) |
| 6 | Starfield CDB index | None of its own since Phase 3 (#7795): the engine pool | Background | The `cdb_index` kind: `prefetch_cdb_material_index` submits a job per source (`byroredux/src/asset_provider/material/cdb.rs`); a lookup that arrives first builds the index itself, and one that arrives during the build waits for it |
| 7 | Legacy specular-mask derivation | None of its own since Phase 1 (`465bde5ab`): the engine pool, `byro-worker-{i}` | Visible | The `legacy_mask` kind (`byroredux/src/legacy_mask.rs`, `byroredux/src/worker_pool/`): it submits a job per source, applies the result on the next step, and the screenshot, linear-capture and material-dump gates wait while one is pending |
| 8 | Scheduler stages and render-data collection | The rayon global pool | None: out of scope (WKP-NG-001) | `par_iter_mut` in `crates/core/src/ecs/scheduler.rs`, `rayon::join` in `byroredux/src/render/mod.rs` and `into_par_iter` in `crates/physics/src/sync.rs` |
| 9 | Device and socket owners | A thread `movie-decode`, the debug-server listener and its per-client readers | None: out of scope (WKP-NG-003) | `crates/video/src/lib.rs`, `crates/debug-server/src/listener.rs` |

No private pool and no spawned background thread is left outside rows 8 and 9: rows 1 to 7 run on the engine pool, which also owns the cell-stream coordinator thread.

---

## 4. Goals and non-goals

### 4.1 Goals

- **WKP-G-001 — One pool.** After Phase 3 no production source outside the pool's module and the §4.2 exceptions builds a thread pool or spawns a background thread; a text-scan test lists the exceptions.
- **WKP-G-002 — Ordered by urgency.** A job of a higher class that is waiting never sits behind a job of a lower class that has not started; a unit test with one worker pins it.
- **WKP-G-003 — Bounded.** The pool's threads and the bytes its running jobs may hold are capped by values it reports, and no job starts that would break a cap.
- **WKP-G-004 — Off the frame thread.** After Phase 3 no job of the §3 inventory runs on the thread that records frames. Two on-demand paths are excepted, because that thread needs the result at once and does the work itself when no worker has started it: a texture resolve whose prefetch read (row 4) is still queued, and a Starfield material lookup whose database index (row 6) is not yet being built ([design §16](../engine/worker-pool.md)).
- **WKP-G-005 — Reported.** What is queued, running and waiting, per kind and class, is reported by one command and one bench line.

### 4.2 Non-goals

- **WKP-NG-001.** The ECS scheduler's stage parallelism, the render-data fan-out and the physics sync stay on rayon's global pool; the pool is not a second scheduler. Whether they share a thread budget is Q5.
- **WKP-NG-002.** No async runtime and no futures: a job is a closure and a result, and the apply point is polled.
- **WKP-NG-003.** A thread that owns a blocking device or socket (the movie decoder, the debug-server listener and its clients) stays a dedicated thread. It is reported, not scheduled (Q6).
- **WKP-NG-004.** GPU queues, transfers and compute are the renderer's, not the pool's.
- **WKP-NG-005.** No per-game branch: the pool knows no game. A job kind's per-game variants live in the consumer, behind the translation boundary.
- **WKP-NG-006.** Jobs are not preempted. A running job finishes; priority decides what starts next.

---

## 5. Requirements by area

### 5.1 One pool (`WKP-POOL`)

- **WKP-POOL-001.** The engine MUST own one worker pool as a resource, and every job of the §3 inventory (rows 1 to 7) MUST be submitted to it. Today rows 1 to 7 are submitted to it (scenario 6, `scenario_6_nothing_else_builds_a_pool_or_a_background_thread` in `byroredux/src/worker_pool/tests.rs`).
- **WKP-POOL-002.** The pool's worker count MUST be at most half the machine's available parallelism and at least one (Q5), and the count and that rule MUST be reported. Today the engine pool follows the rule (`half_parallelism`); the cell-stream coordinator is not counted among the workers and is reported.
- **WKP-POOL-003.** A job kind MUST be declared once, with its name, class, concurrency cap and footprint, and a job of an undeclared kind MUST be refused. Today the engine pool refuses an undeclared kind and declares eight (`legacy_mask`, `texture_read`, `terrain_height`, `nif_parse`, `texture_prefetch`, `tree_growth`, `cdb_index`, `archetype_idle`, the last added by Memory Residency Phase 4).
- **WKP-POOL-004.** The pool MUST NOT take a worker from rayon's global pool, which keeps the rest of the cores (Q5), so a burst of background work cannot starve the scheduler's stages (the isolation the former stream pool was built for, #3089).
- **WKP-POOL-005.** The pool MUST NOT be saved. Its resource MUST carry an entry in the save registry's completeness list that says why, as the existing transient services do.

### 5.2 Priorities (`WKP-PRIO`)

- **WKP-PRIO-001.** Every job MUST carry exactly one class of the closed set in §3 at any moment, and MUST start at the class its kind declares.
- **WKP-PRIO-002.** When a worker is free, the pool MUST start the oldest queued job of the highest class that has one, and MUST NOT start a job of a lower class while a higher class has a queued job it is allowed to start (§5.3).
- **WKP-PRIO-003.** The class of a job that has not started MUST be raisable to a higher class and MUST NOT be lowerable, so a promotion (a texture that has come into view) moves the queued job instead of queueing a second. Today the texture registry hands `TextureStreamer` its promotion requests in priority order (`take_promotion_requests`), the streamer starts at most `MAX_READS_IN_FLIGHT` of them, and raises a queued read to Visible once the frame draws its texture (`raise_drawn`).
- **WKP-PRIO-004.** A job that has not started MUST be cancellable, and a cancelled job MUST report as cancelled and never apply. Today the pool can cancel a queued job and no kind asks it to; the cell-stream coordinator takes a cancel flag between cell requests (`cancel` in `byroredux/src/streaming/pre_parse.rs`), and the texture prefetch withdraws a read that is still queued in its own store.
- **WKP-PRIO-005.** A running job MUST NOT be preempted (WKP-NG-006); the pool MUST report how long the longest running job of each kind has run, so a kind that blocks a worker is visible.

### 5.3 Resource allocation (`WKP-RES`)

- **WKP-RES-001.** Each class MUST have a concurrency cap, and the pool MUST keep at least one worker unreachable by lower classes so a Visible job never waits for every worker to finish a lower-class job. Today the engine pool reserves a worker, and rows 1 to 7 share the rest.
- **WKP-RES-002.** Each job kind MUST declare its concurrency cap, and the pool MUST NOT run more jobs of a kind than its cap.
- **WKP-RES-003.** The pool MUST NOT start a job whose footprint would take the bytes held by running jobs over the class's byte budget, and a job it holds back MUST stay queued with its class. Today the engine pool enforces class budgets over its eight kinds, from the footprint each job declares, and the texture prefetch store bounds its staged bytes (`STAGED_BYTE_CAP`), which is not what a worker holds.
- **WKP-RES-004.** The byte budgets MUST sit under the host-RAM ceilings the Memory Residency PRD sets and MUST NOT restate them (link, never copy).
- **WKP-RES-005.** The thread count, the class caps and the byte budgets SHOULD each be one setting, so the owner can change them without a build. Today each is a `workers.*` setting applied at start (`byroredux/src/worker_pool/settings.rs`).

### 5.4 Applying results (`WKP-DEL`)

- **WKP-DEL-001.** A finished job's result MUST be applied on the thread that owns the target state, at an apply point the worker-pool design declares. Today `legacy_mask`, `texture_read` and `terrain_height` are applied through the pool's `apply` from their consumer's call site (`TerrainHeightService::drain` in `byroredux/src/terrain_height.rs`), and the other four deliver into a channel or a cache that the owner reads ([design §16](../engine/worker-pool.md)).
- **WKP-DEL-002.** Each job kind SHOULD declare an apply budget, so a burst of finished jobs cannot land in one frame. Today the pool takes a budget per kind for the results it holds, and no kind sets one; the cell stream's per-frame spawn budget lives in its consumer.
- **WKP-DEL-003.** A gate that needs a settled state (a screenshot or a linear capture) MUST be able to ask the pool whether a kind has pending jobs and MUST wait for none, so an image does not depend on timing. The Phase 4b worker's capture wait is the precedent (commit `85dfbb11b`: the screenshot, linear-capture and material-dump gates in `byroredux/src/app_events/harness.rs` and `byroredux/src/linear_capture.rs` wait while a derivation is pending).
- **WKP-DEL-004.** A panic inside a job MUST fail that job only: it MUST NOT end a worker, and the kind MUST keep running. Today the pool guards every job with `catch_unwind`, counts it failed and keeps the thread (`worker_pool/mod.rs`); the cell pre-parse also guards each model (#854), tree growth each variant (`tree_geometry.rs`) and the CDB index its build (`cdb.rs`) (checked at HEAD on 2026-12-07).
- **WKP-DEL-005.** A job whose input has gone (a cell unloaded, a material despawned) MUST be able to say so when its result arrives, and the pool MUST drop the result without applying it.
- **WKP-DEL-006.** A worker MUST NOT write to the ECS world: a job's closure receives its input by value and returns its result to the apply point.

### 5.5 Observability (`WKP-OBS`)

- **WKP-OBS-001.** A console command MUST report, per class and per kind: queued, running, finished, cancelled, failed, the p50 and the largest wait, the longest run, and the bytes held. Today `workers.status` reports the engine pool and its coordinator thread.
- **WKP-OBS-002.** The bench line MUST carry the pool's largest wait and the worker count, so an A/B run shows queueing.
- **WKP-OBS-003.** The pool SHOULD log, once per kind per session, the first job that waited longer than a bound that is one setting (WKP-RES-005), whose default Phase 1 takes from the waits Phase 0 measures. Today the bound is `workers.wait_warn_ms`, 1000 ms by default.

---

## 6. Deliberate deviations and risks

This PRD departs from no original-engine behaviour. It changes the engine's own scheduling of work, so the register is of risks to the engine's behaviour.

| # | Today | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Each service owns a private pool | One pool with caps (WKP-POOL-001) | The pools of rows 1, 2, 3 and 7 and their constants | A cap tuned for the old pools starves a service that was fast before → WKP-OBS-001 shows waits, and each migration phase ends in an A/B |
| 2 | A cell parse and a visible texture never compete | They share one pool (WKP-PRIO-002) | — | A parse burst delays a visible texture → WKP-RES-001's reserved worker |
| 3 | A burst oversubscribes the machine unarbitrated (row 1's own doc comment) | The pool is capped, and the scheduler's share is Q5's (WKP-POOL-002) | — | A smaller cap lengthens exterior loads → Phase 3's exit measures a load |
| 4 | Results are applied wherever each service polls | One apply contract (WKP-DEL-001) | Per-service drains | A finished job applied late leaves the neutral state on screen longer → WKP-DEL-002 and a Visible class |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

The pool is game-independent infrastructure; a job kind's per-game behaviour stays in its consumer (WKP-NG-005).

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Cell pre-parse and texture promotion run on it; no per-game pool behaviour |
| Fallout 3 | yes | Legacy specular-mask derivation (Phase 4b) was the first kind to migrate, with Fallout: New Vegas |
| Fallout: New Vegas | yes | The reference game for the acceptance runs below |
| Skyrim (LE / SE / AE) | yes | Tree growth and terrain heights run on it |
| Fallout 4 | yes | Same pool; no game-specific kind |
| Fallout 76 | yes | Same pool; no game-specific kind |
| Starfield | yes | Row 6's CDB index kind is Starfield's; no other difference |

### 7.2 Acceptance

Each scenario is a unit test, a text-scan test or a bench run. A scenario passes when:

1. **Order.** With one worker, three queued Background jobs and then one Visible job, the Visible job starts before any Background job that had not started (WKP-PRIO-002).
2. **Reserve.** With every non-reserved worker busy on Background jobs, a Visible job starts without waiting for one to finish (WKP-RES-001).
3. **Bytes.** With a class byte budget of B and jobs of footprint B/2 each, no more than two of them run at once and the third stays queued with its class (WKP-RES-003).
4. **Cancel and promote.** A queued job cancelled before it starts never applies, and a queued Background job promoted to Visible starts before the other queued Background jobs (WKP-PRIO-003, -004).
5. **Panic.** A job that panics reports as failed, its worker takes the next job, and its kind keeps running (WKP-DEL-004).
6. **One pool.** A text-scan test finds no `ThreadPoolBuilder` and no `thread::Builder` in production sources outside the pool's module and the listed exceptions (WKP-G-001).
7. **Capture.** On the Goodsprings bike pose on Fallout: New Vegas, with the ray tier pinned, the linear capture and the material dump wait for pending derivations; the material dump is identical to the one taken before the migration, at `85dfbb11b`, and the capture has no more tiles outside the A11 tolerance of that build's first capture than that build's own reruns have (WKP-DEL-003).
8. **Frame time.** Phase 0 records the noise floor of `frame_max_ms` on the pinned pose: the number of interleaved runs per build and the spread of the unmodified build across them. A migration phase passes when its median `frame_max_ms` over that many interleaved runs, tier pinned, exceeds the unmodified build's median by no more than that spread (Phase gates 2 and 3).
9. **Count and kinds.** For a stated available parallelism N the pool builds `max(1, N/2)` workers and reports the count and the rule; a job of an undeclared kind is refused (WKP-POOL-002, -003).
10. **Kind cap.** With a kind cap of one, three queued jobs of the kind and idle workers, one runs at a time (WKP-RES-002).
11. **Apply and drop.** A result is handed to the owning thread at the apply point and never run on a worker; a job whose input is gone reports so and its result is dropped; a job's closure cannot reach the world (WKP-DEL-001, -005, -006).
12. **Report.** `workers.status` lists, per class and per kind, queued, running, finished, cancelled, failed, the p50 and largest wait, the longest run and the bytes held; the bench line carries the largest wait and the worker count (WKP-OBS-001, -002, WKP-PRIO-005).
13. **Not saved.** The save registry's completeness test fails when the pool's resource has no entry and passes with one that says why (WKP-POOL-005).

---

## 8. Metrics

Definitions and granularity only; the published numbers will live in a new Worker pool block beside Memory residency in [ROADMAP.md](../../ROADMAP.md)'s Status section, which Phase 1 adds.

| Metric | Definition | Granularity |
|---|---|---|
| Pool wait | Milliseconds from submit to start, p50 and largest | Per class and per kind |
| Run time | Milliseconds from start to finish, p50 and largest | Per kind |
| Threads busy | Workers running a job ÷ workers, sampled once per frame | Per class |
| Bytes held | Footprints of running jobs, the largest over a session | Per class |
| Private pools left | Production sites that build their own pool or background thread, outside the listed exceptions | Per phase |
| Streaming worst frame | `frame_max_ms` of the bench line on a pinned pose during a stream | Per phase |

---

## 9. Delivery sequence

**Phase 0 — Census and design (no engine code).** Replace §3's searched inventory with a checked census at `docs/engine/worker-pool-census.md`: every site that builds a pool or a thread, its kind, thread count, footprint, latency tolerance and apply point. Write `docs/engine/worker-pool.md`, the design that owns the queue, admission, byte accounting, `workers.status` and the apply point's place in the frame, and add it to Related and §11. **Phase 0: verify** the oversubscription the row 1 doc comment describes: the largest count of runnable background threads during an exterior grid load on Fallout: New Vegas, measured with every service awake by sampling the process's thread states from outside (`/proc/<pid>/task/*/stat`), which adds no engine code. Record the `frame_max_ms` noise floor scenario 8 needs. Name the host-RAM ceilings the byte budgets sit under in [Memory Budget](../engine/memory-budget.md) (the ledger of [Memory Residency — PRD](memory-residency.md), MRS-GRW-004). Exit: the census lists every site found by the search in WKP-G-001, the design exists, and the noise floor and the oversubscription figure are checked in.

**Phase 1 — The pool and its first client.** Depends on M-LIGHT Phase 4b (#7787, built) and on Phase 0's design and ceilings. The pool, the kind registry, the three classes, cancel and promote, the byte accounting, the apply contract, `workers.status` and the bench fields (WKP-POOL, -PRIO, -RES, -DEL, -OBS). The legacy specular-mask derivation (row 7) moves from its private pool and is the first kind. Exit: scenarios 1 to 5, 7 and 9 to 13 pass, and the private-pool count falls by one.

**Phase 2 — Terrain heights and texture promotion.** Depends on M39 texture streaming and EXAL terrain heights, both built. Rows 2 and 3 move; their private pools go. Exit: scenario 8 on both, and the private-pool count falls by two.

**Phase 3 — Cell stream, tree growth and the CDB index.** Depends on M40 world streaming. Rows 1, 4, 5 and 6 move; the stream pool and the two spawned threads go, and the cell-stream worker is split (Q6): each model parse becomes a job kind and the request loop a coordinator thread the pool owns. Exit: scenario 6 passes with the listed exceptions, scenario 8 on an exterior stream, and the Phase 0 oversubscription figure measured again.

**Phase 4 — Settings and the published figure.** The thread count, class caps, byte budgets and the wait bound become settings (WKP-RES-005, WKP-OBS-003), one registry entry each. Exit: each is a setting, and the oversubscription figure measured again after Phase 3 is published in the ROADMAP block §8 names.

---

## 10. Decisions required

1. **Q1 — What does the pool take in?** Recommended: every background CPU job the engine builds for itself (§3 rows 1 to 7), migrated in the phases above, because a pool that only some services use arbitrates nothing. Alternative: only new jobs use the pool and the existing services move when someone touches them; cheaper now, and the private pools keep oversubscribing in the meantime.
   **Decided** (2026-12-06): as recommended.
2. **Q2 — How are priorities expressed?** Recommended: a closed set of three classes (§3), first in first out inside a class, with promotion of a queued job, because it is testable and every service can say which class it is. Alternative: a numeric priority per job, which fits anything and lets every submitter invent its own scale; or a deadline per job, which fits the visible texture but needs every service to estimate a time.
   **Decided** (2026-12-06): as recommended.
3. **Q3 — How are threads divided between classes?** Recommended: a concurrency cap per class and one worker reserved for Visible, because it is deterministic and scenario 2 can pin it. Alternative: weighted fair share, which gives lower classes steady progress under load and is harder to test; or no caps, where a burst of one class can take every worker.
   **Decided** (2026-12-06): as recommended.
4. **Q4 — How are host-RAM bytes accounted?** Recommended: each kind declares a footprint and each class has a byte budget under the Memory Residency ceilings (WKP-RES-004). Alternative: the pool counts threads only and each service keeps its own byte limit, as today, so no number is shared and a combined burst is unbounded.
   **Decided** (2026-12-06): as recommended.
5. **Q5 — Does the scheduler's global pool share the thread budget?** Recommended: no; the worker pool takes at most half the available parallelism, as the stream pool does today, and the scheduler keeps the rest, because a partition would halve the scheduler's own parallelism (row 1's doc comment). Alternative: partition the machine at boot (`build_global` with a smaller count), which makes the split real and halves the scheduler's workers; or run the scheduler's stages on the same pool, which merges two kinds of work and is a change to the ECS.
   **Decided** (2026-12-06): as recommended.
6. **Q6 — What happens to the dedicated threads?** Recommended: the cell-stream worker thread becomes a job kind (it is a queue consumer), and the movie decoder and debug listener stay dedicated and are reported, because they own a device or a socket and block on it. Alternative: every thread moves to the pool, which removes the exceptions and puts blocking reads on workers meant for compute.
   **Decided** (2026-12-06): as recommended. **Refined** (2026-12-06, owner): the cell-stream worker is split. Each model parse is the job kind; the loop that takes a cell request and waits for its parses is a coordinator thread the pool owns and reports, not counted among the workers ([design §8](../engine/worker-pool.md)).
7. **Q7 — Where does the pool live?** Recommended: in `byroredux`, beside its first consumers, until a crate outside it needs one (every consumer in §3 rows 1 to 7 is in the binary), because a new crate is a T2 trigger of its own. Alternative: a module in `byroredux-core`, usable by `plugin`, `bsa` and `video` from the start, at the cost of a public contract before there is a second consumer.
   **Decided** (2026-12-06): as recommended.

---

## 11. Document map

| Need | Go to |
|---|---|
| How the pool queues, admits, accounts and applies | [Engine Worker Pool design](../engine/worker-pool.md) |
| Every site that builds a pool or a thread, and the measurements | [Engine background work — census](../engine/worker-pool-census.md) |
| How a cell is parsed off thread and applied | [Exterior Grid Streaming](../engine/exterior-grid-streaming.md) |
| Texture promotion order and the VRAM budget | [Texture Streaming design](../engine/texture-streaming.md) |
| Terrain height jobs and their cache | [EXAL — Terrain height maps](../engine/exal-terrain-height.md) |
| Tree growth and its per-game bound | [EXAL — SpeedTree generator and rendering](../engine/exal-trees.md) |
| Host RAM ceilings | [Memory Budget](../engine/memory-budget.md), [Memory Residency — PRD](memory-residency.md) |
| The scheduler and its stages | [ECS](../engine/ecs.md) |
| The first client's wording | [Reference Lighting — PRD](reference-lighting.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-06 | First draft, from the owner's instruction to design the pool the Phase 4b derivation moves to | — |
| 2 | 2026-12-06 | Q1 to Q7 decided as recommended by the owner; the worker cap (at most half the available parallelism) is written into WKP-POOL-002 and -004 and the class set is marked decided in §3. Not approved | — |
| 3 | 2026-12-06 | Review round 1 folded in: row 7 at HEAD (the worker is committed, `85dfbb11b`), WKP-DEL-003 citation, rows 4 and 8 and the panic and cancel claims settled at HEAD, one class per job (PRIO-001, -003), Phase 0 and Phase 4 rewritten with dependencies, the scenario 8 noise rule, scenarios 9 to 13, WKP-DEL-006 split from DEL-001, the worker-pool design and the ROADMAP block named, vocabulary (cell-stream worker, apply budget). Not approved | claude: revise |
| 4 | 2026-12-06 | Status APPROVED: the owner approved revision 3 unchanged; no content change | owner: approved |
| 5 | 2026-12-06 | Status ACTIVE: tracking issue #7789 and Phase 0 issue #7790 filed; no requirement changed | — |
| 6 | 2026-12-06 | Phase 0 findings folded in: WKP-PRIO-003's "Today" (the registry orders promotions, the pool is first in first out), row 5 (interior thread, streamed cells grow on the cell-stream worker); the design and census documents linked from Related and §11. No requirement changed | — |
| 7 | 2026-12-06 | Scenario 7 reworded: the build before the migration fails the A11 tolerance against its own reruns, so the scenario now asks for identical material dumps and no more failing tiles than those reruns. Phase 1 recorded: the "Today" claims it changed (row 7, WKP-POOL-001 to -003, WKP-RES-001 and -003, WKP-DEL-004, WKP-OBS-001, §7.1) and the Phase 2 issue #7794. No requirement changed. The owner's approval is of the scenario 7 rewording; the other edits are factual and unreviewed | owner: approved |
| 8 | 2026-12-06 | Phase 2 recorded (#7794): the "Today" claims it changed (rows 2 and 3, WKP-POOL-001 to -003, WKP-PRIO-003 and -004, WKP-RES-003, WKP-DEL-001, -002 and -004). No requirement changed | — |
| 9 | 2026-12-06 | Q6 refined by the owner: each model parse is the job kind and the cell request loop a coordinator thread the pool owns, because a job cannot wait for its own children. Phase 3 filed (#7795), #7794 closed | owner: approved |
| 10 | 2026-12-07 | Phase 3 recorded (#7795): the "Today" claims it changed (rows 1, 4, 5 and 6, WKP-POOL-001 to -004, WKP-PRIO-004, WKP-RES-001 and -003, WKP-DEL-001, -002 and -004, WKP-OBS-001). No requirement changed | — |
| 11 | 2026-12-07 | WKP-G-004 names two on-demand paths it excepts, as Phase 3 built them: a resolve that withdraws a queued prefetch read, and a lookup that builds an unstarted CDB index. Both did that work on the calling thread before the migration | owner: approved |
| 12 | 2026-12-07 | Phase 4 filed (#7796), #7795 closed. No requirement changed | — |
| 13 | 2026-12-07 | Phase 4 recorded (#7796): the "Today" claims it changed (WKP-RES-005, WKP-OBS-003). No requirement changed | — |
| 14 | 2026-12-07 | Status SHIPPED: every phase exit met, the §8 figures published in ROADMAP, #7796 closed. Acceptance re-run on `f039367f9`: scenarios 1 to 6 and 9 to 13 pass. Scenario 8 passes against the `85dfbb11b` build on the still pose (+17.8 ms) and the exterior stream (+26.7 ms), allowance +54.3 ms. Scenario 7: the material dumps are identical; the capture does not match that build as it stands, because `87cd4ce46` (#7767, not pool work) changed the ray shaders afterwards and lights one porch wall differently. Against that build with those shaders the capture has 2 and 2 tiles outside tolerance, and the build's own reruns 3 and 2. No requirement changed | — |
