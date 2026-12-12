//! What the C allocator holds, and asking it to give memory back.
//!
//! Only glibc is wired: `mallinfo2` (glibc 2.33) for the byte counts and
//! `malloc_trim` for the return. Elsewhere both read as unavailable.

/// The allocator's own byte counts, summed over every arena.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AllocatorStats {
    /// Bytes the allocator holds in free chunks (`fordblks`). It counts free
    /// chunk space whether or not its pages were already released, so after a
    /// trim it overstates what is resident.
    pub(crate) free: u64,
    /// Bytes handed out and not freed: `uordblks + hblkhd` (arena chunks plus
    /// `mmap`ped blocks).
    pub(crate) in_use: u64,
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod glibc {
    /// `struct mallinfo2` from `<malloc.h>`: ten `size_t` fields in this order.
    #[repr(C)]
    pub(super) struct Mallinfo2 {
        pub(super) arena: usize,
        pub(super) ordblks: usize,
        pub(super) smblks: usize,
        pub(super) hblks: usize,
        pub(super) hblkhd: usize,
        pub(super) usmblks: usize,
        pub(super) fsmblks: usize,
        pub(super) uordblks: usize,
        pub(super) fordblks: usize,
        pub(super) keepcost: usize,
    }

    unsafe extern "C" {
        pub(super) fn mallinfo2() -> Mallinfo2;
        pub(super) fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
}

/// Read the allocator's byte counts. `None` off glibc.
pub(crate) fn stats() -> Option<AllocatorStats> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `mallinfo2` takes no arguments and returns a plain struct by
        // value; it locks each arena itself while it sums them.
        let info = unsafe { glibc::mallinfo2() };
        Some(AllocatorStats {
            free: info.fordblks as u64,
            in_use: (info.uordblks + info.hblkhd) as u64,
        })
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        None
    }
}

/// Run `work` and return what it left allocated: the allocator's in-use bytes
/// after it less before, signed (negative when it freed more than it kept).
/// `None` off glibc. Every thread's allocations in the meantime count too, so
/// it is an estimate.
///
/// A `dhat-heap` build differences the profiler's live heap instead: the
/// profiler's own per-allocation bookkeeping goes through `malloc` as well, and
/// the in-use delta measured about twice the retained bytes there.
pub(crate) fn retained_by<R>(work: impl FnOnce() -> R) -> (R, Option<i64>) {
    let live_before = super::heap_profile::live_heap_bytes();
    let before = stats();
    let result = work();
    let retained = match (live_before, super::heap_profile::live_heap_bytes()) {
        (Some(before), Some(after)) => Some(after as i64 - before as i64),
        _ => before.zip(stats()).map(|(before, after)| after.in_use as i64 - before.in_use as i64),
    };
    (result, retained)
}

/// Ask the allocator to return free memory to the operating system, from every
/// arena. `Some(true)` when it released any, `None` off glibc.
pub(crate) fn trim() -> Option<bool> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `malloc_trim(0)` only releases pages the allocator holds
        // free; it takes each arena's lock while doing so.
        Some(unsafe { glibc::malloc_trim(0) } != 0)
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        None
    }
}

/// Why a return was asked for; printed in its log line. Both are loads the
/// player does not play through: a loading cover or the boot load hides them.
/// A11 (2026-12-05) measured returns after the streamed initial radius and
/// after each settled streaming batch raising the soak's worst frame by about
/// 9 ms, so play-time streaming does not return.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReturnPoint {
    InteriorLoad,
    /// The blocking part of an exterior load: the arrival cell, or the whole
    /// radius for benches and replays.
    ExteriorArrival,
}

impl ReturnPoint {
    fn label(self) -> &'static str {
        match self {
            Self::InteriorLoad => "interior load",
            Self::ExteriorArrival => "exterior arrival",
        }
    }
}

/// One finished return, for the `mem:` line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReturnRecord {
    pub(crate) duration_us: u64,
    /// RSS before less RSS after; negative when something else grew meanwhile.
    pub(crate) rss_drop: i64,
}

static LAST_RETURN: std::sync::Mutex<Option<ReturnRecord>> = std::sync::Mutex::new(None);

/// The return is on by default (MRS-ALC-004). It can be disabled with
/// `BYROREDUX_ALLOC_RETURN=0`. Every variant measured on 2026-12-05 raised
/// the FNV soak's worst frame by 7-12 ms, while the RSS still saved at the
/// end of a run was about 60 MiB (`memory-budget.md`).
fn returns_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("BYROREDUX_ALLOC_RETURN")
            .ok()
            .as_deref()
            .map(|v| v.trim() != "0")
            .unwrap_or(true)
    })
}

#[allow(dead_code)]
fn shader_cache_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| parse_enabled(std::env::var("BYROREDUX_SHADER_CACHE").ok().as_deref()))
}

fn parse_enabled(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// MRS-ALC-001 — ask the allocator to return free memory after a load behind a
/// cover (see [`ReturnPoint`]). Logs the call's duration and the RSS it
/// released (MRS-ALC-002). Runs only with `BYROREDUX_ALLOC_RETURN=1`, and never
/// off glibc or under `dhat-heap` (heap profiles are taken without it).
///
/// Runs on the calling thread, so the load absorbs it before the next frame.
/// glibc's `malloc_trim` holds each arena's lock while it releases that arena's
/// pages, and an allocation on the frame thread waits for its own arena; a
/// worker thread (the first build) let the 10-12 ms trim overlap the first
/// frames after the cover. Neither placement kept the worst frame in the
/// control's range, and the crossings that follow fault roughly half the
/// released pages back in within 30 s.
pub(crate) fn return_free_memory(point: ReturnPoint) {
    if cfg!(feature = "dhat-heap")
        || !cfg!(all(target_os = "linux", target_env = "gnu"))
        || !returns_enabled()
    {
        return;
    }
    let before = super::ProcessMemory::read().map(|p| p.rss);
    let started = std::time::Instant::now();
    let released = trim().unwrap_or(false);
    let elapsed = started.elapsed();
    let after = super::ProcessMemory::read().map(|p| p.rss);
    let rss_drop = before.zip(after).map_or(0, |(b, a)| b as i64 - a as i64);
    let record = ReturnRecord { duration_us: elapsed.as_micros() as u64, rss_drop };
    *LAST_RETURN.lock().unwrap_or_else(|e| e.into_inner()) = Some(record);
    log::info!(
        "Allocator return ({}): {:.2} ms, released={released}, rss_drop_mib={:.1}",
        point.label(),
        elapsed.as_secs_f64() * 1000.0,
        rss_drop as f64 / (1024.0 * 1024.0),
    );
}

/// The last finished return, if any.
pub(crate) fn last_return() -> Option<ReturnRecord> {
    *LAST_RETURN.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::parse_enabled;

    #[test]
    fn return_is_off_unless_asked_for() {
        assert!(!parse_enabled(None));
        assert!(!parse_enabled(Some("0")));
        assert!(!parse_enabled(Some("")));
        assert!(!parse_enabled(Some("yes")));
        assert!(parse_enabled(Some("1")));
        assert!(parse_enabled(Some(" 1\n")));
    }
}
