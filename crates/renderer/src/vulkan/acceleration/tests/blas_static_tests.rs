//! Acceleration-structure tests — static (mesh-keyed) BLAS build, eviction and deferred destroy.
//!
//! Split out of the 2 329-LOC monolithic `tests.rs` under #2977. Every
//! test here is a pure unit test (no live Vulkan context); the split
//! mirrors the production submodule names where tests exist for them.

#[test]
fn blas_triangle_geometry_preserves_the_device_layout() {
    use super::super::predicates::triangle_geometry;
    use ash::vk;

    for stride in [
        std::mem::size_of::<crate::vertex::Vertex>() as vk::DeviceSize,
        crate::shader_constants::SKIN_OUTPUT_STRIDE_BYTES,
    ] {
        let geometry = triangle_geometry(0x1000, 0x2000, stride, 17);
        assert_eq!(geometry.geometry_type, vk::GeometryTypeKHR::TRIANGLES);
        assert_eq!(geometry.flags, vk::GeometryFlagsKHR::OPAQUE);
        // SAFETY: TRIANGLES is the active geometry variant. The constructor
        // writes both addresses to their device-address union variants.
        let (triangles, vertex_address, index_address) = unsafe {
            let triangles = geometry.geometry.triangles;
            (
                triangles,
                triangles.vertex_data.device_address,
                triangles.index_data.device_address,
            )
        };
        assert_eq!(triangles.vertex_format, vk::Format::R32G32B32_SFLOAT);
        assert_eq!(triangles.index_type, vk::IndexType::UINT32);
        assert_eq!(triangles.vertex_stride, stride);
        assert_eq!(triangles.max_vertex, 16);
        assert_eq!(vertex_address, 0x1000);
        assert_eq!(index_address, 0x2000);
    }
}

#[test]
fn blas_build_and_update_share_the_triangle_constructor() {
    use crate::source_scan::function_text;

    let static_blas = include_str!("../blas_static.rs");
    let skinned_blas = include_str!("../blas_skinned.rs");
    let patch_blas = include_str!("../blas_terrain_patch.rs");
    for (source, signature) in [
        (static_blas, "fn prepare_static_blas_batch("),
        (skinned_blas, "fn build_skinned_blas_batched_on_cmd("),
        (skinned_blas, "fn refit_skinned_blas("),
        (patch_blas, "fn create_patch_blas_entry("),
        (patch_blas, "fn record_patch_blas_frame("),
    ] {
        assert!(
            function_text(source, signature).contains("triangle_geometry("),
            "{signature} must use the shared BLAS triangle layout (#7496)"
        );
    }
}

// #2481 / AS-D1-NEW-02 — BLAS registration must release any BLAS already
// occupying the target slot/key before overwriting it, or the previous
// `vk::AccelerationStructureKHR` leaks (no `Drop` impl) and the byte
// budget counters drift upward. Building a real BLAS needs a live Vulkan
// device, so — matching this crate's convention for logic that can only
// be exercised end-to-end with a GPU (e.g. `context/mod.rs`'s
// `rigid_history_hasher_tests`, `context/skinned_blas_refit.rs`'s
// `skin_built_this_frame_skip_tests`) — this pins the fix at the source
// level: the release call must appear, and must appear strictly before
// the registration it guards, at both surviving sites.
//
// #2914 deleted the third — the never-called single-shot
// `blas_static::build_blas` — so `build_blas_releases_before_overwriting`
// went with it. `blas_static.rs` now holds exactly ONE static
// registration site (`build_blas_batched`'s Phase 7); the test below
// asserts that count directly, so reviving a second static build path
// without its `drop_blas` guard fails here rather than silently leaking a
// `vk::AccelerationStructureKHR`.
#[cfg(test)]
mod blas_registration_releases_occupied_slot_tests {
    const BLAS_STATIC_RS: &str = include_str!("../blas_static.rs");
    const BLAS_SKINNED_RS: &str = include_str!("../blas_skinned.rs");

    #[test]
    fn build_blas_batched_releases_before_overwriting() {
        // #2914 — `build_blas_batched`'s Phase 7 is now the ONLY static
        // registration site. Pinning the count is what keeps this test
        // honest: a revived second static build path that forgot its
        // guard would otherwise sail past a bare "find the first one".
        assert_eq!(
            BLAS_STATIC_RS
                .matches("self.blas_entries[handle] = Some(Box::new(BlasEntry {")
                .count(),
            1,
            "blas_static.rs gained a second static registration site — give it \
             a `drop_blas` guard and extend this test, or the entry it \
             overwrites leaks its vk::AccelerationStructureKHR (#2481/#2914)"
        );
        let guard_pos = BLAS_STATIC_RS.find("self.drop_blas(mesh_handle);").expect(
            "build_blas_batched's Phase 7 registration must release any \
             occupied handle before overwriting it (#2481)",
        );
        let assign_pos = BLAS_STATIC_RS
            .find("self.blas_entries[handle] = Some(Box::new(BlasEntry {")
            .expect("build_blas_batched's registration assignment must still exist");
        assert!(
            guard_pos < assign_pos,
            "the release must run BEFORE the overwrite, or the entry being \
             replaced is still live when it's dropped as plain memory"
        );
    }

    #[test]
    fn skinned_blas_batch_releases_before_overwriting() {
        let guard_pos = BLAS_SKINNED_RS
            .find("self.drop_skinned_blas(p.entity_id);")
            .expect(
                "build_skinned_blas_batched_on_cmd's Phase 4 registration must \
                 release any existing entity entry before overwriting it (#2481)",
            );
        let assign_pos = BLAS_SKINNED_RS
            .find("self.skinned_blas.insert(")
            .expect("the skinned_blas registration insert must still exist");
        assert!(
            guard_pos < assign_pos,
            "the release must run BEFORE the insert, or the entry being \
             replaced is still live when it's dropped as plain memory"
        );
    }
}

// ── BLAS compaction rollback + peak accounting ───────────────────────
//
// Both invariants live on `build_blas_batched`'s compaction phase, whose
// only trigger is an allocator OOM part-way through a batch — a live
// device plus a genuinely exhausted pool. Same source-position pinning
// approach the file already uses for `blas_registration_releases_
// occupied_slot_tests` and `tlas_commit_ordering_tests`.
#[cfg(test)]
mod blas_compaction_rollback_tests {
    const BLAS_STATIC_RS: &str = include_str!("../blas_static.rs");

    /// #2926 / PERF-D3-02 — `alloc_compact`'s two early exits
    /// (`create_device_local_uninit`'s `?` and the
    /// `create_acceleration_structure` `bail!`) must not strand the
    /// compaction destinations earlier iterations already allocated. A
    /// `vk::AccelerationStructureKHR` has no `Drop` impl, so an
    /// `alloc_compact`-owned `compact_accels` leaked one handle per already-
    /// compacted mesh — on the one path (OOM) where leaking makes the
    /// next attempt fail sooner. The vec must therefore be owned by the
    /// caller and walked by the rollback arm.
    #[test]
    fn alloc_compact_failure_destroys_already_compacted_structures() {
        let orchestrator =
            crate::source_scan::function_text(BLAS_STATIC_RS, "pub fn build_blas_batched(");
        let decl = orchestrator
            .find(
                "let mut compact_accels: Vec<CompactedBlas> = Vec::with_capacity(prepared.len());",
            )
            .expect(
                "`compact_accels` must be declared OUTSIDE `alloc_compact` so the \
                 rollback arm can see what the helper allocated before it failed (#2926)",
            );
        let helper = crate::source_scan::function_text(BLAS_STATIC_RS, "fn alloc_compact(");
        assert!(
            helper.contains("compact_accels: &mut Vec<CompactedBlas>,"),
            "`alloc_compact` must take `compact_accels` by `&mut` rather than \
             owning it (#2926)"
        );

        let err_arm = orchestrator
            .find("match self.alloc_compact(")
            .expect("the call site must pass the caller-owned vec in");
        assert!(
            decl < err_arm,
            "the caller-owned vec must be declared before the helper that fills it"
        );
        let compact_cleanup = orchestrator[err_arm..]
            .find("for (_, accel, mut buf, _, _, _) in compact_accels {")
            .map(|p| p + err_arm)
            .expect(
                "the `alloc_compact` failure arm must destroy every compaction \
                 destination already allocated — each is a raw \
                 vk::AccelerationStructureKHR with no Drop impl (#2926)",
            );
        let prepared_cleanup = orchestrator[err_arm..]
            .find("for mut p in prepared {")
            .map(|p| p + err_arm)
            .expect("the #316 `prepared` rollback must still run on this arm");
        assert!(
            compact_cleanup < prepared_cleanup,
            "both rollbacks must run on the compaction-failure arm"
        );
    }

    /// #2927 / PERF-D3-03 — the compaction phase is where static-BLAS
    /// residency peaks (originals + destinations both live until Phase 7),
    /// and the Phase-1 `pending_bytes` ledger never sees it. The budget
    /// must be tested against `total_before + total_after` before the
    /// first destination is allocated — the readback above it has already
    /// made the exact peak knowable.
    #[test]
    fn compaction_phase_checks_the_budget_against_the_real_peak() {
        let totals = BLAS_STATIC_RS
            .find("let total_after: u64 = compacted_sizes.iter().sum();")
            .expect("alloc_compact must still sum the compacted sizes");
        let evict = BLAS_STATIC_RS[totals..]
            .find("self.evict_unused_blas(")
            .map(|p| p + totals)
            .expect(
                "the compaction phase must run a budget check — it is the phase \
                 that pushes static-BLAS residency to its batch maximum, and \
                 pre-#2927 it had no eviction call at all",
            );
        let alloc_loop = BLAS_STATIC_RS[totals..]
            .find("for (i, p) in prepared.iter().enumerate() {")
            .map(|p| p + totals)
            .expect("the destination-allocation loop must still exist");
        assert!(
            evict < alloc_loop,
            "the check must run BEFORE the first compaction destination is \
             allocated, or it is measuring a peak it can no longer avoid (#2927)"
        );
        assert!(
            BLAS_STATIC_RS[evict..alloc_loop].contains("total_before.saturating_add(total_after)"),
            "the pending figure must be originals + destinations — both sets are \
             simultaneously resident until Phase 7 destroys the originals (#2927)"
        );
    }
}

/// #3840 — `pending_destroy_static_bytes` only tells the truth if every site
/// that moves static bytes onto the deferred queue credits it, and every site
/// that frees them releases it. A live `AccelerationManager` needs a Vulkan
/// device, so pin the balance structurally instead.
#[cfg(test)]
mod pending_destroy_static_bytes_stays_balanced_tests {
    const BLAS_STATIC_RS: &str = include_str!("../blas_static.rs");
    const BLAS_SKINNED_RS: &str = include_str!("../blas_skinned.rs");

    /// #4001 — every deferred-destroy push in the acceleration module must
    /// spell the countdown as `DEFAULT_COUNTDOWN`.
    ///
    /// `DeferredDestroyQueue::push`'s doc says production callers pass it, and
    /// the constant exists so a `MAX_FRAMES_IN_FLIGHT` bump propagates through
    /// one place. `drop_skinned_blas` passed `MAX_FRAMES_IN_FLIGHT as u32`
    /// directly — identical by construction, and therefore invisible to every
    /// behavioural test, which is exactly why it needs a structural one.
    #[test]
    fn no_deferred_destroy_push_reaches_around_the_shared_countdown() {
        for (label, src) in [
            ("blas_static.rs", BLAS_STATIC_RS),
            ("blas_skinned.rs", BLAS_SKINNED_RS),
        ] {
            let flat = src.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                !flat.contains(".push(entry, MAX_FRAMES_IN_FLIGHT"),
                "{label} pushes onto a deferred-destroy queue with a raw \
                 MAX_FRAMES_IN_FLIGHT cast — use DEFAULT_COUNTDOWN, the single \
                 place that bump is meant to propagate through (#4001)"
            );
        }
        // And the skinned site still pushes at all — an assertion that only
        // forbids the wrong spelling would pass on a deleted push.
        assert!(
            BLAS_SKINNED_RS
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("self.pending_destroy_blas.push(entry, DEFAULT_COUNTDOWN);"),
            "drop_skinned_blas must still defer its BLAS destroy — an earlier \
             frame's command buffer may still reference it (#1782)"
        );
    }

    #[test]
    fn every_static_deferred_push_credits_the_resident_counter() {
        // Both static push sites (`drop_blas`, `evict_unused_blas`) deduct
        // `static_blas_bytes` and must hand the bytes to the resident counter
        // in the same breath, or admission checks under-count real residency.
        let pushes = BLAS_STATIC_RS
            .matches("self.pending_destroy_blas.push(entry, DEFAULT_COUNTDOWN);")
            .count();
        assert_eq!(
            pushes, 2,
            "blas_static.rs's static deferred-destroy push count changed — a new \
             site must also credit `pending_destroy_static_bytes` (#3840)"
        );
        // Collapse whitespace first: the two sites sit at different nesting
        // depths, so rustfmt wraps them differently.
        let flat = BLAS_STATIC_RS
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(
            flat.matches(
                "self.pending_destroy_static_bytes = self .pending_destroy_static_bytes \
                 .saturating_add(entry.size_bytes);"
            )
            .count(),
            pushes,
            "every static push onto `pending_destroy_blas` must credit \
             `pending_destroy_static_bytes` — an uncredited one lets a batch spend \
             headroom whose memory the GPU still holds (#3840)"
        );
    }

    #[test]
    fn both_destroy_paths_release_the_resident_counter() {
        // tick = countdown expiry, drain = shutdown sweep. A path that frees
        // the memory without releasing the counter strands bytes forever and
        // permanently depresses the eviction trigger.
        assert!(
            BLAS_STATIC_RS.contains("if entry.counted_in_static_bytes {")
                && BLAS_STATIC_RS.contains(".saturating_sub(released_static);"),
            "tick_deferred_destroy must release the static bytes it actually frees (#3840)"
        );
        assert!(
            BLAS_STATIC_RS.contains("self.pending_destroy_static_bytes = 0;"),
            "drain_pending_destroys empties the queue, so it must zero \
             `pending_destroy_static_bytes` (#3840)"
        );
    }

    #[test]
    fn skinned_entries_are_excluded_from_the_static_counter() {
        // Skinned BLAS never reach `static_blas_bytes`, so counting them on the
        // way out would make the static budget respond to skinned churn — the
        // exact thrash #920 split the counters to prevent.
        assert!(
            BLAS_SKINNED_RS.contains("counted_in_static_bytes: false,"),
            "skinned BlasEntry construction must opt out of the static byte \
             accounting (#920 / #3840)"
        );
        assert!(
            BLAS_STATIC_RS.contains("counted_in_static_bytes: true,"),
            "static BlasEntry construction must opt in (#3840)"
        );
    }

    #[test]
    fn mid_batch_trigger_uses_resident_bytes_but_the_evict_loop_does_not() {
        // The asymmetry is deliberate and load-bearing. The trigger asks "is
        // the GPU actually full?" (resident). The eviction loop asks "have I
        // scheduled enough?" (paper) — each iteration moves the same bytes from
        // `static_blas_bytes` into `pending_destroy_static_bytes`, so a
        // resident-based break can never be satisfied and would evict every
        // idle candidate on the first pressure event, guaranteeing a rebuild
        // storm on the next frame.
        // #3994 — anchored to `should_evict_mid_batch(`, not to a bare
        // `resident_static_blas_bytes()` search. #3979 added a SECOND call
        // of that accessor (the Phase-1 admission gate), so the bare search
        // now matches whether or not the trigger still uses it — the exact
        // "source-scan pin that cannot fail" #3994 was filed about.
        let trigger = BLAS_STATIC_RS
            .find("should_evict_mid_batch(")
            .expect("the mid-batch eviction trigger must still exist");
        // Bounded by the SECOND argument rather than by the first `)` —
        // that paren belongs to `resident_static_blas_bytes()` itself.
        let trigger_args_end = BLAS_STATIC_RS[trigger..]
            .find("pending_bytes,")
            .map(|rel| trigger + rel)
            .expect("the trigger's second argument must still be `pending_bytes`");
        assert!(
            BLAS_STATIC_RS[trigger..trigger_args_end]
                .contains("self.resident_static_blas_bytes(),"),
            "the mid-batch eviction trigger's first argument must be the RESIDENT \
             figure (#3840): no `tick_deferred_destroy` runs during a batch, so \
             bytes this batch already evicted are still on the GPU"
        );
        let loop_break = BLAS_STATIC_RS
            .find("if !blas_over_budget(\n                self.static_blas_bytes,")
            .expect(
                "evict_unused_blas's loop break must keep using the paper figure \
                 `static_blas_bytes` — see the comment at its push site (#3840)",
            );
        assert!(
            BLAS_STATIC_RS[loop_break..].contains("resident figure belongs"),
            "the paper-vs-resident asymmetry must stay documented at the push site, \
             or a future reader will 'fix' the break into a thrash (#3840)"
        );
    }

    /// #3979 (REN-2026-09-06-D1-01) — the resident counter must have a real
    /// ADMISSION consumer, not just the (inert) mid-batch eviction trigger.
    /// Its docstring has asserted since #3840 that it is "the figure admission
    /// checks must use … letting a batch allocate against headroom that does
    /// not exist yet", while no admission check existed anywhere: the Phase-1
    /// loop called `create_device_local_uninit` unconditionally on every
    /// iteration and the only budget interaction was an eviction request.
    #[test]
    fn the_phase_one_loop_declines_rather_than_allocating_past_residency() {
        // #4196 — the gate is now the per-mesh `admit_next_static_blas` step:
        // `blas_admission_exhausted` alone was armed only from the
        // every-64-meshes eviction block, which a per-reference batch never
        // reaches.
        let prepare =
            crate::source_scan::function_text(BLAS_STATIC_RS, "fn prepare_static_blas_batch(");
        assert!(
            prepare.contains("if !admit_next_static_blas("),
            "build_blas_batched's Phase-1 loop must consult the admission gate \
             before allocating another result buffer — without it the resident \
             counter cannot change any outcome (#3979 / #4196)"
        );
        let gate = prepare
            .find("if !admit_next_static_blas(")
            .expect("the admission gate call must still exist");
        let alloc = prepare
            .find("create_blas_storage(")
            .expect("the Phase-1 result-buffer allocation must still exist");
        assert!(
            gate < alloc,
            "the admission gate must sit AHEAD of the Phase-1 result-buffer allocation — a check after the allocation admits the very byte it was meant to decline (#3979)"
        );
        assert!(
            prepare[gate..alloc].contains("self.resident_static_blas_bytes(),"),
            "the admission gate must be fed the RESIDENT figure, not the paper `static_blas_bytes`: eviction credits the paper figure the instant it queues an entry, but the allocator free is DEFAULT_COUNTDOWN frames out inside draw_frame, which never runs during a batch (#3979 / #3840)"
        );
        assert!(
            prepare.contains("eviction_can_still_reclaim = self.static_blas_bytes < paper_before;"),
            "the gate's 'eviction is out of candidates' input must be derived from the PAPER figure moving across an eviction pass — the resident figure is unchanged by eviction inside a batch, so a resident-based test would never report progress (#3979)"
        );
        assert!(
            prepare[gate..alloc].contains("&mut eviction_can_still_reclaim,")
                && prepare[gate..alloc]
                    .contains("self.evict_unused_blas(device, allocator, pending_bytes);"),
            "the admission step must own an eviction pass against the batch's real \
             `pending_bytes` and write the reclaim flag itself — if only the \
             interval block writes it, a per-reference batch never arms the gate \
             (#4196)"
        );
        assert!(
            BLAS_STATIC_RS.contains("if prepared.is_empty() {"),
            "a batch the gate declines outright must return before Phase 2 — a zero-length batch creates a query pool with queryCount == 0, which VUID-VkQueryPoolCreateInfo-queryCount-02763 forbids (#3979)"
        );
        assert!(
            !BLAS_STATIC_RS.contains("self.pending_destroy_blas.tick"),
            "the admission shortfall must NOT be 'fixed' by ticking the deferred- destroy queue at a batch boundary — that is the #1449 / #1782 use-after-free class; the countdown stands in for a fence wait build_blas_batched does not have (#3979)"
        );
    }
}

/// #3999 — every BLAS-residency accessor must have a live consumer.
///
/// Four `pub` accessors had none, and three named one that did not exist: a
/// texture-stats console command never registered, and two unit tests never
/// written. The newest was added by #3840 *the day before* the audit,
/// specifically so an operator could read how much VRAM the deferred-destroy
/// queue holds — and then not connected. The effect was that the exact
/// overshoot `REN-2026-09-06-D1-01` describes was not diagnosable from a
/// running engine even after the number had been computed.
///
/// A docstring cannot be compiled, so the claim needs a gate. This asserts
/// the consumer end: `fill_rt_integrity_stats` must call each accessor by
/// name. Scanning the caller rather than counting greps means a future
/// refactor that reads the private fields directly — re-orphaning the public
/// surface while keeping the telemetry working — still fails here.
#[cfg(test)]
mod blas_residency_telemetry_tests {
    // #4217 — `fill_rt_integrity_stats` moved to `context/telemetry.rs`
    // with the other four `fill_*` accessors. The scan follows it: the
    // consumer end is what this gate is about, not which file it sits in.
    const CONTEXT_MOD_RS: &str = include_str!("../../context/telemetry.rs");

    #[test]
    fn every_blas_residency_accessor_reaches_the_rt_integrity_snapshot() {
        let fill = CONTEXT_MOD_RS
            .split("pub fn fill_rt_integrity_stats(")
            .nth(1)
            .expect(
                "fill_rt_integrity_stats must still exist — it is the one path \
                 BLAS residency takes to the console (#3999)",
            );
        // Stop at the next documented item so a call elsewhere in the file
        // cannot satisfy this.
        let body = fill
            .split("\n    /// ")
            .next()
            .expect("the fn must still be followed by another documented item");

        for accessor in [
            "accel.total_blas_bytes()",
            "accel.static_blas_bytes()",
            "accel.pending_destroy_static_bytes()",
            "accel.pending_destroy_blas_count()",
            "accel.pending_destroy_scratch_count()",
        ] {
            assert!(
                body.contains(accessor),
                "`{accessor}` is no longer read by fill_rt_integrity_stats — \
                 BLAS device residency and the deferred-destroy backlog become \
                 unreadable from a running engine again, and the accessor \
                 becomes a `pub` item whose docstring names a consumer that \
                 does not exist (#3999)"
            );
        }
    }

    /// The docstrings themselves, since naming a command that was never
    /// registered is what made the original four misleading rather than
    /// merely unused. The sweep found a fifth mention the report did not
    /// list, on the `total_blas_bytes` *field* in `acceleration/mod.rs`.
    #[test]
    fn no_blas_accessor_docstring_names_a_command_that_does_not_exist() {
        // Composed at runtime so this test's own text is not what it matches.
        let phantom = format!("{}{}", "tex", ".stats");
        for (label, src) in [
            ("blas_static.rs", include_str!("../blas_static.rs")),
            ("memory.rs", include_str!("../memory.rs")),
            ("acceleration/mod.rs", include_str!("../mod.rs")),
        ] {
            assert!(
                !src.contains(phantom.as_str()),
                "{label} names a console command that is not in the registry \
                 — the docstring asserts an observability path an operator \
                 cannot take (#3999)"
            );
        }
    }
}

/// #5200 — the #4633 non-finite-transform TLAS drops must reach the whole
/// integrity chain, not just the rate-limited warn.
///
/// Pre-fix, the drop incremented a local counter consumed only by the warn,
/// while `TlasIntegritySnapshot` had fields for the three older causes. A
/// frame whose only drops were non-finite therefore reported
/// `tlas_emitted < tlas_eligible` with every cause counter at zero — the
/// "FAIL, no cause" shape #1228 and #3999 removed for the other causes, on
/// exactly the corrupt-transform frames an operator most needs explained.
/// The core end (verdict + `machine_line`) is pinned by the
/// `rt_integrity_requires_a_complete_cross_layer_sample` test in
/// `byroredux-core`; this pins the renderer half: gather → snapshot →
/// telemetry copy → shared-sample-budget overflow marker.
#[cfg(test)]
mod tlas_non_finite_integrity_tests {
    const TLAS_RS: &str = include_str!("../tlas.rs");
    const ACCELERATION_MOD_RS: &str = include_str!("../mod.rs");
    const TELEMETRY_RS: &str = include_str!("../../context/telemetry.rs");

    #[test]
    fn non_finite_transform_drops_reach_the_integrity_snapshot_and_telemetry() {
        assert!(
            TLAS_RS.contains("non_finite_transform: non_finite_transform as u32,"),
            "build_tlas_instances must publish its non-finite drop count into \
             TlasIntegritySnapshot — otherwise rt.integrity FAILs with every \
             cause counter at zero (#5200)"
        );
        assert!(
            TELEMETRY_RS.contains("stats.non_finite_transform = tlas.non_finite_transform;"),
            "fill_rt_integrity_stats must copy the non-finite count from the \
             snapshot into RtIntegrityStats, like the three BLAS/SSBO causes"
        );
        // The struct-side half: the field must exist beside its siblings.
        let struct_src = ACCELERATION_MOD_RS
            .split("pub struct TlasIntegritySnapshot {")
            .nth(1)
            .and_then(|body| body.split('}').next())
            .expect("TlasIntegritySnapshot must still exist");
        assert!(
            struct_src.contains("pub non_finite_transform: u32,"),
            "TlasIntegritySnapshot is missing the non_finite_transform field"
        );
    }

    #[test]
    fn non_finite_drops_count_in_the_warn_overflow_marker() {
        // The "; ..." overflow marker compares against the shared
        // MISSING_BLAS_SAMPLE_LIMIT budget. It must count non-finite drops
        // alongside the three BLAS/SSBO causes, or a non-finite 6th offender
        // can hide behind a "first 5 offenders" line that looks complete.
        // `.last()` — a same-shaped local exists earlier in the file (the
        // per-slot build path), so the first split would cut at its warn
        // block instead of this gather's.
        let gather = TLAS_RS
            .split("let instance_count = instances.len() as u32;")
            .last()
            .and_then(|body| body.split("// #1142").next())
            .expect("the post-gather warn block must still exist");
        assert!(
            gather.contains("missing_blas_total + non_finite_transform > missing_samples.len()"),
            "the sample overflow marker must include the non-finite drops in \
             its comparison (#5200)"
        );
    }
}

/// #4000 / PERF-D6-01 residual — the acceleration module carries its own
/// hot-path-hashing pin.
///
/// `_audit-common.md`'s rule is that the per-frame render/skinning path is
/// `FxHashMap`/`FxHashSet` end-to-end **across the crate boundary**.
/// `context/mod.rs` holds that line with eight pinned fields — but its guards
/// read that file's own source text, so `skinned_blas`, the one member of
/// `PERF-D6-01`'s seven-field table living outside it, survived #3061's sweep
/// untouched and unnoticed. A guard that can only see one file is why the
/// finding recurred; this is the acceleration module's own.
#[cfg(test)]
mod hot_path_hashing_tests {
    use super::super::{AccelerationManager, BlasEntry};
    use byroredux_core::ecs::storage::EntityId;

    /// The accessor's declared return type is the check (#4000, #6687):
    /// `FxHashMap` names its hasher, so a revert to std's SipHash-1-3 stops
    /// this module compiling. It replaces two text searches of `mod.rs`.
    fn skinned_blas_map(manager: &AccelerationManager) -> &rustc_hash::FxHashMap<EntityId, BlasEntry> {
        &manager.skinned_blas
    }

    /// `skinned_blas` is probed once per skinned draw command in
    /// `build_tlas_instances` and three more times per dirty entity on the
    /// refit path, over a `u32` keyspace.
    #[test]
    fn skinned_blas_stays_fx_hashed() {
        let _: fn(&AccelerationManager) -> &rustc_hash::FxHashMap<EntityId, BlasEntry> = skinned_blas_map;
    }
}

/// #3997 — `memory-budget.md`'s eviction census must name the file that
/// actually holds the per-frame call, and must count every internal one (four
/// since #4196 added the per-mesh admission pass).
///
/// `7463204e` ("split `draw_frame` into phase helpers") moved the per-frame
/// `evict_unused_blas` out of `draw.rs` and the doc kept pointing there, while
/// its sibling claim about `shrink_tlas_to_fit` stayed correct — so the doc
/// described adjacent end-of-frame work as living in one file when it lives in
/// two. Separately it said eviction "runs pre-batch and mid-batch", omitting
/// the compaction-phase call (#2927), which `blas_static.rs`'s own
/// `evict_unused_blas` doc already counted. The code and the doc disagreed
/// with each other.
///
/// This doc is what an auditor is told to check the code against, so a wrong
/// file name here becomes a wrong finding on the next sweep — the same
/// mechanism as #3996.
#[cfg(test)]
mod memory_budget_eviction_census_tests {
    const DOC: &str = include_str!("../../../../../../docs/engine/memory-budget.md");
    const BLAS_STATIC_RS: &str = include_str!("../blas_static.rs");

    #[test]
    fn the_doc_names_the_file_that_holds_the_per_frame_eviction_call() {
        const OWNER: &str = "dispatch_skin_and_cluster";
        assert!(
            include_str!("../../context/dispatch_skin_and_cluster.rs")
                .contains("evict_unused_blas("),
            "the per-frame eviction call left {OWNER}.rs — memory-budget.md \
             points readers there and must be re-pointed with it (#3997)"
        );
        assert!(
            DOC.contains(OWNER),
            "memory-budget.md does not name {OWNER}, which is where the \
             per-frame eviction call has lived since 7463204e (#3997)"
        );

        // The sibling half the doc gets right, and why the split matters: the
        // two shrink calls really are still in `draw.rs`, so the doc has to
        // describe two files rather than one.
        assert!(
            include_str!("../../context/draw.rs").contains("shrink_tlas_to_fit("),
            "shrink_tlas_to_fit left draw.rs too — memory-budget.md's \
             end-of-frame account now needs a third file (#3997)"
        );
    }

    #[test]
    fn the_doc_counts_every_internal_eviction_site() {
        let sites = BLAS_STATIC_RS.matches("self.evict_unused_blas(").count();
        assert_eq!(
            sites, 4,
            "build_blas_batched's internal eviction-site count changed; \
             memory-budget.md and `evict_unused_blas`'s own doc both state \
             four (pre-batch, mid-batch, per-mesh admission, compaction) and \
             must be updated together (#3997 / #2927 / #4196)"
        );
        assert!(
            DOC.contains("at **four** points"),
            "memory-budget.md must state all four internal eviction sites — \
             it once said \"pre-batch and mid-batch\", omitting the compaction \
             call that passes the real residency peak (#2927 / #3997), and the \
             per-mesh admission pass joined them in #4196"
        );
    }
}

/// #4883 — `build_blas_batched`'s pre-submit exits must unwind `prepared`.
/// The Phase 1 result-buffer, Phase 2 scratch and Phase 3 query-pool
/// failures used bare `?`, dropping every prepared original: the raw
/// acceleration-structure handles (no `Drop`) leaked and each `GpuBuffer`
/// tripped the #656 Drop net. Needs an allocator OOM on a live device to
/// exercise, so this pins the shape.
mod batched_build_unwind_tests {
    const BLAS_STATIC_RS: &str = include_str!("../blas_static.rs");

    fn build_body() -> String {
        use crate::source_scan::function_text;
        let orchestrator = function_text(BLAS_STATIC_RS, "pub fn build_blas_batched(");
        // Phases 1-4 end where the compaction phase takes over; it has its
        // own #316 / #2926 rollback. Phases 1 and 2 are helpers, so their exits
        // are part of this scan.
        let end = orchestrator
            .find("let mut compact_accels")
            .expect("compaction phase marker");
        [
            function_text(BLAS_STATIC_RS, "unsafe fn unwind_prepared("),
            &orchestrator[..end],
            function_text(BLAS_STATIC_RS, "fn prepare_static_blas_batch("),
            function_text(BLAS_STATIC_RS, "fn ensure_batch_scratch("),
        ]
        .concat()
    }

    /// The phases are helpers, so their order is one line per phase here. A
    /// phase moved past its neighbour would strand the exits this module pins.
    #[test]
    fn the_orchestrator_runs_its_phases_in_order() {
        let body = crate::source_scan::function_text(BLAS_STATIC_RS, "pub fn build_blas_batched(");
        let mut last = 0;
        for needle in [
            "self.prepare_static_blas_batch(",
            "if prepared.is_empty() {",
            "self.ensure_batch_scratch(",
            ".create_query_pool(",
            ".reset_query_pool(",
            "let build_result = submit_one_time(",
            "self.record_batch_builds(",
            "if let Err(e) = build_result {",
            "match self.alloc_compact(",
            "let copy_result = submit_one_time(",
            "device.destroy_query_pool(query_pool, None);",
            "if let Err(e) = copy_result {",
            "self.commit_compacted_batch(",
        ] {
            let at = body[last..]
                .find(needle)
                .unwrap_or_else(|| panic!("`{needle}` missing or out of order"));
            last += at + needle.len();
        }
    }

    #[test]
    fn pre_submit_exits_unwind_the_prepared_originals() {
        let body = build_body();
        for call in [
            "create_blas_storage(",
            "::create_device_local_uninit(",
            ".create_query_pool(",
        ] {
            let mut sites = 0;
            for (at, _) in body.match_indices(call) {
                sites += 1;
                let tail = &body[at..];
                let stmt = &tail[..tail.find(";\n").expect("statement end")];
                assert!(
                    ![")?\n", ")?;", ")?)"].iter().any(|bare| stmt.contains(bare)),
                    "a bare `?` on `{call}` drops `prepared` without destroying \
                     its acceleration structures (#4883)"
                );
            }
            assert!(sites > 0, "`{call}` not found — the scan broke");
        }
        // Every pre-submit exit plus the submit-failure arm goes through the
        // one helper: BLAS storage allocation or creation (#1097), scratch,
        // query pool, and build submit.
        assert_eq!(body.matches("unsafe fn unwind_prepared(").count(), 1);
        assert_eq!(body.matches("unwind_prepared(").count(), 1 + 4);
    }
}
