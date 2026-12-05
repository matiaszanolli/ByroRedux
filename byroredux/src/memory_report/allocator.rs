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

/// Why a return was asked for; printed in its log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReturnPoint {
    InteriorLoad,
    ExteriorInitialLoad,
    ExteriorSettled,
}

impl ReturnPoint {
    fn label(self) -> &'static str {
        match self {
            Self::InteriorLoad => "interior load",
            Self::ExteriorInitialLoad => "exterior initial load",
            Self::ExteriorSettled => "exterior full detail settled",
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

static RETURN_IN_FLIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_RETURN: std::sync::Mutex<Option<ReturnRecord>> = std::sync::Mutex::new(None);

/// `BYROREDUX_ALLOC_RETURN=0` turns the return off, for the A11 control.
fn returns_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("BYROREDUX_ALLOC_RETURN").map_or(true, |v| v.trim() != "0")
    })
}

/// MRS-ALC-001 — ask the allocator to return free memory, on a worker thread,
/// after a completed load. Logs the call's duration and the RSS it released
/// (MRS-ALC-002). Skipped off glibc, under `dhat-heap` (whose profile would
/// count the worker), with `BYROREDUX_ALLOC_RETURN=0`, and while an earlier
/// return is still running.
///
/// The worker narrows the stall but does not remove it: glibc's `malloc_trim`
/// holds each arena's lock while it releases that arena's pages, and an
/// allocation on the frame thread waits for its own arena.
pub(crate) fn return_free_memory(point: ReturnPoint) {
    use std::sync::atomic::Ordering;
    if cfg!(feature = "dhat-heap")
        || !cfg!(all(target_os = "linux", target_env = "gnu"))
        || !returns_enabled()
        || RETURN_IN_FLIGHT.swap(true, Ordering::AcqRel)
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("alloc-return".into())
        .spawn(move || {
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
            RETURN_IN_FLIGHT.store(false, Ordering::Release);
        });
    if let Err(error) = spawned {
        log::warn!("Allocator return ({}): worker did not start: {error}", point.label());
        RETURN_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// The last finished return, if any.
pub(crate) fn last_return() -> Option<ReturnRecord> {
    *LAST_RETURN.lock().unwrap_or_else(|e| e.into_inner())
}
