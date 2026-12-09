//! Generic bookkeeping core shared by every NIF cache resource —
//! `cell_loader::NifImportRegistry` (flat-import / REFR placements,
//! #381) and `scene_import_cache::SceneImportCache` (hierarchical /
//! NPC spawn, #880).
//!
//! Both wrappers store `Arc<T>` (or `None` for negative-cached parse
//! failures) keyed by lowercased model path, track lifetime
//! hits/misses/parsed/failed counts, and expose telemetry accessors.
//! That shared shape is collected here so each wrapper can layer its
//! own extensions on top:
//!
//!   * `NifImportRegistry` adds LRU eviction (`BYRO_NIF_CACHE_MAX`,
//!     `access_tick`, `evictions`) + per-key animation-clip handle
//!     memoisation (`clip_handles`, #544 / #863) + the streaming
//!     snapshot path (#862).
//!   * `SceneImportCache` adds nothing but its own key (the lower-cased
//!     path): a per-NPC `pre_spawn_hook` runs on a private copy of the
//!     cached scene rather than bypassing the cache (head FaceGen morphs,
//!     #880).
//!
//! Only the bookkeeping core lives here — wrapper-specific machinery
//! (LRU eviction, clip handles, snapshot keys) stays in the wrappers
//! so this module's API surface stays small.

use std::collections::HashMap;
use std::sync::Arc;

/// Shared cache of `Arc<T>` keyed by lowercased model path. `None`
/// entries record a model that failed to parse (or had zero useful
/// geometry) so re-parses don't fire on every placement / NPC spawn.
pub(crate) struct ParsedNifCache<T> {
    /// Storage map. Public to the crate so the wrapper-level
    /// extensions (LRU eviction in `NifImportRegistry`, etc.) can do
    /// O(N) sweeps over keys without paying a method-dispatch
    /// indirection. Direct mutation of this field is discouraged
    /// outside the wrapper layer — the parsed/failed counters
    /// maintained by `insert` / `remove` would drift.
    pub(crate) cache: HashMap<String, Option<Arc<T>>>,
    hits: u64,
    misses: u64,
    /// Live count of `Some(_)` entries — mirrors
    /// `cache.values().filter(|v| v.is_some()).count()` for O(1)
    /// telemetry reads. Maintained in lockstep with `insert` /
    /// `remove`.
    parsed_count: u64,
    /// Live count of `None` entries (failed-parse negative cache).
    failed_count: u64,
}

impl<T> Default for ParsedNifCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> ParsedNifCache<T> {
    pub(crate) fn new() -> Self {
        Self {
            cache: HashMap::new(),
            hits: 0,
            misses: 0,
            parsed_count: 0,
            failed_count: 0,
        }
    }

    /// Bytes the cache holds: its keys, plus `entry_bytes` of each parsed
    /// entry and that entry's own size. The map's table is not counted. For
    /// the memory report (MRS-TEL-001), not a frame.
    pub(crate) fn heap_bytes(&self, entry_bytes: impl Fn(&T) -> usize) -> usize {
        self.cache
            .iter()
            .map(|(key, entry)| {
                key.capacity()
                    + entry
                        .as_deref()
                        .map_or(0, |value| std::mem::size_of::<T>() + entry_bytes(value))
            })
            .sum()
    }

    /// Call `visit` on every parsed entry. For the memory report, not a frame.
    pub(crate) fn for_each_entry(&self, mut visit: impl FnMut(&T)) {
        self.cache.values().filter_map(|entry| entry.as_deref()).for_each(&mut visit);
    }

    /// Read-only probe. Does NOT bump hit/miss counters — call
    /// [`Self::record_hit`] / [`Self::record_miss`] separately when
    /// the call site wants per-lookup tracking. Sites that batch
    /// their own counts (`load_references` end-of-cell commit at
    /// `cell_loader/references/complete.rs`) bypass tracking here and use
    /// [`Self::accumulate_hits`] / [`Self::accumulate_misses`] once
    /// at the commit point.
    pub(crate) fn get(&self, key: &str) -> Option<&Option<Arc<T>>> {
        self.cache.get(key)
    }

    /// Insert (or overwrite) an entry. Adjusts `parsed_count` /
    /// `failed_count` to keep them in lockstep with the new value's
    /// `Some(_)` / `None` shape. Does NOT do LRU eviction — that's
    /// the wrapper's responsibility (only `NifImportRegistry`
    /// supports LRU today).
    pub(crate) fn insert(&mut self, key: String, value: Option<Arc<T>>) {
        match (self.cache.get(&key), &value) {
            (None, Some(_)) => {
                self.parsed_count = self.parsed_count.saturating_add(1);
            }
            (None, None) => {
                self.failed_count = self.failed_count.saturating_add(1);
            }
            (Some(Some(_)), None) => {
                self.parsed_count = self.parsed_count.saturating_sub(1);
                self.failed_count = self.failed_count.saturating_add(1);
            }
            (Some(None), Some(_)) => {
                self.failed_count = self.failed_count.saturating_sub(1);
                self.parsed_count = self.parsed_count.saturating_add(1);
            }
            // Same-state overwrite: counts unchanged.
            (Some(Some(_)), Some(_)) | (Some(None), None) => {}
        }
        self.cache.insert(key, value);
    }

    /// Remove an entry — used by LRU eviction in
    /// `NifImportRegistry`. Returns the removed value so the wrapper
    /// can release any extension state (clip handles, in #863's
    /// case) before dropping it. Adjusts `parsed_count` /
    /// `failed_count` to match the post-remove state.
    pub(crate) fn remove(&mut self, key: &str) -> Option<Option<Arc<T>>> {
        let removed = self.cache.remove(key)?;
        match &removed {
            Some(_) => {
                self.parsed_count = self.parsed_count.saturating_sub(1);
            }
            None => {
                self.failed_count = self.failed_count.saturating_sub(1);
            }
        }
        Some(removed)
    }

    /// Per-call-site hit/miss tracking — bumps the lifetime counters
    /// by 1. Counterpart of [`Self::accumulate_hits`] for sites that
    /// commit per-lookup rather than batched.
    pub(crate) fn record_hit(&mut self) {
        self.hits = self.hits.saturating_add(1);
    }

    pub(crate) fn record_miss(&mut self) {
        self.misses = self.misses.saturating_add(1);
    }

    /// Batched-commit hit/miss accumulation — adds an entire
    /// per-call tally to the lifetime counters in one shot. Used by
    /// `cell_loader::load_references` which counts hits/misses
    /// inline across hundreds of REFR placements and commits the
    /// total under a single resource write lock at end-of-cell
    /// (#523).
    pub(crate) fn accumulate_hits(&mut self, n: u64) {
        self.hits = self.hits.saturating_add(n);
    }

    pub(crate) fn accumulate_misses(&mut self, n: u64) {
        self.misses = self.misses.saturating_add(n);
    }

    pub(crate) fn hits(&self) -> u64 {
        self.hits
    }

    pub(crate) fn misses(&self) -> u64 {
        self.misses
    }

    pub(crate) fn parsed_count(&self) -> u64 {
        self.parsed_count
    }

    pub(crate) fn failed_count(&self) -> u64 {
        self.failed_count
    }

    pub(crate) fn len(&self) -> usize {
        self.cache.len()
    }

    /// Hit rate as a percentage `[0, 100]`. `0.0` when no lookups
    /// have happened yet (avoid NaN).
    pub(crate) fn hit_rate_pct(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            100.0 * self.hits as f64 / total as f64
        }
    }

    /// Iterate over all keys (positive + negative entries). Used by
    /// `NifImportRegistry::snapshot_keys` (#862 streaming) — the
    /// streaming worker consults the snapshot to skip BSA-extract +
    /// parse for paths the main thread already holds.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &String> {
        self.cache.keys()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Insert with `None` only bumps `failed_count`; insert with
    /// `Some(_)` only bumps `parsed_count`. Same-state overwrite
    /// leaves both unchanged.
    #[test]
    fn insert_maintains_parsed_failed_counts() {
        let mut cache: ParsedNifCache<u32> = ParsedNifCache::new();
        cache.insert("a.nif".into(), Some(Arc::new(1)));
        assert_eq!(cache.parsed_count(), 1);
        assert_eq!(cache.failed_count(), 0);

        cache.insert("b.nif".into(), None);
        assert_eq!(cache.parsed_count(), 1);
        assert_eq!(cache.failed_count(), 1);

        // Failure → success transition (re-parse succeeded after a
        // first-pass failure).
        cache.insert("b.nif".into(), Some(Arc::new(2)));
        assert_eq!(cache.parsed_count(), 2);
        assert_eq!(cache.failed_count(), 0);

        // Same-state overwrite must not double-count.
        cache.insert("a.nif".into(), Some(Arc::new(3)));
        assert_eq!(cache.parsed_count(), 2);
        assert_eq!(cache.failed_count(), 0);
    }

    /// `remove` adjusts the counts symmetrically — used by LRU
    /// eviction in `NifImportRegistry`.
    #[test]
    fn remove_decrements_correct_count() {
        let mut cache: ParsedNifCache<u32> = ParsedNifCache::new();
        cache.insert("a.nif".into(), Some(Arc::new(1)));
        cache.insert("b.nif".into(), None);
        assert_eq!(cache.parsed_count(), 1);
        assert_eq!(cache.failed_count(), 1);

        let removed = cache.remove("a.nif").expect("present");
        assert!(removed.is_some());
        assert_eq!(cache.parsed_count(), 0);
        assert_eq!(cache.failed_count(), 1);

        let removed = cache.remove("b.nif").expect("present");
        assert!(removed.is_none());
        assert_eq!(cache.parsed_count(), 0);
        assert_eq!(cache.failed_count(), 0);

        // Removing a non-existent key is a no-op.
        assert!(cache.remove("missing.nif").is_none());
    }

    /// Per-call hit/miss tracking and batched accumulation share
    /// the same lifetime counter — both increments are visible in
    /// `hits()` / `misses()` / `hit_rate_pct()`.
    #[test]
    fn record_and_accumulate_share_lifetime_counters() {
        let mut cache: ParsedNifCache<u32> = ParsedNifCache::new();
        cache.record_hit();
        cache.record_hit();
        cache.record_miss();
        cache.accumulate_hits(8);
        cache.accumulate_misses(2);
        assert_eq!(cache.hits(), 10);
        assert_eq!(cache.misses(), 3);
        // 10 / 13 ≈ 76.9%
        assert!((cache.hit_rate_pct() - (1000.0 / 13.0)).abs() < 1e-6);
    }
}

/// Parser health of the scenes the engine has consumed (#6115).
///
/// `NifScene` carries `truncated`, `dropped_block_count` and `recovered_blocks`
/// so a consumer can see that a file did not parse cleanly, but only the
/// synchronous REFR loader looked: the streaming worker and the NPC loaders
/// cached the partial scene as a positive entry, with no log line naming the
/// file and no retry. Every consumer now routes through
/// [`note_scene_health`], which warns once per path and counts the files in
/// [`partial_scene_count`] (shown on the streaming bench line). Vanilla content
/// measures zero partial scenes, so a non-zero count is mod content.
static PARTIAL_SCENES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Distinct paths already reported. Bounded: past the cap a path is still
/// counted and warned, just not remembered, so a hostile load order cannot
/// grow it without limit.
static REPORTED_PARTIAL: std::sync::Mutex<Option<std::collections::HashSet<String>>> =
    std::sync::Mutex::new(None);
const REPORTED_PARTIAL_CAP: usize = 4096;

/// Warn (once per path) and count if `scene` parsed partially: truncated, or
/// with blocks recovered by skipping. Returns `true` the first time a path is
/// reported. The scene is still usable - this only makes the loss visible.
pub(crate) fn note_scene_health(label: &str, scene: &byroredux_nif::scene::NifScene) -> bool {
    if !scene.truncated && scene.recovered_blocks == 0 {
        return false;
    }
    let mut reported = REPORTED_PARTIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let reported = reported.get_or_insert_with(Default::default);
    let key = label.to_ascii_lowercase();
    if reported.contains(&key) {
        return false;
    }
    if reported.len() < REPORTED_PARTIAL_CAP {
        reported.insert(key);
    }
    PARTIAL_SCENES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    log::warn!(
        "NIF '{label}' parsed partially (truncated={}, {} blocks dropped, {} recovered, {} by guess) - \
         the import works from the blocks that parsed",
        scene.truncated,
        scene.dropped_block_count,
        scene.recovered_blocks,
        scene.recovered_by_guess,
    );
    true
}

/// Distinct files reported by [`note_scene_health`] this process.
pub(crate) fn partial_scene_count() -> u64 {
    PARTIAL_SCENES.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod scene_health_tests {
    use super::*;
    use byroredux_nif::scene::NifScene;

    /// #6115 - a clean scene is silent; a truncated or recovered one is
    /// reported once per path (case-insensitively) and counted.
    #[test]
    fn partial_scenes_are_reported_once_per_path() {
        let clean = NifScene::default();
        assert!(!note_scene_health("meshes\\health\\clean.nif", &clean));

        let truncated = NifScene { truncated: true, dropped_block_count: 3, ..NifScene::default() };
        let before = partial_scene_count();
        assert!(note_scene_health("meshes\\health\\Mod_Truncated.nif", &truncated));
        assert!(partial_scene_count() > before, "the file is counted");
        assert!(
            !note_scene_health("MESHES\\health\\mod_truncated.NIF", &truncated),
            "the same path (any case) is reported once"
        );

        let recovered = NifScene { recovered_blocks: 2, ..NifScene::default() };
        assert!(note_scene_health("meshes\\health\\mod_recovered.nif", &recovered));
    }
    /// #6300 - every production consumer that parses a NIF and keeps what it
    /// imports reports a partial scene. A new `parse_nif` call site without a
    /// `note_scene_health` beside it goes silent for mod content.
    ///
    /// #7883 - the scan read four `cell_loader` files, so the VATS camera and
    /// the loading wheel landed without the report unseen. It now walks every
    /// production file of the binary.
    #[test]
    fn every_scene_consumer_reports_partial_scenes() {
        use byroredux_core::source_scan::production_text_or_whole;
        fn visit(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
            for entry in std::fs::read_dir(dir).expect("readable source directory").flatten() {
                let path = entry.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if path.is_dir() {
                    if name != "tests" {
                        visit(&path, out);
                    }
                } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "tests.rs" {
                    out.push((path.clone(), std::fs::read_to_string(&path).expect("readable source")));
                }
            }
        }
        let mut files = Vec::new();
        visit(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let needle = ["byroredux_nif::", "parse_nif("].concat();
        let mut scanned = 0;
        let mut silent = Vec::new();
        for (path, src) in &files {
            let production = production_text_or_whole(src);
            let parses = production.matches(needle.as_str()).count();
            if parses == 0 {
                continue;
            }
            scanned += 1;
            let reports = production.matches("note_scene_health(").count();
            if reports < parses {
                silent.push(format!("{}: {parses} parse_nif call(s), {reports} note_scene_health call(s)", path.display()));
            }
        }
        assert!(scanned >= 8, "only {scanned} files parse a NIF - the scan is stale");
        assert!(silent.is_empty(), "NIF consumers that do not report a partial scene:\n{}", silent.join("\n"));
    }
}
