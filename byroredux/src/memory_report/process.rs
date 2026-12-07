//! The process's own memory figures, read from `/proc/self/status`.

/// Resident, peak resident and swapped bytes of this process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProcessMemory {
    /// `VmRSS`.
    pub(crate) rss: u64,
    /// `VmHWM`, the resident high-water mark since the process started.
    pub(crate) peak_rss: u64,
    /// `VmSwap`. Session growth counts it beside `rss` (PRD §2), because a
    /// process that is partly swapped out reads low on `rss` alone.
    pub(crate) swap: u64,
}

impl ProcessMemory {
    /// Read the current figures. `None` where `/proc` is absent (not Linux).
    pub(crate) fn read() -> Option<Self> {
        Self::parse(&std::fs::read_to_string("/proc/self/status").ok()?)
    }

    /// Parse the text of `/proc/<pid>/status`, whose memory fields are in kB.
    /// `VmSwap` reads as zero when absent (a kernel without swap accounting).
    pub(crate) fn parse(status: &str) -> Option<Self> {
        let field = |name: &str| {
            status.lines().find_map(|line| {
                let kib = line.strip_prefix(name)?.strip_prefix(':')?.trim();
                kib.strip_suffix("kB")?.trim().parse::<u64>().ok()
            })
        };
        Some(Self {
            rss: field("VmRSS")? * 1024,
            peak_rss: field("VmHWM")? * 1024,
            swap: field("VmSwap").unwrap_or(0) * 1024,
        })
    }
}

/// How far the process's resident set rose above where it stood, at its highest, while `work` ran:
/// what the worker pool's job footprints are measured with. It reads process-wide figures, so a test
/// that calls it is `#[ignore]`d and run alone.
#[cfg(test)]
pub(crate) fn peak_growth<T>(work: impl FnOnce() -> T) -> (T, u64) {
    // Writing 5 to clear_refs resets the peak to the current size, so what built the job's input
    // does not hide the job's own peak.
    std::fs::write("/proc/self/clear_refs", "5").expect("reset VmHWM");
    let before = ProcessMemory::read().expect("/proc/self/status").rss;
    let out = work();
    let peak = ProcessMemory::read().expect("/proc/self/status").peak_rss;
    (out, peak.saturating_sub(before))
}
