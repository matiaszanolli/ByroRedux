//! Pure-function tests for the streaming control loop (M40 Phase 1a).
//!
//! These cover [`compute_streaming_deltas`] and [`world_pos_to_grid`]
//! — the testable seams of the streaming system that don't require
//! Vulkan / a worker thread / a parsed `EsmIndex`. They pin the diff
//! semantics so a future refactor of the App-level driver can't
//! silently miscompute the load / unload set.

use super::{
    build_stream_parse_pool, classify_payload, compute_streaming_deltas, is_spt_model_path,
    join_with_timeout, parse_model_keys, pre_parse_cell_panic_safe, pre_parse_model_skip_reason,
    recv_next_batch_request, recv_next_live_request, stale_pending_coords, world_pos_to_grid, JoinTimeout, LoadCellPayload,
    LoadedCell, PayloadDecision, PreParseModelSkip, StreamingDeltas, StreamingLatencySummary,
    StreamingTelemetry, StreamingWorkerTimings, WorldStreamingState, lod_water_rebuild_due,
};
use crate::asset_provider::{ResolveExtractTotals, TextureProvider};
use crate::cell_loader::UnloadPhaseTimings;
use byroredux_core::ecs::storage::EntityId;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

fn loaded_set(coords: &[(i32, i32)]) -> HashMap<(i32, i32), LoadedCell> {
    coords
        .iter()
        .copied()
        .enumerate()
        .map(|(i, c)| {
            (
                c,
                LoadedCell {
                    cell_root: i as EntityId,
                },
            )
        })
        .collect()
}

#[test]
fn empty_loaded_set_loads_full_radius() {
    // Player at (0,0), radius_load = 1 → expect 9 cells loaded
    // (3×3 grid centered on player), nothing to unload.
    let deltas = compute_streaming_deltas(&HashMap::new(), (0, 0), 1, 2);
    assert_eq!(deltas.to_load.len(), 9);
    assert!(deltas.to_unload.is_empty());
    // Closest-first: the player's own cell should land at index 0.
    assert_eq!(deltas.to_load[0], (0, 0));
}

#[test]
fn fully_loaded_set_no_work() {
    // Player at (0,0), 3×3 grid loaded → no deltas.
    let loaded = loaded_set(&[
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, -1),
        (0, 0),
        (0, 1),
        (1, -1),
        (1, 0),
        (1, 1),
    ]);
    let deltas = compute_streaming_deltas(&loaded, (0, 0), 1, 2);
    assert_eq!(deltas, StreamingDeltas::default());
}

#[test]
fn moving_one_cell_loads_three_unloads_zero() {
    // Player crosses from (0,0) to (1,0). With radius_load=1 and
    // radius_unload=2, the new desired ring picks up 3 new cells on
    // the +x edge but nothing falls outside the unload radius yet
    // (the now-far -x edge is still within Chebyshev 2 of the new
    // player pos).
    let loaded = loaded_set(&[
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, -1),
        (0, 0),
        (0, 1),
        (1, -1),
        (1, 0),
        (1, 1),
    ]);
    let deltas = compute_streaming_deltas(&loaded, (1, 0), 1, 2);
    // New cells along the +x edge — all Chebyshev distance 1 from
    // player, so the closest-first sort drops to lexical (gx, gy)
    // tiebreak: gy = -1, 0, 1.
    assert_eq!(deltas.to_load, vec![(2, -1), (2, 0), (2, 1)]);
    // Nothing to unload — Chebyshev distance from (1,0) to (-1,*)
    // is 2, still inside radius_unload=2.
    assert!(deltas.to_unload.is_empty());
}

#[test]
fn moving_two_cells_loads_and_unloads() {
    // Player crosses from (0,0) to (2,0). Now -x edge is at
    // Chebyshev distance 3 from player, outside unload_radius=2.
    // The new desired set centred on (2,0) overlaps the old loaded
    // set (centred on (0,0)) only in the column gx=1, so 6 of the
    // 9 desired cells are new: gx=2 (Chebyshev 1) and gx=3
    // (Chebyshev 2). Closest-first then lexical gives:
    //   gx=2 first (distance 1): gy = -1, 0, 1
    //   gx=3 next (distance 2):  gy = -1, 0, 1
    let loaded = loaded_set(&[
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, -1),
        (0, 0),
        (0, 1),
        (1, -1),
        (1, 0),
        (1, 1),
    ]);
    let deltas = compute_streaming_deltas(&loaded, (2, 0), 1, 2);
    // (2,0) is the player's own cell (Chebyshev 0) → sorts first.
    // Then ring 1 = gx=2, gy=±1 (lexical on gy: -1, 1).
    // Then ring 2 = gx=3, gy ∈ {-1, 0, 1} (lexical on gy).
    assert_eq!(
        deltas.to_load,
        vec![(2, 0), (2, -1), (2, 1), (3, -1), (3, 0), (3, 1)]
    );
    // Old -x edge falls outside radius_unload (Chebyshev 3).
    assert_eq!(deltas.to_unload, vec![(-1, -1), (-1, 0), (-1, 1)]);
}

#[test]
fn hysteresis_prevents_boundary_thrash() {
    // Player at (1,0), 3×3 around (0,0) is loaded. radius_load=1,
    // radius_unload=2. The cell (-1,0) is at Chebyshev distance 2 from
    // player — exactly on the unload boundary, MUST stay loaded.
    // Pre-hysteresis (single radius), the same player position would
    // unload (-1,0) the moment it left the load radius and reload it
    // the next step back, thrashing every frame at the boundary.
    let loaded = loaded_set(&[
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, -1),
        (0, 0),
        (0, 1),
        (1, -1),
        (1, 0),
        (1, 1),
    ]);
    let deltas = compute_streaming_deltas(&loaded, (1, 0), 1, 2);
    assert!(
        deltas.to_unload.is_empty(),
        "cells at exactly radius_unload=2 must stay loaded: {:?}",
        deltas.to_unload
    );
}

#[test]
fn closest_first_load_order() {
    // Empty world, player at (5, 5), radius=2 → expect 25 cells.
    // The player's own cell is index 0, then the 8 cells of the
    // immediate ring (Chebyshev=1), then the outer 16 cells
    // (Chebyshev=2). Pre-fix arbitrary ordering would surface the
    // visible cell-of-arrival as one of 25 in unspecified order.
    let deltas = compute_streaming_deltas(&HashMap::new(), (5, 5), 2, 3);
    assert_eq!(deltas.to_load.len(), 25);
    assert_eq!(deltas.to_load[0], (5, 5));
    // Indices 1..=8 are all Chebyshev distance 1.
    for c in &deltas.to_load[1..=8] {
        let d = (c.0 - 5).abs().max((c.1 - 5).abs());
        assert_eq!(d, 1, "expected ring-1 cell, got {:?}", c);
    }
    // Indices 9..=24 are all Chebyshev distance 2.
    for c in &deltas.to_load[9..=24] {
        let d = (c.0 - 5).abs().max((c.1 - 5).abs());
        assert_eq!(d, 2, "expected ring-2 cell, got {:?}", c);
    }
}

#[test]
fn radius_zero_loads_only_the_player_cell() {
    // Edge case: radius_load=0 → only the player's cell. radius_unload
    // must be >= radius_load; passing 1 to keep hysteresis valid.
    let deltas = compute_streaming_deltas(&HashMap::new(), (3, -2), 0, 1);
    assert_eq!(deltas.to_load, vec![(3, -2)]);
    assert!(deltas.to_unload.is_empty());
}

#[test]
fn world_pos_to_grid_origin() {
    assert_eq!(world_pos_to_grid(0.0, 0.0), (0, 0));
}

#[test]
fn world_pos_to_grid_positive_quadrant() {
    // Source-y axis is negated when populating world-z; cell (1, 1)
    // mid-point lives at source (4096+2048, 4096+2048, 0) which lands
    // at world (6144, *, -6144).
    assert_eq!(world_pos_to_grid(6144.0, -6144.0), (1, 1));
}

#[test]
fn world_pos_to_grid_negative_quadrant() {
    // Source (-4096, -4096, 0) → world (-4096, *, 4096) → grid (-1, -1).
    assert_eq!(world_pos_to_grid(-2048.0, 2048.0), (-1, -1));
}

#[test]
fn world_pos_to_grid_floor_semantics() {
    // floor(0.999 / 4096) = 0; floor(-0.001 / 4096) = -1. Catches
    // the off-by-one that would put a player straddling the boundary
    // into the wrong cell.
    assert_eq!(world_pos_to_grid(4095.99, 0.0), (0, 0));
    assert_eq!(world_pos_to_grid(4096.01, 0.0), (1, 0));
    assert_eq!(world_pos_to_grid(-0.01, 0.0), (-1, 0));
}

// ── Boundary benchmark telemetry (#2376 / EX-06) ───────────────

#[test]
fn streaming_telemetry_records_independent_ready_deadlines() {
    let start = Instant::now();
    let mut telemetry = StreamingTelemetry::default();
    assert!(!telemetry.boundary_in_progress());
    telemetry.begin_boundary((8, -3), start);
    assert!(telemetry.boundary_in_progress());
    telemetry.observe_pending(7);
    telemetry.record_queued_cells(7);
    telemetry.record_dispatch_slice(Duration::from_millis(2));
    telemetry.record_unload_slice(Duration::from_millis(1), 3);
    telemetry.record_unload_phases(UnloadPhaseTimings {
        ownership_index: Duration::from_millis(1),
        snapshot_capture: Duration::from_millis(1),
        handle_collection: Duration::from_millis(2),
        gpu_release: Duration::from_millis(3),
        owned_state_release: Duration::from_millis(4),
        despawn: Duration::from_millis(5),
        finalization: Duration::from_millis(6),
    });
    telemetry.record_worker(StreamingWorkerTimings {
        queue_wait: Duration::from_millis(6),
        worker: Duration::from_millis(8),
        batch_duplicate_skips: 4,
        ..StreamingWorkerTimings::default()
    });
    telemetry.record_apply_slice(
        Duration::from_millis(3),
        true,
        ResolveExtractTotals {
            elapsed: Duration::from_millis(2),
            count: 5,
            prefetched: 3,
        },
    );
    // Idle slices are not samples, and neither is their texture extraction.
    telemetry.record_apply_slice(
        Duration::from_millis(99),
        false,
        ResolveExtractTotals {
            elapsed: Duration::from_millis(40),
            count: 9,
            prefetched: 9,
        },
    );
    telemetry.record_lod_slice(Duration::from_millis(4), 2);
    telemetry.record_lod_slice(Duration::from_millis(99), 0);

    let full = telemetry
        .settle_full_detail(start + Duration::from_millis(12))
        .expect("full-detail sample");
    let lod = telemetry
        .settle_lod(start + Duration::from_millis(30))
        .expect("LOD sample");
    assert!(!telemetry.boundary_in_progress());

    assert_eq!(full, ((8, -3), Duration::from_millis(12)));
    assert_eq!(lod, ((8, -3), Duration::from_millis(30)));
    assert_eq!(telemetry.boundary_crossings, 1);
    assert_eq!(telemetry.full_detail.samples, 1);
    assert_eq!(telemetry.lod.samples, 1);
    assert_eq!(telemetry.apply_slices.samples, 1);
    assert_eq!(
        telemetry.apply_texture_extract.total,
        Duration::from_millis(2)
    );
    assert_eq!(telemetry.apply_texture_extracts, 5);
    assert_eq!(telemetry.apply_texture_prefetched, 3);
    assert_eq!(telemetry.lod_slices.samples, 1);
    assert_eq!(telemetry.worker_parse.samples, 1);
    assert_eq!(telemetry.worker_batch_duplicate_skips, 4);
    assert_eq!(telemetry.unload_despawn.max, Duration::from_millis(5));
    assert_eq!(telemetry.unload_finalization.max, Duration::from_millis(6));
    assert_eq!(telemetry.queued_cells, 7);
    assert_eq!(telemetry.unloaded_cells, 3);
    assert_eq!(telemetry.peak_pending, 7);
    assert!(telemetry
        .bench_line()
        .contains("unsettled_full=0 unsettled_lod=0"));
    assert!(telemetry
        .bench_line()
        .contains("unload_despawn_max_ms=5.00 unload_finalize_max_ms=6.00"));
    assert!(telemetry
        .bench_line()
        .contains("worker_batch_duplicate_skips=4"));
    // #6106 — refused geometry uploads are counted and shown.
    assert!(telemetry.bench_line().contains("full_detail_refusals=0"));
    telemetry.record_full_detail_refusals(3);
    telemetry.record_full_detail_refusals(2);
    assert_eq!(telemetry.full_detail_geometry_refusals, 5);
    assert!(telemetry.bench_line().contains("full_detail_refusals=5"));
    assert!(telemetry.bench_line().contains(
        "apply_total_ms=3.00 apply_tex_extracts=5 apply_tex_extract_total_ms=2.00 \
         apply_tex_extract_max_ms=2.00 apply_tex_prefetched=3"
    ));
}

/// EX-06 / #2376 — every phase must report a distribution, not just an
/// average. Nearest-rank over the retained window, matching
/// `bench_frame_distribution` so per-phase and whole-frame numbers in one
/// bench line are read the same way.
#[test]
fn latency_summary_reports_nearest_rank_percentiles() {
    let mut summary = StreamingLatencySummary::default();
    // 1..=20 ms, deliberately out of order — the reader sorts.
    for ms in [
        20, 3, 11, 7, 15, 1, 19, 5, 9, 13, 17, 2, 4, 6, 8, 10, 12, 14, 16, 18,
    ] {
        summary.record(Duration::from_millis(ms));
    }
    let [p50, p95, max] = summary.percentiles_ms();
    assert_eq!(summary.samples, 20);
    assert!((p50 - 10.0).abs() < 1e-6, "p50 was {p50}");
    assert!((p95 - 19.0).abs() < 1e-6, "p95 was {p95}");
    assert!((max - 20.0).abs() < 1e-6, "max was {max}");

    // An empty summary reports zeroes rather than dividing by nothing.
    let [p50, p95, max] = StreamingLatencySummary::default().percentiles_ms();
    assert_eq!([p50, p95, max], [0.0, 0.0, 0.0]);
}

/// The window is bounded, but `max` is not: a hitch that scrolled out of the
/// retained samples still happened, and dropping it would defeat the point of
/// the measurement.
#[test]
fn latency_summary_keeps_all_time_max_after_the_window_wraps() {
    let mut summary = StreamingLatencySummary::default();
    summary.record(Duration::from_millis(500)); // the hitch
    for _ in 0..300 {
        summary.record(Duration::from_millis(1));
    }
    let [p50, p95, max] = summary.percentiles_ms();
    assert_eq!(summary.samples, 301);
    assert!(
        (p50 - 1.0).abs() < 1e-6,
        "window should have wrapped past the hitch"
    );
    assert!((p95 - 1.0).abs() < 1e-6);
    assert!(
        (max - 500.0).abs() < 1e-6,
        "the all-time max must survive the window wrapping, got {max}"
    );
}

/// The bench line carries a p50/p95/max triple for each phase EX-06 names.
#[test]
fn bench_line_emits_per_phase_distributions() {
    let mut telemetry = StreamingTelemetry::default();
    let start = Instant::now();
    telemetry.begin_boundary((1, 0), start);
    telemetry.record_apply_slice(
        Duration::from_millis(3),
        true,
        ResolveExtractTotals::default(),
    );
    telemetry.record_unload_slice(Duration::from_millis(2), 1);
    telemetry.record_lod_slice(Duration::from_millis(1), 1);
    telemetry.record_worker(StreamingWorkerTimings {
        queue_wait: Duration::from_millis(4),
        worker: Duration::from_millis(6),
        batch_duplicate_skips: 2,
        ..StreamingWorkerTimings::default()
    });

    let line = telemetry.bench_line();
    for phase in [
        "queue_wait",
        "worker_parse",
        "apply",
        "apply_tex_extract",
        "unload",
        "lod_slice",
        "full_detail",
    ] {
        for stat in ["p50_ms", "p95_ms", "p100_ms"] {
            assert!(
                line.contains(&format!("{phase}_{stat}=")),
                "bench line is missing {phase}_{stat}: {line}"
            );
        }
    }
    // Single samples put p50 and p95 on the same value.
    assert!(line.contains("apply_p50_ms=3.00 apply_p95_ms=3.00 apply_p100_ms=3.00"));
    assert!(line.contains("queue_wait_p50_ms=4.00"));
    assert!(line.contains("worker_parse_p95_ms=6.00"));
}

#[test]
fn streaming_telemetry_surfaces_superseded_boundaries() {
    let start = Instant::now();
    let mut telemetry = StreamingTelemetry::default();
    telemetry.begin_boundary((1, 0), start);
    telemetry
        .settle_full_detail(start + Duration::from_millis(5))
        .expect("first full-detail sample");

    telemetry.begin_boundary((2, 0), start + Duration::from_millis(10));

    assert_eq!(telemetry.boundary_crossings, 2);
    assert_eq!(telemetry.superseded_full_detail, 0);
    assert_eq!(telemetry.superseded_lod, 1);
    assert!(telemetry
        .bench_line()
        .contains("unsettled_full=1 unsettled_lod=1"));
}

// ── Payload generation-counter gate (M40 Phase 1b) ──────────────

#[test]
fn payload_decision_apply_on_matching_generation() {
    // Pending request at gen=7 for (3, 4). Worker payload comes back
    // tagged with the same gen. Drain must apply.
    let mut pending = HashMap::new();
    pending.insert((3, 4), 7u64);
    let decision = classify_payload(&pending, (3, 4), 7);
    assert_eq!(decision, PayloadDecision::Apply);
}

#[test]
fn payload_decision_stale_no_pending_on_unloaded_cell() {
    // Cell was unloaded while the payload was in flight. Pending
    // map has no entry for the coord. Drain must drop the payload —
    // applying it would re-spawn entities the player already left
    // behind.
    let pending = HashMap::new();
    let decision = classify_payload(&pending, (3, 4), 7);
    assert_eq!(decision, PayloadDecision::StaleNoPending);
}

#[test]
fn payload_decision_stale_newer_pending_on_reload_cycle() {
    // Player walked out of (3, 4) (pending entry cleared), then back
    // into it (new request with gen=12). The original gen=7 payload
    // arrives late. Drain must drop it — applying would clobber the
    // gen=12 entity set with the older worker output.
    let mut pending = HashMap::new();
    pending.insert((3, 4), 12u64);
    let decision = classify_payload(&pending, (3, 4), 7);
    assert_eq!(
        decision,
        PayloadDecision::StaleNewerPending {
            pending_generation: 12,
            payload_generation: 7,
        }
    );
}

#[test]
fn payload_decision_does_not_consult_unrelated_coords() {
    // pending[(3, 4)] should not gate decisions for (0, 0).
    let mut pending = HashMap::new();
    pending.insert((3, 4), 7u64);
    assert_eq!(
        classify_payload(&pending, (0, 0), 7),
        PayloadDecision::StaleNoPending
    );
}

// ── Pending-request cancellation on ring exit (#2113 / D7-01) ──

#[test]
fn stale_pending_coords_drops_requests_outside_unload_radius() {
    // Player at (0,0); a request for (5,5) was dispatched while the
    // player was nearby but has since fallen well outside radius_unload.
    // It must be flagged stale so the eventual payload is discarded
    // instead of spawning a cell the player already left.
    let mut pending = HashMap::new();
    pending.insert((5, 5), 3u64);
    assert_eq!(stale_pending_coords(&pending, (0, 0), 2), vec![(5, 5)]);
}

#[test]
fn stale_pending_coords_keeps_requests_inside_unload_radius() {
    // A request still within the hysteresis band must not be cancelled —
    // it's still expected to complete and spawn.
    let mut pending = HashMap::new();
    pending.insert((1, 1), 3u64);
    assert!(stale_pending_coords(&pending, (0, 0), 2).is_empty());
}

#[test]
fn stale_pending_coords_boundary_is_inclusive() {
    // Exactly at radius_unload must stay pending — matches
    // `compute_streaming_deltas`'s `d > radius_unload` unload gate
    // (hysteresis boundary is inclusive of radius_unload itself).
    let mut pending = HashMap::new();
    pending.insert((2, 0), 3u64);
    assert!(stale_pending_coords(&pending, (0, 0), 2).is_empty());
}

// ── Worker panic recovery (#854) ────────────────────────────────

#[test]
fn worker_panic_safe_recovers_panic_with_empty_payload() {
    // Pre-#854: a panic inside `pre_parse_cell` (e.g. a parser-level
    // `unwrap()` regression on vanilla content) propagated up the
    // worker thread, dropped `request_rx`, and silently disabled
    // streaming for the rest of the session. The guard converts the
    // panic into an empty payload tagged with the same coords +
    // generation so the drain step clears `pending` and the worker
    // stays alive for the next request.
    let payload = pre_parse_cell_panic_safe(3, 4, 7, || {
        panic!("simulated parser panic on bad NIF");
    });
    assert_eq!(payload.gx, 3);
    assert_eq!(payload.gy, 4);
    assert_eq!(payload.generation, 7);
    assert!(
        payload.parsed.is_empty(),
        "panic recovery must emit an empty parsed map"
    );
}

#[test]
fn worker_panic_safe_passes_through_normal_payload() {
    // Sanity: the guard is transparent on the success path.
    let mut parsed_in = HashMap::new();
    parsed_in.insert("test/model.nif".to_string(), None);
    let payload = pre_parse_cell_panic_safe(1, 2, 5, || LoadCellPayload {
        gx: 1,
        gy: 2,
        generation: 5,
        timings: Default::default(),
        parsed: parsed_in,
        grown_trees: Vec::new(),
    });
    assert_eq!(payload.gx, 1);
    assert_eq!(payload.gy, 2);
    assert_eq!(payload.generation, 5);
    assert_eq!(payload.parsed.len(), 1);
    assert!(payload.parsed.contains_key("test/model.nif"));
}

// ── Same-dispatch NIF memo (#3670) ───────────────────────────────

#[test]
fn pre_parse_filter_checks_the_frozen_cache_before_the_batch_memo() {
    let cached_keys = HashSet::from([String::from("cached.nif")]);
    let batch_keys = HashSet::from([String::from("shared.nif")]);

    assert_eq!(
        pre_parse_model_skip_reason("cached.nif", &cached_keys, &batch_keys),
        Some(PreParseModelSkip::Cached)
    );
    assert_eq!(
        pre_parse_model_skip_reason("shared.nif", &cached_keys, &batch_keys),
        Some(PreParseModelSkip::BatchDuplicate)
    );
    assert_eq!(
        pre_parse_model_skip_reason("fresh.nif", &cached_keys, &batch_keys),
        None
    );
}

#[test]
fn worker_batch_memo_is_cleared_at_an_empty_queue_boundary() {
    let (request_tx, request_rx) = std::sync::mpsc::channel();
    request_tx.send(1u8).unwrap();
    request_tx.send(2u8).unwrap();

    let mut batch_keys = HashSet::from([String::from("shared.nif")]);
    assert_eq!(
        recv_next_batch_request(&request_rx, &mut batch_keys),
        Some(1)
    );
    assert_eq!(
        recv_next_batch_request(&request_rx, &mut batch_keys),
        Some(2)
    );

    // With no queued request left, disconnecting the producer exercises the
    // same empty-queue branch without making the test wait indefinitely.
    drop(request_tx);
    assert_eq!(recv_next_batch_request(&request_rx, &mut batch_keys), None);
    assert!(
        batch_keys.is_empty(),
        "keys from one dispatch must not survive its empty-queue boundary"
    );
}

/// #5491 — shutdown must cancel the queue, not only close it. A worker
/// looping over 49 queued 50 ms requests used to keep draining them after
/// the sender dropped (`recv` returns queued messages until empty), so the
/// join hit its deadline. With the cancel flag set first, it exits after
/// the request already in flight.
#[test]
fn cancel_flag_stops_a_worker_with_a_queued_backlog() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let (request_tx, request_rx) = std::sync::mpsc::channel::<u32>();
    for i in 0..49 {
        request_tx.send(i).unwrap();
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let handled = Arc::new(AtomicUsize::new(0));
    let (worker_cancel, worker_handled) = (Arc::clone(&cancel), Arc::clone(&handled));
    let worker = std::thread::spawn(move || {
        let mut batch_keys = HashSet::new();
        while recv_next_live_request(&request_rx, &mut batch_keys, &worker_cancel).is_some() {
            std::thread::sleep(Duration::from_millis(50)); // one slow cell
            worker_handled.fetch_add(1, Ordering::SeqCst);
        }
    });

    std::thread::sleep(Duration::from_millis(10)); // a request is in flight
    let started = Instant::now();
    cancel.store(true, Ordering::Release);
    drop(request_tx);
    join_with_timeout(worker, Duration::from_secs(1)).expect("the worker must exit promptly");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "join took {:?} — the backlog was parsed instead of cancelled",
        started.elapsed()
    );
    assert!(
        handled.load(Ordering::SeqCst) <= 2,
        "only the in-flight request may complete, handled {}",
        handled.load(Ordering::SeqCst)
    );
}

// ── #856 / C6-NEW-03 — join_with_timeout regression coverage ─────
//
// Pins the watcher-thread pattern used by
// [`WorldStreamingState::shutdown`]. The streaming worker itself is
// too heavy to wire into a unit test (needs `ExteriorWorldContext`,
// providers, an mpsc pipeline), but `join_with_timeout` is the
// load-bearing piece and is trivially testable against a synthetic
// thread.

#[test]
fn join_with_timeout_returns_ok_when_thread_finishes_before_deadline() {
    let handle = std::thread::Builder::new()
        .name("byro-test-quick".into())
        .spawn(|| std::thread::sleep(std::time::Duration::from_millis(10)))
        .expect("spawn quick test thread");
    let res = join_with_timeout(handle, std::time::Duration::from_millis(500));
    assert_eq!(res, Ok(()));
}

#[test]
fn join_with_timeout_returns_timeout_when_thread_outlives_deadline() {
    let handle = std::thread::Builder::new()
        .name("byro-test-slow".into())
        .spawn(|| std::thread::sleep(std::time::Duration::from_millis(500)))
        .expect("spawn slow test thread");
    let res = join_with_timeout(handle, std::time::Duration::from_millis(50));
    assert_eq!(res, Err(JoinTimeout));
    // Don't block test wall-clock waiting for the detached watcher —
    // the spawned sleep thread will complete on its own. The
    // detached-watcher behaviour matches the production shutdown
    // path's fallback when the bound fires.
}

#[test]
fn join_with_timeout_passes_through_a_panicking_thread_as_ok() {
    // The streaming worker installs its own panic guard
    // (`pre_parse_cell_panic_safe`), so a panic shouldn't reach
    // `join_with_timeout`. But the helper is a general join utility —
    // a panic in the joined thread means it's *done*, not hung, so
    // the contract is "Ok (thread terminated)" rather than propagating
    // the panic payload to the caller.
    let handle = std::thread::Builder::new()
        .name("byro-test-panic".into())
        .spawn(|| {
            panic!("synthetic panic for join_with_timeout test");
        })
        .expect("spawn panicking test thread");
    // The thread panics near-instantly, so `join_with_timeout` returns
    // `Ok` on its first or second poll regardless of this bound — the
    // timeout only matters on the failure path. Keep it generous (not
    // the production 500 ms) so a saturated CI runner that starves the
    // spawned thread past a tight deadline can't flake this into a
    // spurious `JoinTimeout`. See #1169 for the helper's contract.
    let res = join_with_timeout(handle, std::time::Duration::from_secs(30));
    assert_eq!(res, Ok(()));
}

// ── #3089 / CONC-2026-08-16-01 — dedicated stream-parse pool ──────────
//
// The cell-stream worker's Phase 2 fan-out must run on its own rayon
// pool, not the global one the ECS scheduler's `Stage::Update` parallel
// batch also dispatches into — otherwise a large fresh-parse burst
// contends with the frame's own parallel work for the same threads.
// These pin the two properties that make the fix real: the pool leaves
// headroom (doesn't claim every logical core), and tasks run on it
// actually execute on its dedicated, distinctly-named threads rather
// than silently falling back to the global pool.
//
// #3378 — "headroom" here means a cap on oversubscription, not a core
// partition. Nothing resizes rayon's global pool, so it keeps all `N`
// threads regardless of what this pool is sized to; see
// `build_stream_parse_pool`'s docs.

#[test]
fn stream_parse_pool_leaves_headroom_for_the_frame_pool() {
    let pool = build_stream_parse_pool();
    let total = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let expected = (total / 2).max(1);
    assert_eq!(
        pool.current_num_threads(),
        expected,
        "dedicated stream-parse pool must be sized to half the logical cores (floored at 1), \
         not the full machine — the cap bounds oversubscription against the global pool, \
         which keeps all its threads (#3378)"
    );
    if total > 1 {
        assert!(
            pool.current_num_threads() < total,
            "a dedicated pool sized to the whole machine gives back none of the isolation #3089 asks for"
        );
    }
}

#[test]
fn stream_parse_pool_runs_tasks_on_its_own_dedicated_threads() {
    let pool = build_stream_parse_pool();
    // `install` runs the closure (and anything it spawns via
    // `into_par_iter`) on `pool`'s own workers — this reads back the
    // current thread's name from inside that closure to confirm Phase
    // 2's fan-out doesn't land on a rayon-global worker (which would
    // have no name, or a differently-prefixed one).
    let name = pool.install(|| std::thread::current().name().map(str::to_string));
    assert!(
        name.as_deref()
            .is_some_and(|n| n.starts_with("byro-stream-parse-")),
        "cell-stream Phase 2 task ran on an unexpected thread ({name:?}) — it must stay on the \
         dedicated pool, never rayon's global pool, or #3089's contention returns"
    );
}

#[test]
fn pre_parse_parallel_branch_uses_the_dedicated_pool() {
    let pool = build_stream_parse_pool();
    let tex_provider = TextureProvider::new();
    let keys = (0..8)
        .map(|index| format!("meshes\\synthetic-{index}.nif"))
        .collect();
    let (results, thread_names) = parse_model_keys(keys, &pool, &tex_provider);

    assert_eq!(results.len(), 8, "fixture must cross PRE_PARSE_RAYON_MIN");
    assert!(
        !thread_names.is_empty(),
        "parallel branch recorded no workers"
    );
    assert!(
        thread_names
            .iter()
            .all(|name| name.starts_with("byro-stream-parse-")),
        "production Phase 2 escaped its dedicated pool: {thread_names:?}"
    );
}

// ── .spt extension check is char-boundary safe (SPT-2026-09-29-D3-02) ──

#[test]
fn spt_check_tolerates_a_non_ascii_tail() {
    // The old byte-index slice panicked here: `x\u{FFFD}ab` puts the last
    // byte of the 3-byte replacement char exactly 4 from the end.
    assert!(is_spt_model_path("x\u{FFFD}ab.spt"));
    assert!(!is_spt_model_path("x\u{FFFD}ab.nif"));
    // The reported shape — a cp1252 byte decoded to U+FFFD inside the tail.
    assert!(is_spt_model_path("trees\\lava\u{FFFD}d.spt"));
    assert!(!is_spt_model_path("meshes\\tree.nif"));
    // Vanilla shapes keep their verdicts.
    assert!(is_spt_model_path("meshes\\landscape\\trees\\beechautotrees.spt"));
    assert!(is_spt_model_path("BEECHAUTO.SPT"));
    assert!(!is_spt_model_path("meshes\\tree.sptx"));
    assert!(!is_spt_model_path(".sp"));
    assert!(!is_spt_model_path(""));
}

#[test]
fn spt_check_is_case_insensitive_on_the_extension_only() {
    assert!(is_spt_model_path("TREE.SPT"));
    assert!(is_spt_model_path("tree.Spt"));
    assert!(!is_spt_model_path("SPT.sptx"));
}


/// #5705 — a crossing applies its ring one cell at a time; the distant-water
/// rebuild (a fence-waited upload) must run once when the apply settles, not
/// once per landed cell.
#[test]
fn lod_water_rebuilds_once_per_settled_crossing() {
    let frame = Duration::from_millis(16);
    let mut rebuilds = 0u32;
    let mut since_last: Option<Duration> = None;
    let mut waited = Duration::ZERO;
    let mut wanted = true;
    // 90 frames (~1.4 s) of cell-by-cell apply, then 20 settled frames.
    for step in 0..110 {
        let settled = step >= 90;
        if wanted && lod_water_rebuild_due(settled, since_last, waited) {
            rebuilds += 1;
            wanted = false; // the rebuild consumes the dirty flag
            since_last = Some(Duration::ZERO);
            waited = Duration::ZERO;
        } else {
            since_last = since_last.map(|age| age + frame);
            waited += frame;
        }
    }
    assert_eq!(rebuilds, 1, "one rebuild for the whole crossing");
}

/// #5705 — the settle wait is bounded so continuous crossings cannot starve
/// the rebuild, and the 250 ms spacing floor still applies.
#[test]
fn lod_water_rebuild_defer_is_bounded_and_spaced() {
    let max = WorldStreamingState::LOD_WATER_MAX_DEFER;
    assert!(!lod_water_rebuild_due(false, None, max - Duration::from_millis(1)));
    assert!(lod_water_rebuild_due(false, None, max));
    assert!(lod_water_rebuild_due(true, None, Duration::ZERO));
    let floor = WorldStreamingState::LOD_WATER_REBUILD_INTERVAL;
    assert!(!lod_water_rebuild_due(true, Some(floor - Duration::from_millis(1)), max));
    assert!(lod_water_rebuild_due(true, Some(floor), Duration::ZERO));
}

/// #6093 — a `Starved` LOD reconcile clears `lod_reconcile_pending`, so no later
/// frame reaches the settle arm. The boundary must close as its own terminal
/// state, or `boundary_in_progress()` stays true until the next crossing and the
/// `grid-cross` / `grid-soak` bench clock (which holds while one is active)
/// never advances.
#[test]
fn a_starved_lod_boundary_closes_instead_of_freezing_the_bench_clock() {
    let mut telemetry = StreamingTelemetry::default();
    let start = Instant::now();
    telemetry.begin_boundary((4, 2), start);
    telemetry.settle_full_detail(start + Duration::from_millis(5));
    assert!(telemetry.boundary_in_progress(), "LOD is still outstanding");

    assert_eq!(telemetry.starve_lod(), Some((4, 2)));
    assert!(
        !telemetry.boundary_in_progress(),
        "the starved boundary must release the bench clock"
    );
    assert_eq!(telemetry.starved_lod, 1);
    assert_eq!(
        telemetry.lod.samples, 0,
        "a reconcile that did not finish the work must not add a settle latency"
    );

    let line = telemetry.bench_line();
    assert!(line.contains("unsettled_lod=0"), "{line}");
    assert!(line.contains("lod_starved=1"), "{line}");
    assert_eq!(
        telemetry.superseded_lod, 0,
        "a closed starved boundary is not superseded by the next crossing"
    );
    telemetry.begin_boundary((5, 2), start + Duration::from_millis(50));
    assert_eq!(telemetry.superseded_lod, 0);
}

/// #6093 — the retry (#6092) that later settles the same ring finds no active
/// boundary and stays silent; a starve with nothing active is a no-op too.
#[test]
fn starving_or_settling_an_already_closed_lod_phase_is_a_noop() {
    let mut telemetry = StreamingTelemetry::default();
    assert_eq!(telemetry.starve_lod(), None, "nothing active");
    let start = Instant::now();
    telemetry.begin_boundary((0, 0), start);
    telemetry.settle_full_detail(start);
    assert!(telemetry.starve_lod().is_some());
    assert_eq!(telemetry.starve_lod(), None, "already closed");
    assert_eq!(telemetry.settle_lod(start), None, "the retry's settle is silent");
    assert_eq!(telemetry.starved_lod, 1);
}

/// #6093 — a boundary whose full-detail half is still working stays active
/// after a starve: starving closes only the LOD phase.
#[test]
fn starving_lod_leaves_an_unsettled_full_detail_phase_open() {
    let mut telemetry = StreamingTelemetry::default();
    let start = Instant::now();
    telemetry.begin_boundary((1, 1), start);
    telemetry.starve_lod();
    assert!(telemetry.boundary_in_progress());
    assert!(telemetry.bench_line().contains("unsettled_full=1"));
    telemetry.settle_full_detail(start + Duration::from_millis(9));
    assert!(!telemetry.boundary_in_progress());
}

/// #6093 — the gate reads the held-back count: a ring that lost quads is a
/// FAIL even though it reads as complete, and the machine line carries the
/// count for `m-exteriors.sh`-style gates to fail on.
#[test]
fn lod_coverage_with_held_back_quads_fails_its_verdict() {
    use byroredux_core::ecs::LodCoverageStats;
    let clean = LodCoverageStats {
        sampled: true,
        settled: true,
        ..Default::default()
    };
    assert_eq!(clean.verdict(), "PASS");
    assert!(clean.machine_line().contains("held_back=0"));

    let starved = LodCoverageStats {
        held_back: 352,
        ..clean
    };
    assert_eq!(
        starved.verdict(),
        "FAIL",
        "352 quads lost at a closed pool must not read as a passing horizon"
    );
    assert!(starved.machine_line().contains("held_back=352"));
}

#[test]
fn exterior_streaming_step_keeps_admission_dispatch_and_reporting_in_order() {
    use byroredux_core::source_scan::{code_line_count, function_text};
    let step = function_text(include_str!("app_step.rs"), "fn step_streaming_session(");
    assert!(code_line_count(step) <= 200, "keep the exterior streaming step within its line budget");
    let calls = [
        "service_pool_admission(",
        "dispatch_boundary_crossing(",
        "advance_streaming_apply(",
        "reconcile_lod_rings(",
        "report_lod_settle(",
    ].map(|call| step.find(call).unwrap_or_else(|| panic!("missing streaming call: {call}")));
    assert!(calls.windows(2).all(|pair| pair[0] < pair[1]));
}

/// #6093 / #6092 — the caller's handling of `Starved`, which no verdict test
/// reaches: it must close the boundary, flag the retry, and the reconcile must
/// fold held-back quads out of `settled`.
#[test]
fn the_starved_arm_closes_the_boundary_and_arms_the_retry() {
    let step = include_str!("app_step/streaming.rs");
    let arm = step
        .split_once("LodSettleVerdict::Starved(held_back) => {")
        .expect("step_streaming must handle the Starved verdict")
        .1
        .split_once("\n        }\n")
        .expect("the Starved arm ends before the match does")
        .0;
    for needle in [
        "state.lod_reconcile_pending = false;",
        "state.lod_starved = true;",
        "state.telemetry.starve_lod()",
    ] {
        assert!(arm.contains(needle), "the Starved arm lost `{needle}`");
    }
    assert!(
        step.contains("cell_loader::lod_should_rearm_after_starvation("),
        "step_streaming must re-arm the reconcile when the pool reopens"
    );
    // The re-arm edge reads the stricter prop query: props starve at their
    // reserve-reduced ceiling while the essential tier is still open, and the
    // essential query alone would restart them every frame.
    assert!(
        step.contains("ctx.mesh_registry.prop_geometry_admission_open()"),
        "the LOD re-arm must wait for BOTH admission tiers to reopen"
    );

    let helpers = include_str!("streaming_helpers.rs");
    assert!(
        helpers.contains("let settled = complete && held_back == 0;"),
        "a ring held back at a closed pool must not report `settled`"
    );
}

/// #6092 — every distant-LOD ring gates on the pool and classifies a no-block
/// attempt before caching it; a ring that read `None` as a miss again would
/// permanently drop a refused quad. Since #6955 the classification, the held-back
/// accounting and the completion rule are `LodLoadGate`'s (run by
/// `lod_load_gate_holds_back_the_rest_of_a_starved_ring` in `lod_support.rs`); what
/// stays per ring, and is checked here, is that each ring routes its loop through the
/// gate and consults the admission query for its own tier. Terrain LOD is essential
/// geometry (full pool cap, global latch); the object / tree / placement rings are
/// props and stop at the reserve-reduced ceiling with their own latch.
#[test]
fn every_lod_ring_gates_on_admission_and_never_caches_a_refusal() {
    for (name, src, admission_query) in [
        ("terrain_lod", include_str!("cell_loader/terrain_lod.rs"), "scene_geometry_admission_open()"),
        ("object_lod", include_str!("cell_loader/object_lod.rs"), "prop_geometry_admission_open()"),
        ("placement_lod", include_str!("cell_loader/placement_lod.rs"), "prop_geometry_admission_open()"),
        ("tree_lod", include_str!("cell_loader/tree_lod.rs"), "prop_geometry_admission_open()"),
        ("tree_lod_legacy", include_str!("cell_loader/tree_lod_legacy.rs"), "prop_geometry_admission_open()"),
    ] {
        let production = byroredux_core::source_scan::production_text_or_whole(src);
        assert!(
            production.contains(admission_query),
            "{name}: the ring must check pool admission (`{admission_query}`) before an attempt (#6092)"
        );
        if !matches!(name, "terrain_lod" | "tree_lod_legacy") {
            assert!(
                production.contains("GeometryAdmissionClass::Prop"),
                "{name}: its uploads must be admitted as props, or the reserve is not kept back"
            );
        }
        for call in ["LodLoadGate::new(", "gate.admit(", "gate.miss(", "gate.complete()"] {
            assert!(
                production.contains(call),
                "{name}: the load loop must run through the shared LodLoadGate (`{call}`, #6955)"
            );
        }
    }
}

/// #7539 — only the shared full-detail path for uncached geometry counts
/// latch skips for cell retries. The pure query just observes the gate.
#[test]
fn full_detail_prop_uploads_count_latch_skips_after_cache_lookups() {
    let (_, prepare) = include_str!("cell_loader/spawn/mesh_instance.rs")
        .split_once("fn prepare_mesh_upload_range(")
        .expect("placement mesh upload preparation");
    let (prepare, _) = prepare
        .split_once("if fresh.is_empty()")
        .expect("end of placement mesh preparation loop");
    let positions = [
        "acquire_cached(",
        "acquire_matching_scene_mesh_with_fingerprint(",
        "if !ctx.mesh_registry.admit_uncached_upload(admission_class(cached))",
        "fresh.push(",
    ]
    .map(|call| prepare.find(call).unwrap_or_else(|| panic!("missing placement upload call: {call}")));
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
}
