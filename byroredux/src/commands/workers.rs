//! `workers.status` — the engine worker pool (PRD worker-pool, WKP-OBS-001).

use super::shared::*;
use crate::worker_pool::WorkerPool;

pub(crate) struct WorkersStatusCommand;
impl ConsoleCommand for WorkersStatusCommand {
    fn name(&self) -> &str {
        "workers.status"
    }
    fn description(&self) -> &str {
        "The worker pool: worker count and rule, then per class and per kind queued, running, finished, applied, cancelled, failed, dropped, waits and longest run (WKP-OBS-001)"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        match world.try_resource::<WorkerPool>() {
            Some(pool) => CommandOutput::lines(pool.status_lines()),
            None => CommandOutput::line("no worker pool"),
        }
    }
}
