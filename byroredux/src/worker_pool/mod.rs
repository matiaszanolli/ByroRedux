//! The engine's worker pool (PRD `worker-pool`, design `docs/engine/worker-pool.md`).
//!
//! One scheduler over `std::thread` workers: three classes (Visible, Streaming, Background), a
//! reserved worker for Visible, a cap per kind and per class and a byte budget per class. Rayon's
//! global pool stays the scheduler's (WKP-POOL-004): the workers here are their own threads.
//!
//! A job is a `Send + 'static` closure with its input moved in, so it cannot borrow the world
//! (WKP-DEL-006). Its result reaches the owner one of two ways:
//!
//! * [`PoolHandle::submit`]: the result is parked until [`PoolHandle::apply`] runs on the thread that
//!   owns the target state.
//! * [`PoolHandle::spawn`]: the job delivers it itself, into a channel or a cache with its own lock
//!   that the owner reads, and the job leaves the pool when it ends.
//!
//! A thread that has to wait for jobs is not a worker: it is a coordinator
//! ([`PoolHandle::spawn_coordinator`]) or the owning thread.

mod report;
pub(crate) mod settings;
#[cfg(test)]
mod tests;

use byroredux_core::ecs::{Resource, World};
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::ops::Deref;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// The closed set of classes (PRD §3). The discriminant is the queue index and the scan order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Class {
    /// On screen now: the frame shows the wrong thing until it lands.
    Visible = 0,
    /// Soon: something that will be on screen shortly.
    Streaming = 1,
    /// Whenever there is room.
    Background = 2,
}

impl Class {
    pub(crate) const ALL: [Class; 3] = [Class::Visible, Class::Streaming, Class::Background];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Class::Visible => "visible",
            Class::Streaming => "streaming",
            Class::Background => "background",
        }
    }
}

/// A job kind, declared once (WKP-POOL-003). A job of a kind the pool was not built with is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KindSpec {
    pub(crate) name: &'static str,
    /// The class a job of this kind starts at (WKP-PRIO-001).
    pub(crate) class: Class,
    /// The most jobs of this kind running at once (WKP-RES-002).
    pub(crate) cap: usize,
    /// The most finished jobs of this kind [`PoolHandle::apply`] hands over per call (WKP-DEL-002).
    pub(crate) apply_budget: usize,
}

/// The kind of the legacy specular-mask derivation (PRD §3 row 7).
pub(crate) const LEGACY_MASK: &str = "legacy_mask";

/// The kind of a texture promotion's archive read (PRD §3 row 2).
pub(crate) const TEXTURE_READ: &str = "texture_read";

/// The kind of a terrain layer's height-map generation (PRD §3 row 3).
pub(crate) const TERRAIN_HEIGHT: &str = "terrain_height";

/// The kind of one model's extract and parse for a streamed cell (PRD §3 row 1).
pub(crate) const NIF_PARSE: &str = "nif_parse";

/// The kind of a texture read ahead of the resolve that wants it (PRD §3 row 4).
pub(crate) const TEXTURE_PREFETCH: &str = "texture_prefetch";

/// The kind of growing one cell's `.spt` variants (PRD §3 rows 5 and 5b).
pub(crate) const TREE_GROWTH: &str = "tree_growth";

/// The kind of building one Starfield material database's index (PRD §3 row 6).
pub(crate) const CDB_INDEX: &str = "cdb_index";

/// The kind of one archetype idle clip's archive reads and decodes (Memory Residency PRD, MRS-ANM-002).
pub(crate) const ARCHETYPE_IDLE: &str = "archetype_idle";

/// Every kind the engine's pool is built with. A migration phase adds its rows here.
pub(crate) const KINDS: &[KindSpec] = &[KindSpec {
    name: LEGACY_MASK,
    class: Class::Visible,
    // The thread count the service has today: the migration changes ordering and reporting, not
    // concurrency (design §3).
    cap: 2,
    // No cap on a frame's applies: that is today's behaviour.
    apply_budget: usize::MAX,
}, KindSpec {
    name: TEXTURE_READ,
    // Raised to Visible once the frame draws the texture (`TextureStreamer::raise_drawn`).
    class: Class::Streaming,
    cap: 2,
    // The streamer never has more than `MAX_READS_IN_FLIGHT` reads out, which is the bound.
    apply_budget: usize::MAX,
}, KindSpec {
    name: TERRAIN_HEIGHT,
    class: Class::Streaming,
    cap: 2,
    apply_budget: usize::MAX,
}, KindSpec {
    name: NIF_PARSE,
    class: Class::Streaming,
    // The class cap bounds it: every worker that takes Streaming work.
    cap: usize::MAX,
    apply_budget: usize::MAX,
}, KindSpec {
    name: TEXTURE_PREFETCH,
    class: Class::Background,
    cap: usize::MAX,
    apply_budget: usize::MAX,
}, KindSpec {
    name: TREE_GROWTH,
    // An interior load raises its job to Visible: the load is waiting for it.
    class: Class::Streaming,
    // One interior load and the coordinator's current cell.
    cap: 2,
    apply_budget: usize::MAX,
}, KindSpec {
    name: CDB_INDEX,
    class: Class::Background,
    // Each build holds the inflated database and the index it is building.
    cap: 1,
    apply_budget: usize::MAX,
}, KindSpec {
    name: ARCHETYPE_IDLE,
    // An actor stands in its rest pose until the clip lands: soon, not now.
    class: Class::Streaming,
    // The builds share one cache of graphs and rigs behind a lock, so they run one at a time.
    cap: 1,
    apply_budget: usize::MAX,
}];

/// The frame loop's one call a frame: the "threads busy" sample (PRD §8).
pub(crate) fn sample_frame(world: &World) {
    if let Some(pool) = world.try_resource::<WorkerPool>() {
        pool.sample_busy();
    }
}

/// Jobs of any kind not yet applied: what a gate that captures an image waits on, so the image does
/// not depend on how fast a worker ran (WKP-DEL-003). Zero with no pool.
pub(crate) fn pending_jobs(world: &World) -> usize {
    world.try_resource::<WorkerPool>().map_or(0, |pool| pool.pending_any())
}

/// The rule behind the worker count (WKP-POOL-002), reported verbatim by `workers.status`.
pub(crate) const WORKER_RULE: &str = "half the available parallelism, at least one";

/// The workers a machine of `parallelism` hardware threads gets (Q5).
pub(crate) fn worker_count(parallelism: usize) -> usize {
    (parallelism / 2).max(1)
}

/// [`worker_count`] for this machine.
pub(crate) fn half_parallelism() -> usize {
    worker_count(std::thread::available_parallelism().map_or(4, |n| n.get()))
}

/// Class concurrency caps and byte budgets at the engine's default (design §3). [`settings`] lets
/// each be changed (WKP-RES-005).
fn engine_class_caps(workers: usize) -> [usize; 3] {
    [workers, workers, (workers / 2).max(1)]
}

/// Host bytes a class's running jobs may hold. They sit under the per-game RSS budgets of
/// [Memory Residency](../../../docs/prd/memory-residency.md) (design §11); one job larger than its
/// class's budget still runs, alone.
const ENGINE_CLASS_BUDGETS: [u64; 3] = [256 << 20, 512 << 20, 256 << 20];

/// By default a job waiting longer than this logs once per kind (WKP-OBS-003).
const DEFAULT_WAIT_WARN: Duration = Duration::from_secs(1);

/// Waits and runs kept per kind and class for their p50 (design §9).
const SAMPLE_RING: usize = 256;

/// What the pool is built from. The engine's is [`PoolConfig::engine`]; a test builds its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PoolConfig {
    pub(crate) workers: usize,
    pub(crate) class_caps: [usize; 3],
    pub(crate) class_budgets: [u64; 3],
    /// The first job of a kind to wait longer than this is logged (WKP-OBS-003).
    pub(crate) wait_warn: Duration,
    pub(crate) kinds: Vec<KindSpec>,
}

impl PoolConfig {
    pub(crate) fn engine() -> Self {
        let workers = half_parallelism();
        Self {
            workers,
            class_caps: engine_class_caps(workers),
            class_budgets: ENGINE_CLASS_BUDGETS,
            wait_warn: DEFAULT_WAIT_WARN,
            kinds: KINDS.to_vec(),
        }
    }
}

/// Why a submit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubmitError {
    /// The kind is not one the pool was built with (WKP-POOL-003).
    UndeclaredKind(String),
    /// The pool is being dropped; the job's closure is dropped unrun.
    ShutDown,
}

/// The handle of a submitted job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct JobId(u64);

/// What a running job sees: whether it has been cancelled and may stop early (design §5).
#[allow(dead_code)] // no kind's job is long enough to stop early; the pool's tests cover it
pub(crate) struct JobCtx {
    cancelled: Arc<AtomicBool>,
}

#[allow(dead_code)] // see the struct
impl JobCtx {
    pub(crate) fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// How a job is submitted: its footprint, an optional key that coalesces duplicates, and an optional
/// check that its result is still wanted when it arrives.
pub(crate) struct JobSpec {
    footprint: u64,
    key: Option<String>,
    wanted: Option<Box<dyn Fn() -> bool + Send>>,
}

impl JobSpec {
    /// A job that holds `footprint` bytes while it runs (WKP-RES-003).
    pub(crate) fn new(footprint: u64) -> Self {
        Self { footprint, key: None, wanted: None }
    }

    /// Coalesce with a job of the same kind and key that has not been applied yet: the submit
    /// returns that job instead of queueing a second (design §5).
    pub(crate) fn keyed(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Asked on the owning thread when the result arrives; `false` drops it unapplied (WKP-DEL-005).
    #[allow(dead_code)] // no applied kind needs it yet; the pool's tests cover it
    pub(crate) fn wanted(mut self, wanted: impl Fn() -> bool + Send + 'static) -> Self {
        self.wanted = Some(Box::new(wanted));
        self
    }
}

/// How a job ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome<R> {
    Done(R),
    /// The job panicked. The worker took its next job (WKP-DEL-004).
    Failed,
}

/// One finished job, as [`PoolHandle::apply`] hands it over.
#[derive(Debug)]
pub(crate) struct Finished<R> {
    pub(crate) id: JobId,
    pub(crate) key: Option<String>,
    pub(crate) outcome: Outcome<R>,
}

type Work = Box<dyn FnOnce(&JobCtx) -> Box<dyn Any + Send> + Send>;

struct Queued {
    id: u64,
    kind: usize,
    footprint: u64,
    submitted: Instant,
    cancelled: Arc<AtomicBool>,
    work: Work,
}

/// A result parked for its apply site.
struct Parked {
    id: u64,
    result: Option<Box<dyn Any + Send>>,
    wanted: Option<Box<dyn Fn() -> bool + Send>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Queued,
    Running,
    Parked,
}

/// Everything the pool knows about a job until its result is applied, dropped or cancelled.
struct Rec {
    kind: usize,
    class: Class,
    phase: Phase,
    key: Option<String>,
    cancelled: Arc<AtomicBool>,
    wanted: Option<Box<dyn Fn() -> bool + Send>>,
    /// Submitted with [`PoolHandle::spawn`]: it delivers its own result and is never parked.
    detached: bool,
}

/// The counters kept once per kind and once per class (WKP-OBS-001). [`State::tally`] feeds both.
#[derive(Default)]
struct Stats {
    submitted: u64,
    finished: u64,
    failed: u64,
    cancelled: u64,
    dropped: u64,
    applied: u64,
    wait_max: Duration,
    run_max: Duration,
    waits: VecDeque<Duration>,
    runs: VecDeque<Duration>,
}

impl Stats {
    fn record_wait(&mut self, wait: Duration) {
        self.wait_max = self.wait_max.max(wait);
        sample(&mut self.waits, wait);
    }

    fn record_run(&mut self, ran: Duration) {
        self.run_max = self.run_max.max(ran);
        sample(&mut self.runs, ran);
    }
}

fn sample(ring: &mut VecDeque<Duration>, value: Duration) {
    if ring.len() == SAMPLE_RING {
        ring.pop_front();
    }
    ring.push_back(value);
}

/// "Threads busy" (PRD §8): each class's running jobs, counted once per frame.
#[derive(Debug, Default, Clone, Copy)]
struct Busy {
    frames: u64,
    sum: [u64; 3],
    max: [usize; 3],
}

struct KindState {
    spec: KindSpec,
    running: usize,
    /// Jobs not yet applied, dropped or cancelled, in any phase: what a capture gate waits on.
    pending: usize,
    parked: VecDeque<Parked>,
    started: Vec<(u64, Instant)>,
    held: u64,
    held_max: u64,
    /// The one long-wait warning has been logged (WKP-OBS-003).
    warned: bool,
    stats: Stats,
}

struct State {
    next_id: u64,
    queues: [VecDeque<Queued>; 3],
    running: [usize; 3],
    held: [u64; 3],
    held_max: [u64; 3],
    class_stats: [Stats; 3],
    busy: Busy,
    kinds: Vec<KindState>,
    jobs: HashMap<u64, Rec>,
    keys: HashMap<(usize, String), u64>,
    /// The names of the coordinator threads now running.
    coordinators: Vec<&'static str>,
    shutdown: bool,
}

struct Shared {
    cfg: PoolConfig,
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic in a job is caught before it reaches here; a poisoned lock is still consistent.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The side of the pool that gives it work and reads it. A thread that does not own the world (a
/// coordinator) holds a clone.
#[derive(Clone)]
pub(crate) struct PoolHandle {
    shared: Arc<Shared>,
}

/// The worker pool: an ECS resource, never saved (WKP-POOL-005). It owns the worker threads and
/// dereferences to the [`PoolHandle`] everything else goes through.
pub(crate) struct WorkerPool {
    handle: PoolHandle,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Deref for WorkerPool {
    type Target = PoolHandle;

    fn deref(&self) -> &PoolHandle {
        &self.handle
    }
}

/// The engine's own pool, for the one submit site with no world in reach (the material provider's
/// component-database prefetch, whose caches are process-wide too). Set once, at boot.
static ENGINE_POOL: OnceLock<PoolHandle> = OnceLock::new();

/// Remember `world`'s pool as the engine's.
pub(crate) fn register_engine_pool(world: &World) {
    if let Some(pool) = world.try_resource::<WorkerPool>() {
        let _ = ENGINE_POOL.set(pool.handle.clone());
    }
}

/// The engine's pool; `None` in a test or tool that booted no engine.
pub(crate) fn engine_pool() -> Option<&'static PoolHandle> {
    ENGINE_POOL.get()
}

impl Resource for WorkerPool {}

impl Default for WorkerPool {
    fn default() -> Self {
        Self::new(PoolConfig::engine())
    }
}

impl WorkerPool {
    pub(crate) fn new(cfg: PoolConfig) -> Self {
        let workers = cfg.workers.max(1);
        let kinds = cfg
            .kinds
            .iter()
            .map(|spec| KindState {
                spec: *spec,
                running: 0,
                pending: 0,
                parked: VecDeque::new(),
                started: Vec::new(),
                held: 0,
                held_max: 0,
                warned: false,
                stats: Stats::default(),
            })
            .collect();
        let state = State {
            next_id: 0,
            queues: Default::default(),
            running: [0; 3],
            held: [0; 3],
            held_max: [0; 3],
            class_stats: Default::default(),
            busy: Busy::default(),
            kinds,
            jobs: HashMap::new(),
            keys: HashMap::new(),
            coordinators: Vec::new(),
            shutdown: false,
        };
        let shared = Arc::new(Shared { cfg: PoolConfig { workers, ..cfg }, state: Mutex::new(state), wake: Condvar::new() });
        let threads = (0..workers)
            .map(|index| {
                let shared = Arc::clone(&shared);
                std::thread::Builder::new()
                    .name(format!("byro-worker-{index}"))
                    .spawn(move || worker_loop(&shared, index))
                    .expect("worker pool thread")
            })
            .collect();
        Self { handle: PoolHandle { shared }, threads }
    }
}

impl PoolHandle {
    /// The worker count (WKP-POOL-002).
    pub(crate) fn workers(&self) -> usize {
        self.shared.cfg.workers
    }

    /// What this pool was built from.
    pub(crate) fn config(&self) -> &PoolConfig {
        &self.shared.cfg
    }

    /// Count this frame's running jobs per class. The frame loop calls it once.
    pub(crate) fn sample_busy(&self) {
        let mut st = self.shared.lock();
        let running = st.running;
        let busy = &mut st.busy;
        busy.frames += 1;
        for (class, &count) in running.iter().enumerate() {
            busy.sum[class] += count as u64;
            busy.max[class] = busy.max[class].max(count);
        }
    }

    /// Queue `work` as a job of `kind`, which runs on a worker and whose result an
    /// [`apply`](Self::apply) hands over. A keyed submit that finds its key held returns that job.
    pub(crate) fn submit<R, F>(&self, kind: &str, spec: JobSpec, work: F) -> Result<JobId, SubmitError>
    where
        R: Send + 'static,
        F: FnOnce(&JobCtx) -> R + Send + 'static,
    {
        self.enqueue(kind, spec, false, Box::new(move |ctx| Box::new(work(ctx))))
    }

    /// Queue a job that delivers its own result: into a channel its waiter reads, or a cache with its
    /// own lock. No apply site; it leaves the pool when it ends. A job dropped unrun (cancelled, or
    /// the pool shut down) drops its closure, so a channel in it disconnects.
    pub(crate) fn spawn(
        &self,
        kind: &str,
        spec: JobSpec,
        work: impl FnOnce(&JobCtx) + Send + 'static,
    ) -> Result<JobId, SubmitError> {
        let work: Work = Box::new(move |ctx| {
            work(ctx);
            Box::new(())
        });
        self.enqueue(kind, spec, true, work)
    }

    /// Start a thread the pool owns beside its workers: it takes requests, submits jobs and waits
    /// for them, which a worker must not do (design §8). It is reported, not counted among the
    /// workers, and the caller joins it.
    pub(crate) fn spawn_coordinator(
        &self,
        name: &'static str,
        run: impl FnOnce(PoolHandle) + Send + 'static,
    ) -> std::io::Result<std::thread::JoinHandle<()>> {
        let pool = self.clone();
        self.shared.lock().coordinators.push(name);
        let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
            let _listed = Listed(pool.clone(), name);
            run(pool);
        });
        if spawned.is_err() {
            self.unlist(name);
        }
        spawned
    }

    fn unlist(&self, name: &str) {
        let mut st = self.shared.lock();
        if let Some(at) = st.coordinators.iter().position(|n| *n == name) {
            st.coordinators.remove(at);
        }
    }

    fn enqueue(&self, kind: &str, spec: JobSpec, detached: bool, work: Work) -> Result<JobId, SubmitError> {
        let mut st = self.shared.lock();
        if st.shutdown {
            return Err(SubmitError::ShutDown);
        }
        let Some(kind_index) = st.kinds.iter().position(|k| k.spec.name == kind) else {
            return Err(SubmitError::UndeclaredKind(kind.to_owned()));
        };
        if let Some(key) = &spec.key
            && let Some(&held) = st.keys.get(&(kind_index, key.clone()))
        {
            return Ok(JobId(held));
        }
        let id = st.next_id;
        st.next_id += 1;
        let class = st.kinds[kind_index].spec.class;
        let cancelled = Arc::new(AtomicBool::new(false));
        if let Some(key) = &spec.key {
            st.keys.insert((kind_index, key.clone()), id);
        }
        st.jobs.insert(
            id,
            Rec {
                kind: kind_index,
                class,
                phase: Phase::Queued,
                key: spec.key,
                cancelled: Arc::clone(&cancelled),
                wanted: spec.wanted,
                detached,
            },
        );
        st.kinds[kind_index].pending += 1;
        st.tally(kind_index, class, |s| s.submitted += 1);
        st.queues[class as usize].push_back(Queued {
            id,
            kind: kind_index,
            footprint: spec.footprint,
            submitted: Instant::now(),
            cancelled,
            work,
        });
        drop(st);
        self.shared.wake.notify_all();
        Ok(JobId(id))
    }

    /// Whether a job of `kind` under `key` has been submitted and not yet applied, dropped or cancelled.
    pub(crate) fn holds(&self, kind: &str, key: &str) -> bool {
        let st = self.shared.lock();
        st.kinds
            .iter()
            .position(|k| k.spec.name == kind)
            .is_some_and(|index| st.keys.contains_key(&(index, key.to_owned())))
    }

    /// Jobs of `kind` not yet applied, dropped or cancelled. A gate that needs a settled state
    /// waits for zero (WKP-DEL-003).
    #[cfg_attr(not(test), allow(dead_code))] // WKP-DEL-003's per-kind question; the gates wait for every kind
    pub(crate) fn pending(&self, kind: &str) -> usize {
        self.shared.lock().kinds.iter().find(|k| k.spec.name == kind).map_or(0, |k| k.pending)
    }

    /// Jobs of every kind not yet applied, dropped or cancelled.
    pub(crate) fn pending_any(&self) -> usize {
        self.shared.lock().kinds.iter().map(|k| k.pending).sum()
    }

    /// Raise a job that has not started to `class`. A lower class is refused, and a job that has
    /// started cannot move (WKP-PRIO-003). It keeps its age within the new class.
    pub(crate) fn promote(&self, id: JobId, class: Class) -> bool {
        let mut st = self.shared.lock();
        let Some(rec) = st.jobs.get(&id.0) else { return false };
        if rec.phase != Phase::Queued || class >= rec.class {
            return false;
        }
        let from = rec.class as usize;
        let Some(pos) = st.queues[from].iter().position(|q| q.id == id.0) else { return false };
        let job = st.queues[from].remove(pos).expect("position just found");
        let to = &mut st.queues[class as usize];
        let at = to.iter().position(|q| q.id > job.id).unwrap_or(to.len());
        to.insert(at, job);
        st.jobs.get_mut(&id.0).expect("rec exists").class = class;
        drop(st);
        self.shared.wake.notify_all();
        true
    }

    /// Cancel a job (WKP-PRIO-004). One that has not started never runs; a running one has its
    /// [`JobCtx::cancelled`] set and its result is dropped; a parked one is removed unapplied.
    /// `false` when the job is unknown or already applied.
    #[allow(dead_code)] // no kind withdraws a job yet; the pool's tests cover it
    pub(crate) fn cancel(&self, id: JobId) -> bool {
        let mut st = self.shared.lock();
        let Some(rec) = st.jobs.get(&id.0) else { return false };
        match rec.phase {
            Phase::Running => {
                rec.cancelled.store(true, Ordering::Relaxed);
                true
            }
            Phase::Queued => {
                let class = rec.class as usize;
                st.queues[class].retain(|q| q.id != id.0);
                st.forget(id.0, Forget::Cancelled);
                true
            }
            Phase::Parked => {
                let kind = rec.kind;
                st.kinds[kind].parked.retain(|p| p.id != id.0);
                st.forget(id.0, Forget::Cancelled);
                true
            }
        }
    }

    /// Hand the owning thread up to the kind's apply budget of finished jobs, oldest first. A job
    /// whose [`JobSpec::wanted`] now says no is dropped without calling `apply`. Returns how many
    /// were applied. Runs `apply` on the calling thread with no pool lock held (WKP-DEL-001).
    pub(crate) fn apply<R: Send + 'static>(&self, kind: &str, mut apply: impl FnMut(Finished<R>)) -> usize {
        let budget = {
            let st = self.shared.lock();
            let Some(k) = st.kinds.iter().find(|k| k.spec.name == kind) else { return 0 };
            k.spec.apply_budget
        };
        let mut applied = 0;
        while applied < budget {
            let Some((id, key, outcome, wanted)) = self.take_parked::<R>(kind) else { break };
            if wanted.is_some_and(|wanted| !wanted()) {
                self.shared.lock().forget(id, Forget::Dropped);
                continue;
            }
            // Released before the call, so the apply site may submit the same key again.
            self.shared.lock().forget(id, Forget::Applied);
            apply(Finished { id: JobId(id), key, outcome });
            applied += 1;
        }
        applied
    }

    fn take_parked<R: Send + 'static>(&self, kind: &str) -> Option<ParkedTake<R>> {
        let mut st = self.shared.lock();
        let index = st.kinds.iter().position(|k| k.spec.name == kind)?;
        let parked = st.kinds[index].parked.pop_front()?;
        let (key, class) = st.jobs.get(&parked.id).map(|r| (r.key.clone(), r.class))?;
        let outcome = match parked.result.map(|r| r.downcast::<R>()) {
            Some(Ok(value)) => Outcome::Done(*value),
            Some(Err(_)) => {
                log::error!(target: "engine::workers", "a `{kind}` result was not the type its apply site asked for");
                st.tally(index, class, |s| s.failed += 1);
                Outcome::Failed
            }
            None => Outcome::Failed,
        };
        let wanted = parked.wanted;
        Some((parked.id, key, outcome, wanted))
    }
}

type ParkedTake<R> = (u64, Option<String>, Outcome<R>, Option<Box<dyn Fn() -> bool + Send>>);

/// Takes a coordinator off the list when its thread ends, by return or by panic.
struct Listed(PoolHandle, &'static str);

impl Drop for Listed {
    fn drop(&mut self) {
        self.0.unlist(self.1);
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        // Queued jobs will never run. Drop their closures (outside the lock), so a coordinator
        // waiting on a channel one of them holds wakes instead of waiting for ever.
        let unrun: Vec<Queued> = {
            let mut st = self.shared.lock();
            st.shutdown = true;
            let unrun: Vec<Queued> = st.queues.iter_mut().flat_map(std::mem::take).collect();
            for job in &unrun {
                st.forget(job.id, Forget::Cancelled);
            }
            unrun
        };
        drop(unrun);
        self.shared.wake.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// How a job leaves the table.
#[derive(Clone, Copy)]
enum Forget {
    Applied,
    Dropped,
    Cancelled,
    /// A [`PoolHandle::spawn`] job that ran: `finished` or `failed` already counts it.
    Delivered,
}

impl State {
    /// Count one event against the job's kind and the class it is in.
    fn tally(&mut self, kind: usize, class: Class, mut count: impl FnMut(&mut Stats)) {
        count(&mut self.kinds[kind].stats);
        count(&mut self.class_stats[class as usize]);
    }

    /// Remove a job's record, release its key and count how it ended.
    fn forget(&mut self, id: u64, how: Forget) {
        let Some(rec) = self.jobs.remove(&id) else { return };
        if let Some(key) = rec.key {
            self.keys.remove(&(rec.kind, key));
        }
        let kind = &mut self.kinds[rec.kind];
        kind.pending = kind.pending.saturating_sub(1);
        self.tally(rec.kind, rec.class, |s| match how {
            Forget::Applied => s.applied += 1,
            Forget::Dropped => s.dropped += 1,
            Forget::Cancelled => s.cancelled += 1,
            Forget::Delivered => {}
        });
    }

    /// The first queued job `worker` may start now: the highest class that has one passing the kind
    /// cap, the class cap and the class byte budget (design §3). `reserved` workers take Visible only.
    fn pick(&mut self, cfg: &PoolConfig, reserved: bool) -> Option<Queued> {
        for class in Class::ALL {
            let c = class as usize;
            if reserved && class != Class::Visible {
                break;
            }
            if self.running[c] >= cfg.class_caps[c] {
                continue;
            }
            let at = self.queues[c].iter().position(|q| {
                self.kinds[q.kind].running < self.kinds[q.kind].spec.cap
                    && (self.held[c] == 0 || self.held[c].saturating_add(q.footprint) <= cfg.class_budgets[c])
            });
            if let Some(at) = at {
                return self.queues[c].remove(at);
            }
        }
        None
    }
}

fn worker_loop(shared: &Shared, index: usize) {
    // With two or more workers, worker 0 only takes Visible jobs, so a Visible job never waits for
    // every worker to finish a lower-class one (WKP-RES-001). One worker has no reserve.
    let reserved = index == 0 && shared.cfg.workers >= 2;
    loop {
        let (job, class, spec_name) = {
            let mut st = shared.lock();
            loop {
                if st.shutdown {
                    return;
                }
                if let Some(job) = st.pick(&shared.cfg, reserved) {
                    let class = st.jobs.get(&job.id).map_or(Class::Background, |r| r.class);
                    let c = class as usize;
                    st.running[c] += 1;
                    st.held[c] += job.footprint;
                    st.held_max[c] = st.held_max[c].max(st.held[c]);
                    let wait = job.submitted.elapsed();
                    st.tally(job.kind, class, |s| s.record_wait(wait));
                    let kind = &mut st.kinds[job.kind];
                    kind.running += 1;
                    kind.held += job.footprint;
                    kind.held_max = kind.held_max.max(kind.held);
                    kind.started.push((job.id, Instant::now()));
                    let name = kind.spec.name;
                    let bound = shared.cfg.wait_warn;
                    if wait > bound && !kind.warned {
                        kind.warned = true;
                        log::warn!(target: "engine::workers", "first `{name}` job to wait over {bound:?}: {wait:?}");
                    }
                    if let Some(rec) = st.jobs.get_mut(&job.id) {
                        rec.phase = Phase::Running;
                    }
                    break (job, class, name);
                }
                st = shared.wake.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let ctx = JobCtx { cancelled: Arc::clone(&job.cancelled) };
        let began = Instant::now();
        let work = job.work;
        let result = catch_unwind(AssertUnwindSafe(|| work(&ctx)));
        let ran = began.elapsed();
        let mut st = shared.lock();
        let c = class as usize;
        st.running[c] -= 1;
        st.held[c] = st.held[c].saturating_sub(job.footprint);
        {
            let kind = &mut st.kinds[job.kind];
            kind.running -= 1;
            kind.held = kind.held.saturating_sub(job.footprint);
            kind.started.retain(|(id, _)| *id != job.id);
        }
        st.tally(job.kind, class, |s| s.record_run(ran));
        if job.cancelled.load(Ordering::Relaxed) {
            st.forget(job.id, Forget::Cancelled);
        } else {
            let result = match result {
                Ok(value) => {
                    st.tally(job.kind, class, |s| s.finished += 1);
                    Some(value)
                }
                Err(_) => {
                    st.tally(job.kind, class, |s| s.failed += 1);
                    log::warn!(target: "engine::workers", "a `{spec_name}` job panicked; its worker took the next job");
                    None
                }
            };
            if st.jobs.get(&job.id).is_some_and(|rec| rec.detached) {
                st.forget(job.id, Forget::Delivered);
            } else {
                let wanted = st.jobs.get_mut(&job.id).and_then(|rec| {
                    rec.phase = Phase::Parked;
                    rec.wanted.take()
                });
                st.kinds[job.kind].parked.push_back(Parked { id: job.id, result, wanted });
            }
        }
        drop(st);
        // A freed worker, kind slot and byte budget can let a held-back job start.
        shared.wake.notify_all();
    }
}
