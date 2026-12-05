//! The `dhat-heap` build's heap profile (MRS-TEL-005).
//!
//! The profiler lives in a static rather than on `run`'s stack so the bench can
//! write it when the run reaches `bench-hold`: a profile written at exit shows
//! the load peak and the teardown, not the loaded scene. Without the feature
//! every call is a no-op.

#[cfg(feature = "dhat-heap")]
static PROFILER: std::sync::Mutex<Option<dhat::Profiler>> = std::sync::Mutex::new(None);

/// Writes the profile, if it has not been written yet, when dropped.
pub(crate) struct HeapProfileGuard;

impl Drop for HeapProfileGuard {
    fn drop(&mut self) {
        write_now();
    }
}

/// Start the profiler (with `dhat-heap`). Hold the guard for the whole run.
pub(crate) fn start() -> HeapProfileGuard {
    #[cfg(feature = "dhat-heap")]
    {
        *PROFILER.lock().unwrap_or_else(|e| e.into_inner()) = Some(dhat::Profiler::new_heap());
    }
    HeapProfileGuard
}

/// Write the profile now and stop profiling. `true` when this call wrote it;
/// `false` without the feature or once it is written.
pub(crate) fn write_now() -> bool {
    #[cfg(feature = "dhat-heap")]
    {
        // Dropping the profiler writes `dhat-heap.json`. Take it out of the
        // lock first: the write allocates, and the profiler must not be
        // reached through the lock while it does.
        let profiler = PROFILER.lock().unwrap_or_else(|e| e.into_inner()).take();
        let wrote = profiler.is_some();
        drop(profiler);
        wrote
    }
    #[cfg(not(feature = "dhat-heap"))]
    {
        false
    }
}

/// Live heap bytes, which only the `dhat-heap` build knows (MRS-TEL-003).
pub(crate) fn live_heap_bytes() -> Option<u64> {
    #[cfg(feature = "dhat-heap")]
    {
        let profiling = PROFILER.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        profiling.then(|| dhat::HeapStats::get().curr_bytes as u64)
    }
    #[cfg(not(feature = "dhat-heap"))]
    {
        None
    }
}
