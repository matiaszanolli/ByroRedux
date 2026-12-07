//! What `workers.status` and the bench line say about the pool (WKP-OBS-001, -002, design §9).

use super::{Class, Phase, PoolHandle, Stats, WORKER_RULE};
use std::collections::VecDeque;
use std::time::Duration;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn p50(ring: &VecDeque<Duration>) -> Duration {
    let mut sorted: Vec<Duration> = ring.iter().copied().collect();
    sorted.sort();
    sorted.get(sorted.len() / 2).copied().unwrap_or_default()
}

/// One kind's or one class's figures at a moment. WKP-OBS-001 asks for every one of them per class
/// and per kind, so both rows are this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) name: &'static str,
    /// A kind row's declared class; a class row's own.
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
    pub(crate) run_p50: Duration,
    pub(crate) run_max: Duration,
    /// How long the longest-running job has run so far (WKP-PRIO-005).
    pub(crate) running_age: Duration,
    /// Footprint bytes of the running jobs, and the most at once over the session.
    pub(crate) held: u64,
    pub(crate) held_max: u64,
}

impl Report {
    /// A row with the counters of `stats` and nothing queued or running.
    fn of(name: &'static str, class: Class, stats: &Stats) -> Self {
        Self {
            name,
            class,
            queued: 0,
            running: 0,
            parked: 0,
            submitted: stats.submitted,
            finished: stats.finished,
            failed: stats.failed,
            cancelled: stats.cancelled,
            dropped: stats.dropped,
            applied: stats.applied,
            wait_p50: p50(&stats.waits),
            wait_max: stats.wait_max,
            run_p50: p50(&stats.runs),
            run_max: stats.run_max,
            running_age: Duration::ZERO,
            held: 0,
            held_max: 0,
        }
    }

    fn figures(&self) -> String {
        format!(
            "queued={} running={} finished={} applied={} cancelled={} failed={} dropped={} \
             wait_p50={:.2}ms wait_max={:.2}ms run_p50={:.2}ms run_max={:.2}ms running_age={:.2}ms held={}B held_max={}B",
            self.queued,
            self.running,
            self.finished,
            self.applied,
            self.cancelled,
            self.failed,
            self.dropped,
            ms(self.wait_p50),
            ms(self.wait_max),
            ms(self.run_p50),
            ms(self.run_max),
            ms(self.running_age),
            self.held,
            self.held_max
        )
    }
}

impl PoolHandle {
    pub(crate) fn kind_reports(&self) -> Vec<Report> {
        let st = self.shared.lock();
        st.kinds
            .iter()
            .enumerate()
            .map(|(index, k)| Report {
                queued: st.queues.iter().flatten().filter(|q| q.kind == index).count(),
                running: k.running,
                parked: k.parked.len(),
                running_age: k.started.iter().map(|(_, at)| at.elapsed()).max().unwrap_or_default(),
                held: k.held,
                held_max: k.held_max,
                ..Report::of(k.spec.name, k.spec.class, &k.stats)
            })
            .collect()
    }

    pub(crate) fn class_reports(&self) -> Vec<Report> {
        let st = self.shared.lock();
        Class::ALL
            .iter()
            .map(|&class| {
                let c = class as usize;
                Report {
                    queued: st.queues[c].len(),
                    running: st.running[c],
                    parked: st.jobs.values().filter(|r| r.class == class && r.phase == Phase::Parked).count(),
                    running_age: st
                        .kinds
                        .iter()
                        .flat_map(|k| &k.started)
                        .filter(|(id, _)| st.jobs.get(id).is_some_and(|r| r.class == class))
                        .map(|(_, at)| at.elapsed())
                        .max()
                        .unwrap_or_default(),
                    held: st.held[c],
                    held_max: st.held_max[c],
                    ..Report::of(class.name(), class, &st.class_stats[c])
                }
            })
            .collect()
    }

    /// The largest time any job waited between submit and start, over the session.
    pub(crate) fn wait_max(&self) -> Duration {
        self.shared.lock().kinds.iter().map(|k| k.stats.wait_max).max().unwrap_or_default()
    }

    /// `workers.status`: the worker count and its rule, one line per class (with its limits and how
    /// busy it kept the workers), one per kind, one per coordinator thread.
    pub(crate) fn status_lines(&self) -> Vec<String> {
        let workers = self.workers();
        let reserve = if workers >= 2 { "worker 0 takes Visible only" } else { "none (one worker)" };
        let cfg = self.config();
        let busy = self.shared.lock().busy;
        let mut lines = vec![format!(
            "workers={workers} rule=\"{WORKER_RULE}\" reserve: {reserve} wait_warn_ms={} frames_sampled={}",
            cfg.wait_warn.as_millis(),
            busy.frames
        )];
        for c in self.class_reports() {
            let at = c.class as usize;
            // Workers running a job of this class ÷ workers, over the frames sampled.
            let mean = 100.0 * busy.sum[at] as f64 / (busy.frames.max(1) * workers as u64) as f64;
            lines.push(format!(
                "class {:<10} {} budget={}B cap={} busy_mean={mean:.2}% busy_max={}/{workers}",
                c.name,
                c.figures(),
                cfg.class_budgets[at],
                cfg.class_caps[at],
                busy.max[at]
            ));
        }
        for k in self.kind_reports() {
            lines.push(format!("kind {:<16} class={} {}", k.name, k.class.name(), k.figures()));
        }
        for name in &self.shared.lock().coordinators {
            lines.push(format!("coordinator {name} (not counted among the workers)"));
        }
        lines
    }

    /// The tokens the bench line appends (WKP-OBS-002).
    pub(crate) fn bench_tokens(&self) -> String {
        format!("workers={} wait_max_ms={:.2}", self.workers(), ms(self.wait_max()))
    }
}
