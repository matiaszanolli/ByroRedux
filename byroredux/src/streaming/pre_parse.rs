//! #5092 — the streaming pre-parse pipeline: the bounded join, the
//! cell-stream coordinator and the per-cell pre-parser, split out of the
//! streaming driver. Bootstrap uses the same request and payload path instead
//! of maintaining a second synchronous loader.

use crate::cell_loader::{canonical_model_path_key, ExteriorWorldContext};
use super::telemetry::StreamingWorkerTimings;
use super::{LoadCellPayload, LoadCellRequest, PartialNifImport};
use byroredux_core::string::StringPool;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::asset_provider::TextureProvider;
use crate::worker_pool::{JobSpec, PoolHandle, NIF_PARSE};

/// Sentinel returned by [`join_with_timeout`] when the joined thread
/// outlives the timeout. Body is unit since the caller doesn't need
/// to recover any state from the thread — its purpose is to signal
/// "detach, log, move on."
#[derive(Debug, PartialEq, Eq)]
pub struct JoinTimeout;

/// `JoinHandle::join` with a wall-clock timeout. Poll-based on
/// [`std::thread::JoinHandle::is_finished`] (stabilised in Rust
/// 1.61) — no auxiliary watcher thread, no `Arc`-held-resource leak
/// on the timeout path. The previous `mpsc::channel` + watcher-
/// thread pattern (#1169) leaked one watcher thread per timeout,
/// each holding the joined `JoinHandle` indefinitely; reaped by the
/// OS at process exit but a real leak on any future non-terminal
/// caller.
///
/// On `Ok(())`, the joined thread has terminated and `join()` has
/// been called (consumes the handle). On `Err(JoinTimeout)`, the
/// handle has been dropped — equivalent to detaching the thread,
/// matching the contract of the old API.
///
/// Poll cadence: 10 ms. With a 1 s timeout (the production caller)
/// that's ≤100 wakeups during shutdown — negligible CPU, and the
/// fast path (worker exits within the first poll) is one extra
/// `is_finished` check vs. an unconditional join.
///
/// Unit-testable without a full streaming setup — see the
/// `join_with_timeout_*` tests below.
pub fn join_with_timeout(
    handle: JoinHandle<()>,
    timeout: std::time::Duration,
) -> Result<(), JoinTimeout> {
    const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(10);
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if handle.is_finished() {
            // Swallow a panic in the joined thread — the caller's
            // contract is "thread is done," not "thread succeeded."
            // Panics in worker threads are already surfaced by the
            // worker itself (see `pre_parse_cell_panic_safe`).
            let _ = handle.join();
            return Ok(());
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            // Drop the handle here — detaches the thread, which will
            // exit naturally once its current unit completes. Matches
            // the prior contract: caller can move on.
            drop(handle);
            return Err(JoinTimeout);
        }
        // Sleep up to POLL_INTERVAL but never past the deadline so a
        // short remaining window doesn't overshoot.
        let remaining = deadline.saturating_duration_since(now);
        std::thread::sleep(POLL_INTERVAL.min(remaining));
    }
}

/// The cell-stream coordinator (PRD worker-pool Q6): pulls requests off the
/// channel, submits a `nif_parse` job per NIF the cell references, waits for
/// them, and emits a single `LoadCellPayload` per request. It is a thread the
/// pool owns and not a worker, so waiting for its jobs cannot starve them.
///
/// Exits when `request_rx` returns `Err` (sender dropped on
/// `WorldStreamingState` shutdown). Panics inside `pre_parse_cell`
/// are caught and converted into an empty payload — without this
/// guard a single parser-level panic would tear down the worker
/// thread, drop `request_rx`, and silently disable exterior streaming
/// for the rest of the session (#854).
pub(super) fn cell_pre_parse_worker(
    request_rx: mpsc::Receiver<LoadCellRequest>,
    payload_tx: mpsc::Sender<LoadCellPayload>,
    pool: PoolHandle,
    cancel: Arc<AtomicBool>,
) {
    log::info!("cell-stream worker thread started");
    // A dispatch queues several cells synchronously, so the receiver's
    // backlog is the natural batch boundary. Keep the memo only while that
    // backlog remains non-empty; once recv_next_batch_request observes an
    // empty queue it clears the keys before blocking for the next dispatch.
    // This bounds the set by one dispatch and prevents a later, independent
    // crossing from losing a needed payload to an old memo entry. The
    // premise — a memoed key is resident when a later apply needs it —
    // holds because the main thread salvages a stale payload's imports
    // into the registry instead of dropping them (#5512); before that,
    // a key emitted only in a dropped payload never landed and the later
    // apply fell back to a main-thread parse inside the frame budget.
    let mut batch_keys = HashSet::new();
    // `Geometry.csg` handles for precombine decode, opened once per plugin
    // for the thread's life (M49).
    let mut csg_handles = crate::cell_loader::precombined::CsgHandleCache::default();
    while let Some(req) = recv_next_live_request(&request_rx, &mut batch_keys, &cancel) {
        let LoadCellRequest {
            gx,
            gy,
            generation,
            queued_at,
            wctx,
            tex_provider,
            cached_keys,
            tree_preview,
        } = req;
        let worker_started = Instant::now();
        let mut payload = pre_parse_cell_panic_safe(gx, gy, generation, || {
            pre_parse_cell(
                gx,
                gy,
                generation,
                &wctx,
                &tex_provider,
                &cached_keys,
                &mut batch_keys,
                &pool,
                &mut csg_handles,
                tree_preview.as_deref(),
            )
        });
        payload.timings.queue_wait = worker_started.saturating_duration_since(queued_at);
        payload.timings.worker = worker_started.elapsed();
        if payload_tx.send(payload).is_err() {
            // Receiver dropped — main thread is shutting down; exit cleanly.
            break;
        }
    }
    log::info!("cell-stream worker thread exiting");
}

/// [`recv_next_batch_request`], honouring the shutdown cancel flag (#5491).
///
/// Dropping the request sender does NOT stop a worker with a backlog:
/// `mpsc::Receiver::recv` keeps returning every message sent before the
/// disconnect and reports `Disconnected` only once the queue is empty, and
/// the payload receiver lives on the state being shut down, so the worker's
/// `send` keeps succeeding through the whole join timeout. `shutdown` sets
/// `cancel` first; a request received after that is discarded unparsed and
/// the loop ends, bounding the join to the cell already in flight.
pub(crate) fn recv_next_live_request<T>(
    request_rx: &mpsc::Receiver<T>,
    batch_keys: &mut HashSet<String>,
    cancel: &AtomicBool,
) -> Option<T> {
    let req = recv_next_batch_request(request_rx, batch_keys)?;
    if cancel.load(Ordering::Acquire) {
        batch_keys.clear();
        return None;
    }
    Some(req)
}

/// Receive the next request while preserving a worker batch memo only across
/// an already-queued run of requests. The try_recv probe is important: a
/// plain blocking recv cannot tell whether the queue was empty between two
/// dispatches, so a memo would otherwise survive for the worker's whole life.
pub(crate) fn recv_next_batch_request<T>(
    request_rx: &mpsc::Receiver<T>,
    batch_keys: &mut HashSet<String>,
) -> Option<T> {
    if batch_keys.is_empty() {
        return request_rx.recv().ok();
    }

    match request_rx.try_recv() {
        Ok(req) => Some(req),
        Err(mpsc::TryRecvError::Disconnected) => {
            batch_keys.clear();
            None
        }
        Err(mpsc::TryRecvError::Empty) => {
            batch_keys.clear();
            request_rx.recv().ok()
        }
    }
}

/// Run `f` (the cell pre-parse) inside a panic guard. If `f` panics,
/// log and return an empty payload tagged with the request's
/// coordinates and generation. The drain step still observes the
/// (empty) payload, clears the pending entry, and the streaming loop
/// stays live for the next cell crossing — unlike the pre-#854
/// behaviour where the worker thread died and every subsequent send
/// failed.
pub(crate) fn pre_parse_cell_panic_safe<F>(gx: i32, gy: i32, generation: u64, f: F) -> LoadCellPayload
where
    F: FnOnce() -> LoadCellPayload,
{
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        log::error!(
            "[stream-worker] panic in pre_parse_cell({}, {}) gen={} — recovered with empty payload (#854)",
            gx,
            gy,
            generation
        );
        LoadCellPayload {
            gx,
            gy,
            generation,
            timings: StreamingWorkerTimings::default(),
            parsed: HashMap::new(),
            grown_trees: Vec::new(),
            cell_references: None,
        }
    })
}

/// Parse + import a single (path, Option<bytes>) pair. Shared between
/// the serial and parallel branches of `pre_parse_cell` so both paths
/// stay byte-identical — no logic drift between code paths.
///
/// Per-NIF panic guard — converts a parser-level panic into the same
/// `None` failure marker used by the regular `Err` path. Without this,
/// a panic would propagate through rayon's `collect()` and tear down
/// the worker thread (#854). Preserved verbatim across the #877
/// refactor; extracted in #1262 (NIF-D5-NEW-02) to avoid duplicating
/// the closure between the serial / parallel branches.
pub(crate) fn parse_one_nif(
    path: String,
    bytes: Option<Vec<u8>>,
    precombine: bool,
    ctx: &PreParseContext,
) -> ParsedNifResult {
    let mesh_resolver: &TextureProvider = &ctx.mesh_resolver;
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(bytes) = bytes else {
            log::debug!("[stream-worker] NIF not in BSA: '{}'", path);
            return None;
        };
        let mut scene = match byroredux_nif::parse_nif(&bytes) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("[stream-worker] NIF parse failed '{}': {}", path, e);
                return None;
            }
        };
        // #6115 — the sync REFR loader warned on a truncated scene; this worker,
        // which parses the exterior statics, cached it silently.
        crate::parsed_nif_cache::note_scene_health(&path, &scene);
        crate::cell_loader::references::prepare_placed_model_scene(
            &mut scene,
            ctx.replace_model_root,
            &path,
        );
        // M49 — a shared-variant precombine carries its geometry in the
        // companion `.csg`; the walk-based import below would produce zero
        // meshes for it. Same decision the main-thread `PrecombinedSpawnJob`
        // makes: CSG decode when it yields meshes, else the ordinary import.
        if precombine {
            let mut worker_pool = StringPool::new();
            if let Some((meshes, geometry_dedup)) =
                crate::cell_loader::precombined::decode_precombine_csg(
                    &scene,
                    &ctx.csg_blobs,
                    &mut worker_pool,
                )
            {
                return Some(PartialNifImport {
                    scene,
                    meshes,
                    collisions: Vec::new(),
                    worker_pool,
                    bsx: 0,
                    root_flags: 0,
                    lights: Vec::new(),
                    particle_emitters: Vec::new(),
                    embedded_clip: None,
                    precombine_geometry: Some(geometry_dedup),
                });
            }
        }
        let bsx = byroredux_nif::import::extract_bsx_flags(&scene);
        let root_flags = byroredux_nif::import::extract_root_flags(&scene);
        let lights = byroredux_nif::import::import_nif_lights(&scene);
        let particle_emitters = byroredux_nif::import::import_nif_particle_emitters(&scene);
        // Standalone controllers only; the sequences ride the scene
        // satellites the main thread extracts (see `references::import`,
        // #3602 / #6253).
        let embedded_clip = byroredux_nif::anim::import_embedded_animations(&scene);
        let mut worker_pool = StringPool::new();
        let (meshes, collisions) =
            byroredux_nif::import::import_nif_with_collision_and_resolver(
                &scene,
                &mut worker_pool,
                Some(mesh_resolver),
            );
        Some(PartialNifImport {
            scene,
            meshes,
            collisions,
            worker_pool,
            bsx,
            root_flags,
            lights,
            particle_emitters,
            embedded_clip,
            precombine_geometry: None,
        })
    }))
    .unwrap_or_else(|_| {
        log::error!(
            "[stream-worker] panic parsing NIF '{}' — recording None (#854)",
            path
        );
        None
    });
    (path, parsed)
}

pub(crate) type ParsedNifResult = (String, Option<PartialNifImport>);

/// One fresh key the worker pre-parses.
pub(crate) struct PreParseInput {
    key: String,
    /// An FO4 precombine `_oc.nif`: try the `Geometry.csg` decode first.
    precombine: bool,
    /// Decoded size the archive index declares for `key` (0 when no archive
    /// has it): the job's footprint, so the pool admits it before it extracts.
    /// Parsed output, parser scratch and Starfield external meshes are outside
    /// that count.
    declared_bytes: usize,
}

/// One task's measurements, summed into [`ParsePipelineStats`].
pub(crate) struct PreParseTaskTimings {
    extract: Duration,
    parse: Duration,
    input_bytes: usize,
}

/// Run an archive extraction inside a panic guard (#6119). `parse_one_nif`
/// already turns a parser panic into a negative result for its NIF, but the
/// extraction feeding it ran outside that guard: a reader panic unwound the
/// whole cell's pre-parse, discarded every sibling NIF it had parsed, recorded
/// nothing as failed, and left the main thread to replay the same extraction
/// unguarded. A panic here reads as "not in the archives" instead - the same
/// negative entry the parse step produces.
pub(crate) fn extract_guarded(key: &str, extract: impl FnOnce() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(extract)).unwrap_or_else(|_| {
        log::error!("[stream-worker] panic extracting NIF '{key}' — treated as missing (#6119)");
        None
    })
}

/// Extract `input`'s bytes and parse them. Runs inside the pool job, so
/// archive reads and inflates proceed in parallel instead of one at a time
/// on the coordinator (the readers are lock-free — positional reads).
pub(crate) fn pre_parse_one(
    input: PreParseInput,
    ctx: &PreParseContext,
) -> (ParsedNifResult, PreParseTaskTimings) {
    let started = Instant::now();
    let bytes = extract_guarded(&input.key, || ctx.mesh_resolver.extract_mesh(&input.key));
    let extract = started.elapsed();
    let input_bytes = bytes.as_ref().map_or(0, Vec::capacity);
    let parse_started = Instant::now();
    let result = parse_one_nif(input.key, bytes, input.precombine, ctx);
    (
        result,
        PreParseTaskTimings {
            extract,
            parse: parse_started.elapsed(),
            input_bytes,
        },
    )
}

/// What every parse job of one cell shares.
pub(crate) struct PreParseContext {
    mesh_resolver: Arc<TextureProvider>,
    /// `BSPackedGeomObject::filename_hash` → the blob that answers to it,
    /// for the cell's precombine inputs. Empty when the cell has none.
    csg_blobs: HashMap<u32, Arc<byroredux_bsa::CsgArchive>>,
    /// `placement_replaces_model_root` for the cell's game — the same rule
    /// the synchronous REFR import applies.
    replace_model_root: bool,
}

#[derive(Default)]
pub(crate) struct ParsePipelineStats {
    /// Sum of job parse durations; overlapping jobs make this different
    /// from wall time and it includes any external-mesh archive waits.
    parse_task_time: Duration,
    /// Sum of job extraction (archive read + inflate) durations; overlaps
    /// like `parse_task_time`.
    extract_task_time: Duration,
    largest_input: usize,
}

impl ParsePipelineStats {
    fn record_task(&mut self, timings: &PreParseTaskTimings) {
        self.extract_task_time += timings.extract;
        self.parse_task_time += timings.parse;
        self.largest_input = self.largest_input.max(timings.input_bytes);
    }
}

/// Submit one `nif_parse` job per input and wait for all of them, in input
/// order. The jobs run on the pool's workers, never on rayon's global pool,
/// which the frame's parallel stages use (#3089); the pool's Streaming byte
/// budget bounds what the running ones hold. The wait is on the jobs' channel,
/// so it leaves their class alone, and it ends when every job has either sent
/// its result or been dropped.
pub(crate) fn parse_nif_pipeline(
    inputs: impl ExactSizeIterator<Item = PreParseInput>,
    pool: &PoolHandle,
    ctx: &Arc<PreParseContext>,
) -> (Vec<ParsedNifResult>, Vec<String>, ParsePipelineStats) {
    let count = inputs.len();
    let (tx, rx) = mpsc::channel();
    for (index, input) in inputs.enumerate() {
        let (tx, ctx) = (tx.clone(), Arc::clone(ctx));
        let spec = JobSpec::new(input.declared_bytes as u64);
        let submitted = pool.spawn(NIF_PARSE, spec, move |_| {
            let thread_name = std::thread::current().name().map(str::to_string);
            let (result, timings) = pre_parse_one(input, &ctx);
            let _ = tx.send((index, result, thread_name, timings));
        });
        if let Err(error) = submitted {
            // The pool is shutting down; the payload goes out without this key.
            log::debug!("[stream-worker] parse job refused: {error:?}");
        }
    }
    drop(tx);
    let mut observed: Vec<_> = rx.into_iter().collect();
    observed.sort_unstable_by_key(|(index, _, _, _)| *index);
    let mut stats = ParsePipelineStats::default();
    let mut results = Vec::with_capacity(count);
    let mut names = Vec::new();
    for (_, result, name, timings) in observed {
        results.push(result);
        names.extend(name);
        stats.record_task(&timings);
    }
    names.sort_unstable();
    names.dedup();
    (results, names, stats)
}

// The worker-thread regression fixture's entry point: plain model keys,
// extracted through `mesh_resolver` inside the jobs exactly as in production.
#[cfg(test)]
pub(crate) fn parse_model_keys(
    keys: Vec<String>,
    pool: &PoolHandle,
    mesh_resolver: &Arc<TextureProvider>,
) -> (Vec<ParsedNifResult>, Vec<String>) {
    let inputs: Vec<PreParseInput> = keys
        .into_iter()
        .map(|key| PreParseInput {
            declared_bytes: mesh_resolver.mesh_declared_size(&key).unwrap_or(0),
            key,
            precombine: false,
        })
        .collect();
    let ctx = Arc::new(PreParseContext {
        mesh_resolver: Arc::clone(mesh_resolver),
        csg_blobs: HashMap::new(),
        replace_model_root: false,
    });
    let (results, names, _) = parse_nif_pipeline(inputs.into_iter(), pool, &ctx);
    (results, names)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreParseModelSkip {
    Cached,
    BatchDuplicate,
}

/// #4207 — per-cell memo of the per-REFR preflight decision, keyed on the
/// raw model-path `&str` (stable: the strings live in the record index).
/// The canonical key is computed at most once per DISTINCT path instead of
/// per REFR — the loop's own comments document ~95% cache hits and heavy
/// per-cell path duplication, so the old shape re-lowercased and
/// re-formatted 2-3 throwaway strings for every duplicate reference.
pub(crate) enum PreflightDecision {
    /// SpeedTree `.spt` — never a NIF; skip before any key work (#3735).
    SkipSpt,
    /// Already cached / already batched — no new key needed.
    Skip(PreParseModelSkip),
    /// First sighting this cell — insert this canonical key.
    Insert(String),
}

/// Whether a MODL path names a SpeedTree `.spt` binary.
///
/// SPT-2026-09-29-D3-02 — this used to slice `path[path.len() - 4..]` by
/// byte index, which panics when the 4th-from-last byte falls inside a
/// multi-byte character: `read_zstring`'s `from_utf8_lossy` turns a cp1252
/// byte into 3-byte U+FFFD, and mod content can author UTF-8 paths. Test the
/// raw bytes instead — a `&[u8]` has no char boundaries.
pub(crate) fn is_spt_model_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".spt")
}

/// Apply the two cache layers in the same order as the production
/// pre-parse filter. The request snapshot wins when a key is present in both
/// sets; otherwise the worker memo suppresses a result already emitted by an
/// earlier request in this dispatch batch (#3670).
pub(crate) fn pre_parse_model_skip_reason(
    key: &str,
    cached_keys: &HashSet<String>,
    batch_keys: &HashSet<String>,
) -> Option<PreParseModelSkip> {
    if cached_keys.contains(key) {
        Some(PreParseModelSkip::Cached)
    } else if batch_keys.contains(key) {
        Some(PreParseModelSkip::BatchDuplicate)
    } else {
        None
    }
}

/// The refs a cell's loaded bakes absorb, as the main thread's reference pass
/// will see them (#6097).
///
/// `hashes` / `keys` are the cell's precombine hashes and their `_oc.nif`
/// archive keys, in the same order ([`precombine_oc_nif_paths`]); a bake counts
/// when `bake_exists` finds its `_oc.nif`, so a missing one un-skips exactly its
/// own refs, as [`effective_absorbed_refs`] does for a bake that did not load.
/// A bake that is present but fails to decode is not seen here: its refs lose
/// the prefetch and take the main thread's synchronous parse instead.
///
/// [`precombine_oc_nif_paths`]: crate::cell_loader::precombined::precombine_oc_nif_paths
/// [`effective_absorbed_refs`]: crate::cell_loader::precombined::effective_absorbed_refs
fn bake_absorbed_refs(
    bakes: &[(u32, u32)],
    hashes: &[u32],
    keys: &[String],
    bake_exists: impl Fn(&str) -> bool,
) -> HashSet<u32> {
    let present: Vec<u32> = hashes
        .iter()
        .zip(keys)
        .filter(|(_, key)| bake_exists(key))
        .map(|(&hash, _)| hash)
        .collect();
    crate::cell_loader::precombined::effective_absorbed_refs(bakes, &present)
}

/// What the worker knows of one precombine bake once the first pass has run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BakeVerdict {
    /// Not in the archives: draws nothing.
    Absent,
    /// Parsed with at least one mesh: the main thread will spawn it (`count > 0`).
    Drew,
    /// Parsed, but with no mesh (a zero-mesh `_oc.nif`, a CSG-deferred placeholder) or failed to
    /// parse: the main thread's spawn comes back with `count == 0` and its refs render per-REFR.
    DrewNothing,
    /// Not parsed by this request (already cached, or batched from another cell): the worker has no
    /// mesh count, so it assumes the bake draws, as the pre-#6342 predicate did.
    Unknown,
}

/// The refs a cell's bakes *absorb*, as the main thread's `baked_hashes` will see them (#6342): a
/// bake counts when it drew, or when the worker cannot tell ([`BakeVerdict::Unknown`]). Strictly
/// narrower than [`bake_absorbed_refs`], which only asks whether the `_oc.nif` exists.
fn drawn_absorbed_refs(
    bakes: &[(u32, u32)],
    hashes: &[u32],
    keys: &[String],
    verdict: impl Fn(&str) -> BakeVerdict,
) -> HashSet<u32> {
    let drawn: Vec<u32> = hashes
        .iter()
        .zip(keys)
        .filter(|(_, key)| matches!(verdict(key), BakeVerdict::Drew | BakeVerdict::Unknown))
        .map(|(&hash, _)| hash)
        .collect();
    crate::cell_loader::precombined::effective_absorbed_refs(bakes, &drawn)
}

/// The per-model preflight shared by the first pass and the deferred one: a model already cached
/// or already batched is not parsed again, a SpeedTree binary is not a NIF, and anything else is
/// admitted under its canonical key. Memoised per raw path in `decisions` (#4207).
fn admit_model<'a>(
    model_path: &'a str,
    decisions: &mut HashMap<&'a str, PreflightDecision>,
    cached_keys: &HashSet<String>,
    batch_keys: &HashSet<String>,
    model_paths: &mut HashSet<String>,
    skipped_cached: &mut usize,
    skipped_batch_duplicates: &mut usize,
) {
    if !decisions.contains_key(model_path) {
        let d = if is_spt_model_path(model_path) {
            // #3735 — SpeedTree `.spt` binaries are not NIFs; prefetching them
            // was actively harmful (`extract_mesh` missed and wrote a NEGATIVE
            // `NifImportRegistry` entry under the shared cache key, which the
            // sync loader's own resolver then never got past).
            PreflightDecision::SkipSpt
        } else {
            // #3038 — must match the sync REFR loader's key exactly
            // (`references/synth_child.rs`), or the same asset ends up cached
            // under two different `NifImportRegistry` keys and parsed twice.
            let key = canonical_model_path_key(model_path);
            match pre_parse_model_skip_reason(&key, cached_keys, batch_keys) {
                Some(skip) => PreflightDecision::Skip(skip),
                None => PreflightDecision::Insert(key),
            }
        };
        decisions.insert(model_path, d);
    }
    match decisions.get(model_path) {
        Some(PreflightDecision::SkipSpt) => {}
        Some(PreflightDecision::Skip(PreParseModelSkip::Cached)) => *skipped_cached += 1,
        Some(PreflightDecision::Skip(PreParseModelSkip::BatchDuplicate)) => *skipped_batch_duplicates += 1,
        Some(PreflightDecision::Insert(key)) => {
            model_paths.insert(key.clone());
        }
        None => unreachable!("just inserted"),
    }
}

/// Pre-parse one exterior cell's unique, uncached static NIFs for the
/// main-thread streaming drain.
///
/// The coordinator resolves the CELL, canonicalizes and deduplicates its
/// model paths, skips the caller's cache snapshot (#862), and submits a
/// `nif_parse` job per input; each job extracts (archive read + inflate) and
/// parses its own input (#3659).
/// `load_one_exterior_cell` can therefore spawn cached REFR assets directly
/// while consuming this payload only for cache misses.
///
/// Returns a [`LoadCellPayload`] with an empty `parsed` map when the cell is
/// absent, has no references, or every model was cached. The main-thread drain
/// still consumes that empty payload so its pending entry is cleared.
///
/// #6342 — a ref a *present* bake would absorb is parsed after all when its bake did not draw: the
/// first pass parses the bakes and every other model, and the models of the absorbed refs wait for
/// the bakes' results ([`drawn_absorbed_refs`]), a second pass that is empty for a healthy install.
#[allow(clippy::too_many_arguments)] // Worker-side parse inputs: cell id, generation, shared world context, provider, dedupe sets and pools each belong to a different owner.
#[tracing::instrument(
    name = "pre_parse_cell",
    skip_all,
    fields(gx = gx, gy = gy, generation = generation, cached_count = cached_keys.len()),
)]
pub(crate) fn pre_parse_cell(
    gx: i32,
    gy: i32,
    generation: u64,
    wctx: &ExteriorWorldContext,
    tex_provider: &Arc<TextureProvider>,
    cached_keys: &HashSet<String>,
    batch_keys: &mut HashSet<String>,
    pool: &PoolHandle,
    csg_handles: &mut crate::cell_loader::precombined::CsgHandleCache,
    tree_preview: Option<&crate::cell_loader::references::TreePreview>,
) -> LoadCellPayload {
    let mut parsed: HashMap<String, Option<PartialNifImport>> = HashMap::new();
    let cells_map = match wctx
        .record_index
        .cells
        .exterior_cells
        .get(&wctx.worldspace_key)
    {
        Some(m) => m,
        None => {
            return LoadCellPayload {
                gx,
                gy,
                generation,
                timings: StreamingWorkerTimings::default(),
                parsed,
                grown_trees: Vec::new(),
                cell_references: None,
            }
        }
    };
    let Some(cell) = cells_map.get(&(gx, gy)) else {
        return LoadCellPayload {
            gx,
            gy,
            generation,
            timings: StreamingWorkerTimings::default(),
            parsed,
            grown_trees: Vec::new(),
            cell_references: None,
        };
    };

    // MRS-IDX-010 — the index has let go of the cell's placements; they are
    // read back here, off the frame thread, and travel with the payload.
    let cell_references = wctx.record_index.cells.references_of(cell).into_owned();

    // Unique lowercased model paths in this cell. Reuse across
    // duplicate placements — chairs, lanterns, rocks all share one
    // model path each. Filter out paths already in the main-thread
    // cache snapshot — the drain's `load_one_exterior_cell` spawns
    // them directly from cache without needing the worker to
    // re-produce the import (#862). 7×7 grid traversal in WastelandNV
    // typically sees ~95% cache hits on shared statics, so this slash
    // is dominant for the steady-state workload.
    let mut model_paths: HashSet<String> = HashSet::new();
    let mut skipped_cached = 0usize;
    let mut skipped_batch_duplicates = 0usize;
    // M49 — the cell's FO4 precombine `_oc.nif`s, keyed exactly as
    // `PrecombinedSpawnJob` looks them up (the path is already canonical).
    let load_order_paths: Vec<&str> = wctx.plugin_paths.iter().map(String::as_str).collect();
    let precombine_keys = if cell.active_precombined_mesh_hashes().is_empty() {
        Vec::new()
    } else {
        crate::cell_loader::precombined::precombine_oc_nif_paths(
            cell,
            &wctx.plugin_path,
            &wctx.load_order,
            &load_order_paths,
        )
    };
    // #6097 — the refs whose geometry a bake present in the archives absorbs.
    // The main thread's reference pass drops them before any model lookup, so
    // their models are never spawned; parsing them here (95% of an FO4
    // exterior's STAT/SCOL placements) is pure worker and drain cost.
    let absorbed_refs = bake_absorbed_refs(
        cell.active_absorbed_ref_bakes(),
        cell.active_precombined_mesh_hashes(),
        &precombine_keys,
        |key| tex_provider.has_mesh(key),
    );
    // Refs a present bake may absorb, held back until the first pass shows whether it drew (#6342).
    let mut deferred_absorbed: Vec<(u32, &str)> = Vec::new();
    let mut decisions: std::collections::HashMap<&str, PreflightDecision> = HashMap::new();
    for refr in cell_references.iter() {
        let Some(object) = wctx.record_index.cells.statics.get(&refr.base_form_id) else {
            continue;
        };
        let model_path = object.model_path.as_str();
        if model_path.is_empty() {
            continue;
        }
        if absorbed_refs.contains(&refr.form_id)
            && crate::cell_loader::references::precombine_can_replace_record(Some(object.record_type))
        {
            // A present bake probably absorbs this ref, but only a bake that draws does: wait for
            // the bakes' results before deciding whether its model is needed (#6342).
            deferred_absorbed.push((refr.form_id, model_path));
            continue;
        }
        // #3735 / #4207 / #3038 — see `admit_model`.
        admit_model(
            model_path,
            &mut decisions,
            cached_keys,
            batch_keys,
            &mut model_paths,
            &mut skipped_cached,
            &mut skipped_batch_duplicates,
        );
    }
    // Pre-parsing the precombines moves their read, parse and CSG decode off the
    // main thread; the drain's precombine merge and the job's cache hit do
    // the rest. They go first: CSG decode is the heaviest task per input.
    let mut precombine_paths: Vec<String> = Vec::new();
    let mut csg_blobs = HashMap::new();
    // Bakes this request does not parse (cached, or batched from another cell) have no mesh count
    // here; the first pass's verdict treats them as drawing.
    let unparsed_bakes: HashSet<String> = precombine_keys
        .iter()
        .filter(|key| pre_parse_model_skip_reason(key, cached_keys, batch_keys).is_some())
        .cloned()
        .collect();
    let bake_keys = precombine_keys.clone();
    if !precombine_keys.is_empty() {
        let mut seen = HashSet::new();
        for key in precombine_keys {
            match pre_parse_model_skip_reason(&key, cached_keys, batch_keys) {
                Some(PreParseModelSkip::Cached) => skipped_cached += 1,
                Some(PreParseModelSkip::BatchDuplicate) => skipped_batch_duplicates += 1,
                None if seen.insert(key.clone()) => precombine_paths.push(key),
                None => {}
            }
        }
        if !precombine_paths.is_empty() {
            csg_blobs =
                csg_handles.blobs_for_cell(
                    cell.form_id,
                    &wctx.plugin_path,
                    &wctx.load_order,
                    &load_order_paths,
                );
        }
    }
    if skipped_cached > 0 || skipped_batch_duplicates > 0 || !deferred_absorbed.is_empty() {
        log::debug!(
            "[stream-worker] cell ({},{}): {} cached models skipped, {} batch duplicates skipped, \
             {} refs held for their bakes, {} unique to parse",
            gx,
            gy,
            skipped_cached,
            skipped_batch_duplicates,
            deferred_absorbed.len(),
            model_paths.len() + precombine_paths.len(),
        );
    }

    // The coordinator only submits the inputs; each job extracts (archive
    // read + inflate) and parses its own, so the pool's byte budget admits it
    // before anything is allocated. BSA and BA2 both extract through positional reads with no
    // per-archive lock (#3659), so inflates run in parallel (and reads too on
    // Unix — Windows serialises reads on one handle, #4999), and
    // parse starts as soon as a NIF is available instead of behind an
    // extract-all barrier that retained the whole cell's decoded input.
    // Archive lookup precedence is the provider's (`extract_mesh` /
    // `mesh_declared_size` agree on it).
    let precombine_count = precombine_paths.len();
    let inputs: Vec<PreParseInput> = precombine_paths
        .into_iter()
        .map(|key| (key, true))
        .chain(model_paths.into_iter().map(|key| (key, false)))
        .map(|(key, precombine)| PreParseInput {
            declared_bytes: tex_provider.mesh_declared_size(&key).unwrap_or(0),
            key,
            precombine,
        })
        .collect();
    let input_count = inputs.len();
    let pipeline_started = Instant::now();
    let ctx = Arc::new(PreParseContext {
        mesh_resolver: Arc::clone(tex_provider),
        csg_blobs,
        replace_model_root: crate::cell_loader::references::placement_replaces_model_root(
            wctx.record_index.game,
        ),
    });
    let (results, parallel_parse_threads, pipeline) =
        parse_nif_pipeline(inputs.into_iter(), pool, &ctx);
    if input_count > 0 {
        log::debug!(
            "[stream-worker] cell ({gx},{gy}) pipeline: inputs={input_count} \
             precombines={precombine_count} wall_ms={:.3} \
             extract_task_sum_ms={:.3} parse_task_sum_ms={:.3} largest_input_bytes={}",
            pipeline_started.elapsed().as_secs_f64() * 1000.0,
            pipeline.extract_task_time.as_secs_f64() * 1000.0,
            pipeline.parse_task_time.as_secs_f64() * 1000.0,
            pipeline.largest_input,
        );
    }
    // Record only keys for which this request emitted a result, including a
    // negative result. A parser panic caught by the outer request guard
    // therefore does not poison the rest of the batch with keys it never
    // produced.
    batch_keys.extend(results.iter().map(|(key, _)| key.clone()));
    parsed.extend(results);

    // #6342 — the second pass. A ref's model is skipped only if its bake actually drew, which is
    // what the main thread's `baked_hashes` records (`count > 0`); a bake that is in the archives
    // but drew nothing (a zero-mesh `_oc.nif`, a CSG-deferred placeholder, a parse failure) leaves
    // its refs to render per-REFR, and without their models parsed here each unique one takes an
    // inline extract + parse on the main thread, the cost this worker exists to remove.
    let mut parallel_parse_threads = parallel_parse_threads;
    if !deferred_absorbed.is_empty() {
        let drawn = drawn_absorbed_refs(cell.active_absorbed_ref_bakes(), cell.active_precombined_mesh_hashes(), &bake_keys, |key| {
            if !tex_provider.has_mesh(key) {
                BakeVerdict::Absent
            } else if unparsed_bakes.contains(key) {
                BakeVerdict::Unknown
            } else {
                match parsed.get(key) {
                    Some(Some(import)) if !import.meshes.is_empty() => BakeVerdict::Drew,
                    _ => BakeVerdict::DrewNothing,
                }
            }
        });
        let mut late_paths: HashSet<String> = HashSet::new();
        let (mut late_cached, mut late_batched) = (0usize, 0usize);
        for &(form_id, model_path) in &deferred_absorbed {
            if !drawn.contains(&form_id) {
                admit_model(
                    model_path,
                    &mut decisions,
                    cached_keys,
                    batch_keys,
                    &mut late_paths,
                    &mut late_cached,
                    &mut late_batched,
                );
            }
        }
        skipped_batch_duplicates += late_batched;
        if !late_paths.is_empty() {
            log::debug!(
                "[stream-worker] cell ({gx},{gy}): {} models of refs whose bake drew nothing parsed after all",
                late_paths.len()
            );
            let inputs: Vec<PreParseInput> = late_paths
                .into_iter()
                .map(|key| PreParseInput {
                    declared_bytes: tex_provider.mesh_declared_size(&key).unwrap_or(0),
                    key,
                    precombine: false,
                })
                .collect();
            let (late_results, late_threads, _stats) = parse_nif_pipeline(inputs.into_iter(), pool, &ctx);
            batch_keys.extend(late_results.iter().map(|(key, _)| key.clone()));
            parsed.extend(late_results);
            parallel_parse_threads.extend(late_threads);
        }
    }

    // TREE-GEN-014 — the cell's `.spt` variants grow here, off the main thread
    // (a `tree_growth` job the coordinator waits for), and cross as plain data; the `SkipSpt` seam above still keeps a definition
    // from the NIF parser and from the negative cache (#3735).
    let grown_trees = tree_preview
        .map(|preview| {
            crate::cell_loader::references::grow_cell_variants(
                preview,
                &wctx.record_index,
                &cell_references,
                tex_provider.as_ref(),
                cached_keys,
                batch_keys,
                pool,
            )
        })
        .unwrap_or_default();

    LoadCellPayload {
        gx,
        gy,
        generation,
        timings: StreamingWorkerTimings {
            parallel_parse_threads,
            batch_duplicate_skips: skipped_batch_duplicates,
            ..StreamingWorkerTimings::default()
        },
        parsed,
        grown_trees,
        cell_references: Some(cell_references),
    }
}

#[cfg(test)]
mod extraction_guard_tests {
    use super::extract_guarded;

    /// #6119 - a reader panic during extraction is contained to its own NIF
    /// (reads as missing), not propagated to take the whole cell with it.
    #[test]
    fn a_panicking_extraction_reads_as_missing() {
        assert_eq!(extract_guarded("a.nif", || Some(vec![1, 2, 3])), Some(vec![1, 2, 3]));
        assert_eq!(extract_guarded("b.nif", || None), None);
        let panicked = extract_guarded("c.nif", || -> Option<Vec<u8>> { panic!("reader bug") });
        assert_eq!(panicked, None);
    }
}

/// #6097 - which refs the worker may leave unparsed.
#[cfg(test)]
mod absorbed_ref_tests {
    use super::{bake_absorbed_refs, drawn_absorbed_refs, BakeVerdict};

    fn keys(hashes: &[u32]) -> Vec<String> {
        hashes.iter().map(|hash| format!("meshes/precombined/{hash:08x}_oc.nif")).collect()
    }

    #[test]
    fn a_present_bake_absorbs_exactly_its_own_refs() {
        let bakes = [(1, 0xA), (2, 0xA), (3, 0xB)];
        let absorbed = bake_absorbed_refs(&bakes, &[0xA, 0xB], &keys(&[0xA, 0xB]), |_| true);
        assert_eq!(absorbed, [1, 2, 3].into_iter().collect());
    }

    /// A bake whose `_oc.nif` is not in the archives drew nothing, so its refs
    /// render per-REFR and their models must still be parsed.
    #[test]
    fn a_missing_bake_leaves_its_refs_to_their_models() {
        let bakes = [(1, 0xA), (2, 0xB)];
        let missing_a = keys(&[0xA]).remove(0);
        let absorbed =
            bake_absorbed_refs(&bakes, &[0xA, 0xB], &keys(&[0xA, 0xB]), |key| key != missing_a);
        assert_eq!(absorbed, [2].into_iter().collect());
    }

    /// An XCRI ref naming a hash the cell does not list has no bake to absorb it.
    #[test]
    fn a_cell_without_precombines_absorbs_nothing() {
        assert!(bake_absorbed_refs(&[(1, 0xA)], &[], &[], |_| true).is_empty());
        assert!(bake_absorbed_refs(&[(1, 0xC)], &[0xA], &keys(&[0xA]), |_| true).is_empty());
    }

    /// #6342 - a bake in the archives that draws nothing (a zero-mesh `_oc.nif`, a CSG-deferred
    /// placeholder, a parse failure) is not a carrier of its refs' geometry: the main thread
    /// renders them per-REFR, so the worker must still have their models. `bake_absorbed_refs`
    /// (presence only) says they are absorbed; `drawn_absorbed_refs` (what the main thread's
    /// `count > 0` records) says otherwise.
    #[test]
    fn a_bake_that_exists_but_draws_nothing_does_not_absorb_its_refs() {
        let bakes = [(1, 0xA), (2, 0xA), (3, 0xB), (4, 0xC)];
        let hashes = [0xA, 0xB, 0xC];
        let paths = keys(&hashes);
        let by_hash = |verdicts: [BakeVerdict; 3]| {
            let paths = paths.clone();
            move |key: &str| verdicts[paths.iter().position(|p| p == key).expect("a listed bake")]
        };

        // All three are in the archives: the presence predicate absorbs every ref ...
        assert_eq!(bake_absorbed_refs(&bakes, &hashes, &paths, |_| true).len(), 4);
        // ... but bake A parsed to no mesh (CSG-deferred) and bake B failed to parse.
        let drawn = drawn_absorbed_refs(
            &bakes,
            &hashes,
            &paths,
            by_hash([BakeVerdict::DrewNothing, BakeVerdict::DrewNothing, BakeVerdict::Drew]),
        );
        assert_eq!(drawn, [4].into_iter().collect(), "only the bake that drew absorbs its refs");
        assert!(!drawn.contains(&1) && !drawn.contains(&2), "A's refs keep their models");
        assert!(!drawn.contains(&3), "B's ref keeps its model");
    }

    /// A bake this request did not parse (cached, or batched from another cell) has no mesh count
    /// here: it keeps absorbing, as before #6342; an absent one never does.
    #[test]
    fn an_unparsed_bake_is_assumed_to_draw_and_an_absent_one_does_not() {
        let bakes = [(1, 0xA), (2, 0xB)];
        let paths = keys(&[0xA, 0xB]);
        let absent_b = paths[1].clone();
        let drawn = drawn_absorbed_refs(&bakes, &[0xA, 0xB], &paths, |key| {
            if key == absent_b {
                BakeVerdict::Absent
            } else {
                BakeVerdict::Unknown
            }
        });
        assert_eq!(drawn, [1].into_iter().collect());
    }

    /// The loop applies the main thread's type gate, not the absorbed set alone:
    /// an interactive record in an XCRI pair keeps its runtime identity there, so
    /// the worker must keep its model.
    #[test]
    fn the_worker_uses_the_main_threads_type_gate() {
        use byroredux_plugin::RecordType;
        use crate::cell_loader::references::precombine_can_replace_record as gate;
        assert!(gate(Some(RecordType::STAT)) && gate(Some(RecordType::SCOL)));
        assert!(!gate(Some(RecordType::FURN)) && !gate(None));
        let source = byroredux_core::source_scan::strip_test_modules(include_str!("pre_parse.rs"));
        let loop_body = source.split_once("for refr in cell_references.iter()").expect("the preflight loop").1;
        assert!(
            loop_body.contains("deferred_absorbed.push(")
                && source.contains("drawn_absorbed_refs(cell.active_absorbed_ref_bakes()"),
            "an absorbed ref is deferred to the post-bake pass, not dropped outright (#6342)"
        );
        assert!(
            loop_body.contains("absorbed_refs.contains(&refr.form_id)")
                && loop_body.contains("precombine_can_replace_record"),
            "the preflight loop must hold back a STAT/SCOL ref the bakes absorb (#6097 / #6342)"
        );
    }
}

#[cfg(test)]
mod off_thread_tests {
    use super::*;
    use crate::cell_loader::load_order::{parse_record_indexes_in_load_order, temporary_cell_plugin};
    use crate::worker_pool::WorkerPool;

    /// MRS-IDX-010 — a cell streaming in has its references read back from its plugin by the
    /// cell-stream worker, which hands them to the frame thread with the payload.
    #[test]
    fn incoming_references_decode_off_the_frame_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = temporary_cell_plugin(dir.path(), "stream", &[0x2001, 0x2002]);
        let (mut index, load_order) = parse_record_indexes_in_load_order(&[path.to_str().unwrap()]).unwrap();
        // The fixture's one cell, moved out to the exterior grid streaming reads.
        let cell = index.cells.cells.drain().next().expect("one cell").1;
        index.cells.exterior_cells.entry("wastes".into()).or_default().insert((0, 0), cell);
        index.release_unloaded_references();
        assert!(index.cells.exterior_cells["wastes"][&(0, 0)].references.is_empty());

        let wctx = ExteriorWorldContext {
            record_index: Arc::new(index),
            load_order: Arc::new(load_order),
            plugin_path: String::new(),
            plugin_paths: Vec::new(),
            worldspace_key: "wastes".into(),
            climate: None,
            default_weather: None,
            default_weather_source: Default::default(),
            default_water_height: None,
            default_water_type_form: None,
        };
        let pool = WorkerPool::default();
        let handle: PoolHandle = (*pool).clone();
        let (request_tx, request_rx) = mpsc::channel();
        let (payload_tx, payload_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            cell_pre_parse_worker(request_rx, payload_tx, handle, Arc::new(AtomicBool::new(false)))
        });
        request_tx
            .send(LoadCellRequest {
                gx: 0,
                gy: 0,
                generation: 1,
                queued_at: Instant::now(),
                wctx: Arc::new(wctx),
                tex_provider: Arc::new(TextureProvider::new()),
                cached_keys: Arc::default(),
                tree_preview: None,
            })
            .unwrap();
        drop(request_tx);
        let payload = payload_rx.recv().expect("the worker answers");
        worker.join().unwrap();

        let handed_over: Vec<u32> = payload
            .cell_references
            .expect("the worker hands the references over")
            .iter()
            .map(|placed| placed.form_id)
            .collect();
        assert_eq!(handed_over, [0x2001, 0x2002]);
        // Both frame-thread paths spawn from what the worker handed over.
        let frame_thread = include_str!("../streaming_helpers.rs");
        for hand_over in ["job.cell_references.take()", "payload.cell_references.take()"] {
            assert!(frame_thread.contains(hand_over), "`{hand_over}` moved out of streaming_helpers.rs");
        }
    }
}
