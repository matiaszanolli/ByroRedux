//! Tests for `nif_import_registry_tests` extracted from ../cell_loader.rs (refactor stage A).
//!
//! Same qualified path preserved (`nif_import_registry_tests::FOO`).

//! Regression tests for #381 — process-lifetime NIF import cache.
//! Doesn't exercise the cell loader end-to-end (which would require
//! a real BSA + ESM); instead verifies the registry's hit/miss
//! counters and `hit_rate_pct` math, which is the contract the
//! `mesh.cache` debug command surfaces.
//!
//! Bookkeeping primitives (parsed/failed counter math, hit/miss
//! accumulation, clear_entries) are exercised by the
//! `parsed_nif_cache::tests` module; this file covers the wrapper-
//! specific machinery (LRU eviction, clip-handle release, snapshot
//! decoupling).
use super::*;
use crate::parsed_nif_cache::ParsedNifCache;

pub(crate) fn dummy_cached() -> Arc<CachedNifImport> {
    Arc::new(CachedNifImport {
        meshes: Vec::new(),
        beam_volumes: Default::default(),
        synthesized_collision: Default::default(),
        alpha_test_surface: Default::default(),
        geometry_dedup: Vec::new(),
        collisions: Vec::new(),
        collision_authoring: Default::default(),
        lights: Vec::new(),
        particle_emitters: Vec::new(),
        embedded_clip: None,
        graph_sequences: Vec::new(),
        object_sequences: Vec::new(),
        placement_root_billboard: None,
        speedtree_wind: None,
        bsx_flags: 0,
        generated_tree: false,
        behavior_graph_file: None,
        graph_nodes: None,
        cell_skin: None,
        phantom_bounds: None,
        root_flags: 0,
        attach_light_offset: None,
        projectile_offset: None,
        attach_points: None,
        child_attach_connections: None,
        furniture: None,
        pre_merge_materials: Vec::new(),
    })
}

#[test]
fn fresh_registry_has_zero_counters_and_zero_hit_rate() {
    let reg = NifImportRegistry::new();
    assert_eq!(reg.len(), 0);
    assert_eq!(reg.core.hits(), 0);
    assert_eq!(reg.core.misses(), 0);
    assert_eq!(reg.core.parsed_count(), 0);
    assert_eq!(reg.core.failed_count(), 0);
    // Avoid NaN when no lookups have happened.
    assert_eq!(reg.hit_rate_pct(), 0.0);
}

#[test]
fn hit_rate_reflects_hit_miss_ratio() {
    let mut reg = NifImportRegistry::new();
    // Simulate the cell-loader workflow: 1 miss + 3 hits on the
    // same model path → 75% lifetime hit rate.
    let _ = reg.insert("torch.nif".into(), Some(dummy_cached()));
    reg.core.record_miss();
    for _ in 0..3 {
        reg.core.record_hit();
    }
    assert_eq!(reg.core.hits(), 3);
    assert_eq!(reg.core.misses(), 1);
    assert!((reg.hit_rate_pct() - 75.0).abs() < 1e-6);
}

#[test]
fn failed_parse_entry_is_remembered_and_reused() {
    // The cell loader inserts `None` on parse failure so subsequent
    // placements of the same broken model don't re-attempt the parse.
    // Verifies the cache contract that lookups distinguish "not yet
    // tried" from "tried, failed".
    let mut reg = NifImportRegistry::new();
    let _ = reg.insert("broken.nif".into(), None);

    // Subsequent get → Some(None) (entry exists, value is None) —
    // distinct from None (entry doesn't exist).
    let entry = reg.get("broken.nif");
    assert!(matches!(entry, Some(None)));
    assert_eq!(reg.core.failed_count(), 1);
    assert_eq!(reg.core.parsed_count(), 0);
}

/// #635 / FNV-D3-05 — default cap is 2048. Inserting 100 entries
/// stays well within the cap, so no evictions fire.
#[test]
fn default_cap_does_not_evict_small_sessions() {
    let mut reg = NifImportRegistry::new();
    assert_eq!(reg.max_entries(), 2048, "default cap is 2048");
    for i in 0..100u32 {
        let _ = reg.insert(format!("mesh_{i}.nif"), Some(dummy_cached()));
    }
    assert_eq!(reg.len(), 100);
    assert_eq!(reg.evictions, 0);
    assert_eq!(reg.core.parsed_count(), 100);
}

/// Build a registry with an explicit LRU cap and otherwise-default
/// state. Used by every test that exercises eviction without
/// reading `BYRO_NIF_CACHE_MAX` from the environment.
fn registry_with_cap(max_entries: usize) -> NifImportRegistry {
    NifImportRegistry {
        core: ParsedNifCache::new(),
        access_tick: HashMap::new(),
        next_tick: 0,
        max_entries,
        evictions: 0,
        clip_handles: HashMap::new(),
        warned_shared_eviction: false,
        skin_fallbacks_reported: Default::default(),
        eviction_deferred: false,
    }
}

/// #635 / FNV-D3-05 — explicit cap evicts the least-recently inserted
/// entry once the cache exceeds the threshold. Mirrors a doorwalking
/// session that touches more meshes than fit in the configured budget.
#[test]
fn lru_cap_evicts_least_recently_inserted_entry() {
    let mut reg = registry_with_cap(3);
    let _ = reg.insert("a.nif".into(), Some(dummy_cached()));
    let _ = reg.insert("b.nif".into(), Some(dummy_cached()));
    let _ = reg.insert("c.nif".into(), Some(dummy_cached()));
    assert_eq!(reg.len(), 3);
    assert_eq!(reg.evictions, 0);

    // Fourth insert evicts the oldest entry (a.nif).
    let _ = reg.insert("d.nif".into(), Some(dummy_cached()));
    assert_eq!(reg.len(), 3);
    assert_eq!(reg.evictions, 1);
    assert!(
        !reg.core.cache.contains_key("a.nif"),
        "a.nif must have been evicted"
    );
    assert!(reg.core.cache.contains_key("b.nif"));
    assert!(reg.core.cache.contains_key("c.nif"));
    assert!(reg.core.cache.contains_key("d.nif"));
    assert_eq!(
        reg.core.parsed_count(),
        3,
        "evicted slot drops parsed_count"
    );
}

/// #635 / FNV-D3-05 — `touch_keys` bumps the access tick of hit keys
/// so they survive an eviction sweep that would otherwise drop them.
/// Without this, an LRU cap would degrade to "least-recently inserted",
/// flushing out frequently-revisited shared meshes (door frames, sky
/// planes) on every cell load — exactly the case M40 doorwalking
/// can't afford.
#[test]
fn touch_keys_protects_recently_hit_entries_from_lru() {
    let mut reg = registry_with_cap(3);
    let _ = reg.insert("door.nif".into(), Some(dummy_cached())); // tick 0
    let _ = reg.insert("wall.nif".into(), Some(dummy_cached())); // tick 1
    let _ = reg.insert("sky.nif".into(), Some(dummy_cached())); // tick 2

    // Simulate a cell load that hits door.nif again — it must rise
    // above wall.nif and sky.nif in LRU order.
    reg.touch_keys(["door.nif"].iter().copied());

    // Adding a fresh entry now evicts wall.nif (now the oldest tick).
    let _ = reg.insert("table.nif".into(), Some(dummy_cached()));
    assert_eq!(reg.evictions, 1);
    assert!(
        reg.core.cache.contains_key("door.nif"),
        "touched key must survive"
    );
    assert!(
        !reg.core.cache.contains_key("wall.nif"),
        "untouched-and-oldest is the victim"
    );
    assert!(reg.core.cache.contains_key("sky.nif"));
    assert!(reg.core.cache.contains_key("table.nif"));
}

/// #635 / FNV-D3-05 — `insert` keeps `parsed_count` and `failed_count`
/// in lockstep with the cache contents across overwrites. A failed
/// parse upgraded to a successful re-parse must move from the failed
/// bucket to the parsed bucket without leaking a phantom entry in
/// either counter.
#[test]
fn insert_overwrite_transitions_parsed_failed_counters() {
    let mut reg = NifImportRegistry::new();
    let _ = reg.insert("broken.nif".into(), None);
    assert_eq!(reg.core.parsed_count(), 0);
    assert_eq!(reg.core.failed_count(), 1);

    // Replace with a successful parse.
    let _ = reg.insert("broken.nif".into(), Some(dummy_cached()));
    assert_eq!(reg.core.parsed_count(), 1);
    assert_eq!(reg.core.failed_count(), 0);
    assert_eq!(reg.len(), 1);

    // Replace with a failed parse again (e.g., the BSA file rotted).
    let _ = reg.insert("broken.nif".into(), None);
    assert_eq!(reg.core.parsed_count(), 0);
    assert_eq!(reg.core.failed_count(), 1);
}

#[test]
fn batched_commit_matches_per_iteration_semantics() {
    // #523 regression — the batched commit path (`pending_new`
    // staging HashMap + single write lock) must produce the same
    // final counter state as the pre-fix per-iteration writes.
    // Simulates 5 REFRs across 2 unique model paths: chair.nif ×3,
    // lamp.nif ×2. Expected: 2 misses (unique parses) + 3 hits
    // (the subsequent encounters), all committed in one lock.
    let mut reg = NifImportRegistry::new();

    let mut this_call_hits: u64 = 0;
    let mut this_call_misses: u64 = 0;
    let mut pending_new: HashMap<String, Option<Arc<CachedNifImport>>> = HashMap::new();

    let refs = [
        "chair.nif",
        "lamp.nif",
        "chair.nif",
        "chair.nif",
        "lamp.nif",
    ];
    for path in refs {
        let key = path.to_string();
        match pending_new.entry(key) {
            std::collections::hash_map::Entry::Occupied(_) => this_call_hits += 1,
            std::collections::hash_map::Entry::Vacant(entry) => {
                if reg.core.cache.contains_key(entry.key()) {
                    this_call_hits += 1;
                } else {
                    // Simulate a successful parse.
                    entry.insert(Some(dummy_cached()));
                    this_call_misses += 1;
                }
            }
        }
    }

    // Batched commit — mirrors the `resource_mut` write-lock scope
    // at the end of `load_references`.
    reg.accumulate_hits(this_call_hits);
    reg.accumulate_misses(this_call_misses);
    for (k, v) in pending_new {
        let _ = reg.insert(k, v);
    }

    assert_eq!(
        reg.core.hits(),
        3,
        "3 subsequent encounters (2 chairs + 1 lamp)"
    );
    assert_eq!(reg.core.misses(), 2, "2 unique parses");
    assert_eq!(reg.core.parsed_count(), 2);
    assert_eq!(reg.len(), 2);
    assert!(reg.core.cache.contains_key("chair.nif"));
    assert!(reg.core.cache.contains_key("lamp.nif"));
    assert!(
        (reg.hit_rate_pct() - 60.0).abs() < 1e-6,
        "3 hits / 5 lookups = 60.0%, got {}",
        reg.hit_rate_pct()
    );
}

// ── #544: embedded animation clip handle cache ──────────────────────

/// #544 — `clip_handle_for` returns `None` for keys that have never
/// been registered so the spawn loop can fall through to its
/// "register now" branch on the first REFR of a new NIF.
#[test]
fn clip_handle_for_returns_none_for_unregistered_key() {
    let reg = NifImportRegistry::new();
    assert!(reg.clip_handle_for("torch.nif").is_none());
}

/// #544 — `set_clip_handle` round-trips through `clip_handle_for`
/// without touching the rest of the registry's state. Subsequent
/// REFRs of the same model — within a load or across cells — pick up
/// the memoised handle through the read-only lookup.
#[test]
fn set_clip_handle_round_trips_through_clip_handle_for() {
    let mut reg = NifImportRegistry::new();
    reg.set_clip_handle("torch.nif".into(), 7);
    assert_eq!(reg.clip_handle_for("torch.nif"), Some(7));
    assert_eq!(
        reg.clip_handle_for("OTHER.nif"),
        None,
        "lookup must not leak across keys"
    );
    // Cache content is unaffected — clip_handles is an orthogonal
    // index, not derived from `cache`.
    assert_eq!(reg.len(), 0);
}

/// #544 — re-registering a clip for the same key overwrites the
/// previous handle. Future cell loads of a NIF whose embedded clip
/// changes (cache eviction → re-parse) reach the fresh handle.
#[test]
fn set_clip_handle_overwrite_replaces_previous_value() {
    let mut reg = NifImportRegistry::new();
    reg.set_clip_handle("torch.nif".into(), 1);
    reg.set_clip_handle("torch.nif".into(), 42);
    assert_eq!(reg.clip_handle_for("torch.nif"), Some(42));
}

/// #544 — when the LRU sweep evicts a cache entry, its clip handle
/// must drop in the same step so a future re-parse of the key
/// registers a fresh clip. Without this, the registry would hand out
/// a stale handle pointing at a clip that's still in the
/// `AnimationClipRegistry` but is logically discarded; the player
/// would mis-bind silently. Mirrors the eviction-counter bookkeeping
/// in #635.
#[test]
fn lru_eviction_drops_clip_handle_for_victim() {
    let mut reg = registry_with_cap(2);
    let _ = reg.insert("a.nif".into(), Some(dummy_cached()));
    reg.set_clip_handle("a.nif".into(), 1);
    let _ = reg.insert("b.nif".into(), Some(dummy_cached()));
    reg.set_clip_handle("b.nif".into(), 2);
    assert_eq!(reg.clip_handle_for("a.nif"), Some(1));
    assert_eq!(reg.clip_handle_for("b.nif"), Some(2));

    // Triggers eviction of `a.nif` (least-recently inserted). The
    // returned Vec carries the freed clip handle (#863) so the caller
    // can pass it to `AnimationClipRegistry::release`.
    let freed = reg.insert("c.nif".into(), Some(dummy_cached()));
    assert_eq!(
        freed,
        vec![1],
        "insert must return the evicted entry's clip handle"
    );

    assert_eq!(reg.evictions, 1);
    assert!(
        !reg.core.cache.contains_key("a.nif"),
        "a.nif must have been evicted"
    );
    assert!(
        reg.clip_handle_for("a.nif").is_none(),
        "eviction must drop the matching clip handle so a future re-parse \
         registers a fresh clip rather than reaching for a stale handle"
    );
    // Surviving entries' handles untouched.
    assert_eq!(reg.clip_handle_for("b.nif"), Some(2));
}

/// Regression for #1854 — models the FIXED shape of the batched
/// end-of-load commit in `references/mod.rs`: commit ALL of a batch's
/// pending clip handles BEFORE running the batch's inserts, so that if
/// the insert loop's own LRU eviction evicts an EARLIER key from the
/// SAME batch, that key's clip handle is already resident in
/// `clip_handles` and the eviction path (which only frees a handle it
/// finds there) correctly captures and returns it.
///
/// Pre-#1854 the real call site committed all inserts first, then all
/// clip handles — so a key evicted mid-insert-loop had no handle
/// resident yet at eviction time (nothing to free), and the later
/// `set_clip_handle` planted a handle for an already-evicted key that
/// would never be released: a permanent `AnimationClipRegistry` leak
/// plus a dangling `clip_handles` entry. This test proves the
/// commit-handles-first ordering avoids both. Doesn't exercise
/// `load_references` end-to-end (would need >2048 unique synthetic
/// NIFs through a real BSA/ESM) — it pins the `NifImportRegistry`-level
/// contract the fix relies on instead.
#[test]
fn batched_clip_handle_commit_before_insert_avoids_dangling_handle_on_self_eviction() {
    let mut reg = registry_with_cap(2);

    // Simulate one batched commit inserting 3 unique keys into a cache
    // capped at 2 — the third insert evicts the first (oldest tick).
    let keys = ["a.nif", "b.nif", "c.nif"];
    let pending_clip_handles: Vec<(String, u32)> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| ((*k).to_string(), i as u32 + 1))
        .collect();

    // Fixed order: commit the whole batch's clip handles FIRST.
    for (key, handle) in &pending_clip_handles {
        reg.set_clip_handle(key.clone(), *handle);
    }
    // Then run the batch's inserts — this is where eviction fires.
    let mut freed = Vec::new();
    for key in keys {
        freed.extend(reg.insert(key.into(), Some(dummy_cached())));
    }

    assert_eq!(reg.evictions, 1, "capacity 2 with 3 inserts evicts once");
    assert!(
        !reg.core.cache.contains_key("a.nif"),
        "a.nif (earliest tick) must have been evicted"
    );
    assert_eq!(
        freed,
        vec![1],
        "a.nif's clip handle must be captured as freed by the eviction \
         that removed it, not left dangling (#1854)"
    );
    assert!(
        reg.clip_handle_for("a.nif").is_none(),
        "no dangling clip_handles entry must survive for a key evicted \
         within the same batched commit (#1854)"
    );
    assert_eq!(reg.clip_handle_for("b.nif"), Some(2));
    assert_eq!(reg.clip_handle_for("c.nif"), Some(3));
}

/// Regression for #863: when no eviction happens (cache below
/// `max_entries`), `insert` returns an empty Vec — the no-eviction
/// path stays allocation-free.
#[test]
fn insert_returns_empty_vec_when_no_eviction() {
    let mut reg = NifImportRegistry::new(); // default max_entries = 2048
    let freed_a = reg.insert("a.nif".into(), Some(dummy_cached()));
    let freed_b = reg.insert("b.nif".into(), Some(dummy_cached()));
    let freed_c = reg.insert("c.nif".into(), None); // negative cache also returns empty
    assert!(freed_a.is_empty());
    assert!(freed_b.is_empty());
    assert!(freed_c.is_empty());
    assert_eq!(reg.evictions, 0);
}

/// Regression for #863: a victim cache entry without a memoised clip
/// handle (e.g. a NIF that authored no controllers, or a negative
/// cache entry) does NOT appear in the freed-handles Vec — only
/// entries that actually had a clip handle leak when un-released.
///
/// #3705 — eviction victim selection is now clip-handle-aware (prefers
/// a non-animated candidate; see `eviction_prefers_a_non_animated_
/// victim_over_an_older_animated_one`), so the first half of this test
/// gives BOTH initial entries a handle to force a with-handle eviction
/// via the plain-LRU fallback; the second half then evicts a genuinely
/// handle-less entry to keep pinning the empty-freed-Vec case.
#[test]
fn insert_only_returns_freed_handles_for_evicted_entries_with_clips() {
    let mut reg = registry_with_cap(2);
    let _ = reg.insert("a.nif".into(), Some(dummy_cached()));
    reg.set_clip_handle("a.nif".into(), 7);
    let _ = reg.insert("b.nif".into(), Some(dummy_cached()));
    reg.set_clip_handle("b.nif".into(), 8);

    // Both candidates carry a handle — falls back to plain LRU and
    // evicts `a.nif` (oldest tick). freed Vec carries 7.
    let freed_a = reg.insert("c.nif".into(), Some(dummy_cached()));
    // (no set_clip_handle for "c.nif" — it authored no controllers)
    assert_eq!(freed_a, vec![7]);

    // Now `b.nif` (handle) and `c.nif` (no handle) remain. The next
    // eviction must prefer the handle-less `c.nif`, so freed Vec is
    // empty (the cache entry still gets evicted; just nothing to
    // release into AnimationClipRegistry).
    let freed_b = reg.insert("d.nif".into(), Some(dummy_cached()));
    assert!(
        freed_b.is_empty(),
        "no clip handle on c.nif → empty freed Vec"
    );
    assert_eq!(reg.evictions, 2);
    assert_eq!(
        reg.clip_handle_for("b.nif"),
        Some(8),
        "b.nif must have survived both evictions"
    );
}

/// Regression for #3705 / ECS-2026-08-30-D10-05: plain LRU has no
/// concept of "still animated and possibly still visible", so the
/// coldest cache entry can be the one still driving a live
/// `AnimationPlayer`. Eviction now prefers a victim with NO memoised
/// clip handle over one that has one, even when the clip-carrying
/// entry is strictly older. Mirrors `lru_cap_evicts_least_recently_
/// inserted_entry` but gives the oldest entry a clip handle and
/// checks it survives in favor of the next-oldest, non-animated one.
#[test]
fn eviction_prefers_a_non_animated_victim_over_an_older_animated_one() {
    let mut reg = registry_with_cap(3);
    let _ = reg.insert("a.nif".into(), Some(dummy_cached())); // oldest tick
    reg.set_clip_handle("a.nif".into(), 1); // ...but carries a live clip.
    let _ = reg.insert("b.nif".into(), Some(dummy_cached())); // next-oldest, no clip.
    let _ = reg.insert("c.nif".into(), Some(dummy_cached()));
    assert_eq!(reg.len(), 3);

    // Fourth insert forces one eviction. Plain LRU would pick a.nif
    // (oldest tick); the clip-aware policy must pick b.nif instead.
    let freed = reg.insert("d.nif".into(), Some(dummy_cached()));

    assert_eq!(reg.evictions, 1);
    assert!(
        reg.core.cache.contains_key("a.nif"),
        "the animated (clip-carrying) entry must survive despite being \
         the oldest — got cache: {:?}",
        reg.core.cache.keys().collect::<Vec<_>>()
    );
    assert!(
        !reg.core.cache.contains_key("b.nif"),
        "the non-animated next-oldest entry must be the victim instead"
    );
    assert!(
        freed.is_empty(),
        "the evicted entry (b.nif) never had a clip handle, so nothing \
         should be forwarded to AnimationClipRegistry::release"
    );
    assert_eq!(
        reg.clip_handle_for("a.nif"),
        Some(1),
        "a.nif's clip handle must remain resolvable — it was not evicted"
    );
}

/// Companion to the above: once EVERY remaining candidate carries a
/// clip handle, cache pressure has to win — eviction falls back to
/// plain LRU rather than refusing to evict (which would break the
/// cap's actual memory bound).
#[test]
fn eviction_falls_back_to_plain_lru_when_every_candidate_is_animated() {
    let mut reg = registry_with_cap(2);
    let _ = reg.insert("a.nif".into(), Some(dummy_cached())); // oldest
    reg.set_clip_handle("a.nif".into(), 1);
    let _ = reg.insert("b.nif".into(), Some(dummy_cached()));
    reg.set_clip_handle("b.nif".into(), 2);

    let freed = reg.insert("c.nif".into(), Some(dummy_cached()));

    assert_eq!(reg.evictions, 1);
    assert!(
        !reg.core.cache.contains_key("a.nif"),
        "with no non-animated candidate left, the oldest (a.nif) must \
         still be evicted rather than growing past the cap"
    );
    assert_eq!(freed, vec![1]);
    assert_eq!(reg.clip_handle_for("b.nif"), Some(2));
}

/// Regression for #862 / FNV-D3-NEW-03: the cell-stream worker filters
/// its `model_paths` against `NifImportRegistry::snapshot_keys()` so a
/// 7×7 grid traversal in WastelandNV doesn't re-extract+parse every
/// shared rock / roadway / junkpile NIF on every cell crossing. The
/// snapshot must contain every cached key (positive AND negative
/// entries — known-failed parses don't get re-tried either).
#[test]
fn snapshot_keys_includes_positive_and_negative_cache_entries() {
    let mut reg = NifImportRegistry::new();
    let _ = reg.insert("rock_cliff.nif".into(), Some(dummy_cached()));
    let _ = reg.insert("missing_model.nif".into(), None); // negative cache
    let _ = reg.insert("junkpile.nif".into(), Some(dummy_cached()));

    let snap = reg.snapshot_keys();
    assert_eq!(snap.len(), 3);
    assert!(snap.contains("rock_cliff.nif"));
    assert!(snap.contains("missing_model.nif"));
    assert!(snap.contains("junkpile.nif"));
}

#[test]
fn snapshot_keys_returns_empty_set_for_fresh_registry() {
    let reg = NifImportRegistry::new();
    assert!(reg.snapshot_keys().is_empty());
}

#[test]
fn snapshot_keys_decoupled_from_registry_after_capture() {
    // Snapshot captures keys at call time; subsequent registry
    // mutations don't appear in the previously-returned Arc. This
    // matters because the cell-stream worker holds the snapshot
    // across its rayon parse loop while the main thread keeps
    // inserting new payloads — without decoupling, the worker would
    // see a moving target and produce non-deterministic skip
    // decisions.
    let mut reg = NifImportRegistry::new();
    let _ = reg.insert("a.nif".into(), Some(dummy_cached()));
    let snap_before = reg.snapshot_keys();
    assert_eq!(snap_before.len(), 1);

    let _ = reg.insert("b.nif".into(), Some(dummy_cached()));
    // The previously-captured snapshot must NOT see "b.nif".
    assert_eq!(snap_before.len(), 1);
    assert!(!snap_before.contains("b.nif"));
    // A fresh snapshot DOES see it.
    let snap_after = reg.snapshot_keys();
    assert_eq!(snap_after.len(), 2);
    assert!(snap_after.contains("b.nif"));
}

/// FNV-D1-02 / #2078 — `clear()` drops every cached scene (positive AND
/// negative entries), LRU touch state, and memoised clip handle, so a
/// caller that invalidates the registry mid-process (the debug
/// `cell.load` archive-set-change path) starts from a genuinely empty
/// cache rather than one that still remembers content from a different
/// archive set.
#[test]
fn clear_empties_content_and_touch_state() {
    let mut reg = NifImportRegistry::new();
    let _ = reg.insert("a.nif".into(), Some(dummy_cached()));
    let _ = reg.insert("b.nif".into(), None); // negative-cache entry
    reg.set_clip_handle("a.nif".into(), 7);
    reg.touch_keys(["a.nif", "b.nif"]);

    assert_eq!(reg.len(), 2);
    assert_eq!(reg.clip_handle_for("a.nif"), Some(7));
    assert!(!reg.access_tick.is_empty());

    let freed = reg.clear();
    assert_eq!(freed, vec![7], "the memoised clip handle is handed back to be released (#6117)");

    assert_eq!(reg.len(), 0);
    assert_eq!(reg.clip_handle_for("a.nif"), None);
    assert!(reg.access_tick.is_empty());
    assert!(reg.snapshot_keys().is_empty());
    assert_eq!(reg.core.hits(), 0);
    assert_eq!(reg.core.misses(), 0);
}

/// #3387 — `touch_keys` must refresh a resident key in place and leave
/// no trace of a non-resident one.
///
/// The old body proved the entry existed with `contains_key` and then
/// called `insert(key.to_string(), t)`, allocating a `String` and
/// re-hashing to overwrite a `u64` in a slot it had already located.
/// The `get_mut` rewrite is only correct if it keeps both halves of that
/// behaviour: bump what's there, insert nothing for what isn't. A key
/// absent from the cache but present in `access_tick` would be an
/// LRU victim that can never be evicted — the sweep looks for the
/// minimum tick over `access_tick`, not over the cache.
#[test]
fn touch_keys_bumps_residents_and_never_inserts_absent_keys() {
    let mut reg = NifImportRegistry::new();
    let _ = reg.insert("door.nif".into(), Some(dummy_cached()));
    let before = reg.access_tick["door.nif"];

    reg.touch_keys(["door.nif", "never-loaded.nif"].iter().copied());

    assert!(
        reg.access_tick["door.nif"] > before,
        "a resident key's tick must advance",
    );
    assert_eq!(
        reg.access_tick.len(),
        1,
        "an absent key must not gain an access_tick row: {:?}",
        reg.access_tick,
    );
}

/// The tick counter advances once per *touched resident*, not once per
/// key offered. Pins that the early-out moved from after the
/// `next_tick` bump to before it — a non-resident key used to be free,
/// and must stay free, or a cell full of evicted keys would inflate the
/// tick space for nothing.
#[test]
fn touch_keys_spends_no_tick_on_a_non_resident_key() {
    let mut reg = NifImportRegistry::new();
    let _ = reg.insert("door.nif".into(), Some(dummy_cached()));
    let tick_before = reg.next_tick;

    reg.touch_keys(["absent-a.nif", "absent-b.nif"].iter().copied());
    assert_eq!(reg.next_tick, tick_before, "no residents, no ticks spent");

    reg.touch_keys(["door.nif"].iter().copied());
    assert_eq!(reg.next_tick, tick_before + 1, "one resident, one tick");
}

#[test]
fn beam_classification_reuses_positive_and_negative_model_results() {
    let mut cached = Arc::try_unwrap(dummy_cached()).ok().unwrap();
    let mut beam = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[-66.0, -183.0, 0.0], [64.0, 15.0, 0.0]],
        Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(),
    );
    beam.material.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
    beam.material.has_alpha = true;
    let mut opaque = byroredux_nif::import::ImportedMesh::from_geometry(
        beam.positions.clone(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(),
    );
    opaque.material.has_alpha = false;
    cached.meshes = vec![beam, opaque];
    let path = Some("Meshes/Effects/Ambient/WindowLightBeam.nif");
    let first = cached.beam_volumes(path);
    assert!(first[1].is_none());
    let allocation = first.as_ptr();
    let media = first[0].as_ref().unwrap().clone();
    assert_eq!(media.len(), 1);
    assert!(media[0].is_renderable());
    for _ in 0..100 {
        let next = cached.beam_volumes(path);
        assert_eq!(next.as_ptr(), allocation);
        assert!(Arc::ptr_eq(next[0].as_ref().unwrap(), &media));
        assert!(next[1].is_none());
    }
}

/// #6114 - an FO4 `_oc.nif` precombine entry belongs to one cell and is the
/// newest thing in the cache when it lands; under plain LRU it pushed the
/// oldest shared model out. The LRU now drops the oldest per-cell precombine
/// entry first, so the shared statics outlast them.
#[test]
fn lru_evicts_per_cell_precombine_entries_before_shared_models() {
    let oc = |n: u32| format!("meshes\\precombined\\{n:08x}_deadbeef_oc.nif");
    let mut reg = registry_with_cap(4);
    let _ = reg.insert("rock.nif".into(), Some(dummy_cached()));
    let _ = reg.insert(oc(1), Some(dummy_cached()));
    let _ = reg.insert("tree.nif".into(), Some(dummy_cached()));
    let _ = reg.insert(oc(2), Some(dummy_cached()));
    assert_eq!(reg.evictions, 0);

    // Two more inserts overflow twice. Plain LRU would drop `rock.nif` and
    // then the first precombine; here both victims are precombine entries,
    // oldest first.
    let _ = reg.insert("fence.nif".into(), Some(dummy_cached()));
    assert!(!reg.core.cache.contains_key(&oc(1)), "the oldest precombine goes first");
    assert!(reg.core.cache.contains_key("rock.nif"), "the oldest shared model survives it");
    let _ = reg.insert(oc(3), Some(dummy_cached()));
    assert!(!reg.core.cache.contains_key(&oc(2)));
    for shared in ["rock.nif", "tree.nif", "fence.nif"] {
        assert!(reg.core.cache.contains_key(shared), "{shared} must stay resident");
    }
    assert!(reg.core.cache.contains_key(&oc(3)), "the entry just inserted is never its own victim");
    assert_eq!(reg.evictions, 2);
    assert!(!reg.warned_shared_eviction, "no shared model was evicted");

    // With no precombine entry left to drop, a shared model is the victim
    // (plain LRU), and the cap-below-working-set warning latches once.
    let _ = reg.insert(oc(4), Some(dummy_cached()));
    let _ = reg.insert("barrel.nif".into(), Some(dummy_cached()));
    let _ = reg.insert("crate.nif".into(), Some(dummy_cached()));
    let _ = reg.insert("pole.nif".into(), Some(dummy_cached()));
    assert!(reg.warned_shared_eviction);
}

/// #6114 - while a streaming batch is in flight the worker's skip filters
/// assume every model it skipped stays resident, so eviction waits for the
/// batch instead of turning those skips into main-thread re-parses; once the
/// batch settles the registry trims back to its cap.
#[test]
fn deferred_eviction_keeps_the_batch_resident_then_trims_to_the_cap() {
    let mut reg = registry_with_cap(3);
    assert!(reg.set_eviction_deferred(true).is_empty());
    for n in 0..9 {
        let freed = reg.insert(format!("m{n}.nif"), Some(dummy_cached()));
        assert!(freed.is_empty());
    }
    assert_eq!(reg.len(), 9, "the whole batch stays resident past the cap");
    assert_eq!(reg.evictions, 0);

    // Every entry animated: no non-animated preference to apply, so the trim is
    // plain LRU and each victim's clip handle comes back, oldest first.
    for n in 0..9u32 {
        reg.set_clip_handle(format!("m{n}.nif"), 100 + n);
    }
    let freed = reg.set_eviction_deferred(false);
    assert_eq!(reg.len(), 3, "settling the batch trims back to the cap");
    assert_eq!(reg.evictions, 6);
    for kept in ["m6.nif", "m7.nif", "m8.nif"] {
        assert!(reg.core.cache.contains_key(kept), "{kept} is the most recently inserted");
    }
    assert_eq!(freed, (100..106).collect::<Vec<_>>(), "the trim hands back the evicted entries' clip handles");
    assert!(reg.set_eviction_deferred(false).is_empty(), "releasing twice is a no-op");
}

/// #6114 - the deferral is bounded: a load order past the headroom still
/// evicts instead of growing without limit.
#[test]
fn deferred_eviction_is_bounded_by_the_headroom() {
    let mut reg = registry_with_cap(2);
    let _ = reg.set_eviction_deferred(true);
    let ceiling = 2 * super::nif_import_registry::DEFERRED_EVICTION_HEADROOM;
    for n in 0..ceiling + 5 {
        let _ = reg.insert(format!("m{n}.nif"), Some(dummy_cached()));
    }
    assert_eq!(reg.len(), ceiling);
    assert_eq!(reg.evictions, 5);
}

/// #6114 - unlimited mode (`BYRO_NIF_CACHE_MAX=0`) is unaffected by the deferral.
#[test]
fn deferral_does_not_cap_an_unlimited_registry() {
    let mut reg = registry_with_cap(0);
    let _ = reg.set_eviction_deferred(true);
    for n in 0..50 {
        let _ = reg.insert(format!("m{n}.nif"), Some(dummy_cached()));
    }
    assert!(reg.set_eviction_deferred(false).is_empty());
    assert_eq!(reg.len(), 50);
}

/// VLM-INT-006 — which shipped FNV baked-beam models the converter chain claims, on the real meshes
/// (the unit tests above use synthetic ones). Prints one `beam-coverage` line per base model and asserts
/// nothing about the count: the census (`baked_beam_census`) weights each line by its placements.
///
/// `BYROREDUX_FNV_DATA=<Data dir> cargo test -p byroredux --bin byroredux --release -- --ignored --nocapture fnv_baked_beam_converter_coverage`
#[test]
#[ignore = "needs FalloutNV game data: BYROREDUX_FNV_DATA"]
fn fnv_baked_beam_converter_coverage() {
    let Some(data) = std::env::var_os("BYROREDUX_FNV_DATA").filter(|v| !v.is_empty()) else {
        panic!("set BYROREDUX_FNV_DATA to the Fallout New Vegas Data directory");
    };
    let data = std::path::PathBuf::from(data);
    let meshes_bsa = byroredux_bsa::BsaArchive::open(data.join("Fallout - Meshes.bsa")).expect("meshes bsa");
    let mut pool = byroredux_core::string::StringPool::new();
    let models = [
        "FXLightBeam01", "FXLightBeam02", "FXLightBeam03", "FXLightBeam04", "FXLightBeam05", "FXLightBeam06",
        "FXLightBeamBrt01", "FXLightBeamBrt02", "FXLightBeamBrt03", "FXLightBeamBrt04", "FXLightBeamBrt05",
        "FXLightBeamBrt06", "FXLightBeamBrtW01", "FXLightBeamBrtW02", "FXLightBeamBrtW03",
        "FXLightBeamSuperWide01", "FXLightBeamW01", "FXLightBeamW01Dim", "FXLightBeamW02", "FXLightBeamW03",
        "FXLightBeamsVaultWidow01", "FXLightBeamsVaultWidow02", "NVFXLightBeamStreetLight",
        "FXLightBeamNVStrip",
    ];
    for model in models {
        let path = format!("meshes\\effects\\ambient\\{}.nif", model.to_ascii_lowercase());
        let Ok(bytes) = meshes_bsa.extract(&path) else {
            println!("beam-coverage {model}: not in the archive");
            continue;
        };
        let scene = byroredux_nif::parse_nif(&bytes).expect("parse");
        let imported = byroredux_nif::import::import_nif_scene(&scene, &mut pool);
        let mut cached = Arc::try_unwrap(dummy_cached()).ok().unwrap();
        cached.meshes = imported.meshes;
        let verdicts: Vec<bool> = cached.beam_volumes(Some(&path)).iter().map(Option::is_some).collect();
        println!(
            "beam-coverage {model}: {} mesh(es), converted {:?}",
            verdicts.len(),
            verdicts
        );
    }
}

/// Mesh extraction over one or more BSA / BA2 archives (comma-separated, searched in order), for the two
/// ignored beam censuses below.
type MeshExtractor = Box<dyn Fn(&str) -> std::io::Result<Vec<u8>>>;

fn open_mesh_archives(archives: &str) -> MeshExtractor {
    let opened: Vec<MeshExtractor> = archives
        .split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|archive| -> MeshExtractor {
            if archive.to_ascii_lowercase().ends_with(".ba2") {
                let ba2 = byroredux_bsa::Ba2Archive::open(archive).expect("ba2");
                Box::new(move |path| ba2.extract(path))
            } else {
                let bsa = byroredux_bsa::BsaArchive::open(archive).expect("bsa");
                Box::new(move |path| bsa.extract(path))
            }
        })
        .collect();
    Box::new(move |path| {
        let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, path.to_string());
        for extract in &opened {
            match extract(path) {
                Ok(bytes) => return Ok(bytes),
                Err(e) => last = e,
            }
        }
        Err(last)
    })
}

/// The converter chain on a model's real meshes: one entry per mesh, `Some(volumes)` where the chain claims
/// it. `None` when the model is not in the archives or does not parse. `model` is a mesh-relative path.
fn beam_volumes_of_model(
    extract: &MeshExtractor,
    pool: &mut byroredux_core::string::StringPool,
    model: &str,
) -> Option<Vec<Option<Arc<[byroredux_core::ecs::FogVolume]>>>> {
    let lower = model.replace('/', "\\").to_ascii_lowercase();
    let path = if lower.starts_with("meshes\\") {
        lower
    } else {
        format!("meshes\\{lower}")
    };
    let bytes = extract(&path).ok()?;
    let scene = byroredux_nif::parse_nif(&bytes).ok()?;
    let imported = byroredux_nif::import::import_nif_scene(&scene, pool);
    let mut cached = Arc::try_unwrap(dummy_cached()).ok().unwrap();
    cached.meshes = imported.meshes;
    Some(cached.beam_volumes(Some(&path)).to_vec())
}

/// VLM-INT-006 — the same census for any title: which of the listed baked-beam models the converter chain
/// claims, on the real meshes. The models are the `baked_beam_census` base-model paths (`#6774`).
/// Prints one `beam-coverage` line per model; asserts nothing about the count.
///
/// `BYROREDUX_BEAM_ARCHIVE=<BSAs or BA2s holding the meshes, comma-separated> BYROREDUX_BEAM_MODELS='Effects\\Ambient\\X.nif,…'
/// cargo test -p byroredux --bin byroredux --release -- --ignored --nocapture baked_beam_converter_coverage`
#[test]
#[ignore = "needs game data: BYROREDUX_BEAM_ARCHIVE and BYROREDUX_BEAM_MODELS"]
fn baked_beam_converter_coverage() {
    let archive = std::env::var("BYROREDUX_BEAM_ARCHIVE").expect("set BYROREDUX_BEAM_ARCHIVE");
    let models = std::env::var("BYROREDUX_BEAM_MODELS").expect("set BYROREDUX_BEAM_MODELS");
    let extract = open_mesh_archives(&archive);
    let mut pool = byroredux_core::string::StringPool::new();
    for model in models.split(',').map(str::trim).filter(|m| !m.is_empty()) {
        let Some(volumes) = beam_volumes_of_model(&extract, &mut pool, model) else {
            println!("beam-coverage {model}: not in the archive");
            continue;
        };
        let verdicts: Vec<bool> = volumes.iter().map(Option::is_some).collect();
        println!(
            "beam-coverage {model}: {} mesh(es), converted {:?}",
            verdicts.len(),
            verdicts
        );
    }
}

/// VLM-INT-001 — the sun-path census of a title's interior cells: for each interior cell, how many volumes
/// the engine's own converter chain would build from its placed models, by whether they can follow the sun.
///
/// * `shaft` — `LightShaft` volumes (window cards, Oblivion dungeon cards, Repcon cones): a candidate the sun
///   can light when a clear ray crosses real geometry;
/// * `aperture` — `SkyAperture` volumes (a proved source plane: the Nellis hangar);
/// * `passive` — `Homogeneous` volumes from the beam chain (fixture beams beside local lights, which no sun
///   reaches). Authored fog meshes (`fog_volume_from_mesh`, always `Homogeneous`) are not counted: they are never
///   sun-capable, so every sun-capable producer is in `shaft` / `aperture` and only `passive` under-counts;
/// * `sunlight` — placed `LIGH` bases whose editor id contains `sunlight` (Skyrim's indoor sun, which nothing
///   converts into a medium, so it is a gap marker, not a sun path).
///
/// The classification comes from running the real converter chain on every distinct interior base model's
/// meshes, so it cannot drift from what the loader builds. Disabled placements are skipped. This predicts the
/// engine's candidates; whether a clear geometry ray exists is what `interior-shafts-content.sh` measures.
///
/// `BYROREDUX_SUNPATH_ESM=<master.esm> BYROREDUX_BEAM_ARCHIVE=<mesh archives, comma-separated>
/// cargo test -p byroredux --bin byroredux --release -- --ignored --nocapture interior_sun_path_census`
#[test]
#[ignore = "needs game data: BYROREDUX_SUNPATH_ESM and BYROREDUX_BEAM_ARCHIVE"]
fn interior_sun_path_census() {
    use byroredux_core::ecs::FogProfile;
    use std::collections::HashMap;
    let esm = std::env::var("BYROREDUX_SUNPATH_ESM").expect("set BYROREDUX_SUNPATH_ESM");
    let archive = std::env::var("BYROREDUX_BEAM_ARCHIVE").expect("set BYROREDUX_BEAM_ARCHIVE");
    let extract = open_mesh_archives(&archive);
    let index = byroredux_plugin::esm::parse_esm(&std::fs::read(&esm).expect("read esm"))
        .expect("parse esm");
    let mut pool = byroredux_core::string::StringPool::new();

    // One chain run per distinct base model placed in any interior cell.
    let mut models: HashMap<String, [usize; 4]> = HashMap::new(); // path -> [shaft, aperture, passive, unclaimed]
    let mut parsed = 0usize;
    for cell in index.cells.cells.values() {
        for reference in &cell.references {
            let Some(base) = index.cells.statics.get(&reference.base_form_id) else {
                continue;
            };
            if base.model_path.is_empty() || models.contains_key(&base.model_path) {
                continue;
            }
            let mut tally = [0usize; 4];
            if let Some(volumes) = beam_volumes_of_model(&extract, &mut pool, &base.model_path) {
                parsed += 1;
                for mesh in &volumes {
                    match mesh {
                        None => tally[3] += 1,
                        Some(vs) => {
                            for v in vs.iter() {
                                match v.profile {
                                    FogProfile::LightShaft => tally[0] += 1,
                                    FogProfile::SkyAperture => tally[1] += 1,
                                    _ => tally[2] += 1,
                                }
                            }
                        }
                    }
                }
            }
            models.insert(base.model_path.clone(), tally);
        }
    }
    println!(
        "sunpath: {} distinct interior models, {parsed} parsed",
        models.len()
    );
    let mut claimed: Vec<_> = models
        .iter()
        .filter(|(_, t)| t[0] + t[1] + t[2] > 0)
        .collect();
    claimed.sort();
    for (model, t) in &claimed {
        println!(
            "sunpath-model shaft={} aperture={} passive={} {model}",
            t[0], t[1], t[2]
        );
    }

    struct Row {
        cell: String,
        name: String,
        show_sky: Option<bool>,
        shaft: usize,
        aperture: usize,
        passive: usize,
        sunlight: usize,
        refs: usize,
    }
    let mut rows = Vec::new();
    for cell in index.cells.cells.values() {
        let mut row = Row {
            cell: cell.editor_id.clone(),
            name: cell.display_name.clone().unwrap_or_default(),
            show_sky: cell.show_sky,
            shaft: 0,
            aperture: 0,
            passive: 0,
            sunlight: 0,
            refs: cell.references.len(),
        };
        for reference in cell.references.iter().filter(|r| !r.initially_disabled) {
            let Some(base) = index.cells.statics.get(&reference.base_form_id) else {
                continue;
            };
            if let Some(t) = models.get(&base.model_path) {
                row.shaft += t[0];
                row.aperture += t[1];
                row.passive += t[2];
            }
            if base.light_data.is_some() && base.editor_id.to_ascii_lowercase().contains("sunlight")
            {
                row.sunlight += 1;
            }
        }
        rows.push(row);
    }
    let total = rows.len();
    let with = |f: &dyn Fn(&Row) -> bool| rows.iter().filter(|r| f(r)).count();
    println!("sunpath-summary interior_cells={total}");
    println!(
        "sunpath-summary cells_with_shaft_or_aperture={}",
        with(&|r| r.shaft + r.aperture > 0)
    );
    println!(
        "sunpath-summary   of which_aperture={}",
        with(&|r| r.aperture > 0)
    );
    println!(
        "sunpath-summary   of which_show_sky={}",
        with(&|r| r.shaft + r.aperture > 0 && r.show_sky == Some(true))
    );
    println!(
        "sunpath-summary cells_passive_only={}",
        with(&|r| r.shaft + r.aperture == 0 && r.passive > 0)
    );
    println!(
        "sunpath-summary cells_show_sky={}",
        with(&|r| r.show_sky == Some(true))
    );
    println!(
        "sunpath-summary cells_with_sunlight_lights={}",
        with(&|r| r.sunlight > 0)
    );
    println!(
        "sunpath-summary cells_show_sky_without_any_medium={}",
        with(&|r| r.show_sky == Some(true) && r.shaft + r.aperture + r.passive == 0)
    );
    rows.sort_by(|a, b| {
        (b.aperture * 4 + b.shaft)
            .cmp(&(a.aperture * 4 + a.shaft))
            .then(b.sunlight.cmp(&a.sunlight))
            .then(a.cell.cmp(&b.cell))
    });
    for r in rows
        .iter()
        .filter(|r| r.shaft + r.aperture + r.sunlight > 0)
        .take(60)
    {
        println!(
            "sunpath-cell {:<34} show_sky={:<10} shaft={:<4} aperture={:<4} passive={:<4} sunlight={:<4} refs={:<5} {:?}",
            r.cell,
            format!("{:?}", r.show_sky),
            r.shaft,
            r.aperture,
            r.passive,
            r.sunlight,
            r.refs,
            r.name
        );
    }
}

/// A deterministic mixed registry for the trim tests: every fifth key a per-cell
/// precombine, every seventh animated (it carries a clip handle), and every
/// eleventh re-touched so access ticks are not simply insertion order.
fn mixed_deferred_registry(cap: usize, entries: usize) -> NifImportRegistry {
    let mut reg = registry_with_cap(cap);
    let _ = reg.set_eviction_deferred(true);
    for n in 0..entries {
        let key = if n % 5 == 0 {
            format!("meshes\\precombined\\{n:08x}_deadbeef_oc.nif")
        } else {
            format!("m{n}.nif")
        };
        if n % 7 == 0 {
            reg.set_clip_handle(key.clone(), n as u32);
        }
        let _ = reg.insert(key, Some(dummy_cached()));
    }
    let retouch: Vec<String> = (0..entries)
        .filter(|n| n % 11 == 0)
        .map(|n| {
            if n % 5 == 0 {
                format!("meshes\\precombined\\{n:08x}_deadbeef_oc.nif")
            } else {
                format!("m{n}.nif")
            }
        })
        .collect();
    reg.touch_keys(retouch.iter().map(String::as_str));
    reg
}

/// #6590 - the single-pass trim must evict exactly what the one-victim-at-a-time
/// policy did: precombine without a clip handle first, then any handle-less
/// entry, then animated ones, oldest tick first within each tier, and hand the
/// freed clip handles back in that order.
#[test]
fn bulk_trim_matches_the_one_victim_at_a_time_policy() {
    let mut reg = mixed_deferred_registry(40, 300);
    assert_eq!(reg.len(), 300);

    // Oracle: the pre-#6590 loop, run against a snapshot of the bookkeeping.
    let mut live: Vec<(String, u64, bool, bool)> = reg
        .access_tick
        .iter()
        .map(|(k, &t)| {
            (
                k.clone(),
                t,
                reg.clip_handles.contains_key(k),
                k.ends_with("_oc.nif") && k.contains("\\precombined\\"),
            )
        })
        .collect();
    let mut expected_freed = Vec::new();
    while live.len() > 40 {
        type Entry = (String, u64, bool, bool);
        let pick = |pred: &dyn Fn(&Entry) -> bool| {
            live.iter().enumerate().filter(|(_, e)| pred(e)).min_by_key(|(_, e)| e.1).map(|(i, _)| i)
        };
        let i = pick(&|e| e.3 && !e.2)
            .or_else(|| pick(&|e| !e.2))
            .or_else(|| pick(&|_| true))
            .expect("a victim exists");
        let victim = live.remove(i);
        if victim.2 {
            expected_freed.push(reg.clip_handles[&victim.0]);
        }
    }

    let freed = reg.set_eviction_deferred(false);
    assert_eq!(reg.len(), 40);
    assert_eq!(reg.evictions, 260);
    let mut kept: Vec<&String> = reg.core.cache.keys().collect();
    let mut expected_kept: Vec<&String> = live.iter().map(|e| &e.0).collect();
    kept.sort();
    expected_kept.sort();
    assert_eq!(kept, expected_kept, "the same survivors as the one-at-a-time policy");
    assert_eq!(freed, expected_freed, "the same clip handles, in the same order");
}

/// #6590 - settling a streaming batch at Fallout 4's working-set shape (about
/// 10,000 resident against a 2,048 cap) is a single pass over the registry, not
/// one sweep per eviction. The old loop took about a second per 10,000 entries
/// in an optimised build (and far longer unoptimised); the bound is loose
/// enough for a debug build on a loaded machine.
#[test]
fn settling_a_fallout_4_sized_batch_is_not_quadratic() {
    let mut reg = mixed_deferred_registry(2_048, 10_000);
    assert_eq!(reg.len(), 10_000);
    let started = std::time::Instant::now();
    let _ = reg.set_eviction_deferred(false);
    let elapsed = started.elapsed();
    assert_eq!(reg.len(), 2_048);
    assert_eq!(reg.evictions, 10_000 - 2_048);
    assert!(
        elapsed < std::time::Duration::from_millis(1_500),
        "trimming 10,000 entries to 2,048 took {elapsed:?} - the victim choice is no longer a single pass"
    );
}

/// #7947 — the Nellis hangar's architecture meshes are the building itself. A converted submesh gets no
/// raster entity and no BLAS, so a converter that claims one removes a wall. A window-pane converter matched
/// by size did exactly that to four of them.
///
/// `cargo test -p byroredux --bin byroredux -- --ignored fnv_nellis_hangar_architecture_is_never_replaced`
#[test]
#[ignore = "needs installed Fallout: New Vegas meshes (BYROREDUX_FNV_DATA)"]
fn fnv_nellis_hangar_architecture_is_never_replaced() {
    use byroredux_plugin::esm::test_paths;
    let meshes = test_paths::fnv_data_dir().join("Fallout - Meshes.bsa");
    if !meshes.is_file() {
        test_paths::require_or_skip(&meshes.display().to_string());
        return;
    }
    let extract = open_mesh_archives(&meshes.to_string_lossy());
    let mut pool = byroredux_core::string::StringPool::new();
    let mut replaced = Vec::new();
    for piece in [
        "center",
        "centerexl01",
        "centerexl02",
        "left",
        "leftexl01",
        "light",
        "right",
        "rightexr01",
    ] {
        let model = format!("architecture\\nellis afb\\nvnellishangarinterior{piece}.nif");
        let volumes = beam_volumes_of_model(&extract, &mut pool, &model)
            .unwrap_or_else(|| panic!("{model} must load from the shipped meshes"));
        replaced.extend(
            volumes
                .iter()
                .enumerate()
                .filter(|(_, claimed)| claimed.is_some())
                .map(|(submesh, _)| format!("{model} submesh {submesh}")),
        );
    }
    assert!(replaced.is_empty(), "hangar architecture replaced: {replaced:#?}");
}

/// #7948 — the window daylight-card match over a title's whole mesh archive, and where the matched
/// models are placed: `card` lines name each model and how many of its shapes are daylight cards; `placed`
/// lines count the model's placements in interior cells and in exterior cells. Asserts nothing.
///
/// `BYROREDUX_CARD_ESM=<master.esm> BYROREDUX_BEAM_ARCHIVE=<mesh archives, comma-separated>
/// cargo test -p byroredux --bin byroredux --release -- --ignored --nocapture window_daylight_card_census`
#[test]
#[ignore = "needs game data: BYROREDUX_CARD_ESM and BYROREDUX_BEAM_ARCHIVE"]
fn window_daylight_card_census() {
    use std::collections::BTreeMap;
    let archives = std::env::var("BYROREDUX_BEAM_ARCHIVE").expect("set BYROREDUX_BEAM_ARCHIVE");
    let mut models: BTreeMap<String, usize> = BTreeMap::new();
    for archive in archives.split(',').map(str::trim).filter(|a| !a.is_empty()) {
        let bsa = byroredux_bsa::BsaArchive::open(archive).expect("bsa");
        for path in bsa.list_files() {
            let lower = path.replace('/', "\\").to_ascii_lowercase();
            if !lower.ends_with(".nif") {
                continue;
            }
            let Ok(bytes) = bsa.extract(path) else { continue };
            let Ok(scene) = byroredux_nif::parse_nif(&bytes) else { continue };
            let mut pool = byroredux_core::string::StringPool::new();
            let meshes = byroredux_nif::import::import_nif(&scene, &mut pool);
            let cards = window_daylight_cards(&meshes, &pool);
            if cards > 0 {
                println!("card|{lower}|{cards}");
                models.insert(lower.trim_start_matches("meshes\\").to_string(), cards);
            }
        }
    }
    println!("card models: {}", models.len());
    let Ok(esm) = std::env::var("BYROREDUX_CARD_ESM") else {
        return;
    };
    let index = byroredux_plugin::esm::parse_esm(&std::fs::read(&esm).expect("read esm")).expect("parse esm");
    let mut placed: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let exteriors = index.cells.exterior_cells.values().flat_map(|cells| cells.values());
    for cell in index.cells.cells.values().chain(exteriors) {
        for reference in &cell.references {
            let Some(base) = index.cells.statics.get(&reference.base_form_id) else {
                continue;
            };
            let model = base.model_path.replace('/', "\\").to_ascii_lowercase();
            if models.contains_key(&model) {
                placed.entry(model).or_default()[usize::from(!cell.is_interior)] += 1;
            }
        }
    }
    for (model, [interior, exterior]) in &placed {
        println!("placed|{model}|interior={interior}|exterior={exterior}");
    }
}

/// #7948 — on the shipped New Vegas meshes, the interior window models each have exactly one daylight
/// card, and windows that carry their view some other way have none: the vault's (a painted glass
/// texture, no card) and the Nellis hangar's shell (a daylight backdrop of its own, matched by name).
///
/// `cargo test -p byroredux --bin byroredux -- --ignored fnv_window_daylight_cards_are_the_window_models`
#[test]
#[ignore = "needs installed Fallout: New Vegas meshes (BYROREDUX_FNV_DATA)"]
fn fnv_window_daylight_cards_are_the_window_models() {
    use byroredux_plugin::esm::test_paths;
    let archive = test_paths::fnv_data_dir().join("Fallout - Meshes.bsa");
    if !archive.is_file() {
        test_paths::require_or_skip(&archive.display().to_string());
        return;
    }
    let extract = open_mesh_archives(&archive.to_string_lossy());
    let mut pool = byroredux_core::string::StringPool::new();
    let mut cards_of = |model: &str| {
        let bytes = extract(model).unwrap_or_else(|e| panic!("{model}: {e}"));
        let scene = byroredux_nif::parse_nif(&bytes).unwrap_or_else(|e| panic!("{model}: {e}"));
        let meshes = byroredux_nif::import::import_nif_scene(&scene, &mut pool).meshes;
        window_daylight_cards(&meshes, &pool)
    };
    for model in [
        r"meshes\dungeons\nv_goodsprings\nvgsrmwindowseparate.nif",
        r"meshes\dungeons\nv_ushome\ushomrmwindow01.nif",
        r"meshes\architecture\goodsprings\nv_genstorewindow.nif",
        r"meshes\dungeons\nv_goodsprings\nvgsrmwallglass.nif",
    ] {
        assert_eq!(cards_of(model), 1, "{model}");
    }
    for model in [
        r"meshes\dungeons\vault\room\vrmwallwindow01.nif",
        r"meshes\architecture\nellis afb\nvnellishangarinteriorlight.nif",
    ] {
        assert_eq!(cards_of(model), 0, "{model}");
    }
}

/// The cards [`crate::fog::is_window_daylight_card`] matches in one model's meshes.
fn window_daylight_cards(
    meshes: &[byroredux_nif::import::ImportedMesh],
    pool: &byroredux_core::string::StringPool,
) -> usize {
    (0..meshes.len())
        .filter(|&i| {
            let texture = meshes[i].material.textures.base_color.and_then(|s| pool.resolve(s));
            let panes = (0..meshes.len())
                .filter(|&j| j != i && meshes[j].material.has_alpha)
                .map(|j| (&meshes[j], &meshes[j]));
            crate::fog::is_window_daylight_card(texture, &meshes[i].material, &meshes[i], &meshes[i], panes)
        })
        .count()
}

/// The alpha-test surface measurement is made once per distinct geometry for one set of inputs, and
/// again (uncached) for a placement whose inputs differ: a REFR texture or material swap must not
/// read the model's own result.
#[test]
fn alpha_test_surface_is_measured_once_per_input_set() {
    use super::spawn::alpha_cutout::SurfaceKey;
    use byroredux_nif::import::{ImportedMaterial, ImportedMesh};
    let mesh = || ImportedMesh::from_geometry(Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut cached = Arc::try_unwrap(dummy_cached()).ok().expect("a fresh Arc");
    cached.meshes = vec![mesh(), mesh()];
    let material = ImportedMaterial { alpha_test: true, alpha_threshold: 0.5, alpha_test_func: 6, ..Default::default() };
    let own = SurfaceKey::new("textures\\own_d.dds", &material);
    let swapped = SurfaceKey::new("textures\\swapped_d.dds", &material);
    let runs = std::cell::Cell::new(0u32);
    let measure = |value: Option<f32>| {
        let runs = &runs;
        move || {
            runs.set(runs.get() + 1);
            value
        }
    };

    assert_eq!(cached.alpha_test_surface_discard(0, own.clone(), measure(Some(0.02))), Some(0.02));
    assert_eq!(cached.alpha_test_surface_discard(0, own.clone(), measure(Some(0.9))), Some(0.02), "cached");
    assert_eq!(runs.get(), 1);

    assert_eq!(cached.alpha_test_surface_discard(0, swapped.clone(), measure(Some(0.9))), Some(0.9), "swap: fresh");
    assert_eq!(cached.alpha_test_surface_discard(0, swapped, measure(Some(0.9))), Some(0.9));
    assert_eq!(runs.get(), 3, "a swap is not cached over the model's own entry");
    assert_eq!(cached.alpha_test_surface_discard(0, own.clone(), measure(Some(0.9))), Some(0.02), "own entry kept");

    // An unmeasurable mesh is remembered as such; another mesh has its own slot.
    assert_eq!(cached.alpha_test_surface_discard(1, own.clone(), measure(None)), None);
    assert_eq!(cached.alpha_test_surface_discard(1, own.clone(), measure(Some(0.0))), None);
    // An index past the meshes measures every time rather than panicking.
    assert_eq!(cached.alpha_test_surface_discard(9, own, measure(Some(0.3))), Some(0.3));
}
