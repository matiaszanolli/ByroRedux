//! What `workers.status` and the bench line say about the pool (WKP-OBS-001, -002, design §9).

use super::{Class, WorkerPool, WORKER_RULE};
use std::time::Duration;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// One kind's counters at a moment, for the report and the tests.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KindReport {
    pub(crate) name: &'static str,
    pub(crate) class: Class,
    pub(crate) queued: usize,
    pub(crate) running: usize,
    pub(crate) parked: usize,
    pub(crate) submitted: u64,
    pub(crate) finished: u64,
    pub(crate) failed: u64,
    pub(crate) cancelled: u64,
    pub(crate) dropped: u64,
    pub(crate) applied: u64,
    pub(crate) wait_p50: Duration,
    pub(crate) wait_max: Duration,
    pub(crate) run_max: Duration,
    /// How long the longest-running job has run so far (WKP-PRIO-005).
    pub(crate) running_age: Duration,
}

/// One class's queue and bytes at a moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClassReport {
    pub(crate) class: Class,
    pub(crate) queued: usize,
    pub(crate) running: usize,
    pub(crate) held: u64,
    pub(crate) held_max: u64,
    pub(crate) budget: u64,
}

impl WorkerPool {
    pub(crate) fn kind_reports(&self) -> Vec<KindReport> {
        let st = self.shared.lock();
        st.kinds
            .iter()
            .enumerate()
            .map(|(index, k)| {
                let mut waits: Vec<Duration> = k.stats.waits.iter().copied().collect();
                waits.sort();
                KindReport {
                    name: k.spec.name,
                    class: k.spec.class,
                    queued: st.queues.iter().flatten().filter(|q| q.kind == index).count(),
                    running: k.running,
                    parked: k.parked.len(),
                    submitted: k.stats.submitted,
                    finished: k.stats.finished,
                    failed: k.stats.failed,
                    cancelled: k.stats.cancelled,
                    dropped: k.stats.dropped,
                    applied: k.stats.applied,
                    wait_p50: waits.get(waits.len() / 2).copied().unwrap_or_default(),
                    wait_max: k.stats.wait_max,
                    run_max: k.stats.run_max,
                    running_age: k.started.iter().map(|(_, at)| at.elapsed()).max().unwrap_or_default(),
                }
            })
            .collect()
    }

    pub(crate) fn class_reports(&self) -> Vec<ClassReport> {
        let st = self.shared.lock();
        Class::ALL
            .iter()
            .map(|&class| {
                let c = class as usize;
                ClassReport {
                    class,
                    queued: st.queues[c].len(),
                    running: st.running[c],
                    held: st.held[c],
                    held_max: st.held_max[c],
                    budget: self.shared.cfg.class_budgets[c],
                }
            })
            .collect()
    }

    /// The largest time any job waited between submit and start, over the session.
    pub(crate) fn wait_max(&self) -> Duration {
        self.shared.lock().kinds.iter().map(|k| k.stats.wait_max).max().unwrap_or_default()
    }

    /// `workers.status`: the worker count and its rule, one line per class, one per kind.
    pub(crate) fn status_lines(&self) -> Vec<String> {
        let workers = self.workers();
        let reserve = if workers >= 2 { "worker 0 takes Visible only" } else { "none (one worker)" };
        let mut lines = vec![format!("workers={workers} rule=\"{WORKER_RULE}\" reserve: {reserve}")];
        for c in self.class_reports() {
            lines.push(format!(
                "class {:<10} queued={} running={} held={}B held_max={}B budget={}B",
                c.class.name(),
                c.queued,
                c.running,
                c.held,
                c.held_max,
                c.budget
            ));
        }
        for k in self.kind_reports() {
            lines.push(format!(
                "kind {:<12} class={} queued={} running={} finished={} applied={} cancelled={} failed={} dropped={} \
                 wait_p50={:.2}ms wait_max={:.2}ms run_max={:.2}ms running_age={:.2}ms",
                k.name,
                k.class.name(),
                k.queued,
                k.running,
                k.finished,
                k.applied,
                k.cancelled,
                k.failed,
                k.dropped,
                ms(k.wait_p50),
                ms(k.wait_max),
                ms(k.run_max),
                ms(k.running_age)
            ));
        }
        lines
    }

    /// The tokens the bench line appends (WKP-OBS-002).
    pub(crate) fn bench_tokens(&self) -> String {
        format!("workers={} wait_max_ms={:.2}", self.workers(), ms(self.wait_max()))
    }
}
