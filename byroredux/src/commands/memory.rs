//! `mem` — the `mem:` line on demand (Memory Residency PRD MRS-TEL-006).

use super::shared::*;

pub(crate) struct MemCommand;
impl ConsoleCommand for MemCommand {
    fn name(&self) -> &str {
        "mem"
    }
    fn description(&self) -> &str {
        "Process, allocator and per-owner memory, as the bench's `mem:` line (MRS-TEL-006)"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        CommandOutput::lines(vec![
            crate::memory_report::collect(world, None).line(),
            crate::memory_report::other::OtherParts::take(world).line(),
            crate::memory_report::other::CacheEntries::take(world).line(),
        ])
    }
}
