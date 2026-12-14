//! The acceptance scenarios of the worker-pool PRD (§7.2) that are unit tests: 1 to 6 and 9 to 12.
//! Scenario 13 is `save_io/registry_completeness_tests.rs`; 7 is a capture run.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc;

const SPIN: Duration = Duration::from_secs(10);

/// Wait until `cond` holds; a test that never gets there fails instead of hanging.
fn until(what: &str, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(start.elapsed() < SPIN, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn kind(name: &'static str, class: Class, cap: usize) -> KindSpec {
    KindSpec { name, class, cap, apply_budget: usize::MAX }
}

fn pool(workers: usize, kinds: &[KindSpec]) -> WorkerPool {
    WorkerPool::new(PoolConfig {
        workers,
        class_caps: [usize::MAX; 3],
        class_budgets: [u64::MAX; 3],
        wait_warn: Duration::from_secs(1),
        kinds: kinds.to_vec(),
    })
}

/// A job that reports it started, then waits for `release`.
fn gated(
    started: &Arc<Mutex<Vec<&'static str>>>,
    name: &'static str,
    release: &Arc<(Mutex<bool>, Condvar)>,
) -> impl FnOnce(&JobCtx) -> &'static str + Send + 'static {
    let (started, release) = (Arc::clone(started), Arc::clone(release));
    move |_| {
        started.lock().unwrap().push(name);
        let (open, cv) = &*release;
        let mut open = open.lock().unwrap();
        while !*open {
            open = cv.wait(open).unwrap();
        }
        name
    }
}

fn open(release: &Arc<(Mutex<bool>, Condvar)>) {
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
}

fn latch() -> Arc<(Mutex<bool>, Condvar)> {
    Arc::new((Mutex::new(false), Condvar::new()))
}

fn drain(pool: &WorkerPool, kind: &str, want: usize) -> Vec<Finished<&'static str>> {
    let mut all = Vec::new();
    until("results to apply", || {
        pool.apply(kind, |f: Finished<&'static str>| all.push(f));
        all.len() >= want
    });
    all
}

#[test]
fn scenario_1_a_visible_job_starts_before_queued_background_jobs() {
    let pool = pool(1, &[kind("bg", Class::Background, 8), kind("vis", Class::Visible, 8)]);
    let (order, gate) = (Arc::new(Mutex::new(Vec::new())), latch());
    let blocker = latch();
    pool.submit("bg", JobSpec::new(0), gated(&order, "blocker", &blocker)).unwrap();
    until("the blocker to start", || order.lock().unwrap().len() == 1);
    for name in ["b1", "b2", "b3"] {
        pool.submit("bg", JobSpec::new(0), gated(&order, name, &gate)).unwrap();
    }
    pool.submit("vis", JobSpec::new(0), gated(&order, "v", &gate)).unwrap();
    open(&blocker);
    open(&gate);
    until("all five to start", || order.lock().unwrap().len() == 5);
    assert_eq!(*order.lock().unwrap(), ["blocker", "v", "b1", "b2", "b3"]);
}

#[test]
fn scenario_2_a_visible_job_starts_while_every_other_worker_is_busy() {
    let pool = pool(2, &[kind("bg", Class::Background, 8), kind("vis", Class::Visible, 8)]);
    let (order, hold) = (Arc::new(Mutex::new(Vec::new())), latch());
    // Worker 0 only takes Visible, so one Background job runs and the second stays queued.
    pool.submit("bg", JobSpec::new(0), gated(&order, "bg1", &hold)).unwrap();
    pool.submit("bg", JobSpec::new(0), gated(&order, "bg2", &hold)).unwrap();
    until("the first background job", || order.lock().unwrap().len() == 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(*order.lock().unwrap(), ["bg1"], "the reserved worker must not take Background work");
    let visible = latch();
    pool.submit("vis", JobSpec::new(0), gated(&order, "v", &visible)).unwrap();
    until("the visible job", || order.lock().unwrap().contains(&"v"));
    assert_eq!(pool.kind_reports()[0].queued, 1, "bg2 is still queued behind the busy worker");
    open(&visible);
    open(&hold);
}

#[test]
fn scenario_3_a_class_byte_budget_holds_back_the_job_that_would_pass_it() {
    let budget = 1000u64;
    let pool = WorkerPool::new(PoolConfig {
        workers: 4,
        class_caps: [usize::MAX; 3],
        class_budgets: [budget; 3],
        wait_warn: Duration::from_secs(1),
        kinds: vec![kind("bg", Class::Background, 8)],
    });
    let (order, hold) = (Arc::new(Mutex::new(Vec::new())), latch());
    for name in ["a", "b", "c"] {
        pool.submit("bg", JobSpec::new(budget / 2), gated(&order, name, &hold)).unwrap();
    }
    until("two to start", || order.lock().unwrap().len() == 2);
    std::thread::sleep(Duration::from_millis(50));
    let k = &pool.kind_reports()[0];
    assert_eq!((k.running, k.queued), (2, 1), "the third stays queued with its class");
    assert_eq!(pool.class_reports()[Class::Background as usize].held, budget);
    open(&hold);
    until("the third to start", || order.lock().unwrap().len() == 3);
}

#[test]
fn a_job_larger_than_its_class_budget_runs_alone() {
    let pool = WorkerPool::new(PoolConfig {
        workers: 2,
        class_caps: [usize::MAX; 3],
        class_budgets: [100; 3],
        wait_warn: Duration::from_secs(1),
        kinds: vec![kind("bg", Class::Background, 8)],
    });
    let (order, hold) = (Arc::new(Mutex::new(Vec::new())), latch());
    pool.submit("bg", JobSpec::new(500), gated(&order, "big", &hold)).unwrap();
    until("the oversized job", || order.lock().unwrap().len() == 1);
    pool.submit("bg", JobSpec::new(1), gated(&order, "small", &hold)).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(order.lock().unwrap().len(), 1, "nothing else starts while it holds the budget");
    open(&hold);
    until("the small job", || order.lock().unwrap().len() == 2);
}

#[test]
fn scenario_4_cancel_before_start_never_applies_and_promote_jumps_the_queue() {
    let pool = pool(1, &[kind("bg", Class::Background, 8)]);
    let (order, gate, blocker) = (Arc::new(Mutex::new(Vec::new())), latch(), latch());
    pool.submit("bg", JobSpec::new(0), gated(&order, "blocker", &blocker)).unwrap();
    until("the blocker", || order.lock().unwrap().len() == 1);
    let ids: Vec<JobId> = ["b1", "b2", "b3"]
        .iter()
        .map(|n| pool.submit("bg", JobSpec::new(0), gated(&order, n, &gate)).unwrap())
        .collect();
    assert!(pool.cancel(ids[0]));
    assert!(pool.promote(ids[2], Class::Visible));
    assert!(!pool.promote(ids[2], Class::Background), "a class cannot be lowered");
    assert!(!pool.promote(ids[1], Class::Background), "nor raised to where it is");
    open(&blocker);
    open(&gate);
    let done = drain(&pool, "bg", 3);
    let started = order.lock().unwrap().clone();
    assert_eq!(started, ["blocker", "b3", "b2"], "b1 never started");
    assert_eq!(done.len(), 3, "the blocker, b3 and b2 apply; b1 does not");
    assert!(done.iter().all(|f| f.id != ids[0]));
    let k = &pool.kind_reports()[0];
    assert_eq!((k.cancelled, pool.pending("bg")), (1, 0));
}

#[test]
fn scenario_5_a_panicking_job_fails_alone_and_its_worker_takes_the_next() {
    let pool = pool(1, &[kind("bg", Class::Background, 1)]);
    let bad = pool.submit("bg", JobSpec::new(0), |_: &JobCtx| -> &'static str { panic!("a job's panic is the job's") });
    let good = pool.submit("bg", JobSpec::new(0), |_: &JobCtx| "ok");
    let (bad, good) = (bad.unwrap(), good.unwrap());
    let done = drain(&pool, "bg", 2);
    let by_id = |id: JobId| done.iter().find(|f| f.id == id).unwrap();
    assert_eq!(by_id(bad).outcome, Outcome::Failed);
    assert_eq!(by_id(good).outcome, Outcome::Done("ok"));
    let k = &pool.kind_reports()[0];
    assert_eq!((k.failed, k.finished), (1, 1));
}

#[test]
fn scenario_9_the_worker_count_follows_the_rule_and_an_undeclared_kind_is_refused() {
    for (parallelism, workers) in [(1, 1), (2, 1), (3, 1), (4, 2), (8, 4), (32, 16)] {
        assert_eq!(worker_count(parallelism), workers, "parallelism {parallelism}");
    }
    let pool = pool(3, &[kind("bg", Class::Background, 1)]);
    assert_eq!(pool.workers(), 3);
    assert!(pool.status_lines()[0].contains("workers=3") && pool.status_lines()[0].contains(WORKER_RULE));
    let refused = pool.submit("nope", JobSpec::new(0), |_: &JobCtx| ());
    assert_eq!(refused.unwrap_err(), SubmitError::UndeclaredKind("nope".into()));
    assert_eq!(pool.pending_any(), 0, "a refused job leaves nothing behind");
}

#[test]
fn the_engine_declares_the_legacy_mask_kind() {
    let pool = WorkerPool::new(PoolConfig::engine());
    assert!(pool.submit(LEGACY_MASK, JobSpec::new(0), |_: &JobCtx| ()).is_ok());
    assert_eq!(pool.workers(), half_parallelism());
}

#[test]
fn scenario_10_a_kind_cap_of_one_runs_one_at_a_time() {
    let pool = pool(4, &[kind("one", Class::Background, 1)]);
    let (now, high) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    for _ in 0..3 {
        let (now, high) = (Arc::clone(&now), Arc::clone(&high));
        pool.submit("one", JobSpec::new(0), move |_: &JobCtx| {
            let n = now.fetch_add(1, SeqCst) + 1;
            high.fetch_max(n, SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            now.fetch_sub(1, SeqCst);
        })
        .unwrap();
    }
    until("all three", || {
        pool.apply("one", |_: Finished<()>| {});
        pool.pending("one") == 0
    });
    assert_eq!(high.load(SeqCst), 1);
}

#[test]
fn scenario_11_results_apply_on_the_owning_thread_and_an_unwanted_one_is_dropped() {
    let pool = pool(2, &[kind("bg", Class::Background, 4)]);
    let ran_on = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&ran_on);
    pool.submit("bg", JobSpec::new(0).keyed("k"), move |_: &JobCtx| {
        *seen.lock().unwrap() = Some(std::thread::current().id());
        7u32
    })
    .unwrap();
    let wanted = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&wanted);
    pool.submit("bg", JobSpec::new(0).keyed("gone").wanted(move || flag.load(SeqCst)), |_: &JobCtx| 8u32).unwrap();
    wanted.store(false, SeqCst);
    let owner = std::thread::current().id();
    let mut applied = Vec::new();
    until("both to land", || {
        pool.apply("bg", |f: Finished<u32>| {
            assert_eq!(std::thread::current().id(), owner, "apply runs on the calling thread");
            applied.push((f.key.clone(), f.outcome));
        });
        pool.pending("bg") == 0
    });
    assert_eq!(applied, [(Some("k".to_string()), Outcome::Done(7))], "only the wanted result applies");
    assert_ne!(*ran_on.lock().unwrap(), Some(std::thread::current().id()), "the job ran on a worker");
    let k = &pool.kind_reports()[0];
    assert_eq!((k.applied, k.dropped), (1, 1));
}

#[test]
fn a_keyed_submit_returns_the_job_already_held_until_it_is_applied() {
    let pool = pool(1, &[kind("bg", Class::Background, 1)]);
    let hold = latch();
    let order = Arc::new(Mutex::new(Vec::new()));
    let first = pool.submit("bg", JobSpec::new(0).keyed("same"), gated(&order, "first", &hold)).unwrap();
    let second = pool.submit("bg", JobSpec::new(0).keyed("same"), gated(&order, "second", &hold)).unwrap();
    assert_eq!(first, second);
    assert!(pool.holds("bg", "same"));
    open(&hold);
    drain(&pool, "bg", 1);
    assert!(!pool.holds("bg", "same"), "applying releases the key");
    assert_eq!(*order.lock().unwrap(), ["first"], "the second submit never queued a job");
}

#[test]
fn apply_hands_over_at_most_the_kinds_budget_per_call() {
    let mut spec = kind("bg", Class::Background, 4);
    spec.apply_budget = 2;
    let pool = pool(2, &[spec]);
    for _ in 0..5 {
        pool.submit("bg", JobSpec::new(0), |_: &JobCtx| ()).unwrap();
    }
    until("all five to finish", || pool.kind_reports()[0].parked == 5);
    assert_eq!(pool.apply("bg", |_: Finished<()>| {}), 2);
    assert_eq!(pool.apply("bg", |_: Finished<()>| {}), 2);
    assert_eq!(pool.apply("bg", |_: Finished<()>| {}), 1);
}

#[test]
fn a_running_job_sees_its_cancel_and_its_result_is_dropped() {
    let pool = pool(1, &[kind("bg", Class::Background, 1)]);
    let (tx, rx) = mpsc::channel();
    let id = pool
        .submit("bg", JobSpec::new(0), move |ctx: &JobCtx| {
            tx.send(()).unwrap();
            until("the cancel", || ctx.cancelled());
        })
        .unwrap();
    rx.recv_timeout(SPIN).unwrap();
    assert!(pool.cancel(id));
    until("the job to end", || pool.pending("bg") == 0);
    assert_eq!(pool.apply("bg", |_: Finished<()>| panic!("a cancelled job must not apply")), 0);
    assert_eq!(pool.kind_reports()[0].cancelled, 1);
}

#[test]
fn scenario_12_the_report_lists_classes_kinds_and_the_bench_tokens() {
    let pool = pool(2, &[kind("bg", Class::Background, 2)]);
    pool.submit("bg", JobSpec::new(10), |_: &JobCtx| std::thread::sleep(Duration::from_millis(5))).unwrap();
    until("it to finish", || pool.kind_reports()[0].finished == 1);
    let lines = pool.status_lines();
    // WKP-OBS-001: every figure for every class and for every kind, not split between them.
    let rows: Vec<&String> = lines.iter().filter(|l| l.starts_with("class ") || l.starts_with("kind ")).collect();
    assert_eq!(rows.len(), 4, "three classes and one kind: {lines:?}");
    for row in rows {
        for field in [
            "queued=", "running=", "finished=", "applied=", "cancelled=", "failed=", "dropped=", "wait_p50=",
            "wait_max=", "run_p50=", "run_max=", "running_age=", "held=", "held_max=",
        ] {
            assert!(row.contains(field), "`{field}` missing from: {row}");
        }
    }
    for report in [&pool.kind_reports()[0], &pool.class_reports()[Class::Background as usize]] {
        assert_eq!((report.finished, report.held, report.held_max), (1, 0, 10), "{}", report.name);
        assert!(report.run_max >= Duration::from_millis(5), "{}", report.name);
        assert_eq!(report.run_p50, report.run_max, "one run is its own median: {}", report.name);
    }
    let tokens = pool.bench_tokens();
    assert!(tokens.starts_with("workers=2 wait_max_ms="), "{tokens}");
}

/// PRD §8 "threads busy": the share of the workers each class held, over the frames sampled.
#[test]
fn threads_busy_averages_the_frames_sampled() {
    let pool = pool(2, &[kind("bg", Class::Background, 2)]);
    let (order, hold) = (Arc::new(Mutex::new(Vec::new())), latch());
    pool.sample_busy();
    pool.submit("bg", JobSpec::new(0), gated(&order, "only", &hold)).unwrap();
    until("it to start", || order.lock().unwrap().len() == 1);
    pool.sample_busy();
    open(&hold);
    // One of two workers, in one of two frames.
    let row = pool.status_lines().into_iter().find(|l| l.starts_with("class background")).unwrap();
    assert!(row.contains("busy_mean=25.00% busy_max=1/2"), "{row}");
    assert!(pool.status_lines()[0].contains("frames_sampled=2"));
}

/// WKP-OBS-003: the bound is the configuration's, not a constant.
#[test]
fn the_long_wait_warning_follows_the_configured_bound() {
    for (bound, warns) in [(Duration::ZERO, true), (Duration::from_secs(3600), false)] {
        let pool = WorkerPool::new(PoolConfig { wait_warn: bound, kinds: vec![kind("bg", Class::Background, 1)], ..PoolConfig::engine() });
        pool.submit("bg", JobSpec::new(0), |_: &JobCtx| ()).unwrap();
        until("it to finish", || pool.kind_reports()[0].finished == 1);
        assert_eq!(pool.shared.lock().kinds[0].warned, warns, "{bound:?}");
    }
}

#[test]
fn a_promoted_job_is_counted_under_the_class_it_ran_in() {
    let pool = pool(1, &[kind("bg", Class::Background, 8)]);
    let (order, blocker) = (Arc::new(Mutex::new(Vec::new())), latch());
    pool.submit("bg", JobSpec::new(0), gated(&order, "blocker", &blocker)).unwrap();
    until("the blocker", || order.lock().unwrap().len() == 1);
    let id = pool.submit("bg", JobSpec::new(7), |_: &JobCtx| "p").unwrap();
    assert!(pool.promote(id, Class::Visible));
    open(&blocker);
    until("both to finish", || pool.kind_reports()[0].finished == 2);
    let classes = pool.class_reports();
    let (visible, background) = (&classes[Class::Visible as usize], &classes[Class::Background as usize]);
    assert_eq!((visible.finished, visible.held_max, visible.parked), (1, 7, 1));
    assert_eq!((background.finished, background.held_max, background.parked), (1, 0, 1));
    assert_eq!(pool.kind_reports()[0].held_max, 7);
}

#[test]
fn a_spawned_job_delivers_for_itself_and_leaves_the_pool() {
    let pool = pool(2, &[kind("bg", Class::Background, 2)]);
    let (tx, rx) = mpsc::channel();
    pool.spawn("bg", JobSpec::new(9), move |_| tx.send(5u32).unwrap()).unwrap();
    assert_eq!(rx.recv_timeout(SPIN), Ok(5));
    until("the job to leave", || pool.pending_any() == 0);
    assert_eq!(pool.apply("bg", |_: Finished<()>| panic!("a spawned job has no apply site")), 0);
    let k = &pool.kind_reports()[0];
    assert_eq!((k.finished, k.applied, k.parked, k.held, k.held_max), (1, 0, 0, 0, 9));
}

#[test]
fn a_panicking_spawned_job_disconnects_its_channel_and_the_pool_goes_on() {
    let pool = pool(1, &[kind("bg", Class::Background, 1)]);
    let (tx, rx) = mpsc::channel::<u32>();
    pool.spawn("bg", JobSpec::new(0), move |_| {
        let _held = tx;
        panic!("a job's panic is the job's")
    })
    .unwrap();
    assert_eq!(rx.recv_timeout(SPIN), Err(mpsc::RecvTimeoutError::Disconnected));
    until("the job to leave", || pool.pending_any() == 0);
    assert_eq!(pool.kind_reports()[0].failed, 1);
}

/// A coordinator waiting for jobs the pool will never run must wake: dropping
/// the pool drops their closures, and nothing is accepted afterwards.
#[test]
fn dropping_the_pool_drops_queued_jobs_and_refuses_new_ones() {
    let pool = pool(1, &[kind("bg", Class::Background, 1)]);
    let handle = (*pool).clone();
    let (order, hold) = (Arc::new(Mutex::new(Vec::new())), latch());
    pool.submit("bg", JobSpec::new(0), gated(&order, "running", &hold)).unwrap();
    until("the running job", || order.lock().unwrap().len() == 1);
    let (tx, rx) = mpsc::channel::<u32>();
    pool.spawn("bg", JobSpec::new(0), move |_| tx.send(1).unwrap()).unwrap();

    let dropping = std::thread::spawn(move || drop(pool));
    assert_eq!(rx.recv_timeout(SPIN), Err(mpsc::RecvTimeoutError::Disconnected), "the queued job is dropped unrun");
    open(&hold);
    dropping.join().unwrap();
    assert_eq!(handle.spawn("bg", JobSpec::new(0), |_| {}).unwrap_err(), SubmitError::ShutDown);
    assert_eq!(handle.kind_reports()[0].cancelled, 1);
}

#[test]
fn a_coordinator_is_reported_while_it_runs_and_not_counted_as_a_worker() {
    let pool = pool(2, &[kind("bg", Class::Background, 2)]);
    let (release, held) = mpsc::channel::<()>();
    let thread = pool
        .spawn_coordinator("byro-test-coordinator", move |jobs| {
            let (tx, rx) = mpsc::channel();
            jobs.spawn("bg", JobSpec::new(0), move |_| tx.send(()).unwrap()).unwrap();
            rx.recv_timeout(SPIN).unwrap();
            let _ = held.recv();
        })
        .unwrap();
    let listed = |pool: &WorkerPool| pool.status_lines().iter().any(|l| l.starts_with("coordinator byro-test-coordinator"));
    until("the coordinator to be listed", || listed(&pool));
    assert_eq!(pool.workers(), 2);
    release.send(()).unwrap();
    thread.join().unwrap();
    assert!(!listed(&pool), "a thread that ended is not listed");
}

/// Scenario 6 (WKP-G-001): no production source outside this module builds a
/// thread pool or a background thread, but the listed exceptions.
/// `thread::scope` is not a needle: it joins before its caller goes on, so it
/// leaves no background thread. `docs/engine/worker-pool-census.md` records
/// those sites.
#[test]
fn scenario_6_nothing_else_builds_a_pool_or_a_background_thread() {
    use byroredux_core::source_scan::{function_text, rust_files, strip_comments, strip_test_modules};
    // WKP-NG-003: they own a device or a socket and block on it.
    const EXCEPTIONS: [&str; 2] = ["crates/video/src/lib.rs", "crates/debug-server/src/listener.rs"];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    rust_files(&root.join("byroredux/src"), &mut files);
    for krate in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        rust_files(&krate.path().join("src"), &mut files);
    }
    assert!(files.len() > 500, "the walk found the workspace's sources, not {}", files.len());
    let mut found = Vec::new();
    for file in files {
        let name = file.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let is_test = name.contains("/tests/") || name.ends_with("_tests.rs") || name.ends_with("/tests.rs");
        if is_test || name.starts_with("byroredux/src/worker_pool/") {
            continue;
        }
        let mut code = strip_test_modules(&std::fs::read_to_string(&file).unwrap());
        // A `#[cfg(test)]` function outside any test module, which the stripper keeps.
        if name == "crates/core/src/ecs/lock_tracker.rs" {
            code = code.replace(function_text(&code, "fn poison_for_tests"), "");
        }
        let code = strip_comments(&code);
        if ["ThreadPoolBuilder", "thread::Builder", "thread::spawn"].iter().any(|site| code.contains(site)) {
            found.push(name);
        }
    }
    found.sort();
    let mut expected = EXCEPTIONS.map(String::from).to_vec();
    expected.sort();
    assert_eq!(found, expected, "a new thread belongs on the worker pool, or in the exceptions with its reason");
}
