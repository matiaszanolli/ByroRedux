//! Accounting rules for the EX-08 ownership soak gate (#2374).
//!
//! Everything here is pure arithmetic over sampled counts, so it runs in
//! `cargo test` with no Vulkan device and no game data. The live soak supplies
//! numbers; these tests own the judgement applied to them.

use super::*;

/// Build a snapshot whose every field is distinct, so any ordering mismatch
/// between `classes()` and `write_values()` shows up as a value swap rather
/// than a coincidence.
fn distinct() -> OwnershipSnapshot {
    let mut s = OwnershipSnapshot::default();
    let values: Vec<u64> = (1..=s.classes().len() as u64).map(|v| v * 10).collect();
    s.write_values(&values);
    s
}

#[test]
fn classes_cover_every_field() {
    // Pins the class count. Adding a field to `OwnershipSnapshot` without
    // adding it to `classes()` leaves it out of the gate entirely — the leak
    // it represents would then be invisible, which is the exact failure mode
    // EX-08 exists to prevent. Bump this deliberately, alongside `classes()`
    // *and* `write_values()`.
    // The ground-cover occupancy classes, decoded-audio cache bytes and
    // the #5382 voice-LRU classes are each represented in the ownership
    // gate, and so is the M39 resident-texture-bytes figure (TXS-TEL-003),
    // and the Memory Residency geometry-pool, upload-queue and handle
    // slot-table bytes, and the collision shape bytes (MRS-COL-003).
    assert_eq!(OwnershipSnapshot::default().classes().len(), 34);
}

#[test]
fn precombine_mesh_rows_above_baseline_is_a_leak() {
    // EX-15 / #2369 — a precombine-owned entity that outlives its cell's
    // unload is exactly the "double geometry that never goes away" failure
    // mode the class exists to catch, distinct from a generic
    // `cell_root_rows` surplus that could be any owner type.
    let base = OwnershipSnapshot {
        precombine_mesh_rows: 12,
        ..Default::default()
    };
    let mut leaked = base;
    leaked.precombine_mesh_rows = 18;

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(leaked);

    let findings = t.evaluate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].class, "precombine_mesh_rows");
    assert_eq!(findings[0].kind, FindingKind::NotReclaimed);
}

#[test]
fn class_names_are_unique() {
    let classes = OwnershipSnapshot::default().classes();
    let mut names: Vec<&str> = classes.iter().map(|c| c.name).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "duplicate class name in classes()");
}

#[test]
fn classes_and_write_values_agree_on_order() {
    // Round-trip: read every value out positionally, write it back, and expect
    // the identical struct. A field written into the wrong slot in
    // `write_values` — the copy-paste hazard in a 20-line assignment run —
    // fails here.
    let original = distinct();
    let values: Vec<u64> = original.classes().iter().map(|c| c.value).collect();
    let mut rebuilt = OwnershipSnapshot::default();
    rebuilt.write_values(&values);
    assert_eq!(original, rebuilt);
}

#[test]
fn max_with_is_elementwise() {
    let a = OwnershipSnapshot {
        transform_rows: 10,
        physics_bodies: 3,
        ..Default::default()
    };
    let b = OwnershipSnapshot {
        transform_rows: 4,
        physics_bodies: 9,
        ..Default::default()
    };

    let m = a.max_with(&b);
    assert_eq!(m.transform_rows, 10);
    assert_eq!(m.physics_bodies, 9);
    // Untouched fields stay at the shared default rather than picking up
    // whatever happened to sit next to them.
    assert_eq!(m.blas_entries, 0);
}

#[test]
fn no_baseline_means_no_verdict() {
    let mut t = OwnershipTracker::new();
    t.record_cycle(OwnershipSnapshot::default());
    // A soak that never established a baseline cannot claim anything about
    // reclamation; silence is correct, and the report says so explicitly.
    assert!(t.evaluate().is_empty());
    assert!(t.report().iter().any(|l| l.contains("no baseline")));
}

#[test]
fn clean_return_to_baseline_passes() {
    let base = OwnershipSnapshot {
        transform_rows: 100,
        physics_bodies: 5,
        cell_root_index_entries: 1,
        ..Default::default()
    };

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for _ in 0..6 {
        t.record_cycle(base);
    }
    assert!(t.evaluate().is_empty());
    assert!(t.report().iter().any(|l| l.contains("ownership: PASS")));
}

#[test]
fn exact_class_above_baseline_is_a_leak() {
    let base = OwnershipSnapshot {
        physics_bodies: 5,
        ..Default::default()
    };
    let mut leaked = base;
    leaked.physics_bodies = 9;

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(leaked);

    let findings = t.evaluate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].class, "physics_bodies");
    assert_eq!(findings[0].kind, FindingKind::NotReclaimed);
    assert!(findings[0].detail.contains("+4"), "{}", findings[0].detail);
}

#[test]
fn exact_class_below_baseline_is_not_a_finding() {
    // Ending *under* baseline is not a leak. It happens legitimately when the
    // baseline is taken with a cell resident and the soak ends fully unloaded.
    let base = OwnershipSnapshot {
        transform_rows: 100,
        ..Default::default()
    };
    let mut fewer = base;
    fewer.transform_rows = 40;

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(fewer);
    assert!(t.evaluate().is_empty());
}

#[test]
fn bounded_class_above_baseline_is_not_a_leak() {
    // The mesh/texture registries never reuse handles (#372) and the sound
    // cache retains across cells by design. Holding them to an exact return
    // would fail every single run, so the gate must not.
    let base = OwnershipSnapshot {
        meshes_registry: 100,
        textures_registry: 50,
        sound_cache_entries: 4,
        entities_spawned: 1_000,
        ..Default::default()
    };

    let mut settled = base;
    settled.meshes_registry = 180;
    settled.textures_registry = 90;
    settled.sound_cache_entries = 11;
    settled.entities_spawned = 9_000;
    // `meshes_registry` / `textures_registry` / `entities_spawned` are
    // Monotonic; `sound_cache_entries` is Bounded. None may raise
    // NotReclaimed.

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(settled);
    assert!(
        t.evaluate().is_empty(),
        "bounded classes must not raise NotReclaimed: {:?}",
        t.evaluate()
    );
}

#[test]
fn overlapping_playback_can_end_above_baseline_but_the_dispatch_queue_must_drain() {
    // #7800: the Oblivion soak failed on this non-growing series.
    let mut tracker = OwnershipTracker::new();
    let mut sample = OwnershipSnapshot {
        audio_active_sounds: 14,
        ..Default::default()
    };
    tracker.set_baseline(sample);
    for count in [15, 16, 15, 16, 16] {
        sample.audio_active_sounds = count;
        tracker.record_cycle(sample);
    }
    assert!(tracker.evaluate().is_empty());
    assert_eq!(tracker.high_water().audio_active_sounds, 16);

    sample.audio_pending_oneshots = 1;
    tracker.record_cycle(sample);
    let findings = tracker.evaluate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].class, "audio_pending_oneshots");
    assert_eq!(findings[0].kind, FindingKind::NotReclaimed);
}

#[test]
fn one_more_active_sound_each_cycle_still_flags_a_pruning_regression() {
    let mut tracker = OwnershipTracker::new();
    tracker.set_baseline(OwnershipSnapshot::default());
    for count in 1..=MIN_CYCLES_FOR_GROWTH as u64 {
        tracker.record_cycle(OwnershipSnapshot {
            audio_active_sounds: count,
            ..Default::default()
        });
    }
    let findings = tracker.evaluate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].class, "audio_active_sounds");
    assert_eq!(findings[0].kind, FindingKind::MonotonicGrowth);
}

#[test]
fn only_the_final_cycle_decides_reclamation() {
    // A mid-run sample can sit high because unload hysteresis has not yet
    // evicted the trailing cells. Only the settled end state is evidence.
    let base = OwnershipSnapshot {
        transform_rows: 100,
        ..Default::default()
    };
    let mut spike = base;
    spike.transform_rows = 900;

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(spike);
    t.record_cycle(base);
    assert!(t.evaluate().is_empty());
    // …but the spike is still visible in the high-water mark.
    assert_eq!(t.high_water().transform_rows, 900);
}

#[test]
fn monotonic_growth_needs_enough_cycles() {
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);

    // Three rising cycles is below the threshold — a load ramp, not a trend.
    // Uses a Bounded class: `meshes_registry` is Monotonic and exempt.
    for n in 1..MIN_CYCLES_FOR_GROWTH as u64 {
        let mut s = base;
        s.sound_cache_entries = n * 10;
        t.record_cycle(s);
    }
    assert!(
        !t.evaluate()
            .iter()
            .any(|f| f.kind == FindingKind::MonotonicGrowth),
        "growth claimed before {} cycles",
        MIN_CYCLES_FOR_GROWTH
    );

    // One more rise crosses it.
    let mut s = base;
    s.sound_cache_entries = MIN_CYCLES_FOR_GROWTH as u64 * 10;
    t.record_cycle(s);
    assert!(
        t.evaluate()
            .iter()
            .any(|f| f.kind == FindingKind::MonotonicGrowth),
        "growth not detected at {} cycles",
        MIN_CYCLES_FOR_GROWTH
    );
}

#[test]
fn bounded_classes_are_still_subject_to_growth() {
    // "Bounded" exempts a class from the exact-return check, not from the
    // unbounded-growth check. A cache that never stops growing is not bounded,
    // and that is precisely the shape EX-08 asks the soak to fail on.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for n in 1..=MIN_CYCLES_FOR_GROWTH as u64 {
        let mut s = base;
        s.sound_cache_entries = n;
        t.record_cycle(s);
    }
    let findings = t.evaluate();
    let growth: Vec<_> = findings
        .iter()
        .filter(|f| f.kind == FindingKind::MonotonicGrowth)
        .collect();
    assert_eq!(growth.len(), 1);
    assert_eq!(growth[0].class, "sound_cache_entries");
}

#[test]
fn occupancy_creep_inside_the_jitter_tolerance_is_not_growth() {
    // #6058 — the FNV WastelandNV soak's `groundcover_blades` series
    // [245811, 245851, 245862, 245873, 245904] rose every cycle by 0.04 % in
    // total: the sample rides the camera pose, it is not an owned resource.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for blades in [245_811u64, 245_851, 245_862, 245_873, 245_904] {
        let mut s = base;
        s.groundcover_blades = blades;
        t.record_cycle(s);
    }
    assert!(
        t.evaluate()
            .iter()
            .all(|f| f.kind != FindingKind::MonotonicGrowth),
        "a 0.04 % creep in an occupancy sample is jitter"
    );
}

#[test]
fn occupancy_growth_past_the_tolerance_is_still_caught() {
    // The check this class exists for: a visible set / blade population that
    // really grows without bound moves by far more than the jitter band.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for blades in [100_000u64, 110_000, 121_000, 133_100, 146_410] {
        let mut s = base;
        s.groundcover_blades = blades;
        t.record_cycle(s);
    }
    let growth: Vec<_> = t
        .evaluate()
        .into_iter()
        .filter(|f| f.kind == FindingKind::MonotonicGrowth)
        .collect();
    assert_eq!(growth.len(), 1);
    assert_eq!(growth[0].class, "groundcover_blades");
}

#[test]
fn the_tolerance_applies_only_to_occupancy_classes() {
    // The same 0.04 % creep on a retained-cache class stays a finding: a
    // cache that creeps every cycle is exactly what EX-08 asks the soak to fail on.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for entries in [245_811u64, 245_851, 245_862, 245_873, 245_904] {
        let mut s = base;
        s.sound_cache_entries = entries;
        t.record_cycle(s);
    }
    assert!(t
        .evaluate()
        .iter()
        .any(|f| f.kind == FindingKind::MonotonicGrowth && f.class == "sound_cache_entries"));
}

#[test]
fn bouncing_values_are_not_growth() {
    // Steady-state churn — a cache filling and evicting — must not read as a
    // leak, or the gate gets silenced within a week of landing.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for v in [10_u64, 14, 11, 15, 12, 13] {
        let mut s = base;
        s.sound_cache_entries = v;
        t.record_cycle(s);
    }
    assert!(
        !t.evaluate()
            .iter()
            .any(|f| f.kind == FindingKind::MonotonicGrowth),
        "non-monotonic series flagged as growth"
    );
}

#[test]
fn flat_series_is_not_growth() {
    // Strictly-increasing is the test, so a plateau must not trip it.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for _ in 0..MIN_CYCLES_FOR_GROWTH + 2 {
        let mut s = base;
        s.sound_cache_entries = 42;
        t.record_cycle(s);
    }
    assert!(t.evaluate().is_empty());
}

#[test]
fn high_water_folds_baseline_and_every_cycle() {
    let base = OwnershipSnapshot {
        blas_entries: 7,
        ..Default::default()
    };
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);

    let mid = OwnershipSnapshot {
        blas_entries: 3,
        terrain_tiles: 25,
        ..Default::default()
    };
    t.record_cycle(mid);

    // Baseline contributes its own peak even though no cycle matched it.
    assert_eq!(t.high_water().blas_entries, 7);
    assert_eq!(t.high_water().terrain_tiles, 25);
}

#[test]
fn report_names_every_class_and_flags_the_leak() {
    let base = OwnershipSnapshot {
        terrain_tiles: 2,
        ..Default::default()
    };
    let mut leaked = base;
    leaked.terrain_tiles = 20;

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(leaked);
    let report = t.report();
    let joined = report.join("\n");

    // Every class appears, so an operator reading the artifact sees the full
    // picture rather than only the failures.
    for class in OwnershipSnapshot::default().classes() {
        assert!(
            joined.contains(class.name),
            "report omits class {}",
            class.name
        );
    }
    assert!(joined.contains("LEAK"));
    assert!(joined.contains("ownership: FAIL NOT-RECLAIMED terrain_tiles"));
}

#[test]
fn multiple_leaks_are_all_reported() {
    // The gate must not stop at the first finding — a soak run is expensive
    // and should surface every leaked owner in one pass.
    let base = OwnershipSnapshot {
        physics_bodies: 1,
        script_timer_rows: 1,
        particle_emitters: 1,
        ..Default::default()
    };

    let mut leaked = base;
    leaked.physics_bodies = 2;
    leaked.script_timer_rows = 5;
    leaked.particle_emitters = 9;

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(leaked);

    let names: Vec<&str> = t.evaluate().iter().map(|f| f.class).collect();
    assert_eq!(
        names,
        vec!["physics_bodies", "script_timer_rows", "particle_emitters"]
    );
}

#[test]
fn monotonic_classes_are_exempt_from_both_checks() {
    // The three watermark classes rise on every cycle of every correct run:
    // entity ids never repeat, and dropped mesh/texture slots stay as
    // placeholders so re-entering a cell always issues fresh handles (#372).
    // Failing on that would make the gate fire on a perfectly clean engine,
    // which is how gates get switched off.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for n in 1..=MIN_CYCLES_FOR_GROWTH as u64 + 2 {
        let mut s = base;
        s.entities_spawned = n * 1_000;
        s.meshes_registry = n * 200;
        s.textures_registry = n * 50;
        t.record_cycle(s);
    }
    assert!(
        t.evaluate().is_empty(),
        "monotonic watermarks must not produce findings: {:?}",
        t.evaluate()
    );
}

#[test]
fn live_slot_counts_are_not_exempt() {
    // The residency counterparts of the monotonic registries must still be
    // held to an exact return — they are the classes that actually answer
    // "did the GPU resources come back?".
    let base = OwnershipSnapshot {
        meshes_live_slots: 100,
        texture_live_slots: 40,
        ..Default::default()
    };
    let mut leaked = base;
    leaked.meshes_live_slots = 130;
    leaked.texture_live_slots = 55;

    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    t.record_cycle(leaked);

    let names: Vec<&str> = t.evaluate().iter().map(|f| f.class).collect();
    assert_eq!(names, vec!["meshes_live_slots", "texture_live_slots"]);
}

#[test]
fn report_includes_the_per_cycle_series() {
    // A surplus that saturates reads very differently from one that keeps
    // climbing, and baseline/final/high-water alone cannot distinguish them.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for v in [5_u64, 9, 9, 9] {
        let mut s = base;
        s.transform_rows = v;
        t.record_cycle(s);
    }
    let joined = t.report().join("\n");
    assert!(joined.contains("per-cycle series"), "{joined}");
    assert!(joined.contains("5 9 9 9"), "{joined}");
}

#[test]
fn reachability_counts_keep_the_growth_check() {
    // Reclassifying `meshes_in_use` / `textures_in_use` to Bounded removes the
    // exact-return check because the handle *set* legitimately changes between
    // visits (#372). It must NOT remove the growth check — a real leak climbs
    // every cycle, and that is still a failure.
    let base = OwnershipSnapshot::default();
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for n in 1..=MIN_CYCLES_FOR_GROWTH as u64 {
        let mut s = base;
        s.meshes_in_use = 600 + n * 20;
        t.record_cycle(s);
    }
    let growth: Vec<&str> = t
        .evaluate()
        .iter()
        .filter(|f| f.kind == FindingKind::MonotonicGrowth)
        .map(|f| f.class)
        .collect();
    assert_eq!(growth, vec!["meshes_in_use"]);
}

#[test]
fn oscillating_reachability_is_accepted() {
    // The literal FNV WastelandNV series that drove the reclassification.
    // Non-monotonic movement inside a fixed band, with residency flat, is the
    // engine behaving correctly — the gate must stay silent on it.
    let base = OwnershipSnapshot {
        meshes_in_use: 620,
        meshes_live_slots: 718,
        ..Default::default()
    };
    let mut t = OwnershipTracker::new();
    t.set_baseline(base);
    for v in [620_u64, 715, 591, 620, 715] {
        let mut s = base;
        s.meshes_in_use = v;
        t.record_cycle(s);
    }
    assert!(
        t.evaluate().is_empty(),
        "clean oscillation flagged: {:?}",
        t.evaluate()
    );
}

// ── ImageHealth (EX-05 / #2736) ─────────────────────────────────

#[test]
fn image_health_is_clean_only_when_both_totals_are_zero() {
    use crate::ecs::resources::ImageHealth;
    assert!(ImageHealth::default().is_clean());
    assert!(!ImageHealth {
        total_non_finite_rgb: 1,
        ..Default::default()
    }
    .is_clean());
    // Alpha alone must also fail: a NaN alpha propagates through blending and
    // is just as capable of poisoning the frame as a NaN colour.
    assert!(!ImageHealth {
        total_non_finite_alpha: 1,
        ..Default::default()
    }
    .is_clean());
    // A clean current frame does not clear a historical detection.
    assert!(!ImageHealth {
        last_non_finite_rgb: 0,
        total_non_finite_rgb: 42,
        ..Default::default()
    }
    .is_clean());
}

/// M39 TXS-TEL-003 — resident texture bytes face the growth check: a budget
/// that stopped evicting (or a promotion path that leaked an image) shows as
/// bytes climbing across every cycle, while the pose-dependent jitter of
/// streaming does not.
#[test]
fn texture_resident_bytes_climbing_every_cycle_is_growth() {
    let mut tracker = OwnershipTracker::new();
    let at = |bytes| OwnershipSnapshot {
        texture_resident_bytes: bytes,
        ..Default::default()
    };
    tracker.set_baseline(at(100_000_000));
    for bytes in [100_000_000, 120_000_000, 150_000_000, 190_000_000, 240_000_000] {
        tracker.record_cycle(at(bytes));
    }
    let findings = tracker.evaluate();
    assert_eq!(
        findings.iter().map(|f| f.class).collect::<Vec<_>>(),
        vec!["texture_resident_bytes"]
    );

    let mut flat = OwnershipTracker::new();
    flat.set_baseline(at(100_000_000));
    for bytes in [100_000_000, 100_400_000, 99_800_000, 100_100_000, 100_300_000] {
        flat.record_cycle(at(bytes));
    }
    assert!(flat.evaluate().is_empty(), "streaming jitter is not a leak");
}
