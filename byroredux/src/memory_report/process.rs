//! The process's own memory figures: host memory from `/proc/self/status`, and
//! device memory from NVML.

use std::sync::OnceLock;

use nvml_wrapper::enums::device::UsedGpuMemory;
use nvml_wrapper::struct_wrappers::device::ProcessInfo;
use nvml_wrapper::Nvml;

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

/// This process's device memory as NVML reports it per process: the PRD's
/// process VRAM (§2), the figure `mem-residency.sh` reads with
/// `nvidia-smi -q -d PIDS`. Summed over the devices that list the process.
/// `None` without NVML (no NVIDIA driver) or where it does not account memory
/// per process (Windows under WDDM reports it unavailable). NVML is opened on
/// the first call and kept; each call lists the devices' processes, so it is
/// for a report or a load mark, not a frame.
pub(crate) fn process_vram() -> Option<u64> {
    static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
    let nvml = NVML.get_or_init(|| Nvml::init().ok()).as_ref()?;
    let pid = std::process::id();
    let mut total = None;
    for index in 0..nvml.device_count().ok()? {
        let Ok(device) = nvml.device_by_index(index) else {
            continue;
        };
        let graphics = device.running_graphics_processes().unwrap_or_default();
        let compute = device.running_compute_processes().unwrap_or_default();
        if let Some(bytes) = used_by(pid, &graphics, &compute) {
            *total.get_or_insert(0) += bytes;
        }
    }
    total
}

/// The bytes one device charges to `pid`. A process that both draws and
/// computes is listed in both lists with the same memory, so the larger entry
/// is taken, never the sum.
pub(crate) fn used_by(pid: u32, graphics: &[ProcessInfo], compute: &[ProcessInfo]) -> Option<u64> {
    graphics
        .iter()
        .chain(compute)
        .filter(|info| info.pid == pid)
        .filter_map(|info| match info.used_gpu_memory {
            UsedGpuMemory::Used(bytes) => Some(bytes),
            UsedGpuMemory::Unavailable => None,
        })
        .max()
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
