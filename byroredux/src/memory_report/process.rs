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
