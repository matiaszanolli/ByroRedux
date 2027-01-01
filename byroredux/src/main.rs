//! ByroRedux — ECS-driven game loop with Vulkan rendering.

// Heap-allocation profiler (PERF-D2-NEW-03 / #1381). Behind the
// `dhat-heap` feature so default builds keep the system allocator and
// pay no override cost. When enabled, `dhat` becomes the global
// allocator and `main` starts a whole-run profiler that writes
// `dhat-heap.json` on exit.
#[cfg(feature = "dhat-heap")]
#[global_allocator]
static DHAT_ALLOC: dhat::Alloc = dhat::Alloc;

#[cfg(test)]
mod acquisition_scan;
mod anim_convert;
mod app_events;
mod app_frame;
mod app_step;
mod loading_screen;
mod asset_provider;
mod barter;
mod bench;
mod bench_camera;
mod bench_capture;
mod bench_state;
mod boot;
mod capture_state;
pub(crate) mod cell_loader;
mod chargen;
mod cli_args;
mod bow;
mod combat;
mod player_cast;
mod skill_use_emit;
mod commands;
mod crime;
mod detection;
mod components;
mod cornell;
mod debug_load;
mod encumbrance;
mod limbs;
mod env_translate;
mod extensions;
mod fixed_simulation;
mod fog;
mod game_ini;
mod game_profiles;
mod groundcover_state;
mod groundcover_translate;
mod helpers;
mod input_actions;
mod interaction;
mod crafting;
mod armor;
mod lockpick;
mod smithing;
mod inventory;
mod item_condition;
mod music;
mod notifications;
mod perk_activate;
mod load_order_import;
mod preflight;
mod mod_roots;
mod plugin_activation;
mod profile_fingerprint;
mod objectives;
mod held_torch;
mod hud;
mod light_translate;
mod linear_capture;
mod list_cells;
mod material_dump;
mod material_flags;
mod material_translate;
mod mcm_files;
mod mcm_hotkeys;
mod mcm_page;
mod menu_stack;
mod menu_xml_input;
mod menu_drivers;
mod movie_readiness;
mod ammo_recovery;
mod book_menu;
mod level_up;
mod menuxml_dialogue;
mod menuxml_barter;
mod menuxml_container;
mod menuxml_inventory;
mod menuxml_oblivion_items;
mod menuxml_quantity;
mod menuxml_recipe;
mod menuxml_document;
mod menuxml_rest;
mod oblivion_dialogue_ui;
mod oblivion_rest;
mod menuxml_message;
mod menuxml_loading;
mod menuxml_vats;
mod menuxml_level_up;
mod menuxml_pause;
mod name_lookup;
mod npc_spawn;
mod memory_report;
mod ownership_sample;
mod parsed_nif_cache;
mod player_body;
mod player_seat;
mod ragdoll;
mod ragdoll_pose;
mod render;
mod save_io;
mod scene;
mod scene_import_cache;
#[cfg(test)]
mod scheduler_access_tests;
mod scaleform_console;
mod scaleform_dialogue;
mod scaleform_fo4_container;
mod scaleform_items;
mod scaleform_loading;
mod scaleform_messagebox;
mod scaleform_rest;
mod scaleform_hud;
mod settings_io;
mod sf_smoke;
mod streaming;
mod streaming_helpers;
mod studio_host;
mod systems;
mod legacy_mask;
mod worker_pool;
mod static_height;
mod terrain_height;
mod terrain_patches;
mod texture_streamer;
mod ui_input;
mod video;
mod ui_state;
mod ui_translate;
#[cfg(test)]
mod workspace_hygiene_tests;
// The xWMA stream builder the audio and xwma crates' tests use, loaded once for this crate's tests.
#[cfg(test)]
#[path = "../../crates/xwma/tests/support/fixture.rs"]
mod xwma_fixture;
mod zup_yup;

use anyhow::Result;
use byroredux_core::console::CommandRegistry;
use byroredux_core::ecs::{Scheduler, World};
use byroredux_core::settings::{SettingChange, SettingValue, SettingsRegistry};
use byroredux_core::string::StringPool;
use byroredux_renderer::vulkan::context::DrawCommand;
use byroredux_renderer::{RendererConfig, VulkanContext};
use byroredux_ui::UiManager;
use std::time::Instant;
use winit::event::WindowEvent;
use winit::window::{CursorGrabMode, Window};

use crate::components::InputState;

// Only the feature-gated boot path (and its test) call this; without the
// gate the `--no-default-features` CI lane warns it is dead (#5327).
#[cfg(any(test, feature = "debug-server"))]
fn debug_server_allowed(debug_build: bool, opt_in: Option<&str>) -> bool {
    debug_build || matches!(opt_in, Some("1" | "true" | "yes"))
}

#[cfg(test)]
mod debug_server_gate_tests {
    use super::debug_server_allowed;

    #[test]
    fn release_debug_server_requires_explicit_opt_in() {
        assert!(!debug_server_allowed(false, None));
        assert!(!debug_server_allowed(false, Some("0")));
        assert!(debug_server_allowed(false, Some("1")));
        assert!(debug_server_allowed(true, None));
    }
}

/// `--version` / `--help` answers, so a binary release can be identified and
/// asked what it does without opening a window (the engine otherwise treats
/// any unknown argument as a path to load and starts rendering).
///
/// `BYRO_RELEASE` / `BYRO_COMMIT` are stamped by the release workflow at build
/// time; a source build reports itself as such.
fn early_info(first_arg: Option<&std::ffi::OsStr>) -> Option<String> {
    let release = option_env!("BYRO_RELEASE").unwrap_or("source build");
    let commit = option_env!("BYRO_COMMIT").map(|sha| &sha[..sha.len().min(9)]);
    match first_arg?.to_str()? {
        "--version" | "-V" => Some(match commit {
            Some(commit) => format!("byroredux {} ({release}, {commit})", env!("CARGO_PKG_VERSION")),
            None => format!("byroredux {} ({release})", env!("CARGO_PKG_VERSION")),
        }),
        "--help" | "-h" => Some(format!(
            "byroredux {} ({release})\n\
             \n\
             Usage: byroredux [mesh.nif] [options]\n\
             \n\
             Examples (run from the game's Data directory; bare archive names resolve there):\n\
             \x20 byroredux --esm FalloutNV.esm --cell GSProspectorSaloonInterior \\\n\
             \x20   --bsa \"Fallout - Meshes.bsa\" --textures-bsa \"Fallout - Textures.bsa\"\n\
             \x20 byroredux path/to/mesh.nif [--kf animation.kf]\n\
             \n\
             byro-launcher finds installed games and starts the engine for you. The full\n\
             option set and per-game commands: docs/getting-started.md and the repro\n\
             commands in ROADMAP.md.",
            env!("CARGO_PKG_VERSION"),
        )),
        _ => None,
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os();
    let executable = args.next().unwrap_or_else(|| "byroredux".into());
    let first = args.next();
    if let Some(text) = early_info(first.as_deref()) {
        println!("{text}");
        return Ok(());
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("texture-upscale")) {
        let mut command_name = executable;
        command_name.push(" texture-upscale");
        return byro_texture_upscale::run_cli_from(std::iter::once(command_name).chain(args));
    }
    boot::run()
}

/// Nearest-rank frame-time distribution for deterministic bench output.
/// Sorting happens once at bench exit; the hot path only appends one `f64`
/// per rendered frame.
fn bench_frame_distribution(samples_ms: &[f64]) -> [f64; 3] {
    if samples_ms.is_empty() {
        return [0.0; 3];
    }
    let mut sorted = samples_ms.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |fraction: f64| {
        let rank = (fraction * sorted.len() as f64).ceil() as usize;
        sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
    };
    [percentile(0.50), percentile(0.95), sorted[sorted.len() - 1]]
}

/// How far the worst frame overshot the p95 tail, as a ratio (#3559).
///
/// The raw `frame_max_ms` alone cannot distinguish "this scene is heavy"
/// from "one frame blocked": FNV reports `p50=15.88 p95=16.77
/// max=29164.91` — a p95 that is unremarkable next to a max three orders of
/// magnitude above it, which is one blocking frame (interior cell load runs
/// on the render thread), not a distribution problem. Skyrim (41 ms) and
/// Oblivion (20 ms) do not show it, so the shape scales with cell content
/// rather than being a harness artifact.
///
/// Reported as its own `frame_max_over_p95=` token so a sweep harness can
/// gate on the *relationship* without hard-coding a per-scene millisecond
/// threshold, and so a regression is visible without reading raw numbers.
/// `0.0` when there is no p95 to divide by — an empty or degenerate run
/// reports "no signal" rather than an infinity that would parse as a
/// spurious alarm.
fn bench_frame_max_over_p95(distribution: [f64; 3]) -> f64 {
    let [_, p95, max] = distribution;
    if p95 > 0.0 && max.is_finite() {
        max / p95
    } else {
        0.0
    }
}

/// Bench-line key for each GPU bracket the `bench:` summary reports, in the
/// order `app_events` copies them out of `SkinCoverageStats`.
const BENCH_GPU_KEYS: [&str; 32] = [
    "skin_disp",
    "blas_refit",
    "taa",
    "upscale",
    "main_render",
    "svgf",
    "composite",
    "ssao",
    "bloom",
    "volumetrics",
    "cluster_cull",
    "presentation",
    // #3629 — appended last so existing extractors are unaffected.
    "tlas_build",
    "caustic_splat",
    "skin_palette",
    "depth_history_copy",
    // SKYAL sky-cubemap bake — appended, same rule.
    "sky_cube",
    // #4315 — EXAL ground-cover interaction + scatter, appended, same rule.
    "groundcover_scatter",
    // #4618 — the exposure meter, appended, same rule.
    "exposure_meter",
    "groundcover_models",
    "volumetrics_inject",
    "volumetrics_integrate",
    // #5959 — the direct-shadow filter, nested in `svgf`; appended, same rule.
    "shadow_filter",
    // #6316 — the cloud-shadow bake, nested in `sky_cube`; appended, same rule.
    "cloud_shadow",
    // #6533 stage 1b — the world-space combustion local-grid sim; appended, same rule.
    "volumetrics_local_sim",
    "far_sun",
    "cache_update",
    "cache_resolve",
    // #7152 — TSD-4.1's terrain patch pass; appended, same rule.
    "terrain_patch",
    // #7221 — TSD-4.2's patch BLAS builds + refits; appended, same rule.
    "terrain_patch_blas",
    // NDN-MEAS-001 — isolated SVGF spatial stage; appended to preserve prior order.
    "spatial_stage",
    "fire_candidates",
];

/// One bench-line GPU reading: the bracket's key, its milliseconds and whether it ran this snapshot
/// cycle (#2821).
type BenchGpuSample = (&'static str, f32, bool);

/// The bench line's GPU brackets in [`BENCH_GPU_KEYS`] order, each row carrying its key, value and
/// flag together (#6337) — the line's `gpu_<key>=` tokens and the `gpu_inactive=` names are both read
/// off these rows. Append a bracket here, in `BENCH_GPU_KEYS`, and nowhere else.
fn bench_gpu_samples(s: &byroredux_core::ecs::SkinCoverageStats) -> [BenchGpuSample; BENCH_GPU_KEYS.len()] {
    [
        ("skin_disp", s.gpu_skin_dispatch_ms, s.gpu_skin_dispatch_active),
        ("blas_refit", s.gpu_skin_blas_refit_ms, s.gpu_skin_blas_refit_active),
        ("taa", s.gpu_taa_ms, s.gpu_taa_active),
        ("upscale", s.gpu_upscale_ms, s.gpu_upscale_active),
        ("main_render", s.gpu_main_render_ms, s.gpu_main_render_active),
        ("svgf", s.gpu_svgf_ms, s.gpu_svgf_active),
        ("composite", s.gpu_composite_ms, s.gpu_composite_active),
        ("ssao", s.gpu_ssao_ms, s.gpu_ssao_active),
        ("bloom", s.gpu_bloom_ms, s.gpu_bloom_active),
        ("volumetrics", s.gpu_volumetrics_ms, s.gpu_volumetrics_active),
        ("cluster_cull", s.gpu_cluster_cull_ms, s.gpu_cluster_cull_active),
        ("presentation", s.gpu_presentation_ms, s.gpu_presentation_active),
        ("tlas_build", s.gpu_tlas_build_ms, s.gpu_tlas_build_active),
        ("caustic_splat", s.gpu_caustic_splat_ms, s.gpu_caustic_splat_active),
        ("skin_palette", s.gpu_skin_palette_ms, s.gpu_skin_palette_active),
        ("depth_history_copy", s.gpu_depth_history_copy_ms, s.gpu_depth_history_copy_active),
        ("sky_cube", s.gpu_sky_cube_ms, s.gpu_sky_cube_active),
        ("groundcover_scatter", s.gpu_groundcover_scatter_ms, s.gpu_groundcover_scatter_active),
        ("exposure_meter", s.gpu_exposure_meter_ms, s.gpu_exposure_meter_active),
        ("groundcover_models", s.gpu_groundcover_models_ms, s.gpu_groundcover_models_active),
        ("volumetrics_inject", s.gpu_volumetrics_inject_ms, s.gpu_volumetrics_inject_active),
        ("volumetrics_integrate", s.gpu_volumetrics_integrate_ms, s.gpu_volumetrics_integrate_active),
        ("shadow_filter", s.gpu_shadow_filter_ms, s.gpu_shadow_filter_active),
        ("cloud_shadow", s.gpu_cloud_shadow_ms, s.gpu_cloud_shadow_active),
        ("volumetrics_local_sim", s.gpu_volumetrics_local_sim_ms, s.gpu_volumetrics_local_sim_active),
        ("far_sun", s.gpu_far_sun_ms, s.gpu_far_sun_active),
        ("cache_update", s.gpu_cache_update_ms, s.gpu_cache_update_active),
        ("cache_resolve", s.gpu_cache_resolve_ms, s.gpu_cache_resolve_active),
        ("terrain_patch", s.gpu_terrain_patch_ms, s.gpu_terrain_patch_active),
        ("terrain_patch_blas", s.gpu_terrain_patch_blas_ms, s.gpu_terrain_patch_blas_active),
        ("spatial_stage", s.gpu_spatial_stage_ms, s.gpu_spatial_stage_active),
        ("fire_candidates", s.gpu_fire_candidates_ms, s.gpu_fire_candidates_active),
    ]
}

/// The `gpu_<key>=<ms>` tokens of the `bench:` line, space-separated, in [`BENCH_GPU_KEYS`] order.
/// Milliseconds print with three decimals — the `key=<float>` extractors of the four sweep harnesses
/// match them.
fn bench_gpu_tokens(samples: &[BenchGpuSample]) -> String {
    samples.iter().map(|(key, ms, _)| format!("gpu_{key}={ms:.3}")).collect::<Vec<_>>().join(" ")
}

/// Value of the `bench:` line's `gpu_inactive=` token — the brackets whose
/// `gpu_*=0.000` means "did not run this snapshot cycle" rather than "measured
/// zero" (#2821).
///
/// Reported as a companion token rather than by widening the numeric fields to
/// `n/a`: four sweep harnesses extract those with `key=<float>` regexes, and
/// `scripts/fsr_bench_report.py` medians them. This keeps every existing
/// extractor matching while giving the TSV the one bit it was missing — which
/// zeros are real measurements. `none` (not the empty string) when every
/// reported bracket ran, so a truncated line can never read as "all active".
fn bench_gpu_inactive_token(active: [bool; BENCH_GPU_KEYS.len()]) -> String {
    let inactive: Vec<&str> = BENCH_GPU_KEYS
        .iter()
        .zip(active)
        .filter_map(|(key, active)| (!active).then_some(*key))
        .collect();
    if inactive.is_empty() {
        "none".to_string()
    } else {
        inactive.join(",")
    }
}

/// Calls the Scaleform bridge evicted since the previous frame's drain, if
/// any (#2969).
///
/// `latched` is the previous reading, `reported` the current one. `Some(n)`
/// means the batch just drained is missing `n` calls the menu made — the
/// non-contiguity `ScaleformHostBridge::drain_calls`' contract says must be
/// read alongside the batch. `None` covers both "nothing new was lost" and a
/// decrease, which is a menu swap handing over a fresh bridge whose counter
/// restarts at zero rather than calls being un-dropped.
///
/// Split out as a pure predicate because the only live consumer sits inside
/// `render_one_frame`'s Vulkan path, which no test can stand up.
fn host_call_gap(latched: u64, reported: u64) -> Option<u64> {
    reported.checked_sub(latched).filter(|lost| *lost > 0)
}

/// #3772 — combines the explicit per-menu latch reset with
/// [`host_call_gap`]'s existing decrease guard, so the whole
/// reset-then-gap decision is unit-testable without the full per-frame
/// render machinery. `latched_menu` is the menu name the latch was last
/// updated against (`None` before the first drain); `menu` is the current
/// frame's menu. Returns the warning `host_call_gap` would report, using
/// `0` as the effective latch whenever `menu` differs from
/// `latched_menu` — an *explicit* reset, so a swap landing on a frame
/// where the new bridge has already evicted `N < latched` is never
/// misread as "un-dropped" the way comparing the bare latch against the
/// new bridge's smaller count would be.
///
/// Callers still latch `reported`/`menu` themselves afterward (this
/// function is a pure decision, not a mutator) — see `app_frame.rs`.
fn host_call_gap_for_menu(
    latched: u64,
    latched_menu: Option<&str>,
    menu: &str,
    reported: u64,
) -> Option<u64> {
    let effective_latch = if latched_menu == Some(menu) { latched } else { 0 };
    host_call_gap(effective_latch, reported)
}

#[cfg(test)]
mod host_call_gap_tests {
    use super::host_call_gap;

    /// #2969 — the warning must fire on each increase and stay silent
    /// otherwise, so a bridge that has dropped calls once does not repeat the
    /// message every frame for the life of the menu.
    #[test]
    fn a_gap_is_reported_once_per_increase() {
        assert_eq!(host_call_gap(0, 0), None);
        assert_eq!(host_call_gap(0, 7), Some(7));
        // Latched at 7: the same reading next frame is not a new gap.
        assert_eq!(host_call_gap(7, 7), None);
        // A further eviction reports only what is new.
        assert_eq!(host_call_gap(7, 9), Some(2));
    }

    /// A new menu brings a new `ScaleformHostBridge`, so the counter restarts.
    /// That is a reset, not a negative gap — and `checked_sub` must not be
    /// allowed to wrap it into an enormous one.
    #[test]
    fn a_menu_swap_resetting_the_counter_is_not_a_gap() {
        assert_eq!(host_call_gap(9, 0), None);
        assert_eq!(host_call_gap(u64::MAX, 3), None);
    }
}

#[cfg(test)]
mod host_call_gap_for_menu_tests {
    use super::host_call_gap_for_menu;

    /// #3772 — the exact lossy scenario the issue's table describes: menu A
    /// latches at 1000, then menu B swaps in with a fresh bridge that has
    /// ALREADY dropped 999 by the time this frame observes it (999 < 1000,
    /// so the bare-latch comparison used to read this as "un-dropped" and
    /// report nothing). The explicit per-menu reset must instead treat the
    /// swap's first reading as a fresh baseline (0 → 999 is the gap, all
    /// 999 reported) rather than folding it into A's latch.
    #[test]
    fn a_swap_to_a_bridge_that_already_dropped_fewer_than_the_old_latch_reports_all_of_them() {
        // Menu A: no prior latch, first reading of 1000 — reported in full.
        assert_eq!(host_call_gap_for_menu(0, None, "A", 1000), Some(1000));
        // Same menu, same reading next frame: no new gap.
        assert_eq!(host_call_gap_for_menu(1000, Some("A"), "A", 1000), None);
        // Swap to menu B, whose fresh bridge already dropped 999 (< A's
        // latched 1000). The bare-latch comparison (host_call_gap(1000, 999))
        // would silently read this as a decrease and report nothing — the
        // menu-aware version must report all 999 instead.
        assert_eq!(host_call_gap_for_menu(1000, Some("A"), "B", 999), Some(999));
    }

    /// Sanity: staying on the same menu still applies `host_call_gap`'s
    /// ordinary increase-only reporting, unaffected by the reset logic.
    #[test]
    fn same_menu_still_reports_only_increases() {
        assert_eq!(host_call_gap_for_menu(1000, Some("A"), "A", 1000), None);
        assert_eq!(host_call_gap_for_menu(1000, Some("A"), "A", 1005), Some(5));
    }

    /// The very first drain of a session (`latched_menu: None`) is always
    /// treated as a reset — nothing to compare against yet.
    #[test]
    fn no_prior_menu_is_treated_as_a_reset() {
        assert_eq!(host_call_gap_for_menu(0, None, "A", 0), None);
        assert_eq!(host_call_gap_for_menu(0, None, "A", 5), Some(5));
    }
}

#[cfg(test)]
mod bench_frame_distribution_tests {
    use super::{
        bench_frame_distribution, bench_frame_max_over_p95, bench_gpu_inactive_token,
        bench_gpu_samples, bench_gpu_tokens, BENCH_GPU_KEYS,
    };
    use byroredux_core::ecs::SkinCoverageStats;

    #[test]
    fn nearest_rank_reports_median_tail_and_worst_frame() {
        let samples: Vec<f64> = (1..=20).rev().map(f64::from).collect();
        assert_eq!(bench_frame_distribution(&samples), [10.0, 19.0, 20.0]);
        assert_eq!(bench_frame_distribution(&[]), [0.0; 3]);
    }

    /// #3559 — the ratio must separate "heavy scene" from "one blocked
    /// frame". The FNV numbers from the runtime audit are the worked
    /// example; a well-behaved run sits near 1.
    #[test]
    fn frame_max_over_p95_separates_a_blocking_frame_from_a_heavy_scene() {
        // FNV, AUDIT_RUNTIME_2026-08-30: one 29 s cell-load frame.
        let blocked = bench_frame_max_over_p95([15.88, 16.77, 29164.91]);
        assert!(
            blocked > 1000.0,
            "a single blocking frame must stand out by orders of magnitude, \
             got {blocked}"
        );
        // Skyrim: a genuinely heavy tail, no blocking frame.
        let heavy = bench_frame_max_over_p95([8.58, 11.55, 41.11]);
        assert!(
            heavy < 5.0,
            "an ordinary heavy tail must not read as a blocking frame, got \
             {heavy}"
        );
        // Degenerate runs report no signal rather than an infinity that
        // would parse as a spurious alarm.
        assert_eq!(bench_frame_max_over_p95([0.0; 3]), 0.0);
        assert_eq!(bench_frame_max_over_p95(bench_frame_distribution(&[])), 0.0);
    }

    /// #2821 — a skipped bracket must be nameable from the bench line. Before
    /// this the TSV recorded a hard `0.000` for it, indistinguishable from a
    /// pass that ran and measured zero.
    #[test]
    fn inactive_brackets_are_named_never_silently_zero() {
        assert_eq!(
            bench_gpu_inactive_token([true; BENCH_GPU_KEYS.len()]),
            "none"
        );
        assert_eq!(
            bench_gpu_inactive_token([false; BENCH_GPU_KEYS.len()]),
            BENCH_GPU_KEYS.join(",")
        );
        // The realistic case: no skinned draws and TAA off under an FSR
        // preset, everything else measured.
        let mut active = [true; BENCH_GPU_KEYS.len()];
        active[0] = false;
        active[1] = false;
        active[2] = false;
        assert_eq!(bench_gpu_inactive_token(active), "skin_disp,blas_refit,taa");
    }

    /// The token's keys must stay the `gpu_<key>=` names the bench line and
    /// the sweep harnesses' extractors use, or the token cannot be
    /// cross-referenced with the numbers it qualifies.
    #[test]
    fn bench_gpu_keys_match_the_reported_bracket_order() {
        assert_eq!(
            BENCH_GPU_KEYS.len(),
            32,
            "the bench line includes the nested SVGF spatial stage (#8195) — the \
             ground-cover *sampling bench* owns its own report. Note the two \
             ground-cover brackets are different passes: the production \
             interaction+scatter compute IS on the line (#4315); only the \
             `--bench-groundcover-sampling` bracket is not. The line reported \
             12 of them until #3629/#3667 while claiming a full per-pass \
             breakdown"
        );
        // Every position: the rows of `bench_gpu_samples` carry their own key, so a transposed
        // pair of rows (or a key list that no longer follows them) fails here (#6337).
        let samples = bench_gpu_samples(&SkinCoverageStats::default());
        for (index, (key, _, _)) in samples.iter().enumerate() {
            assert_eq!(*key, BENCH_GPU_KEYS[index], "row {index} of bench_gpu_samples is out of BENCH_GPU_KEYS order");
        }
    }

    /// #7386 — a bracket added to `BENCH_GPU_KEYS` must reach the other two GPU-pass readers:
    /// the overlay / byro-dbg `gpu_pass_ms` rows (`metrics_sample_system`) and the slow-frame
    /// hitch line (`gpu_breakdown`). `far_sun` was wired into neither, and the cache,
    /// terrain-patch and patch-BLAS brackets into only the first, because only the `bench:` line
    /// had a parity test. The three spell four brackets differently, so the table names each.
    #[test]
    fn every_bench_gpu_bracket_reaches_the_overlay_rows_and_the_hitch_line() {
        use byroredux_core::ecs::{MetricsSnapshot, TotalTime, World};

        // (bench key, metrics_sample_system key, gpu_breakdown name)
        const READERS: [(&str, &str, &str); BENCH_GPU_KEYS.len()] = [
            ("skin_disp", "skin", "skin"),
            ("blas_refit", "skin_blas_refit", "blas_refit"),
            ("taa", "taa", "taa"),
            ("upscale", "upscale", "upscale"),
            ("main_render", "main_render", "main_render"),
            ("svgf", "svgf", "svgf"),
            ("composite", "composite", "composite"),
            ("ssao", "ssao", "ssao"),
            ("bloom", "bloom", "bloom"),
            ("volumetrics", "volumetrics", "volumetrics"),
            ("cluster_cull", "cluster_cull", "cluster_cull"),
            ("presentation", "presentation", "presentation"),
            ("tlas_build", "tlas_build", "tlas"),
            ("caustic_splat", "caustic_splat", "caustic"),
            ("skin_palette", "skin_palette", "skin_palette"),
            ("depth_history_copy", "depth_history_copy", "depth_history_copy"),
            ("sky_cube", "sky_cube", "sky_cube"),
            ("groundcover_scatter", "groundcover_scatter", "groundcover_scatter"),
            ("exposure_meter", "exposure_meter", "exposure_meter"),
            ("groundcover_models", "groundcover_models", "groundcover_models"),
            ("volumetrics_inject", "volumetrics_inject", "volumetrics_inject"),
            ("volumetrics_integrate", "volumetrics_integrate", "volumetrics_integrate"),
            ("shadow_filter", "shadow_filter", "shadow_filter"),
            ("cloud_shadow", "cloud_shadow", "cloud_shadow"),
            ("volumetrics_local_sim", "volumetrics_local_sim", "volumetrics_local_sim"),
            ("far_sun", "far_sun", "far_sun"),
            ("cache_update", "cache_update", "cache_update"),
            ("cache_resolve", "cache_resolve", "cache_resolve"),
            ("terrain_patch", "terrain_patch", "terrain_patch"),
            ("terrain_patch_blas", "terrain_patch_blas", "terrain_patch_blas"),
            ("spatial_stage", "spatial_stage", "spatial_stage"),
            ("fire_candidates", "fire_candidates", "fire_candidates"),
        ];
        assert_eq!(
            READERS.map(|(bench, _, _)| bench),
            BENCH_GPU_KEYS,
            "the reader table follows BENCH_GPU_KEYS row for row (#7386)"
        );

        // Every bracket ran and has its own time, so a reader wired to another bracket's field shows.
        let mut cov = SkinCoverageStats::default();
        let mut next_ms = 0.0;
        macro_rules! ran {
            ($($ms:ident $active:ident,)*) => {
                $(next_ms += 1.0; cov.$ms = next_ms; cov.$active = true;)*
            };
        }
        ran! {
            gpu_skin_dispatch_ms gpu_skin_dispatch_active,
            gpu_skin_blas_refit_ms gpu_skin_blas_refit_active,
            gpu_taa_ms gpu_taa_active,
            gpu_upscale_ms gpu_upscale_active,
            gpu_main_render_ms gpu_main_render_active,
            gpu_svgf_ms gpu_svgf_active,
            gpu_composite_ms gpu_composite_active,
            gpu_ssao_ms gpu_ssao_active,
            gpu_bloom_ms gpu_bloom_active,
            gpu_volumetrics_ms gpu_volumetrics_active,
            gpu_cluster_cull_ms gpu_cluster_cull_active,
            gpu_presentation_ms gpu_presentation_active,
            gpu_tlas_build_ms gpu_tlas_build_active,
            gpu_caustic_splat_ms gpu_caustic_splat_active,
            gpu_skin_palette_ms gpu_skin_palette_active,
            gpu_depth_history_copy_ms gpu_depth_history_copy_active,
            gpu_sky_cube_ms gpu_sky_cube_active,
            gpu_groundcover_scatter_ms gpu_groundcover_scatter_active,
            gpu_exposure_meter_ms gpu_exposure_meter_active,
            gpu_groundcover_models_ms gpu_groundcover_models_active,
            gpu_volumetrics_inject_ms gpu_volumetrics_inject_active,
            gpu_volumetrics_integrate_ms gpu_volumetrics_integrate_active,
            gpu_shadow_filter_ms gpu_shadow_filter_active,
            gpu_cloud_shadow_ms gpu_cloud_shadow_active,
            gpu_volumetrics_local_sim_ms gpu_volumetrics_local_sim_active,
            gpu_far_sun_ms gpu_far_sun_active,
            gpu_cache_update_ms gpu_cache_update_active,
            gpu_cache_resolve_ms gpu_cache_resolve_active,
            gpu_terrain_patch_ms gpu_terrain_patch_active,
            gpu_terrain_patch_blas_ms gpu_terrain_patch_blas_active,
            gpu_spatial_stage_ms gpu_spatial_stage_active,
            gpu_fire_candidates_ms gpu_fire_candidates_active,
        }
        let samples = bench_gpu_samples(&cov);
        let mut times: Vec<f32> = samples.iter().map(|&(_, ms, _)| ms).collect();
        times.sort_by(f32::total_cmp);
        times.dedup();
        assert!(
            times.len() == READERS.len() && samples.iter().all(|&(_, _, active)| active),
            "the list above runs every bench bracket with its own time: {samples:?}"
        );

        let breakdown = crate::systems::gpu_breakdown(&cov);
        let mut world = World::new();
        world.insert_resource(TotalTime(0.0));
        world.insert_resource(crate::systems::MetricsState::default());
        world.insert_resource(MetricsSnapshot::default());
        world.insert_resource(cov);
        crate::systems::metrics_sample_system(&world, 0.0);
        let rows = world.resource::<MetricsSnapshot>().gpu_pass_ms.clone();

        for ((bench, metrics_key, breakdown_name), (_, ms, _)) in READERS.into_iter().zip(samples) {
            assert_eq!(
                rows.get(metrics_key),
                Some(&Some(ms)),
                "metrics_sample_system's `{metrics_key}` row (the overlay grid, its sum and the byro-dbg wire) must carry `{bench}` (#7386)"
            );
            let token = format!("{breakdown_name}={ms:.1}");
            assert!(
                breakdown.split_whitespace().any(|printed| printed == token),
                "gpu_breakdown (the slow-frame hitch line) must print `{bench}` as `{token}` (#7386): {breakdown}"
            );
        }
        assert_eq!(rows.len(), READERS.len(), "every gpu_pass_ms row belongs to a bench bracket; rows: {rows:?}");
    }

    /// #3629 — the key list and the printed line were free to drift, and
    /// did: `gpu_timers.rs` owned 15 brackets, `BENCH_GPU_KEYS` named 12,
    /// and the format string printed those same 12 under a comment claiming
    /// a "full per-pass GPU breakdown". Tie the three together — every key
    /// must appear as a `gpu_<key>=` token in the line the harness prints,
    /// so adding a bracket to one place without the others fails the build.
    #[test]
    fn every_bench_gpu_key_is_printed_on_the_bench_line() {
        const BENCH_HARNESS_RS: &str = include_str!("app_events/harness.rs");

        let line = bench_gpu_tokens(&bench_gpu_samples(&SkinCoverageStats::default()));
        for key in BENCH_GPU_KEYS {
            let token = format!("gpu_{key}=0.000");
            assert!(
                line.contains(&token),
                "`{token}` is missing from the bench line's GPU tokens — \
                 BENCH_GPU_KEYS names a bracket the line never prints (#3629)",
            );
        }
        // The tokens are what the harness prints, not a second hand-written list beside them.
        assert!(
            BENCH_HARNESS_RS.contains("crate::bench_gpu_tokens(&gpu_samples)"),
            "the bench line must print the generated GPU tokens (#6337)"
        );

        // And the host-side TLAS number must stay distinguishable from the
        // device-side bracket now that both are on the line.
        assert!(
            BENCH_HARNESS_RS.contains("cpu_tlas_ms={:.2}"),
            "the FrameTimings TLAS cost must print as `cpu_tlas_ms=`, not a \
             bare `tlas_ms=`, now that `gpu_tlas_build=` shares the line \
             (#3629)",
        );
    }
}

/// Derive `(deep_color.xyz, depth_below_surface)` from the active
/// camera's [`SubmersionState`]. Returns `[0, 0, 0, 0]` when the
/// camera is above water or no submersion data is available — the
/// composite shader treats `w == 0` as "underwater FX disabled".
struct App {
    window: Option<Window>,
    renderer: Option<VulkanContext>,
    renderer_config: RendererConfig,
    world: World,
    scheduler: Scheduler,
    fixed_simulation: Option<crate::fixed_simulation::FixedSimulationClock>,
    last_frame: Instant,
    /// UI overlay and HUD state (#6695). See [`crate::ui_state::UiState`].
    ui: crate::ui_state::UiState,
    /// Reusable per-frame draw command buffer (cleared each frame, allocation retained).
    draw_commands: Vec<DrawCommand>,
    /// EXAL ground-cover scratch, caches and switches (#6694). See
    /// [`crate::groundcover_state::GroundCoverState`].
    groundcover: crate::groundcover_state::GroundCoverState,
    /// #4180 — the cooperative work deadline `step_streaming` computed this
    /// iteration, handed on to `step_static_blas_restore` so both between-
    /// frames stages share one allowance instead of each starting a fresh
    /// one. `None` when streaming did not run this iteration.
    frame_work_deadline: Option<Instant>,
    /// Reusable per-frame water draw command buffer. Built alongside
    /// `draw_commands` from `WaterPlane` ECS entities; routed through
    /// the renderer's dedicated water pipeline.
    water_commands: Vec<byroredux_renderer::vulkan::water::WaterDrawCommand>,
    /// Reusable per-frame light buffer (cleared each frame, allocation retained).
    gpu_lights: Vec<byroredux_renderer::GpuLight>,
    /// #5055 — ReSTIR remap identities, one `[u32; 4]` per entry of
    /// `gpu_lights`, cleared and refilled in lockstep with it.
    light_ids: Vec<[u32; 4]>,
    /// Reusable per-frame analytic local fog primitives.
    gpu_fog_volumes: Vec<byroredux_renderer::GpuFogVolume>,
    /// #2172 / PERF-D1-02 — decorate-sort scratch for `collect_lights`'
    /// GI-priority ordering. Held here for the same reason `gpu_lights`
    /// is: the buffer is rebuilt from scratch every frame, so only the
    /// allocation is worth carrying over.
    light_sort_scratch: Vec<(f32, byroredux_renderer::GpuLight, [u32; 4])>,
    /// M29.5/M29.6 — reusable per-frame bone-world matrices (column-
    /// major mat4 entries; slot 0 always identity). Sparse layout
    /// indexed by `skin_slot_id × MAX_BONES_PER_MESH`; the renderer
    /// uploads it each frame via `upload_bone_worlds`. The GPU
    /// `skin_palette.comp` does the per-slot `bone_world ×
    /// bind_inverses` multiply and writes the palette SSBO consumed
    /// by `skin_vertices.comp` + `triangle.vert` inline-skinning.
    bone_world: Vec<[[f32; 4]; 4]>,
    /// M29.6 — per-entity persistent slot pool for the bone-palette
    /// SSBOs. Stable slot IDs across frames so the persistent
    /// `bind_inverses` SSBO (uploaded once at first-sight) stays in
    /// lockstep with the per-frame `bone_world` writes.
    skin_slot_pool: byroredux_core::ecs::resources::SkinSlotPool,
    /// Reusable per-frame entity → bone-offset map. Populated by the
    /// skinned-mesh pass in `build_render_data` and read during draw
    /// command emission. Retained across frames so the map's bucket
    /// allocation persists — see #253.
    ///
    /// `FxHashMap`, not std (#2923): `collect_static_mesh_draws` probes
    /// this once for **every** mesh entity in the draw-emit loop, not
    /// just the skinned ones, so most probes are misses on a map keyed
    /// by a small integer — the shape #1368 / #2174 already moved off
    /// SipHash-1-3 elsewhere on the render hot path.
    skin_offsets: rustc_hash::FxHashMap<byroredux_core::ecs::EntityId, u32>,
    /// R1 — per-frame deduplicated material table. Cleared at the
    /// top of `build_render_data`, populated as DrawCommands are
    /// emitted, uploaded as an SSBO before draw. Phase 2 builds it
    /// in lockstep with the legacy per-instance fields; Phases 3–6
    /// migrate shader reads onto it and drop the redundant copies.
    /// Retained on `App` so the `Vec`/`HashMap` allocations persist
    /// across frames — same scratch-buffer pattern as the others
    /// above (#243 / #253 / #509).
    material_table: byroredux_renderer::MaterialTable,
    /// Bench-window state — CLI contract, timing accumulators, camera path,
    /// frame capture (#6693). See [`crate::bench_state::BenchState`].
    bench: crate::bench_state::BenchState,
    /// #4053 — last frame's TLAS-membership verdicts, by reason, stashed off
    /// `RenderFrameView` so the bench summary (which prints from
    /// `about_to_wait`, after the frame has been consumed) can report them.
    /// Zero on a frame that never reached `build_render_data`.
    tlas_policy: crate::render::static_meshes::TlasPolicyCounts,
    /// M39 — re-reads the levels texture promotions need
    /// (`texture_streamer`); created the first frame streaming is on.
    texture_streamer: Option<texture_streamer::TextureStreamer>,
    /// One-off output and camera-override CLI state (#6696). See [`crate::capture_state::CaptureState`].
    capture: crate::capture_state::CaptureState,
    /// World cell streaming state (M40 Phase 1a). `None` outside
    /// `--esm + --grid` exterior mode. When `Some`, every
    /// `about_to_wait` tick reads `ActiveCamera` translation, diffs
    /// the loaded cell set against the player's current grid coords,
    /// and synchronously loads / unloads the deltas via the per-cell
    /// loader.
    streaming: Option<streaming::WorldStreamingState>,
    /// When the global geometry buffer first went dirty while a streaming batch
    /// deferred its rebuild; `None` while clean or not deferring. Drives the
    /// bound on the deferral (`streaming_helpers::GEOMETRY_REBUILD_MAX_DEFER`).
    geometry_deferred_since: Option<std::time::Instant>,
    /// Resumable interior door transition. The job and its providers stay
    /// alive across frames until the REFR/NPC phase completes or is
    /// cancelled by a replacement transition/shutdown (#3671).
    interior_transition: Option<cell_loader::InteriorCellApply>,
    /// The `cell_loader::created::created_work` key the created-reference step
    /// last ran for; while every record is placed and it is unchanged the step
    /// has nothing to do (#6125). Session state.
    created_step_key: Option<u64>,
    /// The enable-ledger fingerprint the enable-edge step last scanned for;
    /// while it is unchanged no withheld placement can have been enabled
    /// (#5065). Session state.
    enabled_step_key: Option<u64>,
    /// The ledger-and-loaded-cells key the relocated-actor step last spawned
    /// for (XCT, #6852). Session state.
    relocation_step_key: Option<u64>,
    loading_screen: loading_screen::LoadingScreen,
    /// The movie player: `PlayBink` requests, full-screen, holding the game (`video.rs`).
    video: video::VideoPlayer,
    loot_appearance_loader: npc_spawn::loot_appearance::LootAppearanceLoader,
    gear_import_loader: npc_spawn::loot_appearance::GearImportLoader,
    /// One archive-provider set shared by both appearance loaders (#5061) —
    /// the first mid-life equip must not re-open every archive on the main
    /// thread, and the session keeps one resident copy of the archive tables
    /// and BGSM cache, not one per loader.
    appearance_providers: npc_spawn::loot_appearance::AppearanceProviders,
    /// Debug server lifecycle owner (#855 / C6-NEW-02). Holding the
    /// handle keeps the TCP listener thread alive; the natural App::Drop
    /// fires the handle's Drop, which sets the shutdown flag and joins
    /// the listener cleanly instead of detaching it. Bench-hold also
    /// reads the confirmed bound endpoint before advertising attachability.
    #[cfg(feature = "debug-server")]
    debug_server: Option<byroredux_debug_server::DebugServerHandle>,
    /// Debug-UI overlay state — egui context + winit input
    /// translator. `None` until `resumed` constructs the window;
    /// initialised once at boot and outlives the rest of the App.
    /// Forwarded every `WindowEvent` so egui can grab clicks /
    /// keypresses when the overlay is visible.
    debug_ui: Option<byroredux_debug_ui::DebugUiState>,
    /// Save/load feedback produced before the window/debug UI exists (notably
    /// `--load`). Flushed into the player toast + console at resume.
    pending_player_messages: Vec<String>,
    /// Latched flag: the Entities panel asked us to rebuild its
    /// list this frame. Cleared at the start of every frame; set
    /// true by Phase 4b's `PanelOutputs::refresh_entities`. Held
    /// here (not in `DebugUiState`) because the snapshot is built
    /// from `&self.world`, which `DebugUiState::run`'s closure
    /// can't reach.
    debug_ui_refresh_entities: bool,
    /// #1584 — persistent scratch sets for the per-frame `meshes_in_use` /
    /// `textures_in_use` dedup walk in `about_to_wait`. Hoisted off the hot
    /// path so it `clear()`+reuses them instead of allocating two fresh
    /// `HashSet`s every frame (zero-steady-state-alloc posture). Capacity
    /// stabilises at the live cell's unique-handle count.
    in_use_mesh_scratch: std::collections::HashSet<u32>,
    in_use_tex_scratch: std::collections::HashSet<u32>,
    /// Phase 9 — timestamp at the END of the previous
    /// RedrawRequested handler. Subtracting from `Instant::now()`
    /// at the START of the next RedrawRequested yields
    /// "between_frames_ms" in `CpuFrameTimings`. `None` until
    /// the first frame closes; the per-frame writer uses 0.0 on
    /// the first frame so the panel doesn't show garbage.
    last_redraw_end: Option<Instant>,
}

impl Drop for App {
    /// Release the ECS clone of the GPU allocator BEFORE `VulkanContext`
    /// is dropped, on *every* teardown path — not just the
    /// `WindowEvent::CloseRequested` arm (#1477 / REN-D7-NEW-01).
    ///
    /// `App` declares `renderer` before `world`, so Rust's
    /// declaration-order field drop would otherwise run
    /// `VulkanContext::Drop` (which calls `Arc::try_unwrap` on the
    /// allocator) while `world` still holds the extra strong-count via
    /// `AllocatorResource` — re-arming the device+surface+instance leak
    /// path (#1406 / MEM-03) on any panic unwind or non-CloseRequested
    /// exit. Doing the removal here makes the ordering structural: this
    /// `drop()` body runs first, then the fields drop naturally with the
    /// resource already gone and `renderer` already taken.
    ///
    /// Idempotent with the `CloseRequested` handler — `remove_resource`
    /// and `Option::take` are both no-ops the second time.
    fn drop(&mut self) {
        // An unfinished interior apply owns GPU/ECS objects under its cell
        // root. Reclaim those before the renderer is torn down; simply
        // dropping the cursor would leave the partial cell's handles in the
        // live registries during shutdown (#3671).
        self.cancel_interior_cell_apply();
        // INVARIANT (REG-08 / #1640, #1477): remove the `AllocatorResource`
        // (the ECS allocator clone) BEFORE `renderer.take()` drops the
        // `VulkanContext`. Reversing these two lines re-arms the
        // allocator-outlives-context hazard (#1406) on panic-unwind.
        self.world
            .remove_resource::<byroredux_renderer::vulkan::allocator::AllocatorResource>();
        self.renderer.take();
    }
}

fn install_universal_settings(
    world: &mut World,
    args: &[String],
    renderer_config: &mut RendererConfig,
) {
    // One core-owned model feeds the launcher, in-game menu, and sandbox SDK.
    // Subsystems register entries without depending on a presentation layer.
    let mut settings = SettingsRegistry::default();
    byroredux_debug_ui::register_builtin_settings(&mut settings)
        .expect("debug-UI built-in settings must be valid and unique");
    interaction::register_input_settings(&mut settings)
        .expect("input settings must be valid and unique");
    bow::register_settings(&mut settings).expect("bow settings must be valid and unique");
    worker_pool::settings::register_settings(&mut settings)
        .expect("worker pool settings must be valid and unique");
    // Q4 / MUS-MIX-001 — the music level defaults to the game's own; seeded before the stored
    // values load, so a level the user chose still wins.
    if let Err(error) = settings.set_default(
        music::MUSIC_VOLUME_SETTING_ID,
        SettingValue::Number(music::default_music_volume(args)),
    ) {
        log::warn!("could not seed the music volume default: {error}");
    }
    let mut settings_persistence = settings_io::SettingsPersistence::discover();
    settings_io::load(&mut settings, &settings_persistence);

    // Explicit CLI selection wins for reproducible benchmarks; ordinary
    // launches inherit the persisted menu value before Vulkan is created.
    let explicit_upscaler = args
        .iter()
        .any(|arg| arg == "--upscaler" || arg == "--fsr-quality");
    let mut upscaler_source = boot::UpscalerSource::Default;
    if explicit_upscaler {
        upscaler_source = boot::UpscalerSource::Cli;
        let active_upscaler = renderer_config.upscaler.to_string();
        if let Err(error) = settings.set(
            byroredux_debug_ui::UPSCALER_SETTING_ID,
            SettingValue::Choice(active_upscaler.clone()),
        ) {
            log::warn!("could not seed the upscaler setting from '{active_upscaler}': {error}");
        }
        // #4974 — the flag wins for this launch only. The menu shows it, but
        // a later unrelated settings save must not make it the default.
        settings_persistence.pin_stored(byroredux_debug_ui::UPSCALER_SETTING_ID);
    } else if let Some(entry) = settings.get(byroredux_debug_ui::UPSCALER_SETTING_ID)
        && let SettingValue::Choice(spec) = &entry.value {
            match cli_args::parse_upscaler_spec(spec) {
                Ok(mode) => {
                    renderer_config.upscaler = mode;
                    if entry.value != entry.default {
                        upscaler_source = boot::UpscalerSource::Persisted;
                    }
                }
                Err(error) => log::warn!("persisted upscaler '{spec}' is invalid: {error}"),
            }
        }
    cli_args::apply_anisotropy_setting(&settings, renderer_config);
    boot::log_upscaler_selection(
        renderer_config.upscaler,
        upscaler_source,
        settings_persistence.path(),
    );
    world.insert_resource(settings);
    world.insert_resource(settings_persistence);
    interaction::sync_registered_settings(world);
    // WKP-RES-005 — the pool takes the stored limits here, before anything is submitted to it.
    worker_pool::settings::apply_settings(world);
    worker_pool::register_engine_pool(world);
}

/// #4975 — the one writer of the upscaler setting once the renderer exists.
///
/// Records the mode the renderer is actually running: after startup (where a
/// failed FSR context promotes to TAA) and after every menu / `r.upscaler`
/// switch (where a failed rebuild rolls back to the previous mode). Neither
/// requester writes the registry itself, so the menu and `settings.toml` can
/// never claim a mode that is not running. `chosen` is true when a requested
/// switch landed: that is an explicit in-session choice, so it also releases a
/// CLI launch override (#4974) and is persisted. A non-`chosen` record is not
/// a choice at all, so it pins the stored value instead (#5030): one
/// transient FSR failure must not rewrite what a no-flag launch runs.
pub(crate) fn record_active_upscaler(
    world: &World,
    active: byroredux_renderer::vulkan::upscaling::UpscalerMode,
    chosen: bool,
) {
    let spec = active.to_string();
    let Some(changed) = world.try_resource_mut::<SettingsRegistry>().map(|mut settings| {
        settings
            .set(
                byroredux_debug_ui::UPSCALER_SETTING_ID,
                SettingValue::Choice(spec.clone()),
            )
            .unwrap_or_else(|error| {
                log::warn!("could not record the active upscaler '{spec}': {error}");
                false
            })
    }) else {
        return;
    };
    // Scoped so the persistence write lock is released before the registry
    // read below — no nested resource locks.
    let Some((should_save, persistence)) = world
        .try_resource_mut::<settings_io::SettingsPersistence>()
        .map(|mut persistence| {
            if chosen {
                // An explicit in-session choice supersedes any launch
                // override (#4974): release the pin and persist.
                let released =
                    persistence.unpin_stored(byroredux_debug_ui::UPSCALER_SETTING_ID);
                (released || changed, persistence.clone())
            } else {
                // #5030 — a non-chosen record (the startup FSR→TAA promotion
                // or a rolled-back switch) must not become the persisted
                // default: pin whatever the file already holds, so neither
                // this call nor a later unrelated save writes the fallback.
                persistence.pin_stored(byroredux_debug_ui::UPSCALER_SETTING_ID);
                (false, persistence.clone())
            }
        })
    else {
        return;
    };
    if should_save {
        let settings = world.resource::<SettingsRegistry>();
        settings_io::save(&settings, &persistence);
    }
}

#[cfg(test)]
mod active_upscaler_setting_tests {
    use super::*;
    use byroredux_renderer::vulkan::upscaling::{FsrQuality, UpscalerMode};

    fn world_at(path: std::path::PathBuf) -> World {
        let mut settings = SettingsRegistry::default();
        byroredux_debug_ui::register_builtin_settings(&mut settings).unwrap();
        let mut world = World::new();
        world.insert_resource(settings);
        world.insert_resource(settings_io::SettingsPersistence::at(path));
        world
    }

    fn stored_upscaler(path: &std::path::Path) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        let line = text
            .lines()
            .find(|line| line.contains(byroredux_debug_ui::UPSCALER_SETTING_ID))?;
        Some(line.split_once('=')?.1.trim().trim_matches('"').to_string())
    }

    fn live_upscaler(world: &World) -> SettingValue {
        world
            .resource::<SettingsRegistry>()
            .get(byroredux_debug_ui::UPSCALER_SETTING_ID)
            .unwrap()
            .value
            .clone()
    }

    /// #4974 / #4975 — with a CLI launch override pinned, recording the
    /// running mode (e.g. the #2480 startup promotion to TAA) updates the
    /// menu but not the file; an explicit in-session switch that lands
    /// releases the pin and persists.
    #[test]
    fn launch_override_stays_off_disk_until_an_in_session_choice_lands() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let world = world_at(path.clone());
        world
            .resource_mut::<settings_io::SettingsPersistence>()
            .pin_stored(byroredux_debug_ui::UPSCALER_SETTING_ID);

        record_active_upscaler(&world, UpscalerMode::Taa, false);
        assert_eq!(live_upscaler(&world), SettingValue::Choice("taa".into()));
        assert_eq!(stored_upscaler(&path), None, "a pinned override must not persist");

        let chosen = UpscalerMode::Fsr3(FsrQuality::Quality);
        record_active_upscaler(&world, chosen, true);
        assert_eq!(stored_upscaler(&path), Some(chosen.to_string()));
    }

    /// #4975 / #5030 — a non-chosen record (the startup FSR→TAA promotion, or
    /// a switch that rolled back) still shows the *running* mode in the
    /// registry, but it is not a user choice: the file keeps whatever it
    /// held, and the pin the record takes shields it from a later unrelated
    /// save (#4974 mechanism).
    #[test]
    fn non_chosen_record_leaves_settings_toml_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let world = world_at(path.clone());

        record_active_upscaler(&world, UpscalerMode::Taa, false);
        assert_eq!(stored_upscaler(&path), None, "a fallback must not persist");
        assert_eq!(live_upscaler(&world), SettingValue::Choice("taa".into()));
        assert!(
            world
                .resource_mut::<settings_io::SettingsPersistence>()
                .unpin_stored(byroredux_debug_ui::UPSCALER_SETTING_ID),
            "a non-chosen record must pin the stored value against later saves"
        );

        // The pin is what makes a later unrelated save harmless; with it
        // released here, that save would write the fallback.
        record_active_upscaler(&world, UpscalerMode::Taa, false);
        let settings = world.resource::<SettingsRegistry>().clone();
        let persistence = world
            .resource::<settings_io::SettingsPersistence>()
            .clone();
        settings_io::save(&settings, &persistence);
        assert_eq!(
            stored_upscaler(&path),
            None,
            "the pin taken by the record must hold across unrelated saves"
        );
    }

    /// #4975 — the menu change loop stages the upscaler without writing the
    /// registry; only `record_active_upscaler` does, after the switch runs.
    #[test]
    fn setting_change_loop_stages_the_upscaler_without_writing_the_registry() {
        // Needles are composed at runtime so this test's own text cannot
        // satisfy them (#3442) — this module sits above the loop it scans.
        let src = include_str!("main.rs");
        let loop_head = ["for change in ", "outputs.game.setting_changes {"].concat();
        let mut loops = src.split(loop_head.as_str());
        let loop_body = loops.nth(1).expect("setting change loop");
        assert!(loops.next().is_none(), "exactly one setting change loop");
        let staged = loop_body
            .find(&["if change.id == ", "byroredux_debug_ui::UPSCALER_SETTING_ID {"].concat())
            .expect("upscaler staging branch");
        let registry_write = loop_body
            .find(&["settings.set(", "&change.id"].concat())
            .expect("generic registry write");
        assert!(staged < registry_write, "the upscaler must be diverted first");
        let branch = &loop_body[staged..registry_write];
        assert!(branch.contains(&[".request(", "spec.clone())"].concat()));
        assert!(branch.contains("continue;"));
        let step = include_str!("app_step.rs");
        let switch = step
            .split(["pub(crate) fn ", "step_upscaler_switch("].concat().as_str())
            .nth(1)
            .unwrap()
            .split("\n    }\n")
            .next()
            .unwrap();
        assert!(
            switch.find(&["ctx.", "set_upscaler_mode("].concat()).unwrap()
                < switch.find(&["crate::", "record_active_upscaler("].concat()).unwrap()
        );
    }
}

impl App {
    fn new(debug_mode: bool, args: &[String], mut renderer_config: RendererConfig) -> Self {
        // Three-phase construction (#1670) — see the helpers in `boot`.
        let mut world = boot::build_world(debug_mode, args);
        // Stage 1 — seed ExposureTuning from the parsed CLI config so the
        // per-frame resource push (app_frame) does not clobber the
        // `--auto-exposure` / `--tonemap` boot state with resource defaults
        // on frame 1. The resource is the live truth afterwards; console
        // commands mutate it, the context follows.
        {
            let mut tuning = world.resource_mut::<crate::components::ExposureTuning>();
            tuning.auto = renderer_config.auto_exposure;
            tuning.agx = matches!(renderer_config.tonemap, byroredux_renderer::TonemapOp::Agx);
        }
        // Install the universal typed registry before extension initialization
        // so `initialize` observes the same persisted values as engine/UI code.
        install_universal_settings(&mut world, args, &mut renderer_config);
        if let Err(error) = extensions::load_requested_extensions(&world, args) {
            // Executable components are an optional attachment. Reject the
            // requested code profile atomically while leaving the base engine
            // and content path available for diagnostics or recovery.
            log::error!("executable extension profile was not activated: {error:#}");
        }
        let scheduler = boot::build_scheduler();

        // Start debug server (feature-gated, zero cost when disabled).
        // The returned handle's Drop signals shutdown + joins the
        // listener thread; stash it on App so natural teardown is tidy
        // (#855 / C6-NEW-02).
        //
        // #1788 / CONC-D4-02 — this must run BEFORE
        // `install_runtime_registries` below: `debug_server::start` adds
        // `DebugDrainSystem` to the scheduler via `add_exclusive`, and
        // `install_runtime_registries` snapshots `SystemList` /
        // `SchedulerAccessReport` from the scheduler as it stands at
        // that point. Snapshotting first (the pre-fix order) silently
        // dropped the drain system from both the `systems` and
        // `sys.accesses` console command output on every debug-mode
        // launch — `debug_server::start`'s own doc comment already
        // states this precondition ("Call this after all systems have
        // been added to the scheduler").
        // Only `debug_server::start` mutates the scheduler here; rebinding
        // under the gate keeps the no-feature build free of an unused `mut`
        // (#5327).
        #[cfg(feature = "debug-server")]
        let mut scheduler = scheduler;
        #[cfg(feature = "debug-server")]
        let debug_server = if debug_server_allowed(
            cfg!(debug_assertions),
            std::env::var("BYRO_DEBUG_SERVER").ok().as_deref(),
        ) {
            let debug_port: u16 = std::env::var("BYRO_DEBUG_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(9876);
            match byroredux_debug_server::start(&mut scheduler, debug_port) {
                Ok(handle) => Some(handle),
                Err(error) => {
                    log::error!("Debug server failed to bind 127.0.0.1:{debug_port}: {error}");
                    // `--bench-hold` exists to be attached to: held open with no debug server, the
                    // engine waits for a client that can never connect, and a smoke gate that
                    // times out leaves it running on the next gate's port. Exit instead.
                    if args.iter().any(|arg| arg == "--bench-hold") {
                        eprintln!(
                            "bench-hold-unavailable: the debug server could not bind 127.0.0.1:{debug_port} \
                             ({error}); is another engine still running? Exiting instead of holding open."
                        );
                        std::process::exit(2);
                    }
                    None
                }
            }
        } else {
            log::info!("Debug server disabled (set BYRO_DEBUG_SERVER=1 to opt in)");
            None
        };

        boot::install_runtime_registries(&mut world, &scheduler);

        let mut pending_player_messages = Vec::new();
        let mut startup_load_queued = false;
        // Queue startup restore after the save resources exist. The request
        // drains after renderer and scene setup, sharing the F9/menu path.
        if let Some(slot) = cli_args::parse_string_arg(args, "--load") {
            let output = save_io::queue_startup_load(&world, &slot);
            if save_io::command_output_is_failure(&output) {
                log::warn!("startup --load: {}", output.lines.join(" | "));
            } else {
                log::info!("startup --load: {}", output.lines.join(" | "));
                startup_load_queued = true;
            }
            pending_player_messages.extend(output.lines);
        }
        if !startup_load_queued
            && let Err(error) = extensions::queue_session_event(
                &world,
                byroredux_sdk::event::SessionEvent {
                    phase: byroredux_sdk::event::SessionPhase::NewGame,
                    slot: None,
                },
            ) {
                log::warn!("new-game extension lifecycle event was not queued: {error}");
            }

        Self {
            window: None,
            renderer: None,
            renderer_config,
            world,
            scheduler,
            fixed_simulation: crate::fixed_simulation::enabled().then(Default::default),
            last_frame: Instant::now(),
            draw_commands: Vec::new(),
            frame_work_deadline: None,
            water_commands: Vec::new(),
            gpu_lights: Vec::new(),
            light_ids: Vec::new(),
            gpu_fog_volumes: Vec::new(),
            light_sort_scratch: Vec::new(),
            bone_world: Vec::new(),
            // M29.6 — slot pool capacity. The persistent bind_inverses
            // SSBO is sized for MAX_TOTAL_BONES bones (196608 after the
            // #1284 step-2 bump, 12 MB target). Each pool slot occupies
            // MBPM (currently 144) bones, and slot 0 is reserved for
            // the global identity. So allocatable slot count =
            // `MAX_SKIN_SLOTS` = (MAX_TOTAL_BONES / MBPM) - 1 =
            // floor(196608 / 144) - 1 = 1364. Allocating one slot beyond
            // would push the palette past the SSBO boundary.
            skin_slot_pool: byroredux_core::ecs::resources::SkinSlotPool::new(
                byroredux_renderer::vulkan::scene_buffer::MAX_SKIN_SLOTS as u32,
            ),
            skin_offsets: rustc_hash::FxHashMap::default(),
            material_table: byroredux_renderer::MaterialTable::new(),
            bench: Default::default(),
            groundcover: Default::default(),
            ui: Default::default(),
            capture: Default::default(),
            tlas_policy: Default::default(),
            texture_streamer: None,
            streaming: None,
            geometry_deferred_since: None,
            interior_transition: None,
            created_step_key: None,
            enabled_step_key: None,
            relocation_step_key: None,
            loading_screen: loading_screen::LoadingScreen::default(),
            video: video::VideoPlayer::default(),
            loot_appearance_loader: Default::default(),
            gear_import_loader: Default::default(),
            appearance_providers: Default::default(),
            #[cfg(feature = "debug-server")]
            debug_server,
            debug_ui: None,
            pending_player_messages,
            debug_ui_refresh_entities: false,
            in_use_mesh_scratch: std::collections::HashSet::new(),
            in_use_tex_scratch: std::collections::HashSet::new(),
            last_redraw_end: None,
        }
    }

    fn debug_server_endpoint(&self) -> Option<String> {
        #[cfg(feature = "debug-server")]
        {
            self.debug_server
                .as_ref()
                .map(|server| server.local_addr().to_string())
        }
        #[cfg(not(feature = "debug-server"))]
        {
            None
        }
    }

    /// Called once after the renderer is ready — delegates to scene::setup_scene.
    fn setup_scene(&mut self) {
        let ctx = self.renderer.as_mut().unwrap();
        scene::setup_scene(
            &mut self.world,
            ctx,
            &mut self.ui.manager,
            &mut self.ui.hud,
            &mut self.ui.scaleform_hud,
            self.capture.camera_pos_override,
            self.capture.camera_forward_override,
            &mut self.streaming,
        );
    }

    /// Route native window input to the focused Scaleform menu before world
    /// controls. F3 remains an engine-global debug-overlay binding.
    fn route_scaleform_window_event(&mut self, event: &WindowEvent) -> bool {
        // #2973 — refresh the cached modifier set and cursor position BEFORE
        // any early return. `dispatch_window_event` below is the only other
        // writer and it sits behind the focus gate, so without this a modifier
        // pressed or released while the menu is unfocused is never observed.
        // Cache only: nothing is dispatched to the menu from here.
        ui_input::cache_window_state(event, &mut self.ui.input_state);

        if ui_input::is_debug_overlay_key(event) {
            return false;
        }

        let window_size = self
            .window
            .as_ref()
            .map(Window::inner_size)
            .unwrap_or_default();
        // M48 GUI-PAGE-004 / GUI-XML-002 — an open menu document takes the input while it is the
        // registry's input owner; its driver takes the activations on its next step.
        let owner = self.world.try_resource::<byroredux_core::ecs::resources::MenuRegistry>().and_then(|registry| {
            self.ui.menu_documents.iter().position(|document| crate::menu_xml_input::owns_input(&registry, &document.name))
        });
        if let Some(document) = owner.map(|position| &mut self.ui.menu_documents[position]) {
            let extent = document.extent();
            let mut routed = false;
            let mut selection_changed = false;
            let mut rest_action = None;
            let dispatch = ui_input::dispatch_window_event(event, &mut self.ui.input_state, window_size, extent, |event| {
                if document.state.fallout_level_up_mut().is_none() && crate::menuxml_rest::is_rest_document(document.code) {
                    rest_action = crate::menuxml_rest::direct_input(document, &event, &self.world).or(rest_action);
                }
                let handled = if document.name == crate::menuxml_pause::MENU {
                    crate::menuxml_pause::route(document, &event)
                } else {
                    document.state.route(&mut document.renderer, &event)
                };
                routed |= handled;
                selection_changed |= handled
                    && matches!(
                        event,
                        byroredux_ui::UiInputEvent::KeyDown { .. }
                            | byroredux_ui::UiInputEvent::MouseDown { .. }
                    );
            });
            if selection_changed && document.code == crate::menuxml_message::MESSAGE_MENU_CODE {
                crate::menuxml_message::show_oblivion_focus(document);
            }
            if routed {
                document.touch();
            }
            if dispatch.captured {
                self.release_world_input_for_ui();
            }
            if let Some(action) = rest_action {
                crate::oblivion_rest::apply(&self.world, action);
            }
            return dispatch.captured;
        }
        let Some(ui_manager) = self.ui.manager.as_mut() else {
            return false;
        };
        if !ui_manager.has_input_focus() {
            return false;
        }

        let ui_size = (ui_manager.width, ui_manager.height);
        let dispatch = ui_input::dispatch_window_event(
            event,
            &mut self.ui.input_state,
            window_size,
            ui_size,
            |event| {
                if let Some(movie) = self.ui.console_movie.as_mut()
                    && ui_manager.input_owner() == Some(movie.layer.as_str())
                    && let Some(layer) = ui_manager.layer_mut(&movie.layer)
                {
                    movie.observe_input(layer, &event);
                }
                if let Some(movie) = self.ui.rest_movie.as_ref()
                    && ui_manager.input_owner() == Some(movie.layer.as_str())
                    && let Some(layer) = ui_manager.layer_mut(&movie.layer)
                    && movie.route(layer, &event)
                {
                    return;
                }
                if let Some(movie) = self.ui.skyrim_items.as_mut()
                    && ui_manager.input_owner() == Some(movie.layer.as_str())
                    && let Some(layer) = ui_manager.layer_mut(&movie.layer)
                    && movie.route(layer, &event)
                {
                    return;
                }
                if let Some(movie) = self.ui.fo4_container.as_ref()
                    && ui_manager.input_owner() == Some(movie.layer.as_str())
                    && let Some(layer) = ui_manager.layer_mut(&movie.layer)
                    && movie.route(layer, &event)
                {
                    return;
                }
                // Focus ownership already guarantees modal capture. The
                // per-listener handled result is intentionally not used to
                // decide whether world input receives this event.
                ui_manager.handle_input(event);
            },
        );
        if let Some(is_in_stage) = dispatch.mouse_in_stage {
            ui_manager.set_mouse_in_stage(is_in_stage);
        }
        if dispatch.captured {
            self.release_world_input_for_ui();
        }
        dispatch.captured
    }

    /// Whether a full-screen cover owns the frame — the loading screen or a movie
    /// (GECK *PlayBink*: it "appears to stop game time", BIK-PRES-002): simulation time is
    /// held still and world input is released.
    fn cover_holds_game(&self) -> bool {
        self.loading_screen.active() || self.video.active()
    }

    /// Clear held gameplay input when a modal menu takes ownership so a key
    /// pressed before the transfer cannot leave the camera moving underneath
    /// the menu.
    fn release_world_input_for_ui(&mut self) {
        let had_mouse_capture = ui_input::release_world_input(&self.world);

        if had_mouse_capture
            && let Some(window) = self.window.as_ref() {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
                window.set_cursor_visible(true);
            }
    }

    /// Return mouse look to gameplay after a native modal closes.
    fn capture_world_input(&mut self) {
        if self.cover_holds_game()
            || !self.window.as_ref().is_some_and(Window::has_focus)
            || self
                .ui.manager
                .as_ref()
                .is_some_and(UiManager::has_input_focus)
        {
            self.release_world_input_for_ui();
            return;
        }
        self.world.resource_mut::<InputState>().mouse_captured = true;
        if let Some(window) = self.window.as_ref() {
            let _ = window
                .set_cursor_grab(CursorGrabMode::Confined)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked));
            window.set_cursor_visible(false);
        }
    }

    /// Leave the open conversation, on whichever surface it is (the native page or the dialogue
    /// movie, GUI-PAGE-004): the shared teardown, then the movie's layer closes.
    fn leave_open_dialogue(&mut self) {
        let native = self.debug_ui.as_ref().is_some_and(byroredux_debug_ui::DebugUiState::dialogue_menu_visible);
        let code = crate::menuxml_dialogue::DIALOGUE_MENU_CODE;
        let movie = self.ui.dialogue_movie.is_some() || self.menu_document_mut(code).is_some();
        Self::leave_dialogue_page(&self.world, native || movie);
        if let Some(movie) = self.ui.dialogue_movie.take() {
            self.ui.movie_calls.remove(&movie.layer);
            self.drop_movie_layer(&movie.layer);
        }
        if let Some(position) = self.ui.menu_documents.iter().position(|document| document.code == code) {
            let document = self.ui.menu_documents.remove(position);
            if let Some(ctx) = self.renderer.as_mut() {
                document.close(ctx);
            }
        }
    }

    /// #5409 — the one teardown every path that LEAVES the dialogue page
    /// runs: the open line's OnEnd fragment dispatches and the selection
    /// clears ([`end_open_conversation`]). Takes the page flag rather
    /// than the UI state so the decision is testable headless; callers
    /// sample it BEFORE their visibility flip — after the flip,
    /// `dialogue_menu_visible` already reads false and the guard is
    /// dead. The page's Close button, Escape and the Inventory key all
    /// funnel through here now.
    fn leave_dialogue_page(world: &World, dialogue_page_visible: bool) {
        if dialogue_page_visible {
            crate::systems::npc_dialogue::end_open_conversation(world);
        }
    }

    /// What every path that leaves or replaces a native page ends first, before its visibility
    /// flip: the open conversation (#5409), a barter or crafting session, and an open mod
    /// configuration page, whose script hears `OnConfigClose` (LMC-UI-002; Escape and the
    /// Inventory key too, #7548).
    fn end_native_page_sessions(&mut self) {
        self.leave_open_dialogue();
        crate::barter::end_barter(&mut self.world);
        crate::crafting::end_crafting(&self.world);
        crate::mcm_page::leave(&self.world);
    }

    fn toggle_game_menu(&mut self) {
        if self.close_menu_document(crate::menuxml_pause::DOCUMENT_CODE) {
            return;
        }
        if self.close_book_menu() {
            return;
        }
        if self.debug_ui.as_ref().is_some_and(byroredux_debug_ui::DebugUiState::rest_menu_visible) {
            crate::oblivion_rest::cancel(&self.world);
        }
        // #5409 — closing the modal over the dialogue page (Escape routes
        // here) must end the open conversation exactly like the page's
        // Close button; the bare visibility flip used to skip OnEnd and
        // leave the stale selection on the NPC.
        self.end_native_page_sessions();
        if !self.debug_ui.as_ref().is_some_and(byroredux_debug_ui::DebugUiState::game_menu_visible)
            && self.open_fallout_pause()
        {
            return;
        }
        let opened = self
            .debug_ui
            .as_mut()
            .is_some_and(byroredux_debug_ui::DebugUiState::toggle_game_menu);
        if opened {
            self.release_world_input_for_ui();
        } else {
            self.capture_world_input();
        }
    }

    fn open_inventory_menu(&mut self) {
        if self.debug_ui.as_ref().is_some_and(byroredux_debug_ui::DebugUiState::rest_menu_visible) {
            return;
        }
        // #5409 — the Inventory key replaces the dialogue page outright;
        // the open line ends before the page switch, same as Escape.
        self.end_native_page_sessions();
        if self.open_oblivion_inventory() || self.open_fallout_inventory() || self.open_skyrim_items(None) {
            if let Some(ui) = self.debug_ui.as_mut() {
                ui.close_game_menu();
            }
            self.release_world_input_for_ui();
            return;
        }
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.open_inventory_menu();
            self.release_world_input_for_ui();
        }
    }

    /// P4 blocker 2 — the dialogue response surface rides the same modal
    /// machinery as the pause/inventory pages: gameplay input released while
    /// it is open, focus recaptured by `resume_from_game_menu` on close.
    fn open_dialogue_menu(&mut self) {
        // M48 GUI-PAGE-004 — prefer the game's movie or XML when its driver can load the surface.
        if self.open_dialogue_movie() || self.open_dialogue_document() {
            self.release_world_input_for_ui();
            return;
        }
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.open_dialogue_menu();
            self.release_world_input_for_ui();
        }
    }

    /// Open the conversation on the game's dialogue movie (S1); `false` when the game has none or
    /// it does not load. A fresh selection inside an open conversation keeps the open movie.
    fn open_dialogue_movie(&mut self) -> bool {
        if self.ui.dialogue_movie.is_some() {
            return true;
        }
        let target = self.world.try_resource::<byroredux_core::ecs::resources::MenuRegistry>().and_then(|registry| {
            // Wave 1 (Skyrim): the one dialogue movie whose protocol `scaleform_dialogue` serves.
            (registry.game() == byroredux_core::ecs::resources::menu_registry::MenuGame::Skyrim)
                .then(|| registry.table().by_name(crate::scaleform_dialogue::MENU).cloned())
                .flatten()
                .filter(|def| def.target == byroredux_core::ecs::resources::menu_registry::TargetSurface::Movie)
                // #7861 — a movie that never showed its clip this session stays on the fallback.
                .filter(|def| !self.ui.unready_movies.contains(def.name.as_str()))
                .map(|def| (def, registry.game()))
        });
        let Some((def, game)) = target else {
            return false;
        };
        match self.open_movie_menu(&def.name, def.document.as_deref(), game) {
            Ok(line) => {
                log::info!("{line} — the conversation's surface (GUI-PAGE-004)");
                let layer = def.document.as_deref().map(byroredux_ui::UiManager::installed_menu_name).unwrap_or(def.name);
                if let Some(movie) = self.ui.manager.as_mut().and_then(|manager| manager.layer_mut(&layer)) {
                    // The dialogue movie overlays the live scene and speaking actor.
                    movie.set_stage_transparent();
                    let bridge = movie.host_bridge();
                    for method in crate::scaleform_dialogue::SERVED_METHODS {
                        bridge.register_method(method);
                    }
                }
                self.ui.movie_calls.insert(layer.clone(), Vec::new());
                self.ui.dialogue_movie = Some(crate::scaleform_dialogue::DialogueMovie::new(layer));
                true
            }
            Err(error) => {
                log::warn!("{error}; the conversation opens on the native page");
                false
            }
        }
    }

    /// M48 GUI-PAGE-004 — the dialogue movie's frame: apply what it asked (the drained host calls),
    /// then present the conversation's snapshot when it changed. A conversation that ended
    /// elsewhere (a Goodbye, `dialogue.end`) closes the movie.
    pub(crate) fn step_dialogue_movie(&mut self) {
        let Some(movie) = self.ui.dialogue_movie.as_mut() else {
            return;
        };
        let calls = self.ui.movie_calls.get_mut(&movie.layer).map(std::mem::take).unwrap_or_default();
        let npc = self.world.try_resource::<crate::systems::npc_dialogue::DialogueSurfaceState>().and_then(|surface| surface.npc);
        let snapshot = crate::systems::npc_dialogue::dialogue_snapshot(&self.world);
        let mut done = false;
        for call in calls.iter().filter_map(crate::scaleform_dialogue::decode) {
            if call == crate::scaleform_dialogue::DialogueCall::Close {
                movie.closing = true;
            }
            done |= crate::scaleform_dialogue::apply(&self.world, npc, snapshot.as_ref(), call);
        }
        if movie.closing {
            movie.closing_frames += 1;
        }
        let ended = npc.is_none() && !movie.closing;
        let fade_overran = movie.closing_frames > crate::scaleform_dialogue::MAX_FADE_FRAMES;
        if done || ended || fade_overran {
            self.close_dialogue_movie();
            return;
        }
        let Some(layer) = self.ui.manager.as_mut().and_then(|manager| manager.layer_mut(&movie.layer)) else {
            return;
        };
        if movie.wait(layer) == crate::movie_readiness::Readiness::TimedOut {
            self.abandon_dialogue_movie();
        } else if let Some(snapshot) = snapshot.as_ref() {
            movie.feed(layer, snapshot);
        }
    }

    /// #7861 — the movie loaded but never exposed its dialogue clip: the conversation moves to the
    /// next surface (the native page), and later conversations this session open there directly.
    fn abandon_dialogue_movie(&mut self) {
        log::warn!("{}: the movie never exposed its dialogue clip; the conversation moves to the native page", crate::scaleform_dialogue::MENU);
        self.ui.unready_movies.insert(crate::scaleform_dialogue::MENU);
        self.close_dialogue_movie();
        self.open_dialogue_menu();
    }

    /// Close the dialogue movie's layer and give the world its input back.
    fn close_dialogue_movie(&mut self) {
        if let Some(movie) = self.ui.dialogue_movie.take() {
            self.ui.movie_calls.remove(&movie.layer);
            self.drop_movie_layer(&movie.layer);
            self.capture_world_input();
        }
    }

    /// #5367 Phase L — the Goodbye-close half. The Late system already
    /// ended the conversation (OnEnd ran, selection cleared); this is the
    /// same modal teardown the page's own Close button reaches, minus the
    /// now-redundant `end_open_conversation`.
    fn close_dialogue_menu(&mut self) {
        if self.ui.dialogue_movie.is_some() {
            self.close_dialogue_movie();
            return;
        }
        if self.close_menu_document(crate::menuxml_dialogue::DIALOGUE_MENU_CODE) {
            return;
        }
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.capture_world_input();
    }

    fn resume_from_game_menu(&mut self) {
        if self.close_book_menu() {
            return;
        }
        // #5152/#5409 — the dialogue page closing (its Close button,
        // Escape, or the Inventory key — all funnelled through
        // [`Self::leave_dialogue_page`]) ends the open line: the OnEnd
        // fragment runs and the selection clears, before the shared
        // close/teardown.
        self.end_native_page_sessions();
        self.close_menu_document(crate::menuxml_pause::DOCUMENT_CODE);
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.capture_world_input();
    }
}

// Tear down the active exterior streaming state: drain every loaded
// cell via `unload_cell`, flush the renderer's deferred-destroy
// queues, then shutdown the worker thread with a bounded timeout.
// Leaves `*streaming_slot = None` on return.
//
// Free function (not an `App` method) so the caller can split-borrow
// `&mut self.world` / `&mut self.streaming` / `&mut self.renderer`
// without aliasing — the `App` method form fights the borrow checker
// when `ctx` was already extracted from `self.renderer.as_mut()`.
//
// Pulled out of the `WindowEvent::CloseRequested` handler so
// transition flows can re-use the same teardown sequence — the
// shutdown ordering invariants (loaded cells before worker join
// before context drop) are identical at door transitions.

// Phase 14 — `render_one_frame` is an inherent method on `App` so it
// can be called from both the `WindowEvent::RedrawRequested` arm (now
// a no-op) and the `about_to_wait` tick. Trait impl reopens after the
// inherent block below.

/// Phase 4b — build the per-frame [`PanelSnapshot`] the egui
/// overlay reads. Always populates `metrics`; the entity list is
/// rebuilt only when the Entities panel asked to refresh (avoids
/// walking the Name component query every frame for an overlay
/// that's hidden most of the time).
fn build_debug_ui_snapshot(
    world: &World,
    refresh_entities: bool,
    include_inventory: bool,
    include_dialogue: bool,
) -> byroredux_debug_ui::PanelSnapshot {
    // #5822 — the panels read core's snapshot type directly.
    let metrics = world
        .try_resource::<byroredux_core::ecs::MetricsSnapshot>()
        .map(|m| m.clone());

    let entities = if refresh_entities {
        // Resolve `Name` through the world's StringPool — `Name`
        // holds a `FixedString` symbol, not the resolved string.
        let mut out: Vec<(u32, String)> = Vec::new();
        if let (Some(q), Some(pool)) = (
            world.query::<byroredux_core::ecs::Name>(),
            world.try_resource::<StringPool>(),
        ) {
            for (id, name) in q.iter() {
                let resolved = pool
                    .resolve(name.0)
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                out.push((id, resolved));
            }
        }
        Some(out)
    } else {
        None
    };

    let settings = world
        .try_resource::<SettingsRegistry>()
        .map(|registry| registry.entries().cloned().collect())
        .unwrap_or_default();

    byroredux_debug_ui::PanelSnapshot {
        game: byroredux_native_ui::PageSnapshot {
            // LMC-UI-002: the registered config menus and the open page, translated.
            mcm: crate::mcm_page::live_snapshot(world),
            loading_tip: None,
            interaction_prompt: build_interaction_prompt(world),
            target_health: crate::hud::target_health(world),
            show_crosshair: setting_bool(world, byroredux_debug_ui::SHOW_CROSSHAIR_SETTING_ID, true),
            show_prompts: setting_bool(world, byroredux_debug_ui::SHOW_PROMPTS_SETTING_ID, true),
            show_vitals: setting_bool(world, byroredux_debug_ui::SHOW_VITALS_SETTING_ID, true),
            vitals: inventory::vitals_snapshot(world),
            show_objectives: setting_bool(
                world,
                byroredux_debug_ui::SHOW_OBJECTIVES_SETTING_ID,
                true,
            ),
            objectives: objectives::snapshot(world),
            stealth_indicator: detection::indicator_view(world),
            settings,
            inventory: include_inventory
                .then(|| inventory::snapshot(world))
                .flatten(),
            book: crate::book_menu::snapshot(world),
            dialogue: include_dialogue
                .then(|| crate::systems::npc_dialogue::dialogue_snapshot(world))
                .flatten(),
            // Empty outside a script message box: the queue drains as answered.
            message_box: crate::notifications::front_message_box(world),
            barter: crate::barter::snapshot(world),
            crafting: crate::crafting::snapshot(world),
            chargen: crate::chargen::snapshot(world),
            rest: crate::oblivion_rest::snapshot(world),
            labels: ui_labels(world),
        },
        metrics,
        entities,
        studio: studio_host::snapshot(world),
    }
}

/// M48 GUI-PAGE-005 — the load order's words for the native pages (a handle; the engine text
/// when no load order resolved them).
fn ui_labels(world: &World) -> byroredux_core::ui_labels::UiLabels {
    world.try_resource::<byroredux_core::ui_labels::UiLabels>().map(|labels| labels.clone()).unwrap_or_default()
}

fn build_interaction_prompt(world: &World) -> Option<byroredux_native_ui::InteractionPrompt> {
    let target = world
        .try_resource::<crate::interaction::InteractionState>()
        .and_then(|state| state.target)?;
    let verb = if matches!(target.kind, crate::interaction::InteractionKind::Container | crate::interaction::InteractionKind::Corpse)
        && crate::inventory::uses_container_browser(world)
    {
        "Open"
    } else {
        target.kind.verb()
    };
    let binding = world
        .try_resource::<crate::interaction::ActionBindings>()
        .map(|bindings| bindings.binding_label(crate::interaction::InputAction::Activate))
        .unwrap_or("E");
    // GUI-PAGE-005 — the verb in the game's word (`sTakeAll`, `sTalk` …), shared with the table.
    let verb = world.try_resource::<byroredux_core::ui_labels::UiLabels>().map_or_else(|| verb.into(), |labels| labels.shared(verb));
    Some(byroredux_native_ui::InteractionPrompt { binding, verb })
}

/// Report a player quicksave / quickload. The command's output is operator text (the slot,
/// the file path, a refusal's reason): it goes to the log and the console. The HUD gets the
/// game's own line for the outcome (#6825, GUI-PAGE-005): `sQuickSaving` / `sQuickLoading`
/// ("Quicksaving..." / "Quickloading..."), `sCantSaveNow` when a save is refused, and the
/// engine's "Load failed." when a load is (no game authors a load-failure notice).
fn surface_save_load_output(
    debug_ui: Option<&mut byroredux_debug_ui::DebugUiState>,
    world: &World,
    action: save_io::PlayerSaveAction,
    output: byroredux_core::console::CommandOutput,
) {
    let context = action.context();
    let joined = output.lines.join(" | ");
    let failed = save_io::command_output_is_failure(&output);
    if failed {
        log::warn!("{context}: {joined}");
    } else {
        log::info!("{context}: {joined}");
    }
    let labels = ui_labels(world);
    let player_line = match (action, failed) {
        (save_io::PlayerSaveAction::Quicksave, false) => labels.text("Quicksaving..."),
        (save_io::PlayerSaveAction::Quickload, false) => labels.text("Quickloading..."),
        (save_io::PlayerSaveAction::Quicksave, true) => labels.text("You cannot save right now."),
        (save_io::PlayerSaveAction::Quickload, true) => save_io::LOAD_FAILED,
    };
    if let Some(ui) = debug_ui {
        ui.push_player_message(player_line.to_owned());
        for line in output.lines {
            ui.push_console_line(line);
        }
    }
}

/// The live registry value of `id`, if the registry and the entry exist.
fn setting_value(world: &World, id: &str) -> Option<SettingValue> {
    world
        .try_resource::<SettingsRegistry>()
        .and_then(|registry| registry.get(id).map(|entry| entry.value.clone()))
}

pub(crate) fn setting_number(world: &World, id: &str, fallback: f32) -> f32 {
    match setting_value(world, id) {
        Some(SettingValue::Number(value)) => value,
        _ => fallback,
    }
}

pub(crate) fn setting_choice(world: &World, id: &str) -> Option<String> {
    match setting_value(world, id) {
        Some(SettingValue::Choice(value)) => Some(value),
        _ => None,
    }
}

pub(crate) fn setting_bool(world: &World, id: &str, fallback: bool) -> bool {
    match setting_value(world, id) {
        Some(SettingValue::Bool(value)) => value,
        _ => fallback,
    }
}

/// Apply the [`PanelOutputs`] the overlay produced back to the world. Queued
/// loads use the debug server's `PendingDebugLoadSlot`, setting changes are
/// validated by the universal registry, and console expressions dispatch
/// through the shared `CommandRegistry`. Refresh requests latch for the next
/// snapshot. Console responses are appended to the overlay scrollback.
fn apply_debug_ui_outputs(
    world: &mut World,
    outputs: byroredux_debug_ui::PanelOutputs,
    refresh_entities_flag: &mut bool,
    debug_ui: Option<&mut byroredux_debug_ui::DebugUiState>,
) -> (bool, bool) {
    let mut debug_ui = debug_ui;
    for action in outputs.game.rest_actions {
        crate::oblivion_rest::apply(world, action);
    }
    // LMC-UI-002 — what the player did on the Mod Configuration page runs the config script's events.
    crate::mcm_page::apply(world, outputs.game.mcm_actions);
    // M47.2 — the answered message box leaves the queue; the page stays up
    // for the next one, and the last answer closes it back to the world.
    // A character-creation screen closes on its answer, or unchanged when the page is dismissed;
    // the next screen asked for opens on a later frame (`App::present_chargen`).
    let chargen_answered = outputs.game.chargen_choice.is_some();
    if let Some(choice) = outputs.game.chargen_choice {
        if crate::chargen::apply(world, choice) {
            world.resource_mut::<crate::player_body::PlayerBodyRebuildRequest>().0 = true;
        }
    } else if outputs.game.resume_game && debug_ui.as_deref().is_some_and(byroredux_debug_ui::DebugUiState::chargen_menu_visible) {
        crate::chargen::dismiss(world);
    }
    let resume_game = outputs.game.resume_game
        || chargen_answered
        || outputs
            .game.message_box_choice
            .is_some_and(|choice| !crate::notifications::answer_message_box(world, Some(choice)));
    let quit_game = outputs.game.quit_game;
    for command in outputs.studio_commands {
        studio_host::apply_command(world, command);
    }
    if outputs.game.quicksave
        && let Err(error) =
            save_io::queue_player_save_action(world, save_io::PlayerSaveAction::Quicksave)
        {
            surface_save_load_output(
                debug_ui.as_deref_mut(),
                world,
                save_io::PlayerSaveAction::Quicksave,
                byroredux_core::console::CommandOutput::error(error),
            );
        }
    if outputs.game.quickload
        && let Err(error) =
            save_io::queue_player_save_action(world, save_io::PlayerSaveAction::Quickload)
        {
            surface_save_load_output(
                debug_ui.as_deref_mut(),
                world,
                save_io::PlayerSaveAction::Quickload,
                byroredux_core::console::CommandOutput::error(error),
            );
        }
    let mut settings_changed = false;
    for action in outputs.game.inventory_actions {
        if inventory::apply_action(world, action) == inventory::MutationResult::Unavailable {
            log::warn!("native inventory action was unavailable for the current player/item");
        }
    }
    // M47.2 — barter trades, one unit each; a refusal is player feedback.
    for action in outputs.game.barter_actions {
        if let Err(reason) = crate::barter::apply_action(world, action) {
            crate::notifications::push(world, reason);
        }
    }
    // M43 — crafting at the open bench; a refusal is player feedback.
    for action in outputs.game.crafting_actions {
        if let Err(reason) = crate::crafting::apply_action(world, action) {
            crate::notifications::push(world, reason);
        }
    }
    for action in outputs.game.dialogue_actions {
        match action {
            byroredux_native_ui::DialogueUiAction::SelectTopic {
                npc,
                topic_form_id,
            } => {
                if let Err(error) = crate::systems::npc_dialogue::select_topic_by_form_id(
                    world,
                    byroredux_core::ecs::EntityId::from(npc),
                    topic_form_id,
                ) {
                    log::warn!("native dialogue action was unavailable: {error}");
                }
            }
        }
    }
    if outputs.refresh_entities {
        *refresh_entities_flag = true;
    }
    if !outputs.queued_loads.is_empty() {
        let mut slot = world.resource_mut::<byroredux_core::ecs::PendingDebugLoadSlot>();
        for load in outputs.queued_loads {
            match load {
                byroredux_debug_ui::QueuedLoad::Nif { path, label } => {
                    slot.push(byroredux_core::ecs::PendingDebugLoad::Nif { path, label });
                }
            }
        }
    }
    for change in outputs.game.setting_changes {
        // The upscaler entry cannot be applied here: switching rebuilds every
        // render-resolution target and needs `&mut VulkanContext`. Stage it
        // for the frame boundary, where `step_upscaler_switch` drains it.
        // #4975 — the registry is NOT set here: `record_active_upscaler`
        // writes the mode that actually lands (or the rollback target) after
        // the switch, so neither the menu nor a same-tick save of another
        // setting can persist a mode that never ran.
        if change.id == byroredux_debug_ui::UPSCALER_SETTING_ID {
            if let byroredux_core::settings::SettingValue::Choice(ref spec) = change.value {
                world
                    .resource_mut::<byroredux_core::ecs::PendingUpscalerSwitch>()
                    .request(spec.clone());
                log::info!("upscaler setting change staged: {spec}");
            }
            continue;
        }
        let result = {
            let mut settings = world.resource_mut::<SettingsRegistry>();
            settings.set(&change.id, change.value.clone())
        };
        match result {
            Ok(changed) => {
                // #6204 — an explicit menu edit supersedes a session-only
                // console value (`terrain.blend`'s pin): release it and persist.
                let released = world
                    .try_resource_mut::<settings_io::SettingsPersistence>()
                    .is_some_and(|mut persistence| persistence.unpin_stored(&change.id));
                settings_changed |= changed || released;
                if let Some(ui) = debug_ui.as_deref_mut() {
                    ui.apply_setting_change(&change);
                }
                if let Some(companion) = interaction::apply_control_setting(world, &change) {
                    let companion_changed = world
                        .resource_mut::<SettingsRegistry>()
                        .set(&companion.id, companion.value)
                        .unwrap_or_else(|error| {
                            log::warn!("rejected companion binding change: {error}");
                            false
                        });
                    settings_changed |= companion_changed;
                }
                apply_camera_setting(world, &change);
                log::info!(
                    "universal setting changed: {} = {:?}",
                    change.id,
                    change.value
                );
            }
            Err(error) => {
                log::warn!("rejected universal setting change: {error}");
            }
        }
    }
    if settings_changed {
        let persistence = world.resource::<settings_io::SettingsPersistence>().clone();
        let settings = world.resource::<SettingsRegistry>();
        settings_io::save(&settings, &persistence);
    }
    if outputs.console_evals.is_empty() {
        return (resume_game, quit_game);
    }
    // Collect responses first, then push into the overlay's
    // scrollback. Splitting the two phases keeps the `&World`
    // borrow CommandRegistry needs cleanly disjoint from the
    // `&mut DebugUiState` borrow `push_console_line` needs.
    let mut response_lines: Vec<String> = Vec::new();
    for expr in outputs.console_evals {
        // CONC-D3-04 / #1786 — `reg` stays held (read) across `execute`;
        // see the lock contract on `ConsoleCommand::execute`.
        if let Some(reg) = world.try_resource::<CommandRegistry>() {
            let output = reg.execute(world, &expr);
            log::info!("debug-ui console: {} → {}", expr, output.lines.join(" | "));
            response_lines.extend(output.lines);
        }
    }
    if let Some(ui) = debug_ui {
        for line in response_lines {
            ui.push_console_line(line);
        }
    }
    (resume_game, quit_game)
}

fn apply_camera_setting(world: &World, change: &SettingChange) {
    if change.id != byroredux_debug_ui::FOV_SETTING_ID {
        return;
    }
    let SettingValue::Number(degrees) = &change.value else {
        return;
    };
    // A calibrated reference rung declares its own field of view (the
    // environment rung's 90° faces, RLT-REF-012); the player's setting must
    // not change what the exporter and the gate runner measure.
    if world.try_resource::<crate::cornell::HarnessCameraFov>().is_some() {
        return;
    }
    let Some(active) = world.try_resource::<byroredux_core::ecs::ActiveCamera>() else {
        return;
    };
    let entity = active.0;
    drop(active);
    if let Some(mut cameras) = world.query_mut::<byroredux_core::ecs::Camera>()
        && let Some(camera) = cameras.get_mut(entity) {
            camera.fov_y = degrees.to_radians();
        }
}

fn sync_camera_setting(world: &World) {
    let change = world
        .resource::<SettingsRegistry>()
        .get(byroredux_debug_ui::FOV_SETTING_ID)
        .map(|entry| SettingChange::new(&entry.id, entry.value.clone()));
    if let Some(change) = change {
        apply_camera_setting(world, &change);
    }
}

#[cfg(test)]
mod dialogue_page_leave_tests {
    use crate::systems::npc_dialogue::{DialogueSurfaceState, NpcDialogueTopic};
    use byroredux_core::ecs::storage::EntityId;
    use byroredux_core::ecs::world::World;

    fn world_with_open_conversation() -> (World, EntityId) {
        let mut world = World::new();
        let npc = world.spawn();
        world.insert(
            npc,
            NpcDialogueTopic {
                topic_form_id: 0x0001,
                topic_editor_id: "GREETING".to_owned(),
                topic_name: "GREETING".to_owned(),
                info_form_id: 0x0002,
                owning_quest: None,
                speaker_text: "Hey there.".to_owned(),
                response_number: 0,
                emotion_type: 0,
                topics: Vec::new(),
                goodbye: false,
                choices: false,
            },
        );
        world.insert_resource(DialogueSurfaceState {
            npc: Some(npc),
            ..Default::default()
        });
        (world, npc)
    }

    /// #5409 — Escape and the Inventory key leave the dialogue page
    /// through `toggle_game_menu` / `open_inventory_menu`; both run the
    /// shared teardown, so the outgoing line's OnEnd dispatches and the
    /// stale selection clears instead of surviving the page on the NPC
    /// until a later Goodbye timer fires.
    #[test]
    fn leaving_the_dialogue_page_ends_the_open_conversation() {
        let (world, npc) = world_with_open_conversation();
        super::App::leave_dialogue_page(&world, true);
        assert!(
            world.get::<NpcDialogueTopic>(npc).is_none(),
            "the selection stamp must clear with the page"
        );
        let surface = world
            .try_resource::<DialogueSurfaceState>()
            .expect("surface resource");
        assert_eq!(surface.npc, None, "no conversation stays open");
        assert_eq!(surface.close_after, None, "no stale Goodbye timer survives");
    }

    /// The negative half: closing the modal over any other page (pause,
    /// inventory) leaves a conversation that was never the page's alone.
    #[test]
    fn leaving_another_page_keeps_the_conversation() {
        let (world, npc) = world_with_open_conversation();
        super::App::leave_dialogue_page(&world, false);
        assert!(
            world.get::<NpcDialogueTopic>(npc).is_some(),
            "only the dialogue page's leave tears the conversation down"
        );
        assert_eq!(
            world
                .try_resource::<DialogueSurfaceState>()
                .expect("surface resource")
                .npc,
            Some(npc)
        );
    }

    /// The routing half of the pin: the three native page-leave paths
    /// (Escape's `toggle_game_menu`, the Inventory key's
    /// `open_inventory_menu`, and the Close button's
    /// `resume_from_game_menu`) each funnel through
    /// [`App::end_native_page_sessions`]. It runs
    /// [`App::leave_open_dialogue`] and so [`App::leave_dialogue_page`]
    /// for either surface (the native page, or since #6666 the dialogue
    /// movie), and closes an open mod configuration page (#7548) — all sampled before the
    /// visibility flip. Static by necessity (the paths need a live window + UI);
    /// same convention as the cinematic purge's wiring pin.
    #[test]
    fn every_native_page_leave_path_routes_through_the_shared_teardown() {
        let src = include_str!("main.rs");
        // Split on this module's own name, not the first #[cfg(test)] —
        // main.rs carries earlier test-only markers above the call sites.
        let production = src
            .split("mod dialogue_page_leave_tests")
            .next()
            .expect("this module still exists");
        assert_eq!(
            production.matches("Self::leave_dialogue_page(&self.world, native || movie);").count(),
            1,
            "leave_open_dialogue runs the shared teardown for either surface"
        );
        let teardown = production
            .split("fn end_native_page_sessions(&mut self) {")
            .nth(1)
            .and_then(|rest| rest.split("\n    }\n").next())
            .expect("the shared teardown exists");
        for step in [
            "self.leave_open_dialogue();",
            "crate::barter::end_barter(&mut self.world);",
            "crate::crafting::end_crafting(&self.world);",
            "crate::mcm_page::leave(&self.world);",
        ] {
            assert!(teardown.contains(step), "the shared teardown runs {step}");
        }
        for path in ["toggle_game_menu", "open_inventory_menu", "resume_from_game_menu"] {
            let body = production
                .split(&format!("    fn {path}(&mut self) {{"))
                .nth(1)
                .and_then(|rest| rest.split("\n    }\n").next())
                .expect("the page-leave path exists");
            assert!(
                body.contains("        self.end_native_page_sessions();"),
                "{path} runs the shared teardown before its flip (#5409, #7548)"
            );
        }
    }
}

#[cfg(test)]
mod early_info_tests {
    use super::early_info;
    use std::ffi::OsStr;

    #[test]
    fn version_and_help_answer_without_starting_the_engine() {
        for flag in ["--version", "-V"] {
            let text = early_info(Some(OsStr::new(flag))).expect("a version line");
            assert!(text.starts_with("byroredux "), "{text}");
            assert_eq!(text.lines().count(), 1, "one line, scriptable: {text}");
        }
        for flag in ["--help", "-h"] {
            let text = early_info(Some(OsStr::new(flag))).expect("usage text");
            assert!(text.contains("Usage: byroredux"), "{text}");
        }
    }

    /// Everything else is the engine's own business: a path, a flag, no
    /// argument at all, or the `texture-upscale` subcommand.
    #[test]
    fn other_arguments_are_left_to_the_engine() {
        assert_eq!(early_info(None), None);
        for arg in ["mesh.nif", "--esm", "--cell", "texture-upscale", "--versions"] {
            assert_eq!(early_info(Some(OsStr::new(arg))), None, "{arg}");
        }
    }
}
