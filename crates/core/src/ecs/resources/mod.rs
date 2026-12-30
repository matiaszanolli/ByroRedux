//! Built-in engine resources.

use super::components::ItemInstanceId;
use super::resource::Resource;
use std::num::NonZeroU32;

mod hardcore;
pub use hardcore::HardcoreMode;
pub mod menu_registry;
pub use menu_registry::{MenuRegistry, MenuTransition};
mod capture;
pub use capture::{
    DepthCapture, DepthCaptureBridge, ScreenshotBridge, SCREENSHOT_OWNER_CLI,
    SCREENSHOT_OWNER_DEBUG_SERVER, SCREENSHOT_OWNER_NONE,
};
mod telemetry;
pub use telemetry::{
    format_gpu_bracket_ms, CpuFrameTimings, DebugStats, GiCacheStats, GiCacheTelemetry, HairWalkStats,
    ImageHealth, LodCoverageStats, RtIntegrityStats, ScratchRow, ScratchTelemetry,
    ShadowMaskCensus, SkinCoverageStats, TerrainSeamStats, TextureResidencyTelemetry,
    UpscalerTelemetry, VolumetricsFrameState,
};
pub mod skin_slot_pool;
pub use skin_slot_pool::{SkinSlotPool, SkinSpillCause};
pub mod ownership;
pub use ownership::{
    FindingKind, OwnerClass, OwnershipFinding, OwnershipSnapshot, OwnershipTelemetry,
    OwnershipTracker, ReclaimPolicy,
};

/// System names stored as a resource for debug and console queries.
pub struct SystemList(pub Vec<String>);
impl Resource for SystemList {}

/// Snapshot of [`crate::ecs::scheduler::AccessReport`] captured at
/// scheduler-build time and stored as a resource so console commands
/// (`sys.accesses`) can read the per-stage declared-access map without
/// a live `Scheduler` reference. R7.
pub struct SchedulerAccessReport(pub crate::ecs::scheduler::AccessReport);
impl Resource for SchedulerAccessReport {}

/// Per-frame delta time in seconds.
pub struct DeltaTime(pub f32);
impl Resource for DeltaTime {}

/// Accumulated wall-clock time since engine start, in seconds.
pub struct TotalTime(pub f32);
impl Resource for TotalTime {}

/// Global engine configuration.
pub struct EngineConfig {
    pub vsync: bool,
    pub target_fps: Option<u32>,
    pub debug_logging: bool,
}

impl Resource for EngineConfig {}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            vsync: true,
            target_fps: None,
            debug_logging: cfg!(debug_assertions),
        }
    }
}

/// The currently-selected entity reference for debugger operations.
///
/// Bethesda-console heritage — `prid <FormID>` picks a reference, then
/// follow-up commands (`getpos`, `inspect`, `cam.tp` w/o args, …)
/// operate on the picked ref by default. byro-dbg uses `EntityId`
/// rather than `FormID` because the renderer-side debugger talks
/// directly to the ECS; an M47-era in-game console would resolve
/// FormID → EntityId through `byroredux_plugin` and set this same
/// resource.
///
/// World-scoped state (not per-TCP-client). Single-developer-at-a-time
/// is the dev-tool reality; two clients would fight, but the simpler
/// state model is worth the tradeoff for now.
#[derive(Debug, Default)]
pub struct SelectedRef(pub Option<super::storage::EntityId>);

impl Resource for SelectedRef {}

/// Per-stack divergent state.
///
/// Allocated only when an [`ItemStack`](super::components::ItemStack)
/// can't be represented by `(base_form_id, count)` alone — modlists,
/// condition deltas, charge state, named items. Most inventory rows
/// don't need one; the stack-only common case keeps `instance` at
/// `None`.
///
/// Fields are open-ended: future equip mechanics (FO4 OMOD, weapon
/// charge, food spoilage) extend this struct rather than parallel
/// inventory types. Phase A of #896 ships it minimal; Phase B/C and
/// M45 fill in real fields.
#[derive(Debug, Default, Clone, PartialEq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct ItemInstance {
    /// The improvement quality (Skyrim tempering): `0` unimproved, then `1` Fine, `2` Superior, `3`
    /// Exquisite, `4` Flawless, `5` Epic, `6` Legendary (UESP *Skyrim:Smithing*, *Item Quality*). Required
    /// (no default on the wire): a snapshot from before it has no record of an item's improvement.
    pub quality: u8,
    /// Authored Fallout equipment condition. Older snapshots and ordinary stacks use full condition.
    #[cfg_attr(feature = "inspect", serde(skip_serializing_if = "Option::is_none"))]
    pub condition: Option<f32>,
    /// The Fallout 4 object modifications installed on this copy: the `OMOD` forms, one per attach point, in the
    /// order they were installed. They are saved by durable identity, so a reordered load order resolves the
    /// same modifications (crafting-support PRD CRFT-SAVE-001, CRFT-SAVE-002); one whose plugin is gone is
    /// dropped. Required on the wire: a snapshot from before it has no record of what a copy had installed.
    #[cfg_attr(feature = "inspect", serde(with = "crate::stable_form_id::vec"))]
    pub mods: Vec<u32>,
}

impl ItemInstance {
    /// The item's condition fraction in `[0, 1]`: Full condition is `1.0`, and an older/ordinary copy with no
    /// stored condition (or a non-finite one) reads full. Clamped on every read so a poisoned save cannot leak
    /// past the condition range.
    pub fn condition_fraction(&self) -> f32 {
        self.condition.filter(|value| value.is_finite()).unwrap_or(1.0).clamp(0.0, 1.0)
    }

    /// Store the condition as a fraction, clamped to `[0, 1]`; full condition clears the optional field so an
    /// undamaged item keeps the stack-only shape. A non-finite value is treated as zero.
    pub fn set_condition_fraction(&mut self, fraction: f32) {
        let clamped = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
        self.condition = (clamped < 1.0).then_some(clamped);
    }

    /// Reduce condition by `amount` (a positive fraction), clamped at zero.
    pub fn damage_condition(&mut self, amount: f32) {
        if amount.is_finite() && amount > 0.0 {
            let now = self.condition_fraction();
            self.set_condition_fraction(now - amount);
        }
    }

    /// Restore condition by `amount` (a positive fraction), clamped at one.
    pub fn repair_condition(&mut self, amount: f32) {
        if amount.is_finite() && amount > 0.0 {
            let now = self.condition_fraction();
            self.set_condition_fraction(now + amount);
        }
    }
}

/// Sparse arena for [`ItemInstance`]s with a free-list for slot reuse.
///
/// The free-list is what prevents Bethesda's pickup-drop-pickup save-
/// bloat tail. When an `ItemInstance` is released, its slot returns
/// to `free` and the next allocation reuses it. Save format dumps
/// `instances` + `free` verbatim — bounded, not log-shaped.
///
/// Slot 0 is reserved as a sentinel so [`ItemInstanceId`] (which
/// wraps `NonZeroU32`) can encode "no instance" as the absence of
/// the option without burning a u32 niche.
#[derive(Debug)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct ItemInstancePool {
    instances: Vec<Option<ItemInstance>>,
    free: Vec<u32>,
}

impl Resource for ItemInstancePool {}

impl Default for ItemInstancePool {
    fn default() -> Self {
        // Pre-fill slot 0 as the reserved sentinel.
        Self {
            instances: vec![None],
            free: Vec::new(),
        }
    }
}

impl ItemInstancePool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate an instance, reusing a freed slot if available.
    pub fn allocate(&mut self, inst: ItemInstance) -> ItemInstanceId {
        if let Some(slot) = self.free.pop() {
            self.instances[slot as usize] = Some(inst);
            ItemInstanceId(NonZeroU32::new(slot).expect("free-list never holds slot 0"))
        } else {
            let slot = self.instances.len();
            // `usize::MAX` would wrap; in practice the cap is u32::MAX
            // entries, far above any realistic save's instance count.
            assert!(slot <= u32::MAX as usize, "ItemInstancePool overflow");
            self.instances.push(Some(inst));
            ItemInstanceId(
                NonZeroU32::new(slot as u32).expect("slot >= 1 since slot 0 is reserved"),
            )
        }
    }

    /// Release a slot back to the free-list. Returns the freed
    /// instance if it was live, `None` if the slot was already free
    /// or out of bounds (defensive — duplicate-free is a logic bug
    /// elsewhere but we don't want to corrupt the arena over it).
    pub fn release(&mut self, id: ItemInstanceId) -> Option<ItemInstance> {
        let slot = id.0.get();
        let cell = self.instances.get_mut(slot as usize)?;
        let taken = cell.take()?;
        // Avoid double-pushing onto `free` if release is called twice
        // for the same id (the `cell.take` above guards the live state
        // but the free-list contract still needs deduping).
        if !self.free.contains(&slot) {
            self.free.push(slot);
        }
        Some(taken)
    }

    pub fn get_mut(&mut self, id: ItemInstanceId) -> Option<&mut ItemInstance> {
        self.instances
            .get_mut(id.0.get() as usize)
            .and_then(|cell| cell.as_mut())
    }

    pub fn get(&self, id: ItemInstanceId) -> Option<&ItemInstance> {
        self.instances
            .get(id.0.get() as usize)
            .and_then(|cell| cell.as_ref())
    }

    /// Number of live instances (excludes free slots and the sentinel).
    pub fn live_count(&self) -> usize {
        self.instances
            .iter()
            .skip(1) // skip the sentinel
            .filter(|c| c.is_some())
            .count()
    }
}

#[cfg(test)]
mod tests {
    /// RCG-DBG-003: `gi.cache` says the cache is absent instead of printing zeros for it, prints the
    /// update stride, and reports the miss fraction only when a lookup happened.
    #[test]
    fn gi_cache_lines_name_what_has_no_source_and_never_invent_a_miss_fraction() {
        assert_eq!(
            GiCacheStats::default().lines(),
            ["gi.cache: no frame has been rendered yet"]
        );
        let mut stats = GiCacheStats { sampled: true, ray_quality_tier: 2, update_stride: 5, telemetry: None, ..Default::default() };
        let off = stats.lines().join("\n");
        assert!(off.contains("not allocated"), "{off}");
        assert!(off.contains("update_stride=5 (one update path per 5x5 pixel block)"), "{off}");
        assert!(off.contains("telemetry: off"), "{off}");
        stats.update_stride = 0;
        assert!(stats.lines().join("\n").contains("no update paths"));

        stats.telemetry = Some(GiCacheTelemetry { fragments: 100, gi_traced: 0, gi_lod_culled: 90, ..Default::default() });
        let none = stats.lines().join("\n");
        assert!(none.contains("gi_lod_culled=90"), "{none}");
        assert!(none.contains("miss_fraction: n/a"), "no lookups, no fraction: {none}");

        stats.telemetry = Some(GiCacheTelemetry { cache_resolved: 75, cache_misses: 25, ..Default::default() });
        assert!(stats.lines().join("\n").contains("miss_fraction=0.2500"));
    }

    /// RCG-DBG-003: when the cache is allocated, `gi.cache` prints size,
    /// per-level voxel edges, update fraction, occupancy and evictions.
    #[test]
    fn gi_cache_lines_report_allocated_cache() {
        let stats = GiCacheStats {
            sampled: true,
            update_stride: 4,
            cache_allocated: true,
            cache_entry_count: 1 << 20,
            cache_level_count: 3,
            cache_size_mib: 64,
            cache_voxel_edges: [16, 32, 64, 0, 0, 0, 0, 0],
            cache_occupancy: Some(1000),
            cache_evictions: Some(3),
            ..Default::default()
        };
        let out = stats.lines().join("\n");
        assert!(out.contains("cache allocated"), "{out}");
        assert!(out.contains("size_mib=64"), "{out}");
        assert!(out.contains("entries=1048576"), "{out}");
        assert!(out.contains("levels=3"), "{out}");
        assert!(out.contains("voxel_edge_per_level"), "{out}");
        assert!(out.contains("L0=16"), "{out}");
        assert!(out.contains("L1=32"), "{out}");
        assert!(!out.contains("L3="), "only cache_level_count levels: {out}");
        assert!(out.contains("update_fraction=0.0625"), "1/(4x4): {out}");
        assert!(out.contains("occupancy=1000"), "{out}");
        assert!(out.contains("evictions=3"), "{out}");
        assert!(!out.contains("not allocated"), "{out}");
    }

    /// DLOD-GATE-001..005 -- the `lod-coverage:` line carries the tree, placement and moat fields the
    /// smoke gate parses, and only churn (not the moat counts, which Phase 3 drives to zero) fails the verdict.
    #[test]
    fn lod_coverage_machine_line_carries_the_tree_placement_and_moat_fields() {
        let mut stats = LodCoverageStats {
            sampled: true,
            settled: true,
            tree_resident: 7,
            placement_resident: 3,
            object_moat_cells: 12,
            tree_moat_cells: 5,
            ..Default::default()
        };
        let line = stats.machine_line();
        for key in [
            "tree_resident=7",
            "placement_resident=3",
            "tree_churn=0",
            "object_moat_cells=12",
            "tree_moat_cells=5",
        ] {
            assert!(line.contains(key), "{key} missing from {line}");
        }
        assert_eq!(stats.verdict(), "PASS", "a moat is reported, not yet a verdict failure");
        stats.tree_churn = 1;
        assert_eq!(stats.verdict(), "FAIL", "tree thrash fails the verdict like terrain and object churn");
    }

    use super::*;

    #[test]
    fn debug_stats_default_is_zero() {
        let stats = DebugStats::default();
        assert_eq!(stats.fps, 0.0);
        assert_eq!(stats.avg_fps(), 0.0);
        assert_eq!(stats.min_max_frame_time(), (0.0, 0.0));
    }

    #[test]
    fn push_frame_time_updates_fps() {
        let mut stats = DebugStats::default();
        stats.push_frame_time(1.0 / 60.0); // 60 FPS
        assert!((stats.fps - 60.0).abs() < 0.5);
        assert!((stats.frame_time_ms - 16.67).abs() < 0.1);
    }

    #[test]
    fn avg_fps_over_multiple_frames() {
        let mut stats = DebugStats::default();
        for _ in 0..10 {
            stats.push_frame_time(1.0 / 30.0); // 30 FPS
        }
        assert!((stats.avg_fps() - 30.0).abs() < 0.5);
    }

    #[test]
    fn min_max_frame_time_correct() {
        let mut stats = DebugStats::default();
        stats.push_frame_time(0.010); // 10ms
        stats.push_frame_time(0.020); // 20ms
        stats.push_frame_time(0.005); // 5ms
        let (min, max) = stats.min_max_frame_time();
        assert!((min - 0.005).abs() < 1e-6);
        assert!((max - 0.020).abs() < 1e-6);
    }

    #[test]
    fn scratch_row_bytes_used_is_capacity_times_elem_size() {
        let row = ScratchRow {
            name: "x",
            len: 10,
            capacity: 100,
            elem_size_bytes: 32,
        };
        assert_eq!(row.bytes_used(), 100 * 32);
        assert_eq!(row.wasted_bytes(), (100 - 10) * 32);
    }

    #[test]
    fn scratch_row_wasted_is_zero_when_full() {
        let row = ScratchRow {
            name: "full",
            len: 50,
            capacity: 50,
            elem_size_bytes: 8,
        };
        assert_eq!(row.wasted_bytes(), 0);
    }

    #[test]
    fn skin_coverage_default_is_trivially_covered() {
        // Default reports zero dispatches → no work missed; this is
        // the no-skinned-content-this-frame baseline that `skin.
        // coverage` should print as "n/a".
        let cov = SkinCoverageStats::default();
        assert!(cov.fully_covered());
        assert_eq!(cov.dispatches_total, 0);
        assert_eq!(cov.refits_succeeded, 0);
    }

    #[test]
    fn skin_coverage_full_when_refits_match_dispatches() {
        let cov = SkinCoverageStats {
            dispatches_total: 23,
            refits_succeeded: 23,
            ..Default::default()
        };
        assert!(cov.fully_covered());
    }

    #[test]
    fn skin_coverage_partial_when_refits_lag() {
        // 23 visible skinned entities but only 22 refit — one was
        // dropped somewhere between dispatches collection and the refit
        // loop. This is exactly the regression mode the instrumentation
        // exists to surface.
        let cov = SkinCoverageStats {
            dispatches_total: 23,
            refits_succeeded: 22,
            ..Default::default()
        };
        assert!(!cov.fully_covered());
    }

    /// #1194 / PERF-DIM7-INSTR — `dispatches_skipped` + GPU timer
    /// fields. Pin: they default to zero, and the GPU timers don't affect
    /// `fully_covered`. `dispatches_skipped` does, in the one direction a
    /// skip is true: an elided entity is covered, and it is never refit
    /// (#7711), so the fixture holds 4 skipped and 6 refit, not 10 refit.
    /// PERF-DIM7-01 / -02 / -03 (#1195 / #1196 / #1197) landed the
    /// consumers that increment `dispatches_skipped` and populate the GPU
    /// timer values; this test guards the fields against accidental
    /// removal from the struct.
    #[test]
    fn skin_coverage_dim7_instr_fields_default_to_zero_and_dont_break_green_bar() {
        let cov = SkinCoverageStats {
            dispatches_total: 10,
            refits_succeeded: 6,
            dispatches_skipped: 4, // some entities elided this frame
            gpu_skin_dispatch_ms: 1.234,
            gpu_skin_palette_ms: 0.789,
            gpu_skin_blas_refit_ms: 2.345,
            gpu_taa_ms: 0.456,
            ..Default::default()
        };
        assert!(
            cov.fully_covered(),
            "instrumentation fields must not gate the green-bar — \
             dispatches_skipped is a positive signal (work elided), \
             not a regression",
        );
        assert_eq!(cov.dispatches_skipped, 4);
        assert!((cov.gpu_skin_dispatch_ms - 1.234).abs() < 1e-6);
        assert!((cov.gpu_skin_palette_ms - 0.789).abs() < 1e-6);
        assert!((cov.gpu_skin_blas_refit_ms - 2.345).abs() < 1e-6);
        assert!((cov.gpu_taa_ms - 0.456).abs() < 1e-6);
    }

    /// #7711 — the measured shape: FNV `FreesideAtomicWrangler` reads
    /// `dispatches_total 106`, `dispatches_skipped 7`, `refits_succeeded 99`
    /// with nothing missed, and printed `PARTIAL — 7 of 106`.
    #[test]
    fn skin_coverage_full_when_every_entity_is_refit_or_skipped_as_unchanged() {
        let cov = SkinCoverageStats {
            dispatches_total: 106,
            dispatches_skipped: 7,
            refits_succeeded: 99,
            ..Default::default()
        };
        assert_eq!(cov.missed(), 0);
        assert!(cov.fully_covered());
    }

    /// A skip must not hide a real miss: 10 visible, 4 skipped, 5 refit
    /// leaves one entity that was neither.
    #[test]
    fn skin_coverage_partial_counts_only_entities_neither_refit_nor_skipped() {
        let cov = SkinCoverageStats {
            dispatches_total: 10,
            dispatches_skipped: 4,
            refits_succeeded: 5,
            ..Default::default()
        };
        assert_eq!(cov.missed(), 1);
        assert!(!cov.fully_covered());
    }

    /// Counters from different moments can overshoot; `missed` never wraps.
    #[test]
    fn skin_coverage_missed_saturates_at_zero() {
        let cov = SkinCoverageStats {
            dispatches_total: 3,
            dispatches_skipped: 3,
            refits_succeeded: 2,
            ..Default::default()
        };
        assert_eq!(cov.missed(), 0);
    }

    #[test]
    fn skin_coverage_partial_when_slots_failed_nonzero() {
        // Even if refits == dispatches arithmetically, a non-zero
        // failed-slot count means visible entities were silently
        // skipped from the dispatches stream (they never reached
        // first-sight). The green-bar must fail.
        let cov = SkinCoverageStats {
            dispatches_total: 10,
            refits_succeeded: 10,
            slots_failed: 2,
            ..Default::default()
        };
        assert!(!cov.fully_covered());
    }

    #[test]
    fn rt_integrity_requires_a_complete_cross_layer_sample() {
        let pending = RtIntegrityStats::default();
        assert_eq!(pending.verdict(), "PENDING");

        let unsupported = RtIntegrityStats {
            sampled: true,
            cluster_sampled: true,
            ..Default::default()
        };
        assert_eq!(unsupported.verdict(), "UNSUPPORTED");

        let clean = RtIntegrityStats {
            frame: 42,
            sampled: true,
            rt_supported: true,
            rt_flag: true,
            tlas_build_succeeded: true,
            tlas_eligible: 17,
            tlas_emitted: 17,
            cluster_sampled: true,
            cluster_max_lights: 23,
            ..Default::default()
        };
        assert_eq!(clean.verdict(), "PASS");
        assert_eq!(
            clean.machine_line(),
            "rt-integrity: frame=42 sampled=1 rt_supported=1 rt_flag=1 \
             tlas_build=1 tlas_eligible=17 tlas_emitted=17 missing_skinned=0 \
             missing_rigid=0 missing_ssbo=0 non_finite_transform=0 \
             lights_submitted=0 \
             lights_uploaded=0 lights_dropped=0 cluster_sampled=1 \
             cluster_overflowed=0 cluster_dropped=0 cluster_max=23 \
             blas_total_bytes=0 blas_static_bytes=0 \
             blas_pending_destroy_bytes=0 blas_pending_destroy_count=0 \
             scratch_pending_destroy_count=0 texture_pending_destroy_count=0 \
             moved_surfaces=0 moved_surfaces_kept=0 \
             verdict=PASS"
        );

        // #6493 — a mover list over its cap is telemetry like the backlog
        // below: a crowd on screen must read on the line without failing it.
        let crowded = RtIntegrityStats {
            moved_surfaces_submitted: 212,
            moved_surfaces_kept: 64,
            ..clean
        };
        assert_eq!(crowded.verdict(), "PASS");
        assert!(
            crowded.machine_line().contains("moved_surfaces=212 moved_surfaces_kept=64 verdict=PASS"),
            "{}",
            crowded.machine_line()
        );

        // #3999 — BLAS residency is telemetry, not a correctness predicate.
        // A large deferred-destroy backlog is exactly the state
        // `REN-2026-09-06-D1-01` needs an operator to be able to *see*, so it
        // must reach `machine_line` while leaving the verdict alone; folding
        // it into `verdict()` would turn an ordinary eviction burst into a
        // FAIL.
        let backlogged = RtIntegrityStats {
            blas_total_bytes: 89_128_960,
            blas_static_bytes: 67_108_864,
            blas_pending_destroy_bytes: 4_194_304,
            blas_pending_destroy_count: 3,
            scratch_pending_destroy_count: 1,
            texture_pending_destroy_count: 5,
            ..clean
        };
        assert_eq!(backlogged.verdict(), "PASS");
        let line = backlogged.machine_line();
        assert!(
            line.contains("blas_total_bytes=89128960 blas_static_bytes=67108864"),
            "{line}"
        );
        assert!(
            line.contains(
                "blas_pending_destroy_bytes=4194304 blas_pending_destroy_count=3 \
                 scratch_pending_destroy_count=1 texture_pending_destroy_count=5"
            ),
            "{line}"
        );

        // #5200 — non-finite-transform drops are the fourth cause. Pre-fix
        // this state reported FAIL with every cause counter at zero (the
        // "FAIL, no cause" shape), because only `tlas_emitted !=
        // tlas_eligible` saw the gap.
        let non_finite_only = RtIntegrityStats {
            tlas_eligible: 17,
            tlas_emitted: 16,
            non_finite_transform: 1,
            ..clean
        };
        assert_eq!(non_finite_only.verdict(), "FAIL");
        let line = non_finite_only.machine_line();
        assert!(
            line.contains("missing_ssbo=0 non_finite_transform=1 "),
            "the non-finite count must name the FAIL cause: {line}"
        );
    }

    #[test]
    fn terrain_seam_stats_pending_before_first_sample() {
        assert_eq!(TerrainSeamStats::default().verdict(), "PENDING");
    }

    #[test]
    fn terrain_seam_stats_clean_run_passes() {
        let clean = TerrainSeamStats {
            sampled: true,
            pairs_checked: 12,
            pairs_dirty: 0,
            height_mismatch_vertices: 0,
            normal_mismatch_pairs: 0,
            dirty_pairs: Vec::new(),
        };
        assert_eq!(clean.verdict(), "PASS");
        assert_eq!(
            clean.machine_line(),
            "terrain-seams: sampled=1 pairs_checked=12 pairs_dirty=0 \
             height_mismatch_vertices=0 normal_mismatch_pairs=0 first_dirty_pair=none \
             dirty_pair_list=none verdict=PASS"
        );
    }

    /// #6458 — the machine line names the dirty pair, so a gate can exempt a
    /// specific known crack rather than a count signature.
    #[test]
    fn terrain_seam_stats_machine_line_names_the_dirty_pair() {
        let mut dirty = TerrainSeamStats {
            sampled: true,
            pairs_checked: 17,
            pairs_dirty: 1,
            height_mismatch_vertices: 3,
            normal_mismatch_pairs: 15,
            dirty_pairs: Vec::new(),
        };
        dirty.note_dirty_pair((3, 0), (4, 0));
        assert_eq!(
            dirty.machine_line(),
            "terrain-seams: sampled=1 pairs_checked=17 pairs_dirty=1 \
             height_mismatch_vertices=3 normal_mismatch_pairs=15 first_dirty_pair=3,0/4,0 \
             dirty_pair_list=3,0/4,0 verdict=FAIL"
        );
        // Negative coordinates keep the `gx,gy/gx,gy` shape, and every pair is
        // listed, sorted, once (#7569).
        dirty.note_dirty_pair((-2, 5), (-1, 5));
        dirty.note_dirty_pair((3, 0), (4, 0));
        assert_eq!(dirty.first_dirty_pair_label(), "-2,5/-1,5");
        assert_eq!(dirty.dirty_pair_list_label(), "-2,5/-1,5;3,0/4,0");
    }

    /// The list is sorted, so the first pair is the smallest dirty one,
    /// whatever order the resident set is walked in.
    #[test]
    fn terrain_seam_stats_keeps_the_smallest_dirty_pair() {
        let pairs = [((5, 1), (6, 1)), ((3, 0), (3, 1)), ((3, 0), (4, 0)), ((7, -2), (8, -2))];
        for rotation in 0..pairs.len() {
            let mut stats = TerrainSeamStats::default();
            for i in 0..pairs.len() {
                let (a, b) = pairs[(i + rotation) % pairs.len()];
                stats.note_dirty_pair(a, b);
            }
            assert_eq!(
                stats.dirty_pair_list_label(),
                "3,0/3,1;3,0/4,0;5,1/6,1;7,-2/8,-2",
                "rotation {rotation}"
            );
        }
    }

    #[test]
    fn terrain_seam_stats_any_dirty_pair_fails() {
        // Zero-tolerance on HEIGHT by design (see `pairs_dirty`'s doc):
        // authored terrain shares byte-identical LAND height payloads at
        // seams, so any height disagreement at all is a real
        // authoring/merge defect, not a magnitude judgement call for this
        // resource to make.
        let dirty = TerrainSeamStats {
            sampled: true,
            pairs_checked: 12,
            pairs_dirty: 1,
            height_mismatch_vertices: 3,
            normal_mismatch_pairs: 0,
            dirty_pairs: vec![((3, 0), (4, 0))],
        };
        assert_eq!(dirty.verdict(), "FAIL");
    }

    /// #2371 live-data finding (2026-08-26) — normal-byte disagreement
    /// alone (no height disagreement) must NOT fail the verdict. See
    /// `pairs_dirty`'s doc: a live FO4 Commonwealth run measured pervasive
    /// VNML raw-byte disagreement (15/17 pairs) alongside near-perfect
    /// height agreement, consistent with a benign per-game boundary-normal
    /// authoring convention rather than a geometric crack. Without this
    /// guard, every FO4 boundary smoke run would hard-fail on an
    /// unconfirmed signal.
    #[test]
    fn terrain_seam_stats_normal_only_mismatch_still_passes() {
        let normal_only = TerrainSeamStats {
            sampled: true,
            pairs_checked: 17,
            pairs_dirty: 0,
            height_mismatch_vertices: 0,
            normal_mismatch_pairs: 15,
            dirty_pairs: Vec::new(),
        };
        assert_eq!(
            normal_only.verdict(),
            "PASS",
            "normal-byte disagreement alone must not fail the height-only verdict"
        );
    }

    #[test]
    fn rt_integrity_fails_each_silent_drop_class() {
        let clean = RtIntegrityStats {
            sampled: true,
            rt_supported: true,
            rt_flag: true,
            tlas_build_succeeded: true,
            tlas_eligible: 3,
            tlas_emitted: 3,
            cluster_sampled: true,
            ..Default::default()
        };

        for broken in [
            RtIntegrityStats {
                rt_flag: false,
                ..clean
            },
            RtIntegrityStats {
                tlas_build_succeeded: false,
                ..clean
            },
            RtIntegrityStats {
                tlas_emitted: 2,
                missing_rigid_blas: 1,
                ..clean
            },
            RtIntegrityStats {
                missing_skinned_blas: 1,
                ..clean
            },
            RtIntegrityStats {
                missing_ssbo_instance: 1,
                ..clean
            },
            RtIntegrityStats {
                lights_submitted: 513,
                lights_uploaded: 512,
                lights_dropped: 1,
                ..clean
            },
            RtIntegrityStats {
                cluster_overflowed: 1,
                cluster_dropped: 9,
                cluster_max_lights: 137,
                ..clean
            },
        ] {
            assert_eq!(broken.verdict(), "FAIL", "{broken:?}");
        }
    }

    #[test]
    fn item_instance_pool_allocate_starts_at_one() {
        let mut pool = ItemInstancePool::new();
        let id = pool.allocate(ItemInstance::default());
        // Slot 0 is reserved; first allocation must land at 1.
        assert_eq!(id.0.get(), 1);
        assert_eq!(pool.live_count(), 1);
    }

    #[cfg(feature = "inspect")]
    #[test]
    fn item_instance_condition_round_trips_and_old_snapshots_read() {
        // `quality` and `mods` are required on the wire; only `condition` may be absent.
        let old: ItemInstance = serde_json::from_str(r#"{"quality":2,"mods":[]}"#).unwrap();
        assert_eq!(old.quality, 2);
        assert_eq!(old.condition, None);
        let item = ItemInstance { condition: Some(0.5), ..Default::default() };
        let restored: ItemInstance = serde_json::from_str(&serde_json::to_string(&item).unwrap()).unwrap();
        assert_eq!(restored.condition, Some(0.5));
    }

    #[test]
    fn item_instance_condition_reader_clamps_wear_and_repair() {
        let mut item = ItemInstance::default();
        assert_eq!(item.condition_fraction(), 1.0);
        item.damage_condition(0.25);
        assert_eq!(item.condition, Some(0.75));
        item.damage_condition(2.0);
        assert_eq!(item.condition, Some(0.0), "clamped at zero");
        item.repair_condition(0.4);
        assert_eq!(item.condition, Some(0.4));
        item.repair_condition(2.0);
        assert_eq!(item.condition, None, "full condition drops the optional field");
        item.set_condition_fraction(f32::NAN);
        assert_eq!(item.condition_fraction(), 0.0, "non-finite reads as zero");
    }

    #[test]
    fn item_instance_pool_release_reclaims_slot() {
        let mut pool = ItemInstancePool::new();
        let a = pool.allocate(ItemInstance::default());
        let b = pool.allocate(ItemInstance::default());
        assert_eq!(pool.live_count(), 2);
        let released = pool.release(a);
        assert!(released.is_some());
        assert_eq!(pool.live_count(), 1);
        // Next allocation reuses `a`'s slot (LIFO from free-list).
        let c = pool.allocate(ItemInstance::default());
        assert_eq!(c, a);
        assert_eq!(pool.live_count(), 2);
        // `b` stays valid throughout.
        assert!(pool.get(b).is_some());
    }

    #[test]
    fn item_instance_pool_double_release_does_not_corrupt_free_list() {
        let mut pool = ItemInstancePool::new();
        let a = pool.allocate(ItemInstance::default());
        let _ = pool.allocate(ItemInstance::default());
        assert!(pool.release(a).is_some());
        // Second release of the same id is a no-op rather than a
        // duplicate free-list entry.
        assert!(pool.release(a).is_none());
        let c = pool.allocate(ItemInstance::default());
        // Should reuse `a`'s slot exactly once.
        assert_eq!(c, a);
        let d = pool.allocate(ItemInstance::default());
        // `d` lands at a fresh slot — would be slot 1's reuse if the
        // free-list were corrupted with a duplicate entry.
        assert_ne!(d, a);
    }

    #[test]
    fn scratch_telemetry_aggregates_rows() {
        let mut tlm = ScratchTelemetry::default();
        tlm.rows.push(ScratchRow {
            name: "a",
            len: 1,
            capacity: 10,
            elem_size_bytes: 4,
        });
        tlm.rows.push(ScratchRow {
            name: "b",
            len: 5,
            capacity: 5,
            elem_size_bytes: 16,
        });
        assert_eq!(tlm.total_bytes(), 10 * 4 + 5 * 16);
        assert_eq!(tlm.total_wasted(), ((10 - 1) * 4));
    }

    /// Test fixture — fresh idle bridge.
    fn idle_bridge() -> ScreenshotBridge {
        ScreenshotBridge {
            requested: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            result: std::sync::Arc::new(std::sync::Mutex::new(None)),
            owner: std::sync::Arc::new(std::sync::atomic::AtomicU8::new(SCREENSHOT_OWNER_NONE)),
            generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    /// #1603 — a screenshot copy recorded into the renderer staging
    /// buffer, then cancelled (client `recv_timeout` during an engine
    /// stall), must NOT be published when its delayed readback finally
    /// completes — even if a new request has since claimed the bridge
    /// under the same owner tag. The renderer gates the
    /// `screenshot_result` write on the capture generation; this pins
    /// the generation discipline that makes that gate correct.
    #[test]
    fn screenshot_cancelled_readback_not_served_to_later_claimant() {
        let bridge = idle_bridge();

        // Claim A records a copy; the renderer captures the generation.
        assert!(bridge.try_claim(SCREENSHOT_OWNER_DEBUG_SERVER));
        let captured_gen = bridge.generation();
        assert!(
            bridge.readback_is_current(captured_gen),
            "uncancelled in-flight capture is current"
        );

        // Client A times out → drain cancels.
        bridge.cancel();

        // A new request (claim B) reuses the same owner tag.
        assert!(bridge.try_claim(SCREENSHOT_OWNER_DEBUG_SERVER));

        // A's straggler readback finally completes. Despite owner being
        // DEBUG_SERVER again (B's claim), the captured generation is
        // stale → the renderer must NOT publish A's pixels.
        assert!(
            !bridge.readback_is_current(captured_gen),
            "cancel() must invalidate the pre-cancel capture generation"
        );

        // B's own capture, recorded after the claim, IS current.
        let b_gen = bridge.generation();
        assert!(
            bridge.readback_is_current(b_gen),
            "B's fresh capture is current"
        );
    }

    /// #1011 — `cancel()` must clear both the AtomicBool `requested`
    /// flag AND any buffered result bytes. Either alone would leak
    /// state into the next request.
    #[test]
    fn screenshot_bridge_cancel_clears_request_and_result() {
        use std::sync::atomic::Ordering;

        let bridge = idle_bridge();

        // Simulate a renderer that has finished a capture (result
        // present) but a still-pending follow-up request (flag set).
        bridge.request();
        *bridge.result.lock().unwrap() = Some(vec![0xDE, 0xAD]);

        assert!(bridge.cancel(), "cancel reports state mutated");
        assert!(!bridge.requested.load(Ordering::Acquire), "flag cleared");
        assert!(
            bridge.result.lock().unwrap().is_none(),
            "buffered result discarded"
        );
    }

    #[test]
    fn screenshot_bridge_cancel_is_idempotent_on_clean_state() {
        let bridge = idle_bridge();
        assert!(
            !bridge.cancel(),
            "cancel on clean state reports no mutation"
        );
    }

    #[test]
    fn screenshot_bridge_cancel_handles_request_only() {
        let bridge = idle_bridge();
        bridge.request();
        assert!(bridge.cancel());
        assert!(!bridge.requested.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn screenshot_bridge_cancel_handles_result_only() {
        let bridge = idle_bridge();
        *bridge.result.lock().unwrap() = Some(vec![0xCA, 0xFE]);
        assert!(bridge.cancel());
        assert!(bridge.result.lock().unwrap().is_none());
    }

    /// #1006 — `try_claim` succeeds on an idle bridge and atomically
    /// sets both owner + requested.
    #[test]
    fn screenshot_bridge_try_claim_succeeds_when_idle() {
        let bridge = idle_bridge();
        assert!(bridge.try_claim(SCREENSHOT_OWNER_CLI));
        assert_eq!(bridge.current_owner(), SCREENSHOT_OWNER_CLI);
        assert!(bridge.requested.load(std::sync::atomic::Ordering::Acquire));
    }

    /// #1006 — second `try_claim` rejects when another owner holds
    /// the bridge; no mutation occurs.
    #[test]
    fn screenshot_bridge_try_claim_rejects_when_owned() {
        let bridge = idle_bridge();
        assert!(bridge.try_claim(SCREENSHOT_OWNER_CLI));
        // Different owner — must reject.
        assert!(!bridge.try_claim(SCREENSHOT_OWNER_DEBUG_SERVER));
        // Same owner — also rejects (a still-in-flight request must
        // complete its result drain before re-claiming).
        assert!(!bridge.try_claim(SCREENSHOT_OWNER_CLI));
        // Owner unchanged.
        assert_eq!(bridge.current_owner(), SCREENSHOT_OWNER_CLI);
    }

    /// #1006 — `take_result_for` only returns bytes when owner matches.
    /// On a successful take, owner resets to NONE so the next consumer
    /// can claim.
    #[test]
    fn screenshot_bridge_take_result_for_owner_gated() {
        let bridge = idle_bridge();
        bridge.try_claim(SCREENSHOT_OWNER_DEBUG_SERVER);
        *bridge.result.lock().unwrap() = Some(vec![0xBE, 0xEF]);

        // Wrong owner — bytes stay queued.
        assert!(bridge.take_result_for(SCREENSHOT_OWNER_CLI).is_none());
        assert!(
            bridge.result.lock().unwrap().is_some(),
            "bytes not consumed by wrong owner"
        );
        assert_eq!(bridge.current_owner(), SCREENSHOT_OWNER_DEBUG_SERVER);

        // Correct owner — bytes drain AND owner resets.
        let bytes = bridge.take_result_for(SCREENSHOT_OWNER_DEBUG_SERVER);
        assert_eq!(bytes, Some(vec![0xBE, 0xEF]));
        assert_eq!(
            bridge.current_owner(),
            SCREENSHOT_OWNER_NONE,
            "successful take releases ownership"
        );
    }

    /// #1006 — after a successful drain, the bridge is idle and the
    /// other consumer can claim it.
    #[test]
    fn screenshot_bridge_handoff_cli_to_debug_server() {
        let bridge = idle_bridge();
        bridge.try_claim(SCREENSHOT_OWNER_CLI);
        *bridge.result.lock().unwrap() = Some(vec![0x01]);
        assert!(bridge.take_result_for(SCREENSHOT_OWNER_CLI).is_some());
        // Debug-server can now claim.
        assert!(bridge.try_claim(SCREENSHOT_OWNER_DEBUG_SERVER));
    }

    /// #1006 — `cancel()` also resets ownership so the bridge is fully
    /// reusable after a timeout cleanup.
    #[test]
    fn screenshot_bridge_cancel_resets_owner() {
        let bridge = idle_bridge();
        bridge.try_claim(SCREENSHOT_OWNER_DEBUG_SERVER);
        bridge.cancel();
        assert_eq!(bridge.current_owner(), SCREENSHOT_OWNER_NONE);
        // Either consumer can claim a fresh bridge.
        assert!(bridge.try_claim(SCREENSHOT_OWNER_CLI));
    }

    /// #1174 — a panic in the encode path (or any other writer) leaves
    /// the `result` mutex poisoned. Public API must recover transparently
    /// so the bridge isn't a one-shot process-killer.
    #[test]
    fn screenshot_bridge_recovers_from_poisoned_mutex() {
        use std::sync::Arc;

        let bridge = Arc::new(idle_bridge());
        // Seed a result so `take_result` has something to find.
        *bridge.result.lock().unwrap() = Some(vec![0x42]);

        // Poison the mutex by panicking inside a lock guard on a
        // helper thread, then joining the resulting Err.
        let poisoner = Arc::clone(&bridge);
        let res = std::thread::spawn(move || {
            let _guard = poisoner.result.lock().unwrap();
            panic!("synthetic encode failure");
        })
        .join();
        assert!(res.is_err(), "helper thread should have panicked");
        assert!(
            bridge.result.is_poisoned(),
            "mutex should be poisoned after the panic"
        );

        // Every public accessor must succeed despite the poison.
        let bytes = bridge.take_result();
        assert_eq!(bytes, Some(vec![0x42]), "take_result recovers state");

        // `cancel()` and `take_result_for` also recover; exercise both.
        *bridge.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(vec![0x99]);
        bridge.try_claim(SCREENSHOT_OWNER_CLI);
        let claimed = bridge.take_result_for(SCREENSHOT_OWNER_CLI);
        assert_eq!(claimed, Some(vec![0x99]));

        *bridge.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(vec![0xAA]);
        bridge.request();
        assert!(bridge.cancel(), "cancel recovers + reports mutated state");
    }

    // ---- #3305 shadow-mask census ----

    /// `actor_layer_total` is an exact partition: every actor-layer
    /// instance either reached the actor bucket or was diverted by one
    /// cause. `rt.masks` reports both halves next to each other, so a
    /// residual would read as unexplained instances and undermine the one
    /// question the command exists to answer.
    #[test]
    fn the_actor_census_partitions_into_bucketed_plus_diverted() {
        // Every cause distinct and non-zero: a zero in any of them would let
        // that term be dropped from the sum without the assertion noticing.
        let census = ShadowMaskCensus {
            sampled: true,
            dynamic_actor: 9,
            actor_layer_total: 21,
            actor_diverted_glass: 1,
            actor_diverted_effect_shader: 4,
            actor_diverted_fire_refraction: 7,
            ..Default::default()
        };
        assert_eq!(census.actor_diverted(), 12);
        assert_eq!(
            census.dynamic_actor + census.actor_diverted(),
            census.actor_layer_total
        );
    }

    /// The verdict is the triage signal: `CLEAR` acquits the mask system
    /// and sends a missing-shadow investigation back to the BLAS/refit
    /// candidates; `DIVERTED` names it as a live suspect.
    #[test]
    fn the_census_verdict_distinguishes_pending_clear_and_diverted() {
        assert_eq!(ShadowMaskCensus::default().verdict(), "PENDING");

        let clear = ShadowMaskCensus {
            sampled: true,
            dynamic_actor: 4,
            actor_layer_total: 4,
            ..Default::default()
        };
        assert_eq!(clear.verdict(), "CLEAR");

        let diverted = ShadowMaskCensus {
            sampled: true,
            actor_layer_total: 4,
            actor_diverted_effect_shader: 4,
            ..Default::default()
        };
        assert_eq!(diverted.verdict(), "DIVERTED");
    }

    /// `shadow_invisible` is the pair of buckets outside the sun's
    /// `ALL_OPAQUE` cull mask, and `total` covers every bucket — so a
    /// census whose `total` disagrees with the TLAS's emitted count means
    /// an unaccounted bucket, not a quiet miscount.
    #[test]
    fn the_census_totals_cover_every_bucket() {
        let census = ShadowMaskCensus {
            sampled: true,
            architecture: 100,
            static_prop: 50,
            dynamic_actor: 7,
            foliage: 20,
            effect: 6,
            glass: 3,
            ..Default::default()
        };
        assert_eq!(census.total(), 186);
        assert_eq!(census.shadow_invisible(), 9);
    }

    /// The machine line is what `byro-dbg` prints and what a harness would
    /// parse, so the fields the #3305 triage reads must actually be in it.
    #[test]
    fn the_census_machine_line_carries_the_triage_fields() {
        let census = ShadowMaskCensus {
            frame: 42,
            sampled: true,
            dynamic_actor: 2,
            effect: 5,
            actor_layer_total: 7,
            actor_diverted_effect_shader: 5,
            ..Default::default()
        };
        let line = census.machine_line();
        for needle in [
            "shadow-masks:",
            "frame=42",
            "sampled=1",
            "dynamic_actor=2",
            "effect=5",
            "actor_layer_total=7",
            "actor_diverted=5",
            "verdict=DIVERTED",
        ] {
            assert!(
                line.contains(needle),
                "machine_line missing `{needle}`: {line}"
            );
        }
    }
}
