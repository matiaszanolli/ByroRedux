//! Aggregates CPU / RAM / VRAM / GPU pass-time metrics into
//! [`MetricsSnapshot`] at a fixed cadence (2 Hz default).
//!
//! The system is registered in the Late stage. It returns immediately
//! when called inside the throttle window, so per-frame overhead is a
//! single resource read + compare. On the sample tick it walks the
//! sysinfo `System` (one `/proc` traversal on Linux, one snapshot
//! enumeration on Windows) and the gpu-allocator block list (cheap
//! O(blocks) iteration), so the cost is bounded.
//!
//! Why a resource, not a thread-local: rayon-scheduled systems can
//! land on any thread in the pool, and sysinfo's CPU reading needs the
//! prior tick to compute the delta. A thread-local would reset CPU% to
//! zero whenever the scheduler moved the system to a fresh worker
//! thread. The resource keeps the state pinned to the world.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use byroredux_core::ecs::{
    CpuFrameTimings, MetricsSnapshot, Resource, SchedulerSystemTimings, SkinCoverageStats,
    TotalTime, World,
};
use byroredux_renderer::vulkan::allocator::{AllocatorResource, GpuMemoryBudget};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// Default 2 Hz cadence. Tuned so the debug UI updates fast enough to
/// read like a live dashboard without burning CPU on per-frame
/// `/proc` walks. Operators wanting tighter / looser sampling can
/// adjust by editing this constant — the system has no runtime config
/// hook today because there's no use case yet.
const SAMPLE_PERIOD_SECS: f32 = 0.5;

/// Persistent state for the metrics sampler. Held in the world as a
/// resource so the cross-frame `sysinfo::System` retains the prior CPU
/// sample needed to compute `%`-since-last-tick.
pub struct MetricsState {
    sys: Mutex<System>,
    nvml: Mutex<Option<NvmlSampler>>,
    pid: Option<Pid>,
    last_sample_secs: f32,
}

struct NvmlSampler {
    nvml: nvml_wrapper::Nvml,
    device_index: u32,
}

#[derive(Default, Clone, Copy)]
struct NvidiaSample {
    gpu_busy_pct: Option<f32>,
    memory_busy_pct: Option<f32>,
    vram_used_bytes: Option<u64>,
    vram_total_bytes: Option<u64>,
}

impl Resource for MetricsState {}

impl MetricsState {
    pub fn new() -> Self {
        Self {
            sys: Mutex::new(System::new()),
            nvml: Mutex::new(None),
            // PID lookup is infallible on every supported OS; the
            // `Option` is sysinfo's idiom, not a real failure mode.
            pid: sysinfo::get_current_pid().ok(),
            last_sample_secs: f32::NEG_INFINITY,
        }
    }

    /// Match NVML telemetry to the physical device selected by Vulkan.
    /// Exact model-name matching avoids reporting another NVIDIA adapter on
    /// hybrid or multi-GPU systems. Unsupported devices fail closed.
    pub fn configure_nvidia_monitor(&self, vendor_id: u32, vulkan_device_name: &str) {
        const NVIDIA_VENDOR_ID: u32 = 0x10DE;
        if vendor_id != NVIDIA_VENDOR_ID {
            *self.nvml.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        }

        let result = (|| -> Result<NvmlSampler, String> {
            let nvml = nvml_wrapper::Nvml::init().map_err(|e| e.to_string())?;
            let device_count = nvml.device_count().map_err(|e| e.to_string())?;
            let mut matches = Vec::new();
            for index in 0..device_count {
                let device = nvml.device_by_index(index).map_err(|e| e.to_string())?;
                let name = device.name().map_err(|e| e.to_string())?;
                if name.trim().eq_ignore_ascii_case(vulkan_device_name.trim()) {
                    matches.push(index);
                }
            }
            match matches.as_slice() {
                [device_index] => Ok(NvmlSampler {
                    nvml,
                    device_index: *device_index,
                }),
                [] => Err(format!(
                    "no NVIDIA device matched Vulkan device '{vulkan_device_name}'"
                )),
                _ => Err(format!(
                    "multiple NVIDIA devices matched Vulkan device '{vulkan_device_name}'"
                )),
            }
        })();

        let mut sampler = self.nvml.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(value) => {
                log::info!("NVML GPU telemetry enabled for '{vulkan_device_name}'");
                *sampler = Some(value);
            }
            Err(error) => {
                log::info!("NVML GPU telemetry unavailable: {error}");
                *sampler = None;
            }
        }
    }

    fn sample_nvidia_monitor(&self) -> Option<NvidiaSample> {
        let sampler = self.nvml.lock().unwrap_or_else(|e| e.into_inner());
        let sampler = sampler.as_ref()?;
        let device = sampler.nvml.device_by_index(sampler.device_index).ok()?;
        let utilization = device.utilization_rates().ok();
        let memory = device.memory_info().ok();
        Some(NvidiaSample {
            gpu_busy_pct: utilization.as_ref().map(|rates| rates.gpu as f32),
            memory_busy_pct: utilization.as_ref().map(|rates| rates.memory as f32),
            vram_used_bytes: memory.as_ref().map(|info| info.used),
            vram_total_bytes: memory.as_ref().map(|info| info.total),
        })
    }
}

impl Default for MetricsState {
    fn default() -> Self {
        Self::new()
    }
}

/// Gate a GPU bracket's millisecond reading on whether it actually ran
/// this snapshot cycle — `None` when it didn't (or GPU timestamps are
/// unavailable at all), distinct from `Some(0.0)`, a bracket that
/// genuinely completed sub-microsecond. Pulled out of
/// `metrics_sample_system`'s per-pass `gpu_pass_ms.insert` calls so the
/// gating logic is unit-testable without a `World`. #2513 / REN-D20-NEW-03.
fn gpu_bracket_ms(ms: f32, active: bool) -> Option<f32> {
    active.then_some(ms)
}

/// Late-stage system: refresh the host/GPU metrics resources at the
/// throttle cadence.
pub fn metrics_sample_system(world: &World, _dt: f32) {
    let now_secs = world.resource::<TotalTime>().0;

    // Throttle: acquire MetricsState mutably, gate, then collect the
    // sysinfo readings inside the same write scope so the lock window
    // covers exactly one `refresh + read` pair.
    let (cpu_pct, ram_used_b, ram_total_b, process_ram_b, nvidia_metrics) = {
        let mut state = world.resource_mut::<MetricsState>();
        if now_secs - state.last_sample_secs < SAMPLE_PERIOD_SECS {
            return;
        }
        state.last_sample_secs = now_secs;
        let pid = state.pid;
        // #2398 — deliberate deviation from the #466 fail-fast lock-poison
        // doctrine the ECS layer applies to storages/resources. This lock
        // guards a `sysinfo::System` handle whose only consumer is the
        // diagnostics overlay / `byro-dbg`: a torn CPU or RAM reading is a
        // wrong number on a debug panel, while re-panicking here would take
        // the render loop down for a metric nothing simulates against.
        // Losing the overlay is the worse failure, so recover and carry on.
        let mut sys = state.sys.lock().unwrap_or_else(|e| e.into_inner());
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let cpu = sys.global_cpu_usage();
        let ram_used = sys.used_memory();
        let ram_total = sys.total_memory();
        let proc_ram = if let Some(pid) = pid {
            // Memory is the only process figure read, so refresh only it.
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing().with_memory(),
            );
            sys.process(pid).map(|p| p.memory()).unwrap_or(0)
        } else {
            0
        };
        drop(sys);
        let nvidia_metrics = state.sample_nvidia_monitor();
        (cpu, ram_used, ram_total, proc_ram, nvidia_metrics)
    };

    let (vram_used_b, vram_reserved_b) =
        if let Some(alloc_res) = world.try_resource::<AllocatorResource>() {
            // #2398 — same diagnostics-only rationale as `state.sys` above.
            // `generate_report()` reads gpu-allocator's own bookkeeping; a
            // report taken while another thread panicked mid-update yields a
            // stale or torn VRAM figure on the overlay, never a GPU
            // operation. The allocator itself is not mutated here.
            let alloc = alloc_res.0.lock().unwrap_or_else(|e| e.into_inner());
            let report = alloc.generate_report();
            // gpu-allocator 0.28: `total_reserved_bytes` →
            // `total_capacity_bytes` (same semantics).
            (report.total_allocated_bytes, report.total_capacity_bytes)
        } else {
            (0, 0)
        };

    let vram_budget_b = world
        .try_resource::<GpuMemoryBudget>()
        .map(|b| b.total_vram_bytes)
        .unwrap_or(0);
    let (vulkan_heap_used_mb, vulkan_heap_budget_mb) = world
        .try_resource::<GpuMemoryBudget>()
        .and_then(|budget| {
            Some((
                budget.live_heap_usage_bytes?,
                budget.live_heap_budget_bytes?,
            ))
        })
        .map(|(usage, budget)| (Some(usage / (1024 * 1024)), Some(budget / (1024 * 1024))))
        .unwrap_or((None, None));

    let mut gpu_pass_ms: BTreeMap<String, Option<f32>> = BTreeMap::new();
    if let Some(cov) = world.try_resource::<SkinCoverageStats>() {
        // Order in the BTreeMap is alphabetical — the UI renders
        // the rows in that order, which roughly groups related
        // passes (e.g. `skin*` together). Adding the four
        // debug-UI-Phase-6 brackets surfaces the main-render
        // pathology the 540 ms / 1 FPS report flagged.
        //
        // #2513 / REN-D20-NEW-03 — `None` when the bracket's own
        // `*_active` flag says it didn't run this cycle, so the debug UI
        // can render "n/a" instead of an indistinguishable `0.000 ms`.
        gpu_pass_ms.insert(
            "bloom".to_string(),
            gpu_bracket_ms(cov.gpu_bloom_ms, cov.gpu_bloom_active),
        );
        gpu_pass_ms.insert(
            "caustic_splat".to_string(),
            gpu_bracket_ms(cov.gpu_caustic_splat_ms, cov.gpu_caustic_splat_active),
        );
        gpu_pass_ms.insert(
            "cluster_cull".to_string(),
            gpu_bracket_ms(cov.gpu_cluster_cull_ms, cov.gpu_cluster_cull_active),
        );
        gpu_pass_ms.insert(
            "composite".to_string(),
            gpu_bracket_ms(cov.gpu_composite_ms, cov.gpu_composite_active),
        );
        gpu_pass_ms.insert(
            "main_render".to_string(),
            gpu_bracket_ms(cov.gpu_main_render_ms, cov.gpu_main_render_active),
        );
        gpu_pass_ms.insert(
            "depth_history_copy".to_string(),
            gpu_bracket_ms(
                cov.gpu_depth_history_copy_ms,
                cov.gpu_depth_history_copy_active,
            ),
        );
        gpu_pass_ms.insert(
            "skin".to_string(),
            gpu_bracket_ms(cov.gpu_skin_dispatch_ms, cov.gpu_skin_dispatch_active),
        );
        gpu_pass_ms.insert(
            "skin_palette".to_string(),
            gpu_bracket_ms(cov.gpu_skin_palette_ms, cov.gpu_skin_palette_active),
        );
        gpu_pass_ms.insert(
            "skin_blas_refit".to_string(),
            gpu_bracket_ms(cov.gpu_skin_blas_refit_ms, cov.gpu_skin_blas_refit_active),
        );
        gpu_pass_ms.insert(
            "ssao".to_string(),
            gpu_bracket_ms(cov.gpu_ssao_ms, cov.gpu_ssao_active),
        );
        gpu_pass_ms.insert(
            "svgf".to_string(),
            gpu_bracket_ms(cov.gpu_svgf_ms, cov.gpu_svgf_active),
        );
        gpu_pass_ms.insert(
            "spatial_stage".to_string(),
            gpu_bracket_ms(cov.gpu_spatial_stage_ms, cov.gpu_spatial_stage_active),
        );
        gpu_pass_ms.insert(
            "fire_candidates".to_string(),
            gpu_bracket_ms(cov.gpu_fire_candidates_ms, cov.gpu_fire_candidates_active),
        );
        gpu_pass_ms.insert(
            "taa".to_string(),
            gpu_bracket_ms(cov.gpu_taa_ms, cov.gpu_taa_active),
        );
        gpu_pass_ms.insert(
            "tlas_build".to_string(),
            gpu_bracket_ms(cov.gpu_tlas_build_ms, cov.gpu_tlas_build_active),
        );
        gpu_pass_ms.insert(
            "presentation".to_string(),
            gpu_bracket_ms(cov.gpu_presentation_ms, cov.gpu_presentation_active),
        );
        gpu_pass_ms.insert(
            "upscale".to_string(),
            gpu_bracket_ms(cov.gpu_upscale_ms, cov.gpu_upscale_active),
        );
        gpu_pass_ms.insert(
            "volumetrics".to_string(),
            gpu_bracket_ms(cov.gpu_volumetrics_ms, cov.gpu_volumetrics_active),
        );
        gpu_pass_ms.insert(
            "sky_cube".to_string(),
            gpu_bracket_ms(cov.gpu_sky_cube_ms, cov.gpu_sky_cube_active),
        );
        gpu_pass_ms.insert(
            "groundcover_scatter".to_string(),
            gpu_bracket_ms(
                cov.gpu_groundcover_scatter_ms,
                cov.gpu_groundcover_scatter_active,
            ),
        );
        gpu_pass_ms.insert(
            "exposure_meter".to_string(),
            gpu_bracket_ms(cov.gpu_exposure_meter_ms, cov.gpu_exposure_meter_active),
        );
        gpu_pass_ms.insert(
            "groundcover_models".to_string(),
            gpu_bracket_ms(cov.gpu_groundcover_models_ms, cov.gpu_groundcover_models_active),
        );
        gpu_pass_ms.insert(
            "volumetrics_inject".to_string(),
            gpu_bracket_ms(cov.gpu_volumetrics_inject_ms, cov.gpu_volumetrics_inject_active),
        );
        gpu_pass_ms.insert(
            "volumetrics_integrate".to_string(),
            gpu_bracket_ms(cov.gpu_volumetrics_integrate_ms, cov.gpu_volumetrics_integrate_active),
        );
        gpu_pass_ms.insert(
            "volumetrics_local_sim".to_string(),
            gpu_bracket_ms(cov.gpu_volumetrics_local_sim_ms, cov.gpu_volumetrics_local_sim_active),
        );
        gpu_pass_ms.insert(
            "shadow_filter".to_string(),
            gpu_bracket_ms(cov.gpu_shadow_filter_ms, cov.gpu_shadow_filter_active),
        );
        gpu_pass_ms.insert(
            "cloud_shadow".to_string(),
            gpu_bracket_ms(cov.gpu_cloud_shadow_ms, cov.gpu_cloud_shadow_active),
        );
        gpu_pass_ms.insert(
            "far_sun".to_string(),
            gpu_bracket_ms(cov.gpu_far_sun_ms, cov.gpu_far_sun_active),
        );
        gpu_pass_ms.insert(
            "cache_update".to_string(),
            gpu_bracket_ms(cov.gpu_cache_update_ms, cov.gpu_cache_update_active),
        );
        gpu_pass_ms.insert(
            "cache_resolve".to_string(),
            gpu_bracket_ms(cov.gpu_cache_resolve_ms, cov.gpu_cache_resolve_active),
        );
        gpu_pass_ms.insert(
            "terrain_patch".to_string(),
            gpu_bracket_ms(cov.gpu_terrain_patch_ms, cov.gpu_terrain_patch_active),
        );
        gpu_pass_ms.insert(
            "terrain_patch_blas".to_string(),
            gpu_bracket_ms(cov.gpu_terrain_patch_blas_ms, cov.gpu_terrain_patch_blas_active),
        );
    }

    let mut cpu_pass_ms: BTreeMap<String, f32> = BTreeMap::new();
    if let Some(cpu) = world.try_resource::<CpuFrameTimings>() {
        // Names match the `FrameTimings` field names so a reader
        // can grep one term across both the bench output and the
        // overlay panel. The atw_* phases are sequential siblings; atw_post
        // contains render_one_frame. between_frames measures the preceding
        // gap outside render_one_frame, not the complete about_to_wait call.
        cpu_pass_ms.insert("acquire".to_string(), cpu.acquire_ms);
        cpu_pass_ms.insert("atw_post".to_string(), cpu.atw_post_ms);
        cpu_pass_ms.insert("atw_pre".to_string(), cpu.atw_pre_ms);
        cpu_pass_ms.insert("atw_scheduler".to_string(), cpu.atw_scheduler_ms);
        cpu_pass_ms.insert("between_frames".to_string(), cpu.between_frames_ms);
        cpu_pass_ms.insert("cmd_record".to_string(), cpu.cmd_record_ms);
        cpu_pass_ms.insert("fence_wait".to_string(), cpu.fence_wait_ms);
        cpu_pass_ms.insert("rof_draw_call".to_string(), cpu.rof_draw_call_ms);
        cpu_pass_ms.insert("rof_post_draw".to_string(), cpu.rof_post_draw_ms);
        cpu_pass_ms.insert("rof_pre_draw".to_string(), cpu.rof_pre_draw_ms);
        cpu_pass_ms.insert("ssbo_build".to_string(), cpu.ssbo_build_ms);
        cpu_pass_ms.insert("pipeline_compile".to_string(), cpu.pipeline_compile_ms);
        cpu_pass_ms.insert("parameter_upload".to_string(), cpu.parameter_upload_ms);
        cpu_pass_ms.insert("fog_cluster".to_string(), cpu.fog_cluster_ms);
        cpu_pass_ms.insert("post_present".to_string(), cpu.post_present_ms);
        // #3467 — exported so a bench run can chart the rebuild slice that
        // `GEOMETRY_REBUILD_CHUNK_BYTES` is supposed to bound.
        cpu_pass_ms.insert("geometry_rebuild".to_string(), cpu.geometry_rebuild_ms);
        cpu_pass_ms.insert("submit_present".to_string(), cpu.submit_present_ms);
        cpu_pass_ms.insert("tlas_build".to_string(), cpu.tlas_build_ms);
    }

    let sampled_at_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // Phase 11 — top-N system timings. Cloning the whole list is
    // fine; the scheduler caps it at the registered system count
    // (~39 today) so this is a few hundred bytes. The scheduler keeps
    // the names borrowed (`&'static str`) to stay allocation-free on
    // the per-frame path, so the `String` conversion happens here
    // instead — at this sampler's ≤ 2 Hz cadence, not per frame
    // (#2166). Empty when the tracker was never armed (no debug
    // overlay opened and no `BYRO_PROFILE`).
    let top_systems_ms: Vec<(String, f32)> = world
        .try_resource::<SchedulerSystemTimings>()
        .map(|t| {
            t.systems
                .iter()
                .map(|&(name, ms)| (name.to_string(), ms))
                .collect()
        })
        .unwrap_or_default();

    // `BYRO_PROFILE=1` logs the per-system wall-time breakdown at the
    // metrics cadence (~2 Hz) — the scheduler already collects it for the
    // egui debug-UI, but the overlay isn't readable from an offline
    // `--screenshot` capture. Env-gated so it's silent in normal runs.
    if std::env::var_os("BYRO_PROFILE").is_some() && !top_systems_ms.is_empty() {
        let top: Vec<String> = top_systems_ms
            .iter()
            .take(8)
            .map(|(name, ms)| format!("{name}={ms:.2}ms"))
            .collect();
        log::info!("sched top systems: {}", top.join("  "));
    }

    let mut snap = world.resource_mut::<MetricsSnapshot>();
    snap.sampled_at_secs = sampled_at_secs;
    snap.cpu_pct = cpu_pct;
    snap.ram_used_mb = ram_used_b / (1024 * 1024);
    snap.ram_total_mb = ram_total_b / (1024 * 1024);
    snap.process_ram_mb = process_ram_b / (1024 * 1024);
    snap.vram_used_mb = vram_used_b / (1024 * 1024);
    snap.vram_reserved_mb = vram_reserved_b / (1024 * 1024);
    snap.vram_budget_mb = vram_budget_b / (1024 * 1024);
    snap.gpu_busy_pct = nvidia_metrics.and_then(|sample| sample.gpu_busy_pct);
    snap.gpu_memory_busy_pct = nvidia_metrics.and_then(|sample| sample.memory_busy_pct);
    snap.driver_vram_used_mb = nvidia_metrics
        .and_then(|sample| sample.vram_used_bytes)
        .map(|bytes| bytes / (1024 * 1024));
    snap.driver_vram_total_mb = nvidia_metrics
        .and_then(|sample| sample.vram_total_bytes)
        .map(|bytes| bytes / (1024 * 1024));
    snap.vulkan_heap_used_mb = vulkan_heap_used_mb;
    snap.vulkan_heap_budget_mb = vulkan_heap_budget_mb;
    snap.gpu_pass_ms = gpu_pass_ms;
    snap.cpu_pass_ms = cpu_pass_ms;
    snap.top_systems_ms = top_systems_ms;
}

#[cfg(test)]
mod tests {
    use super::gpu_bracket_ms;

    /// Regression for #2513 / REN-D20-NEW-03: an inactive bracket must
    /// gate to `None`, not `Some(0.0)` — the two were indistinguishable
    /// at every consumer before this fix, even though #2278 had already
    /// landed the `*_active` flag needed to tell them apart.
    #[test]
    fn inactive_bracket_gates_to_none_not_zero() {
        assert_eq!(gpu_bracket_ms(0.0, false), None);
        assert_eq!(gpu_bracket_ms(1.184, false), None);
    }

    #[test]
    fn active_bracket_passes_its_ms_through_even_when_zero() {
        assert_eq!(gpu_bracket_ms(0.0, true), Some(0.0));
        assert_eq!(gpu_bracket_ms(1.184, true), Some(1.184));
    }
}
