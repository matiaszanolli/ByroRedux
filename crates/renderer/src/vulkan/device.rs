//! Physical device selection and logical device creation.

use anyhow::{Context, Result};
use ash::vk;
use std::ffi::CStr;

/// Holds the selected queue family indices.
#[derive(Debug, Clone, Copy)]
pub struct QueueFamilyIndices {
    pub graphics: u32,
    pub present: u32,
}

/// Runtime GPU capabilities detected during device creation.
///
/// `Default` (all-false / zero) is the "no capabilities" baseline — used by
/// gating-logic unit tests; the real device-creation path fully populates
/// every field.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeviceCapabilities {
    /// True if VK_KHR_acceleration_structure + VK_KHR_ray_query are available.
    ///
    /// Always `true` on a device this renderer runs on: the committed shader
    /// set makes RT mandatory (#3759), so `is_device_suitable` rejects any
    /// device without it and `create_logical_device` enables the RT
    /// extensions and features unconditionally. Kept — like
    /// `synchronization2_supported` — for diagnostics and the
    /// `rt_supported` telemetry lane, not as a gate: no renderer code path
    /// branches on it (#4894).
    pub ray_query_supported: bool,
    /// True if `VK_EXT_fragment_shader_interlock` is available and
    /// `fragmentShaderPixelInterlock` is enabled. Required for the
    /// deterministic ReSTIR reservoir claim (#7958): `triangle.frag`'s
    /// `main()` ends with an interlocked compare-and-store so overlapping
    /// fragments cannot leave a torn slot.
    pub fragment_shader_interlock_supported: bool,
    /// True if the physical device exposes `samplerAnisotropy` in
    /// `VkPhysicalDeviceFeatures`. Required to enable anisotropic
    /// filtering on the shared texture sampler. Universally available
    /// on desktop GPUs; we still guard it to be safe on SoCs.
    pub sampler_anisotropy_supported: bool,
    /// `maxSamplerAnisotropy` from `VkPhysicalDeviceLimits`, already
    /// clamped to our configured target (16×). Zero when
    /// `sampler_anisotropy_supported` is false.
    pub max_sampler_anisotropy: f32,
    /// Absolute `mipLodBias` limit accepted by `vkCreateSampler`, from
    /// `VkPhysicalDeviceLimits::maxSamplerLodBias`. FSR render-resolution
    /// presets request a negative material-texture bias; clamp against this
    /// value before rebuilding the bindless sampler set.
    pub max_sampler_lod_bias: f32,
    /// True if the physical device exposes `multiDrawIndirect` in
    /// `VkPhysicalDeviceFeatures`. Enables `vkCmdDrawIndexedIndirect`
    /// with `drawCount > 1` — one API call dispatches an arbitrary
    /// number of draws reading their parameters from an
    /// `INDIRECT_BUFFER`. Universally supported on desktop GPUs since
    /// Vulkan 1.0. The draw path uses it to collapse consecutive
    /// batches sharing `(pipeline_key, is_decal)` into a single
    /// command-buffer entry. See #309.
    pub multi_draw_indirect_supported: bool,
    /// True if the physical device exposes `drawIndirectFirstInstance` in
    /// `VkPhysicalDeviceFeatures`. Without it every
    /// `VkDrawIndexedIndirectCommand::firstInstance` must be 0
    /// (VUID-VkDrawIndexedIndirectCommand-firstInstance-00554), but the
    /// engine's indirect draws carry the batch's instance-SSBO index in
    /// `firstInstance` — `triangle.vert` reads it back as `gl_InstanceIndex` —
    /// so every batch after the first is non-zero. The batched draw path and
    /// the ground-cover model tier (whose GPU-emitted draws have no direct
    /// fallback) therefore need this feature; see
    /// [`DeviceCapabilities::indirect_draws_supported`]. #4827.
    pub draw_indirect_first_instance_supported: bool,
    /// True if the physical device exposes `fillModeNonSolid` in
    /// `VkPhysicalDeviceFeatures`. Required to bind a pipeline whose
    /// `polygon_mode` is `vk::PolygonMode::LINE` (wireframe). Universally
    /// available on desktop GPUs but missing on some mobile drivers.
    /// When false, the wireframe pipeline variants are not created
    /// and `NiWireframeProperty` meshes silently fall back to FILL —
    /// the audit at #869 noted Oblivion vanilla ships zero wireframe
    /// meshes, so the fallback is invisible to gameplay content.
    pub fill_mode_non_solid_supported: bool,
    /// `maxPerStageDescriptorUpdateAfterBindSampledImages` from
    /// `VkPhysicalDeviceDescriptorIndexingProperties` (Vulkan 1.2 core),
    /// already clamped to a sane ceiling. The `TextureRegistry` sizes its
    /// bindless array with this so we don't silently truncate on cells with
    /// many unique textures. Fixes the REN-MEM-C3 residency cliff (#425).
    pub max_bindless_sampled_images: u32,
    /// `minAccelerationStructureScratchOffsetAlignment` from
    /// `VkPhysicalDeviceAccelerationStructurePropertiesKHR`. Every BLAS /
    /// TLAS build's `scratch_data.device_address` must be a multiple of
    /// this value (typically 128 or 256 on desktop drivers, but the spec
    /// permits any power of two). `gpu-allocator` returns GpuOnly
    /// allocations at >= 256 B alignment on every desktop driver we've
    /// shipped against, so the constraint is currently met for free, but
    /// nothing in the allocator API guarantees it. The
    /// `debug_assert!(scratch_address % align == 0)` at every
    /// `cmd_build_acceleration_structures` call site catches a future
    /// driver that returns a smaller alignment than the AS spec needs.
    /// `1` when the driver reports zero. See #659 / #260 R-05.
    pub min_accel_struct_scratch_offset_alignment: u32,
    /// `VkPhysicalDeviceLimits::timestampPeriod` — nanoseconds per
    /// `vkCmdWriteTimestamp` tick on this device. Multiply the masked,
    /// wrap-aware tick delta by this value to get elapsed nanoseconds.
    /// Typically `1.0` on
    /// NVIDIA + AMD desktop drivers, `52.083...` on Intel Arc, but
    /// the spec only guarantees > 0. Used by the per-pass GPU timer
    /// (#1194 / PERF-DIM7-INSTR) — zero if `timestamp_supported`
    /// is false (host driver lacks query support entirely).
    pub timestamp_period_ns: f32,
    /// `timestampValidBits` for the selected graphics queue family. Vulkan
    /// timestamp values wrap at this width; `GpuPerFrameTimers` masks
    /// wrap-aware deltas with it. Zero disables timestamp queries.
    pub timestamp_valid_bits: u32,
    /// `timestampComputeAndGraphics` from `VkPhysicalDeviceLimits`, combined
    /// with a non-zero graphics-family `timestamp_valid_bits`.
    pub timestamp_supported: bool,
    /// `synchronization2` from `VkPhysicalDeviceVulkan13Features`.
    /// Required by the renderer: `PipelineStageFlags::NONE` (== 0) is
    /// only a legal stage-mask value in sync1 `vkCmdPipelineBarrier`
    /// calls when this feature is enabled (VUID-vkCmdPipelineBarrier-
    /// srcStageMask-4957). `is_device_suitable` rejects any GPU that
    /// doesn't expose it, so this field is always `true` at runtime.
    /// Kept in `DeviceCapabilities` for diagnostic logging only. #1437.
    pub synchronization2_supported: bool,
    /// `hostQueryReset` from `VkPhysicalDeviceVulkan12Features`. Enables
    /// the host-side `vkResetQueryPool` (no command buffer). Two
    /// independent consumers need it: the BLAS-compaction path
    /// (`blas_static.rs`, RT-only) and the per-pass GPU timers
    /// (`gpu_timers.rs`, #1194 — RT-*independent*). It was previously
    /// gated on `ray_query_supported`, which silently broke the timer
    /// path on a timestamp-capable but RT-less GPU (the feature was
    /// disabled yet `GpuPerFrameTimers::new` still called
    /// `reset_query_pool` → VUID-vkResetQueryPool-None-02665). We now
    /// probe and enable it on its own merits (#1478 / REN-D23-NEW-01).
    /// Vulkan 1.2 core; universally available on every RT-capable
    /// desktop GPU, so the BLAS-compaction path is unaffected.
    pub host_query_reset_supported: bool,
    /// Whether `pipelineStatisticsQuery` is supported. It is enabled only
    /// in opt-in profiling runs because query instrumentation can perturb
    /// rendering performance.
    pub pipeline_statistics_query_supported: bool,
    /// True if the physical device advertises `VK_KHR_shader_float16_int8`
    /// *and* the `shaderFloat16` feature.
    ///
    /// Load-bearing for FSR. FidelityFX SDK 1.1.4's Vulkan backend decides
    /// whether to compile FP16 shader permutations by calling
    /// `vkEnumerateDeviceExtensionProperties` on the **physical** device
    /// (`ffx_vk.cpp` `GetDeviceCapabilitiesVK`) — despite the comment there
    /// reading "check if extensions are enabled", it inspects what the device
    /// *supports*, not what this engine *enabled*. So if the device advertises
    /// FP16 and `create_logical_device` fails to enable `shaderFloat16`, the
    /// SDK still dispatches FP16 shaders against a device where the feature is
    /// off, which is undefined behaviour rather than a clean error.
    ///
    /// `create_logical_device` therefore enables `shaderFloat16` whenever this
    /// is true, and asserts the pairing at startup so the coupling cannot be
    /// broken silently.
    pub shader_float16_supported: bool,
    /// `VK_EXT_memory_budget` exposes a live per-heap usage / budget
    /// pair via `vkGetPhysicalDeviceMemoryProperties2` chained with
    /// `VkPhysicalDeviceMemoryBudgetPropertiesEXT`. Without it, the
    /// debug-UI's "VRAM usage" line has to fall back to
    /// `gpu_allocator::generate_report` (which reports our own
    /// allocations, not the driver's view including swapchain images
    /// plus descriptor pools plus every other Vulkan-internal residency
    /// cost). Universally supported on shipped desktop drivers since
    /// 2018; the gate exists so device creation doesn't fail when a
    /// SoC / software rasteriser doesn't advertise it.
    pub memory_budget_supported: bool,
}

/// Physical-device feature bits the renderer cannot run without, as reported
/// by one `vkGetPhysicalDeviceFeatures2` chain.
struct RequiredFeatureProbe<'a> {
    core: &'a vk::PhysicalDeviceFeatures,
    vulkan12: &'a vk::PhysicalDeviceVulkan12Features<'a>,
    vulkan13: &'a vk::PhysicalDeviceVulkan13Features<'a>,
    acceleration_structure: &'a vk::PhysicalDeviceAccelerationStructureFeaturesKHR<'a>,
    ray_query: &'a vk::PhysicalDeviceRayQueryFeaturesKHR<'a>,
    fragment_shader_interlock: &'a vk::PhysicalDeviceFragmentShaderInterlockFeaturesEXT<'a>,
}

/// Every feature bit `create_logical_device` enables unconditionally, by its
/// Vulkan name, that this device does NOT support. Empty means the device can
/// be created. #4895 — the suitability check used to probe only extension
/// presence plus `shaderInt64` / `synchronization2`, so a device missing any
/// other force-enabled bit failed at `vkCreateDevice` instead of being
/// skipped for the next candidate. This list and the `(true)` enables in
/// `create_logical_device` must stay in lockstep
/// (`required_features_match_the_unconditional_enables` pins it).
///
/// - `shaderInt64`: the committed geometry, water, UI and caustic modules
///   mirror `GpuInstance::skinned_vertex_address` as a `uint64_t`, which
///   emits the SPIR-V `Int64` capability even in stages that never
///   dereference it (VUID-VkShaderModuleCreateInfo-pCode-08740).
/// - `independentBlend`: the alpha-blend and UI pipelines use per-attachment
///   blend states.
/// - `fragmentStoresAndAtomics`: `atomicAdd` on the ray-budget SSBO in the
///   fragment shader (VUID-RuntimeSpirv-NonWritable-06340).
/// - `textureCompressionBC`: every shipped Bethesda texture is BC1/3/5/7;
///   without it every DDS `vkCreateImage` fails.
/// - the descriptor-indexing bits: the bindless texture arrays.
/// - `bufferDeviceAddress`: RT acceleration structures and `triangle.vert`'s
///   `PhysicalStorageBufferAddresses` capability.
/// - `synchronization2`: `PipelineStageFlags::NONE` in sync1 barriers
///   (VUID-vkCmdPipelineBarrier-srcStageMask-4957, #1437).
/// - `accelerationStructure` / `rayQuery`: the committed `RayQueryKHR`
///   modules (#3759).
fn missing_required_features(probe: &RequiredFeatureProbe) -> Vec<&'static str> {
    let on = |bit: vk::Bool32| bit == vk::TRUE;
    [
        ("shaderInt64", on(probe.core.shader_int64)),
        ("independentBlend", on(probe.core.independent_blend)),
        (
            "fragmentStoresAndAtomics",
            on(probe.core.fragment_stores_and_atomics),
        ),
        ("textureCompressionBC", on(probe.core.texture_compression_bc)),
        (
            "runtimeDescriptorArray",
            on(probe.vulkan12.runtime_descriptor_array),
        ),
        (
            "descriptorBindingPartiallyBound",
            on(probe.vulkan12.descriptor_binding_partially_bound),
        ),
        (
            "descriptorBindingSampledImageUpdateAfterBind",
            on(probe.vulkan12.descriptor_binding_sampled_image_update_after_bind),
        ),
        (
            "shaderSampledImageArrayNonUniformIndexing",
            on(probe.vulkan12.shader_sampled_image_array_non_uniform_indexing),
        ),
        ("bufferDeviceAddress", on(probe.vulkan12.buffer_device_address)),
        ("synchronization2", on(probe.vulkan13.synchronization2)),
        (
            "accelerationStructure",
            on(probe.acceleration_structure.acceleration_structure),
        ),
        ("rayQuery", on(probe.ray_query.ray_query)),
        (
            "fragmentShaderPixelInterlock",
            on(probe.fragment_shader_interlock.fragment_shader_pixel_interlock),
        ),
    ]
    .into_iter()
    .filter_map(|(name, supported)| (!supported).then_some(name))
    .collect()
}

impl DeviceCapabilities {
    /// Whether the per-pass GPU timers (`gpu_timers.rs`) can run on this
    /// device. BOTH gates are required and independent of ray-query support:
    /// `timestamp_supported` for `vkCmdWriteTimestamp`, and
    /// `host_query_reset_supported` because the timer's `new()` /
    /// `read_and_reset()` use the host-side `vkResetQueryPool` (no command
    /// buffer). `host_query_reset` was historically gated on RT support, so a
    /// timestamp-capable but RT-less GPU reached `reset_query_pool` with the
    /// feature disabled (VUID-vkResetQueryPool-None-02665). This predicate is
    /// the single source of truth for that gate. See #1478 / #1636.
    pub fn gpu_timers_supported(&self) -> bool {
        self.timestamp_supported && self.timestamp_valid_bits > 0 && self.host_query_reset_supported
    }

    /// Shared gate for logical-device feature enablement and the optional
    /// opaque fragment-invocation query pool.
    pub fn fragment_invocation_query_enabled(&self) -> bool {
        self.fragment_invocation_query_enabled_for(std::env::var_os("BYRO_PROFILE").is_some())
    }

    fn fragment_invocation_query_enabled_for(&self, profiling: bool) -> bool {
        self.pipeline_statistics_query_supported && self.gpu_timers_supported() && profiling
    }

    /// Whether the engine's indirect-draw paths may be used on this device.
    /// BOTH features are required: `multiDrawIndirect` (a single
    /// `vkCmdDrawIndexedIndirect` with `drawCount > 1`) and
    /// `drawIndirectFirstInstance` (a non-zero `firstInstance` inside the
    /// indirect commands — every batch after the first carries its
    /// instance-SSBO index there). Enabling only the former leaves every
    /// non-first batch in violation of
    /// VUID-VkDrawIndexedIndirectCommand-firstInstance-00554. When this is
    /// false the batched path falls back to direct `cmd_draw_indexed` calls,
    /// which take `firstInstance` as a plain argument and need no feature,
    /// and the ground-cover model tier (GPU-emitted indirect draws, no direct
    /// fallback) is not created. #4827.
    pub fn indirect_draws_supported(&self) -> bool {
        self.multi_draw_indirect_supported && self.draw_indirect_first_instance_supported
    }
}

/// Sum of `VkMemoryHeap.size` across every `DEVICE_LOCAL` heap exposed
/// by the physical device — approximates total VRAM. Used as the
/// denominator in budget computations (BLAS residency cap, memory-
/// usage warn threshold). See #505.
///
/// Note: `heap.size` is the heap's *capacity*, not the driver's
/// *free* figure. `VK_EXT_memory_budget` gives a more accurate live
/// budget but is still an extension (not core); heap size is a
/// stable upper bound and works uniformly across all Vulkan 1.0+
/// drivers.
pub fn total_device_local_bytes(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> vk::DeviceSize {
    // SAFETY: `get_physical_device_memory_properties` has no preconditions
    // beyond a valid physical device handle, which the caller holds through
    // the `VulkanContext` construction chain.
    let mem_props = unsafe { instance.get_physical_device_memory_properties(physical_device) };
    mem_props.memory_heaps[..mem_props.memory_heap_count as usize]
        .iter()
        .filter(|heap| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
        .map(|heap| heap.size)
        .sum()
}

/// Size of the *smallest* `DEVICE_LOCAL` heap. On systems with a
/// discrete + integrated GPU exposed through the same Vulkan device
/// (rare but possible in hybrid laptops), this is the tighter of the
/// two — running an allocator to that heap's limit fails first.
/// Returns 0 when no `DEVICE_LOCAL` heap exists.
pub fn smallest_device_local_heap_bytes(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> vk::DeviceSize {
    let mem_props = unsafe {
        // SAFETY: `instance` is the live Vulkan instance and `physical_device`
        // was enumerated from it; the query has no preconditions beyond a valid
        // handle and writes only into the returned properties struct.
        instance.get_physical_device_memory_properties(physical_device)
    };
    mem_props.memory_heaps[..mem_props.memory_heap_count as usize]
        .iter()
        .filter(|heap| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
        .map(|heap| heap.size)
        .min()
        .unwrap_or(0)
}

/// Size of the DEVICE_LOCAL heap selected for a buffer's Vulkan memory
/// requirements. The first compatible memory type mirrors gpu-allocator's
/// `MemoryLocation::GpuOnly` selection, so callers budget the heap that will
/// actually back the allocation instead of guessing from unrelated heaps.
pub fn device_local_heap_bytes_for_memory_type_bits(
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    memory_type_bits: u32,
) -> Option<vk::DeviceSize> {
    mem_props.memory_types[..mem_props.memory_type_count as usize]
        .iter()
        .enumerate()
        .find(|(index, memory_type)| {
            memory_type_bits & (1u32 << index) != 0
                && memory_type
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .and_then(|(_, memory_type)| {
            mem_props
                .memory_heaps
                .get(memory_type.heap_index as usize)
                .map(|heap| heap.size)
        })
}

/// Required device extensions (always needed).
const REQUIRED_EXTENSIONS: &[&CStr] = &[ash::khr::swapchain::NAME];

/// RT extensions. Mandatory since #3759: the committed shader set declares
/// `RayQueryKHR`, so `is_device_suitable` rejects a device lacking any of
/// these and `create_logical_device` always enables them.
const RT_EXTENSIONS: &[&CStr] = &[
    ash::khr::acceleration_structure::NAME,
    ash::khr::ray_query::NAME,
    ash::khr::deferred_host_operations::NAME,
];

/// Fragment shader interlock extension. Mandatory since #7958: `triangle.frag`
/// ends `main()` with an interlocked compare-and-store for the ReSTIR
/// reservoir claim, so overlapping fragments cannot leave a torn slot.
const INTERLOCK_EXTENSIONS: &[&CStr] = &[ash::ext::fragment_shader_interlock::NAME];

/// Extensions inspected by the FidelityFX Vulkan backend.
///
/// FidelityFX SDK 1.1.4 enumerates the *physical* device rather than the
/// logical-device extension list when it chooses shader permutations and
/// optional backend paths. Enable every advertised extension it recognizes so
/// those choices match the device we actually create. Core-promoted feature
/// bits are enabled separately in the Vulkan 1.2/1.3 feature chain below.
const FFX_OPTIONAL_EXTENSIONS: &[&CStr] = &[
    ash::ext::subgroup_size_control::NAME,
    ash::khr::shader_float16_int8::NAME,
    ash::khr::dedicated_allocation::NAME,
    ash::khr::get_memory_requirements2::NAME,
    ash::amd::device_coherent_memory::NAME,
    ash::amd::buffer_marker::NAME,
    ash::khr::synchronization2::NAME,
    ash::ext::descriptor_indexing::NAME,
];

fn has_device_extension(available: &[vk::ExtensionProperties], name: &CStr) -> bool {
    available.iter().any(|ext| {
        // #5273 — ash's bounded accessor scans the fixed array, so a
        // non-conforming (non-terminated) driver name cannot read past it.
        ext.extension_name_as_c_str().unwrap_or_default() == name
    })
}

/// Preference key for otherwise-suitable physical devices. Device type is the
/// primary policy: a discrete GPU always outranks every non-discrete device,
/// regardless of reported heap size. Device-local memory only breaks ties
/// between devices of the same type.
fn device_preference_key(
    device_type: vk::PhysicalDeviceType,
    device_local_bytes: vk::DeviceSize,
) -> (u8, vk::DeviceSize) {
    let type_priority = match device_type {
        vk::PhysicalDeviceType::DISCRETE_GPU => 4,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 3,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
        vk::PhysicalDeviceType::OTHER => 1,
        vk::PhysicalDeviceType::CPU => 0,
        _ => 1,
    };
    (type_priority, device_local_bytes)
}

/// A CPU Vulkan implementation can expose the extensions required by our
/// shaders, but it cannot execute the renderer's RT-heavy frame within a
/// playable memory or latency budget. Integrated GPUs remain supported: their
/// DEVICE_LOCAL heap is system memory, but their work is hardware accelerated.
fn is_hardware_render_device(device_type: vk::PhysicalDeviceType) -> bool {
    // #4596 — opt-in CPU-device admission for the headless validation lane:
    // lavapipe is a CPU device, so the lavapipe boot can never pick a device
    // without this. Production keeps the rejection (a CPU implementation
    // cannot run the RT-heavy frame within a playable budget).
    if std::env::var_os("BYRO_ALLOW_CPU_VULKAN_DEVICE").is_some() {
        return true;
    }
    device_type != vk::PhysicalDeviceType::CPU
}

struct PhysicalDeviceCandidate {
    device: vk::PhysicalDevice,
    indices: QueueFamilyIndices,
    caps: DeviceCapabilities,
    properties: vk::PhysicalDeviceProperties,
    device_local_bytes: vk::DeviceSize,
    preference: (u8, vk::DeviceSize),
}

/// Picks a suitable physical device that supports our required extensions
/// and has graphics + present queue families for the given surface. Among
/// suitable devices, discrete GPUs are always preferred.
pub fn pick_physical_device(
    instance: &ash::Instance,
    surface_loader: &ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
) -> Result<(vk::PhysicalDevice, QueueFamilyIndices, DeviceCapabilities)> {
    let devices = unsafe {
        // SAFETY: `instance` is the live Vulkan instance; enumeration writes
        // only into the returned Vec of device handles.
        instance
            .enumerate_physical_devices()
            .context("Failed to enumerate physical devices")?
    };

    if devices.is_empty() {
        anyhow::bail!("No Vulkan-capable GPU found");
    }

    let mut selected: Option<PhysicalDeviceCandidate> = None;
    for &device in &devices {
        let properties = unsafe {
            // SAFETY: `instance` is live and `device` was enumerated from it
            // above; the query writes only into the returned properties struct.
            instance.get_physical_device_properties(device)
        };
        if !is_hardware_render_device(properties.device_type) {
            // #5273/#5120 — ash's bounded `device_name_as_c_str()` over the
            // fixed array, not an unbounded `CStr::from_ptr`.
            log::warn!(
                "Rejecting Vulkan CPU device {:?}: software ray tracing would consume system RAM and is not playable",
                properties.device_name_as_c_str().unwrap_or_default(),
            );
            continue;
        }
        if let Some((indices, caps)) =
            is_device_suitable(instance, surface_loader, surface, device)?
        {
            let device_local_bytes = total_device_local_bytes(instance, device);
            let preference = device_preference_key(properties.device_type, device_local_bytes);
            let name = properties.device_name_as_c_str().unwrap_or_default();
            log::info!(
                "Suitable GPU: {:?} ({:?}, {} MiB device-local, ray query: {}, sync2: {})",
                name,
                properties.device_type,
                device_local_bytes / (1024 * 1024),
                caps.ray_query_supported,
                caps.synchronization2_supported,
            );

            let candidate = PhysicalDeviceCandidate {
                device,
                indices,
                caps,
                properties,
                device_local_bytes,
                preference,
            };
            if selected
                .as_ref()
                .is_none_or(|current| candidate.preference > current.preference)
            {
                selected = Some(candidate);
            }
        }
    }

    let Some(selected) = selected else {
        anyhow::bail!(
            "No suitable GPU found (need graphics + present queues, swapchain support, \
             the feature bits logged per rejected device above (shaderInt64, BC \
             textures, descriptor indexing, bufferDeviceAddress, synchronization2, \
             …), and VK_KHR_ray_query + \
             VK_KHR_acceleration_structure + VK_KHR_deferred_host_operations — the \
             committed shader set declares RayQueryKHR and \
             PhysicalStorageBufferAddresses, so RT is mandatory, not optional. \
             RTX 20-series / RDNA2 / Arc or newer required; software Vulkan CPU \
             devices are intentionally rejected)"
        );
    };

    let name = selected
        .properties
        .device_name_as_c_str()
        .unwrap_or_default();
    log::info!(
        "Selected GPU: {:?} ({:?}, {} MiB device-local, ray query: {}, sync2: {})",
        name,
        selected.properties.device_type,
        selected.device_local_bytes / (1024 * 1024),
        selected.caps.ray_query_supported,
        selected.caps.synchronization2_supported,
    );

    Ok((selected.device, selected.indices, selected.caps))
}

fn is_device_suitable(
    instance: &ash::Instance,
    surface_loader: &ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
    device: vk::PhysicalDevice,
) -> Result<Option<(QueueFamilyIndices, DeviceCapabilities)>> {
    let available_extensions = unsafe {
        // SAFETY: `instance` is live and `device` was enumerated from it; the
        // query writes only into the returned Vec of extension properties.
        instance
            .enumerate_device_extension_properties(device)
            .context("Failed to enumerate device extensions")?
    };

    let has_extension = |name: &CStr| has_device_extension(&available_extensions, name);

    // Check required extensions.
    for required in REQUIRED_EXTENSIONS {
        if !has_extension(required) {
            return Ok(None);
        }
    }

    // Check the RT extensions. Despite `RT_EXTENSIONS`' historical
    // "optional" framing, these are load-bearing for the shader set this
    // renderer actually ships (#3759).
    let ray_query_supported = RT_EXTENSIONS.iter().all(|ext| has_extension(ext));
    // The committed shader modules declare `RayQueryKHR` (`triangle.frag`,
    // `water.frag`, `caustic_splat.comp`, `volumetrics_inject.comp`) and
    // `PhysicalStorageBufferAddresses` (`triangle.vert`, `triangle.frag`,
    // `skin_vertices.comp`). Per the Vulkan SPIR-V environment appendix those
    // require `VkPhysicalDeviceRayQueryFeaturesKHR::rayQuery` and
    // `VkPhysicalDeviceVulkan12Features::bufferDeviceAddress` to be ENABLED,
    // and `create_logical_device` withholds both when this flag is false — so
    // an RT-less device cannot legally create them
    // (VUID-VkShaderModuleCreateInfo-pCode-08740). Identical reasoning, and
    // identical shape, to the `shaderInt64` rejection below.
    //
    // #1561 fixed only the `water.frag` half of this, by gating
    // `WaterPipeline` on the flag. The MAIN geometry pipeline is created
    // unconditionally in `context::init`, and `triangle.vert` carries
    // `PhysicalStorageBufferAddresses` even though it has no ray query at
    // all — so there was no partial-render fallback to preserve: the whole
    // main pass was illegal on such a device. Rejecting here is what makes
    // `init.rs`'s "RT is mandatory" comment true.
    //
    // #4894 removed the downstream `ray_query_supported == false` branches
    // (`accel_manager`, `skin_compute`, `skin_palette`, `groundcover`,
    // `water`, the rt-disabled descriptor-layout permutation, the
    // `buffer_device_address` gating) this rejection had made unreachable.
    if !ray_query_supported {
        return Ok(None);
    }

    // Check the fragment shader interlock extension. Mandatory since #7958:
    // `triangle.frag` ends `main()` with an interlocked compare-and-store for
    // the ReSTIR reservoir claim, so overlapping fragments cannot leave a torn
    // slot.
    let fragment_shader_interlock_supported =
        INTERLOCK_EXTENSIONS.iter().all(|ext| has_extension(ext));
    if !fragment_shader_interlock_supported {
        return Ok(None);
    }

    // Optional `VK_EXT_memory_budget`. Live per-heap usage / budget
    // for the debug-UI VRAM panel — without it we fall back to
    // `gpu_allocator::generate_report` which only sees our own
    // allocations, not the driver's full residency view.
    let memory_budget_supported = has_extension(ash::ext::memory_budget::NAME);

    // Query core features + limits.
    let features = unsafe {
        // SAFETY: `instance` is live and `device` was enumerated from it; the
        // query writes only into the returned features struct.
        instance.get_physical_device_features(device)
    };
    let properties = unsafe {
        // SAFETY: `instance` is live and `device` was enumerated from it; the
        // query writes only into the returned properties struct.
        instance.get_physical_device_properties(device)
    };
    let sampler_anisotropy_supported = features.sampler_anisotropy == vk::TRUE;
    // Cap at 16× — the point of diminishing returns on every modern
    // GPU, and the common "16x AF" preset players expect.
    let max_sampler_anisotropy = if sampler_anisotropy_supported {
        properties.limits.max_sampler_anisotropy.min(16.0)
    } else {
        0.0
    };
    let multi_draw_indirect_supported = features.multi_draw_indirect == vk::TRUE;
    let draw_indirect_first_instance_supported = features.draw_indirect_first_instance == vk::TRUE;
    let fill_mode_non_solid_supported = features.fill_mode_non_solid == vk::TRUE;

    // One `vkGetPhysicalDeviceFeatures2` round-trip for every feature bit
    // `create_logical_device` force-enables (#4895) — see
    // `missing_required_features` — plus the optional
    // `VkPhysicalDeviceVulkan12Features.hostQueryReset`, needed (decoupled
    // from RT) by the GPU timer path (#1478 / REN-D23-NEW-01). The two KHR
    // feature structs are legal to chain: the RT extensions defining them
    // were confirmed present above.
    let mut vulkan12_features = vk::PhysicalDeviceVulkan12Features::default();
    let mut vulkan13_features = vk::PhysicalDeviceVulkan13Features::default();
    let mut accel_features = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default();
    let mut ray_query_features = vk::PhysicalDeviceRayQueryFeaturesKHR::default();
    let mut fragment_shader_interlock_features =
        vk::PhysicalDeviceFragmentShaderInterlockFeaturesEXT::default();
    let mut features2 = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut vulkan12_features)
        .push_next(&mut vulkan13_features)
        .push_next(&mut accel_features)
        .push_next(&mut ray_query_features)
        .push_next(&mut fragment_shader_interlock_features);
    unsafe {
        // SAFETY: `instance` is live and `device` was enumerated from it;
        // `features2` and the four feature structs it chains via pNext are
        // stack-local and outlive this call, which writes only into them.
        instance.get_physical_device_features2(device, &mut features2);
    }
    let missing = missing_required_features(&RequiredFeatureProbe {
        core: &features,
        vulkan12: &vulkan12_features,
        vulkan13: &vulkan13_features,
        acceleration_structure: &accel_features,
        ray_query: &ray_query_features,
        fragment_shader_interlock: &fragment_shader_interlock_features,
    });
    if !missing.is_empty() {
        // #5273/#5120 — bounded accessor; the unbounded from_ptr form this
        // block added in #4895 read past `properties` on a non-conforming
        // driver name.
        log::warn!(
            "Rejecting GPU {:?}: missing required Vulkan features {missing:?}",
            properties.device_name_as_c_str().unwrap_or_default(),
        );
        return Ok(None);
    }
    let synchronization2_supported = vulkan13_features.synchronization2 == vk::TRUE;
    let host_query_reset_supported = vulkan12_features.host_query_reset == vk::TRUE;
    // Both limbs matter: the SDK keys its FP16 permutation off the extension
    // being advertised, and the feature bit is what makes enabling it legal.
    let shader_float16_supported = vulkan12_features.shader_float16 == vk::TRUE
        && has_device_extension(&available_extensions, ash::khr::shader_float16_int8::NAME);

    // Query descriptor indexing properties for the UPDATE_AFTER_BIND bindless
    // array ceiling. Vulkan 1.2 core exposes this via the pNext chain on
    // `vkGetPhysicalDeviceProperties2`. Falls back to the plain
    // `maxPerStageDescriptorSampledImages` limit on older drivers — still
    // vastly larger than the hardcoded 1024 we were using before (#425).
    //
    // Same `vkGetPhysicalDeviceProperties2` call also pulls
    // `VkPhysicalDeviceAccelerationStructurePropertiesKHR` so the BLAS /
    // TLAS scratch alignment requirement is available without a second
    // round-trip. The AS struct is only meaningful when the RT extensions
    // are present; we still chain it unconditionally because Vulkan
    // tolerates pNext entries the driver doesn't recognise (returns
    // zero-initialised), and reading zero out lets us default to a
    // trivial alignment of 1 when RT is unsupported (#659).
    let mut indexing_props = vk::PhysicalDeviceDescriptorIndexingProperties::default();
    let mut accel_props = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
    let mut props2 = vk::PhysicalDeviceProperties2::default()
        .push_next(&mut indexing_props)
        .push_next(&mut accel_props);
    unsafe {
        // SAFETY: `instance` is live and `device` was enumerated from it;
        // `props2` and the `indexing_props` / `accel_props` structs it chains
        // via pNext are stack-local and outlive this call, which writes only
        // into them.
        instance.get_physical_device_properties2(device, &mut props2);
    }
    // 65535 is a u16 ceiling — it dates back to the pre-#992 `R16_UINT`
    // mesh_id encoding where the per-pixel instance index couldn't
    // address more than this. Post-#992 the mesh_id is `R32_UINT` and
    // `MAX_INSTANCES = 0x40000`, but the bindless texture array sized
    // at 65535 still has plenty of headroom for the worst observed
    // cell's unique-texture count (~10K). Bumping this further pays
    // descriptor-set rebuild cost without any observable win, so it
    // stays at the historical value pending a future pass that
    // actually needs more bindless textures.
    const BINDLESS_CEILING: u32 = 65535;
    let reported_limit =
        if indexing_props.max_per_stage_descriptor_update_after_bind_sampled_images > 0 {
            indexing_props.max_per_stage_descriptor_update_after_bind_sampled_images
        } else {
            properties.limits.max_per_stage_descriptor_sampled_images
        };
    let max_bindless_sampled_images = reported_limit.min(BINDLESS_CEILING);

    // AS scratch alignment. When the driver reports zero (spec violation,
    // but cheap to handle), fall back to 1 (trivial — every address is a
    // multiple of 1): the assert can't catch what the driver lied about,
    // and crashing on init is worse than letting the build run.
    let min_accel_struct_scratch_offset_alignment = if accel_props
        .min_acceleration_structure_scratch_offset_alignment
        > 0
    {
        accel_props.min_acceleration_structure_scratch_offset_alignment
    } else {
        1
    };

    // Find queue families.
    let queue_families = unsafe {
        // SAFETY: `instance` is live and `device` was enumerated from it; the
        // query writes only into the returned Vec of queue-family properties.
        instance.get_physical_device_queue_family_properties(device)
    };

    let mut graphics = None;
    let mut present = None;

    for (i, family) in queue_families.iter().enumerate() {
        let i = i as u32;

        if family.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
            graphics = Some(i);
        }

        let present_support = unsafe {
            // SAFETY: `surface_loader` wraps the live instance; `device` was
            // enumerated from it, `surface` was created against it, and `i` is a
            // valid queue-family index bounded by `queue_families.len()`. The
            // query writes only into the returned support flag.
            surface_loader
                .get_physical_device_surface_support(device, i, surface)
                .unwrap_or(false)
        };

        if present_support {
            present = Some(i);
        }

        if graphics.is_some() && present.is_some() {
            break;
        }
    }

    match (graphics, present) {
        (Some(g), Some(p)) => {
            let timestamp_valid_bits = queue_families
                .get(g as usize)
                .map_or(0, |family| family.timestamp_valid_bits);
            Ok(Some((
                QueueFamilyIndices {
                    graphics: g,
                    present: p,
                },
                DeviceCapabilities {
                    ray_query_supported,
                    sampler_anisotropy_supported,
                    max_sampler_anisotropy,
                    max_sampler_lod_bias: properties.limits.max_sampler_lod_bias,
                    multi_draw_indirect_supported,
                    draw_indirect_first_instance_supported,
                    fill_mode_non_solid_supported,
                    max_bindless_sampled_images,
                    min_accel_struct_scratch_offset_alignment,
                    // #1194 / #4868 — timestamps wrap at the selected queue
                    // family's `timestamp_valid_bits`; the timer applies this
                    // mask when computing each bracket delta.
                    timestamp_period_ns: properties.limits.timestamp_period,
                    timestamp_valid_bits,
                    timestamp_supported:
                        properties.limits.timestamp_compute_and_graphics == vk::TRUE
                            && timestamp_valid_bits > 0,
                    synchronization2_supported,
                    host_query_reset_supported,
                    pipeline_statistics_query_supported: features.pipeline_statistics_query
                        == vk::TRUE,
                    shader_float16_supported,
                    memory_budget_supported,
                    fragment_shader_interlock_supported,
                },
            )))
        }
        _ => Ok(None),
    }
}

/// Creates a logical device with graphics and present queues.
/// Enables the mandatory RT extensions and features unconditionally —
/// `is_device_suitable` has already rejected any device lacking them.
pub fn create_logical_device(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    indices: QueueFamilyIndices,
    caps: &DeviceCapabilities,
) -> Result<(ash::Device, vk::Queue, vk::Queue)> {
    let unique_families: Vec<u32> = if indices.graphics == indices.present {
        vec![indices.graphics]
    } else {
        vec![indices.graphics, indices.present]
    };

    let queue_priorities = [1.0_f32];
    let queue_create_infos: Vec<vk::DeviceQueueCreateInfo> = unique_families
        .iter()
        .map(|&family| {
            vk::DeviceQueueCreateInfo::default()
                .queue_family_index(family)
                .queue_priorities(&queue_priorities)
        })
        .collect();

    // Enable only the features we actually need. Anisotropic filtering
    // is gated behind a device-features toggle (see issue #136).
    // Independent blend: required because the alpha-blend and UI pipelines
    // use different blend states per color attachment (HDR blends, G-buffer
    // attachments overwrite). Without this feature the validation layer
    // rejects any pipeline where pAttachments[i] != pAttachments[0].
    let mut device_features = vk::PhysicalDeviceFeatures::default()
        .sampler_anisotropy(caps.sampler_anisotropy_supported)
        // Every unconditional `(true)` below is a hard requirement that
        // `missing_required_features` has already verified on this device
        // (#4895) — BC because every shipped Bethesda texture is BC-family,
        // shaderInt64 for the shared GpuInstance uint64_t device address.
        .texture_compression_bc(true)
        .shader_int64(true)
        .independent_blend(true)
        // #309 — `vkCmdDrawIndexedIndirect` with drawCount > 1
        // collapses the per-batch `cmd_draw_indexed` loop into one API
        // call per pipeline group. Universally supported on desktop
        // GPUs since Vulkan 1.0 and the fallback path (the
        // pre-#309 per-batch loop) kicks in if the device doesn't
        // expose it.
        .multi_draw_indirect(caps.multi_draw_indirect_supported)
        // #4827 — every batch after the first carries its instance-SSBO
        // index as `VkDrawIndexedIndirectCommand::firstInstance`, which is
        // only legal with this feature (VUID-VkDrawIndexedIndirectCommand-
        // firstInstance-00554). Enabled whenever the device exposes it;
        // `DeviceCapabilities::indirect_draws_supported` requires both bits
        // and routes every indirect consumer to its fallback otherwise.
        .draw_indirect_first_instance(caps.draw_indirect_first_instance_supported)
        // #869 — enables `vk::PolygonMode::LINE` so wireframe pipeline
        // variants can be created. Silently downgrades to FILL when
        // the device doesn't expose it (mobile / some compute-only
        // GPUs); Oblivion vanilla ships zero wireframe meshes so the
        // fallback is invisible to gameplay content.
        .fill_mode_non_solid(caps.fill_mode_non_solid_supported)
        // Required for atomicAdd on the ray budget SSBO (binding 11) in
        // the fragment shader. Universally available on desktop Vulkan 1.0
        // GPUs; the RT mipmap system won't compile pipelines without it.
        // VUID-RuntimeSpirv-NonWritable-06340.
        .fragment_stores_and_atomics(true);
    device_features =
        device_features.pipeline_statistics_query(caps.fragment_invocation_query_enabled());

    // Build extension list: required + RT (mandatory, #3759) + fragment
    // shader interlock (mandatory, #7958) + optional FidelityFX facilities.
    let mut extensions: Vec<*const i8> = REQUIRED_EXTENSIONS
        .iter()
        .chain(RT_EXTENSIONS)
        .chain(INTERLOCK_EXTENSIONS)
        .map(|e| e.as_ptr())
        .collect();
    if caps.memory_budget_supported {
        extensions.push(ash::ext::memory_budget::NAME.as_ptr());
        log::info!("Enabling VK_EXT_memory_budget for live VRAM usage queries");
    }

    let available_extensions = unsafe {
        // SAFETY: `instance` is live and `physical_device` was enumerated from
        // it; the query writes only into the returned extension-properties Vec.
        instance
            .enumerate_device_extension_properties(physical_device)
            .context("Failed to enumerate FidelityFX device extensions")?
    };
    let mut enabled_ffx_extensions = 0;
    for extension in FFX_OPTIONAL_EXTENSIONS {
        if has_device_extension(&available_extensions, extension) {
            extensions.push(extension.as_ptr());
            enabled_ffx_extensions += 1;
        }
    }

    // FidelityFX's capability query also reads these physical-device feature
    // bits before choosing FP16 shaders, non-uniform storage-buffer access,
    // and wave64 pipelines. Mirror every supported bit into the logical
    // device. The AMD coherent-memory feature is extension-specific, so only
    // put that structure in the query/create chains when the extension exists.
    let coherent_memory_extension = has_device_extension(
        &available_extensions,
        ash::amd::device_coherent_memory::NAME,
    );
    let mut supported_vulkan12_features = vk::PhysicalDeviceVulkan12Features::default();
    let mut supported_vulkan13_features = vk::PhysicalDeviceVulkan13Features::default();
    let mut supported_coherent_memory = vk::PhysicalDeviceCoherentMemoryFeaturesAMD::default();
    let mut supported_features2 = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut supported_vulkan12_features)
        .push_next(&mut supported_vulkan13_features);
    if coherent_memory_extension {
        supported_features2 = supported_features2.push_next(&mut supported_coherent_memory);
    }
    unsafe {
        // SAFETY: the physical device belongs to this live instance and every
        // pNext structure is stack-local and outlives the feature query.
        instance.get_physical_device_features2(physical_device, &mut supported_features2);
    }
    // FidelityFX's Vulkan shader blobs use the Int16 SPIR-V capability even
    // when FP16 arithmetic is disabled. Mirror the physical-device bit into
    // the core feature set so those modules are legal to create.
    device_features.shader_int16 = supported_features2.features.shader_int16;

    // Feature chain (pNext): Vulkan 1.2 features.
    // - buffer_device_address: required for RT acceleration structures AND by
    //   `triangle.vert`'s `PhysicalStorageBufferAddresses` capability, which
    //   has no ray query in it at all.
    // - descriptor_indexing features: required for bindless texture arrays.
    //   These are Vulkan 1.2 core (no extension needed), universally available
    //   on desktop GPUs that support Vulkan 1.2+.
    //
    // #2383(2) — enabled unconditionally. It used to be gated on
    // `caps.ray_query_supported`, which is `true` at every call that reaches
    // here (the suitability rejection above), so the gate selected `true` and
    // merely read as though an RT-less device were supported. It was reported
    // from outside the project as a bug for exactly that reason, against a
    // fork that had removed the RT requirement — where the same line really
    // does disable a Vulkan 1.2 core feature the main pass needs. Same
    // treatment as `shader_int64(true)` above, and for the same reason:
    // suitability owns the decision (`missing_required_features`, #4895), so
    // this reads as the unconditional requirement it is.
    let mut vulkan12_features = vk::PhysicalDeviceVulkan12Features::default()
        .buffer_device_address(true)
        .shader_sampled_image_array_non_uniform_indexing(true)
        .runtime_descriptor_array(true)
        .descriptor_binding_partially_bound(true)
        .descriptor_binding_sampled_image_update_after_bind(true)
        // FidelityFX chooses its FP16 permutation and storage-buffer
        // descriptor indexing from physical-device capabilities. See
        // `DeviceCapabilities::shader_float16_supported` for why the FP16
        // limb is load-bearing rather than an optimization.
        .descriptor_indexing(supported_vulkan12_features.descriptor_indexing == vk::TRUE)
        .shader_float16(supported_vulkan12_features.shader_float16 == vk::TRUE)
        .shader_storage_buffer_array_non_uniform_indexing(
            supported_vulkan12_features.shader_storage_buffer_array_non_uniform_indexing
                == vk::TRUE,
        )
        // Host-side `vkResetQueryPool`. Two consumers: the BLAS-compaction
        // path (`blas_static.rs`, RT-only) AND the per-pass GPU timers
        // (`gpu_timers.rs`, #1194 — RT-independent). It was previously
        // gated on `ray_query_supported`, which left the feature disabled
        // on a timestamp-capable but RT-less GPU while the timer path still
        // issued `reset_query_pool` (VUID-vkResetQueryPool-None-02665,
        // #1478 / REN-D23-NEW-01). Enable it on its own probed support so
        // both consumers are correct; `GpuPerFrameTimers::new` gates on the
        // same flag so it self-disables on a device that lacks it.
        .host_query_reset(caps.host_query_reset_supported);

    // The FSR backend picks FP16 shader permutations off the *physical*
    // device, so a device that advertises FP16 while this chain leaves
    // `shaderFloat16` disabled would run FP16 code with the feature off —
    // undefined behaviour, and silent. Assert the pairing here so a future
    // edit to the chain above fails loudly at startup instead.
    let shader_float16_enabled = supported_vulkan12_features.shader_float16 == vk::TRUE;
    debug_assert!(
        !caps.shader_float16_supported || shader_float16_enabled,
        "device advertises FP16 (so the FSR backend will compile FP16 permutations) \
         but this device chain left shaderFloat16 disabled"
    );
    if caps.shader_float16_supported {
        log::debug!("shaderFloat16 enabled — FSR will use its FP16 shader permutations");
    } else {
        log::debug!("shaderFloat16 unavailable — FSR will use its FP32 shader permutations");
    }

    let mut accel_features =
        vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default().acceleration_structure(true);

    let mut ray_query_features = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);

    let mut fragment_shader_interlock_features =
        vk::PhysicalDeviceFragmentShaderInterlockFeaturesEXT::default()
            .fragment_shader_pixel_interlock(true);

    // Vulkan 1.3 core feature chain. `synchronization2` is required
    // (#1437) — `is_device_suitable` already rejected any GPU without
    // it, so this is always `true`. The feature makes
    // `PipelineStageFlags::NONE` a legal stage-mask in sync1
    // `vkCmdPipelineBarrier` calls (bloom, SSAO, caustic, texture,
    // volumetrics all use NONE as the "no prior writes" form since
    // #1160 / #949 / #1100 / #1121 / #1122).
    let mut vulkan13_features = vk::PhysicalDeviceVulkan13Features::default()
        .synchronization2(true)
        // FidelityFX requests a required subgroup size for wave64 shader
        // permutations when the physical device advertises it.
        .subgroup_size_control(supported_vulkan13_features.subgroup_size_control == vk::TRUE)
        .compute_full_subgroups(supported_vulkan13_features.compute_full_subgroups == vk::TRUE);

    let mut coherent_memory_features = vk::PhysicalDeviceCoherentMemoryFeaturesAMD::default()
        .device_coherent_memory(supported_coherent_memory.device_coherent_memory == vk::TRUE);

    // Always push Vulkan 1.2 + 1.3 + the mandatory RT features. The
    // AMD coherent-memory structure is only pushed when its extension is
    // available.
    let mut create_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_create_infos)
        .enabled_features(&device_features)
        .enabled_extension_names(&extensions)
        .push_next(&mut vulkan12_features)
        .push_next(&mut vulkan13_features)
        .push_next(&mut accel_features)
        .push_next(&mut ray_query_features)
        .push_next(&mut fragment_shader_interlock_features);
    if coherent_memory_extension {
        create_info = create_info.push_next(&mut coherent_memory_features);
    }

    let device = unsafe {
        // SAFETY: `instance` is live and `physical_device` was enumerated from
        // it; `create_info` and everything it borrows — the `queue_create_infos`
        // slice, the `extensions` name-pointer slice, and the pNext feature
        // structs — are stack-local and outlive this call.
        instance
            .create_device(physical_device, &create_info, None)
            .context("Failed to create logical device")?
    };

    // #1759 / TD7-002 — `buffer::aligned_flush_range` rounds non-coherent
    // host-visible flush ranges up to a hardcoded `NON_COHERENT_ATOM_SIZE`
    // (256) instead of the device-reported `nonCoherentAtomSize`. 256 is a
    // conservative upper bound — every known GPU reports <= 256 (typically
    // 64) — so over-aligning is safe. But a device reporting a LARGER atom
    // size would make every flush under-align and silently corrupt the
    // mapped range (VUID-VkMappedMemoryRange-size-01390). Pin the
    // assumption at device-create time so such an exotic device trips here
    // in debug builds rather than producing invisible GPU corruption. The
    // query is `cfg(debug_assertions)`-gated so it costs nothing — and
    // leaves no unused binding — in release. Promote to real
    // `PhysicalDeviceLimits` plumbing if this ever fires.
    #[cfg(debug_assertions)]
    {
        let atom = unsafe {
            // SAFETY: `instance` is live and `physical_device` was enumerated
            // from it; the query writes only into the returned properties struct.
            instance.get_physical_device_properties(physical_device)
        }
        .limits
        .non_coherent_atom_size;
        debug_assert!(
            atom <= super::buffer::NON_COHERENT_ATOM_SIZE,
            "device reports nonCoherentAtomSize={atom} > the {} the flush \
             path aligns to; flushes would under-align. Plumb \
             PhysicalDeviceLimits into buffer::aligned_flush_range. \
             See buffer.rs NON_COHERENT_ATOM_SIZE / #1759.",
            super::buffer::NON_COHERENT_ATOM_SIZE,
        );
    }

    let graphics_queue = unsafe {
        // SAFETY: `device` was just created above with a queue-create-info for
        // `indices.graphics`, so queue index 0 of that family is guaranteed to
        // exist.
        device.get_device_queue(indices.graphics, 0)
    };
    let present_queue = unsafe {
        // SAFETY: `device` was just created above with a queue-create-info for
        // `indices.present`, so queue index 0 of that family is guaranteed to
        // exist.
        device.get_device_queue(indices.present, 0)
    };

    log::info!(
        "Logical device created (graphics queue family: {}, present: {}, sync2: {}, FidelityFX extensions: {})",
        indices.graphics,
        indices.present,
        caps.synchronization2_supported,
        enabled_ffx_extensions,
    );

    Ok((device, graphics_queue, present_queue))
}

#[cfg(test)]
mod caps_tests {
    use super::{
        DeviceCapabilities, RequiredFeatureProbe, device_preference_key,
        is_hardware_render_device, missing_required_features,
    };
    use ash::vk;

    #[test]
    fn discrete_gpu_outranks_integrated_regardless_of_reported_memory() {
        let discrete = device_preference_key(vk::PhysicalDeviceType::DISCRETE_GPU, 1);
        let integrated = device_preference_key(vk::PhysicalDeviceType::INTEGRATED_GPU, u64::MAX);
        assert!(discrete > integrated);
    }

    #[test]
    fn same_type_prefers_more_device_local_memory() {
        let smaller =
            device_preference_key(vk::PhysicalDeviceType::DISCRETE_GPU, 4 * 1024 * 1024 * 1024);
        let larger =
            device_preference_key(vk::PhysicalDeviceType::DISCRETE_GPU, 8 * 1024 * 1024 * 1024);
        assert!(larger > smaller);
    }

    #[test]
    fn non_discrete_fallback_order_is_stable() {
        let key = |device_type| device_preference_key(device_type, 0);
        assert!(
            key(vk::PhysicalDeviceType::INTEGRATED_GPU) > key(vk::PhysicalDeviceType::VIRTUAL_GPU)
        );
        assert!(key(vk::PhysicalDeviceType::VIRTUAL_GPU) > key(vk::PhysicalDeviceType::OTHER));
        assert!(key(vk::PhysicalDeviceType::OTHER) > key(vk::PhysicalDeviceType::CPU));
    }

    #[test]
    fn software_cpu_device_is_rejected_but_integrated_gpu_is_allowed() {
        assert!(!is_hardware_render_device(vk::PhysicalDeviceType::CPU));
        assert!(is_hardware_render_device(
            vk::PhysicalDeviceType::INTEGRATED_GPU
        ));
    }

    /// Names every bit a fully-empty device lacks — i.e. the whole required
    /// set, in `missing_required_features`' order.
    fn all_required_feature_names() -> Vec<&'static str> {
        missing_required_features(&RequiredFeatureProbe {
            core: &vk::PhysicalDeviceFeatures::default(),
            vulkan12: &vk::PhysicalDeviceVulkan12Features::default(),
            vulkan13: &vk::PhysicalDeviceVulkan13Features::default(),
            acceleration_structure: &vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default(),
            ray_query: &vk::PhysicalDeviceRayQueryFeaturesKHR::default(),
            fragment_shader_interlock: &vk::PhysicalDeviceFragmentShaderInterlockFeaturesEXT::default(),
        })
    }

    /// #4895 — a device exposing every required bit passes; dropping any
    /// single one names exactly that bit. The checked-in shader modules
    /// declare `OpCapability Int64` (the shared GpuInstance mirror's 64-bit
    /// device address), so `shaderInt64` is among them
    /// (VUID-VkShaderModuleCreateInfo-pCode-08740), and BC is a requirement,
    /// not an optional capability: every shipped Bethesda texture is BC.
    #[test]
    fn required_features_reject_each_missing_bit() {
        let core = vk::PhysicalDeviceFeatures::default()
            .shader_int64(true)
            .independent_blend(true)
            .fragment_stores_and_atomics(true)
            .texture_compression_bc(true);
        let vulkan12 = vk::PhysicalDeviceVulkan12Features::default()
            .runtime_descriptor_array(true)
            .descriptor_binding_partially_bound(true)
            .descriptor_binding_sampled_image_update_after_bind(true)
            .shader_sampled_image_array_non_uniform_indexing(true)
            .buffer_device_address(true);
        let vulkan13 = vk::PhysicalDeviceVulkan13Features::default().synchronization2(true);
        let accel =
            vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default().acceleration_structure(true);
        let ray_query = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
        let fragment_shader_interlock =
            vk::PhysicalDeviceFragmentShaderInterlockFeaturesEXT::default()
                .fragment_shader_pixel_interlock(true);
        let full = RequiredFeatureProbe {
            core: &core,
            vulkan12: &vulkan12,
            vulkan13: &vulkan13,
            acceleration_structure: &accel,
            ray_query: &ray_query,
            fragment_shader_interlock: &fragment_shader_interlock,
        };
        assert!(missing_required_features(&full).is_empty());

        let no_int64 = core.shader_int64(false);
        assert_eq!(
            missing_required_features(&RequiredFeatureProbe {
                core: &no_int64,
                ..full
            }),
            ["shaderInt64"]
        );
        let no_bc = core.texture_compression_bc(false);
        assert_eq!(
            missing_required_features(&RequiredFeatureProbe {
                core: &no_bc,
                ..full
            }),
            ["textureCompressionBC"]
        );
        let no_bda = vulkan12.buffer_device_address(false);
        assert_eq!(
            missing_required_features(&RequiredFeatureProbe {
                vulkan12: &no_bda,
                ..full
            }),
            ["bufferDeviceAddress"]
        );
        let no_sync2 = vulkan13.synchronization2(false);
        assert_eq!(
            missing_required_features(&RequiredFeatureProbe {
                vulkan13: &no_sync2,
                ..full
            }),
            ["synchronization2"]
        );
        let no_ray_query = ray_query.ray_query(false);
        assert_eq!(
            missing_required_features(&RequiredFeatureProbe {
                ray_query: &no_ray_query,
                ..full
            }),
            ["rayQuery"]
        );
        let no_interlock = fragment_shader_interlock.fragment_shader_pixel_interlock(false);
        assert_eq!(
            missing_required_features(&RequiredFeatureProbe {
                fragment_shader_interlock: &no_interlock,
                ..full
            }),
            ["fragmentShaderPixelInterlock"]
        );
        assert_eq!(all_required_feature_names().len(), 13);
    }

    /// #5273 — every `device_name` / `extension_name` read in this file
    /// goes through ash's bounded `*_as_c_str()` accessors
    /// (`CStr::from_bytes_until_nul` over the fixed array), never an
    /// unbounded `CStr::from_ptr` whose soundness rests on the driver
    /// NUL-terminating the name. #5120 set that spelling on the bin side;
    /// #5273 brought the renderer's four device-name blocks (and the
    /// extension-name comparison) in line. Scanned over production text —
    /// this test's own message names the banned call.
    #[test]
    fn device_names_read_through_bounded_accessors() {
        let production = crate::source_scan::production_text(include_str!("device.rs"));
        let banned = format!("{}{}", "CStr::from", "_ptr(");
        assert!(
            !production.contains(&banned),
            "use properties.device_name_as_c_str() / ext.extension_name_as_c_str() \
             instead — the unbounded form reads past `properties` on a \
             non-conforming driver name (#5273/#5120)"
        );
        // #5717 — the same fixed-array driver strings are read the same
        // way one file over (instance.rs validation layers) and in the
        // launcher preflight, which runs on arbitrary machines before
        // the engine. A from_ptr in either reads past the properties
        // struct on a non-conforming driver.
        let instance = crate::source_scan::production_text_or_whole(include_str!("instance.rs"));
        for (name, source) in [("device.rs", &production), ("instance.rs", &instance)] {
            assert!(
                !source.contains(&banned),
                "{name}: use ash's *_as_c_str() bounded accessors instead \
                 of an unbounded CStr::from_ptr (#5273/#5717)"
            );
        }
        let preflight = std::fs::read_to_string(format!(
            "{}/../../tools/byro-launcher/src/preflight.rs",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("launcher preflight source");
        assert!(
            !preflight.contains(&banned),
            "preflight.rs: use ash's *_as_c_str() bounded accessors instead \
             of an unbounded CStr::from_ptr (#5717)"
        );
    }

    /// #4895 — every feature `create_logical_device` enables with a literal
    /// `(true)` must be probed by `missing_required_features`, and nothing
    /// probed may go un-enabled. Otherwise a device lacking the bit is
    /// accepted and fails at `vkCreateDevice` instead of being skipped for
    /// the next candidate — the asymmetry this issue fixed. Pinned by source
    /// inspection: the enables live in builder chains a unit test cannot
    /// observe without a device.
    #[test]
    fn required_features_match_the_unconditional_enables() {
        let production = crate::source_scan::production_text(include_str!("device.rs"));
        // Code lines only: the prose around the enables quotes some of them.
        let body: String = production[production
            .find("pub fn create_logical_device(")
            .expect("device.rs must define create_logical_device")..]
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        // `.snake_case_feature(true)` → `snakecasefeature`, compared
        // case-insensitively against the Vulkan camelCase names.
        let needle = format!("({})", "true");
        let mut enabled: Vec<String> = body
            .match_indices(needle.as_str())
            .map(|(at, _)| {
                let head = &body[..at];
                let dot = head.rfind('.').expect("builder call has a leading dot");
                head[dot + 1..].replace('_', "")
            })
            .collect();
        enabled.sort();
        enabled.dedup();
        let mut required: Vec<String> = all_required_feature_names()
            .into_iter()
            .map(str::to_ascii_lowercase)
            .collect();
        required.sort();
        assert_eq!(
            enabled, required,
            "create_logical_device's unconditional `(true)` enables and \
             missing_required_features must name the same feature set (#4895)"
        );
    }

    /// #3759 — the committed SPIR-V is what makes RT mandatory, so pin the
    /// two facts together: (a) the modules the UNCONDITIONALLY-created main
    /// geometry pipeline loads really do declare capabilities that need the
    /// RT feature set enabled, and (b) `is_device_suitable` therefore rejects
    /// a device without it.
    ///
    /// `RayQueryKHR` requires `VkPhysicalDeviceRayQueryFeaturesKHR::rayQuery`
    /// and `PhysicalStorageBufferAddresses` requires
    /// `VkPhysicalDeviceVulkan12Features::bufferDeviceAddress`, so creating
    /// these modules on a device without them violates
    /// VUID-VkShaderModuleCreateInfo-pCode-08740. Both are now requested
    /// unconditionally (#2383) — the rejection below, not a per-feature gate,
    /// is what keeps that legal.
    ///
    /// #1561 gated `WaterPipeline` on the flag and stopped there. This
    /// catches the same defect for any module that joins the ungated set:
    /// recompiling the shaders without RT would make (a) fail loudly instead
    /// of quietly deleting the reason for the rejection.
    #[test]
    fn committed_shader_contract_requires_a_ray_query_capable_device() {
        /// `OpCapability`, and the two capability operands that need the RT
        /// feature set. Values from the SPIR-V registry.
        const OP_CAPABILITY: u32 = 17;
        const RAY_QUERY_KHR: u32 = 4472;
        const PHYSICAL_STORAGE_BUFFER_ADDRESSES: u32 = 5347;

        /// Decode the `OpCapability` operands out of a committed `.spv`.
        /// The capability block is the first thing in the module after the
        /// 5-word header, so a linear instruction walk reaches all of them.
        fn capabilities(spv: &[u8]) -> Vec<u32> {
            let words: Vec<u32> = spv
                .as_chunks::<4>().0
                .iter()
                .map(|&w| u32::from_le_bytes(w))
                .collect();
            assert_eq!(words.first().copied(), Some(0x0723_0203), "SPIR-V magic");
            let mut out = Vec::new();
            let mut i = 5; // past the header
            while i < words.len() {
                let word_count = (words[i] >> 16) as usize;
                let opcode = words[i] & 0xFFFF;
                assert!(word_count > 0, "zero-length SPIR-V instruction");
                if opcode == OP_CAPABILITY {
                    out.push(words[i + 1]);
                }
                i += word_count;
            }
            out
        }

        // The two modules `create_triangle_pipeline` loads verbatim, with no
        // `ray_query_supported` gate at the call site.
        let vert = capabilities(super::super::pipeline::TRIANGLE_VERT_SPV);
        let frag = capabilities(super::super::pipeline::TRIANGLE_FRAG_SPV);

        assert!(
            frag.contains(&RAY_QUERY_KHR),
            "triangle.frag must still declare RayQueryKHR for this gate to be \
             the reason RT is mandatory; got {frag:?}"
        );
        // `triangle.vert` has no ray query at all, only the buffer-address
        // capability — which is why there is no partial-render fallback on an
        // RT-less device: the whole main pass is illegal, not just the
        // ray-traced half.
        assert!(
            vert.contains(&PHYSICAL_STORAGE_BUFFER_ADDRESSES),
            "triangle.vert must still declare PhysicalStorageBufferAddresses; \
             got {vert:?}"
        );

        // (b) Given (a), device selection must decline an RT-less device
        // rather than record the flag and carry on. Pinned by source
        // inspection: `is_device_suitable` needs a live `VkInstance` and a
        // physical device, neither of which a unit test can conjure.
        let source = include_str!("device.rs");
        let production = crate::source_scan::production_text(source);
        let normalized: String = production.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(
            normalized.contains("if!ray_query_supported{returnOk(None);}"),
            "is_device_suitable must reject a device lacking the RT extensions"
        );

        // (c) #2383 — and given that rejection, the two core features every
        // committed module needs are requested unconditionally rather than
        // re-derived from the RT flag. Re-coupling either to
        // `ray_query_supported` would be inert here (the rejection makes it
        // always true) while silently breaking any build that relaxes the
        // rejection — which is how this was reported.
        for feature in [".buffer_device_address(true)", ".shader_int64(true)"] {
            let needle: String = feature.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(
                normalized.contains(&needle),
                "create_logical_device must request `{feature}` unconditionally \
                 — the RT rejection above is what makes that correct, not a \
                 per-feature ray-query gate (#2383)"
            );
        }
    }

    /// #1636 / #1478 — the GPU-timer gate must require BOTH `timestamp` and
    /// `host_query_reset`, and must NOT depend on ray-query. A regression to
    /// the old RT-coupled gate would re-arm a host `vkResetQueryPool` with the
    /// feature disabled on a timestamp-capable, RT-less GPU
    /// (VUID-vkResetQueryPool-None-02665).
    #[test]
    fn gpu_timers_gate_requires_timestamp_bits_and_host_reset_independent_of_rt() {
        let caps = |timestamp: bool, host_reset: bool, rt: bool| DeviceCapabilities {
            timestamp_supported: timestamp,
            timestamp_valid_bits: if timestamp { 64 } else { 0 },
            host_query_reset_supported: host_reset,
            ray_query_supported: rt,
            ..Default::default()
        };
        // Both present → enabled, regardless of ray-query.
        assert!(caps(true, true, false).gpu_timers_supported());
        assert!(caps(true, true, true).gpu_timers_supported());
        // Either missing → disabled.
        assert!(!caps(true, false, true).gpu_timers_supported());
        assert!(!caps(false, true, true).gpu_timers_supported());
        assert!(!caps(false, false, false).gpu_timers_supported());
        assert!(!DeviceCapabilities {
            timestamp_supported: true,
            timestamp_valid_bits: 0,
            host_query_reset_supported: true,
            ..Default::default()
        }
        .gpu_timers_supported());
    }

    #[test]
    fn fragment_invocation_queries_are_opt_in_and_require_all_device_features() {
        let caps = |statistics: bool, timestamp: bool, host_reset: bool| DeviceCapabilities {
            pipeline_statistics_query_supported: statistics,
            timestamp_supported: timestamp,
            timestamp_valid_bits: if timestamp { 64 } else { 0 },
            host_query_reset_supported: host_reset,
            ..Default::default()
        };

        assert!(caps(true, true, true).fragment_invocation_query_enabled_for(true));
        assert!(!caps(true, true, true).fragment_invocation_query_enabled_for(false));
        assert!(!caps(false, true, true).fragment_invocation_query_enabled_for(true));
        assert!(!caps(true, false, true).fragment_invocation_query_enabled_for(true));
        assert!(!caps(true, true, false).fragment_invocation_query_enabled_for(true));
    }

    /// #4827 — indirect draws need BOTH `multiDrawIndirect` and
    /// `drawIndirectFirstInstance`. Every batch after the first carries its
    /// instance-SSBO index as `firstInstance`, which is illegal in an indirect
    /// command without the second feature
    /// (VUID-VkDrawIndexedIndirectCommand-firstInstance-00554). Enabling
    /// only `multiDrawIndirect` — the shipped state before this fix — must not
    /// count as "indirect draws supported".
    #[test]
    fn indirect_draws_require_both_indirect_features() {
        let caps = |multi: bool, first_instance: bool| DeviceCapabilities {
            multi_draw_indirect_supported: multi,
            draw_indirect_first_instance_supported: first_instance,
            ..Default::default()
        };
        assert!(caps(true, true).indirect_draws_supported());
        assert!(
            !caps(true, false).indirect_draws_supported(),
            "multiDrawIndirect alone leaves every non-first batch's firstInstance illegal"
        );
        assert!(!caps(false, true).indirect_draws_supported());
        assert!(!caps(false, false).indirect_draws_supported());
    }

    /// #4827 — the feature is probed AND enabled wherever `multiDrawIndirect`
    /// is, and no indirect consumer bypasses the combined predicate. Pinned by
    /// source inspection (a unit test cannot conjure a `VkDevice`). Needles are
    /// composed at runtime so this module's own text cannot satisfy them
    /// (#3442) — and the slices stop at each file's `#[cfg(test)]` boundary.
    #[test]
    fn first_instance_feature_is_enabled_and_every_indirect_consumer_is_gated() {
        fn production(source: &str) -> String {
            crate::source_scan::production_text_or_whole(source)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect()
        }

        let device = production(include_str!("device.rs"));
        for needle in [
            format!(".{}(caps.{}_supported)", "multi_draw_indirect", "multi_draw_indirect"),
            format!(
                ".{}(caps.{}_supported)",
                "draw_indirect_first_instance", "draw_indirect_first_instance"
            ),
            format!("features.{}==vk::TRUE", "draw_indirect_first_instance"),
        ] {
            assert!(
                device.contains(&needle),
                "device.rs must probe and enable `{needle}` — `multiDrawIndirect` \
                 without `drawIndirectFirstInstance` violates \
                 VUID-VkDrawIndexedIndirectCommand-firstInstance-00554 (#4827)"
            );
        }

        // The two indirect gates must read the combined predicate, never the
        // single `multiDrawIndirect` bit.
        let gate = format!("device_caps.{}()", "indirect_draws_supported");
        let single = format!("device_caps.{}", "multi_draw_indirect_supported");
        for (name, src) in [
            ("context/geometry_pass.rs", production(include_str!("context/geometry_pass.rs"))),
            (
                "context/build_and_upload_instances.rs",
                production(include_str!("context/build_and_upload_instances.rs")),
            ),
        ] {
            assert!(
                src.contains(&gate),
                "{name} must gate its indirect-draw path on `{gate}` (#4827)"
            );
            assert!(
                !src.contains(&single),
                "{name} must not gate indirect draws on `multiDrawIndirect` alone (#4827)"
            );
        }

        // The model tier's draws are GPU-emitted with a non-zero
        // `firstInstance` and have no direct fallback: it must be created only
        // when the combined predicate holds.
        let init = production(crate::vulkan::context::INIT_SOURCES);
        let tier = format!("{}::new(", "GroundCoverModelTier");
        let tier_pos = init.find(&tier).expect("init.rs must create the model tier");
        assert!(
            init[..tier_pos].contains(&format!("!device_caps.{}()", "indirect_draws_supported")),
            "the ground-cover model tier must not be created without \
             `indirect_draws_supported()` (#4827)"
        );

        // #4888 — the blade pipeline is a third indirect consumer: its frame
        // record issues one `cmd_draw_indirect` per LOD stream with
        // `draw_count = frame_chunk_count` (up to GROUNDCOVER_MAX_CHUNKS),
        // so it needs `multiDrawIndirect`
        // (VUID-vkCmdDrawIndirect-drawCount-02718). The pre-#4888 pin
        // scanned only geometry_pass.rs, build_and_upload_instances.rs and
        // the tier site — the blade slipped through ungated.
        let blade = format!("{}::new(", "GroundCoverPipeline");
        let blade_pos =
            init.find(&blade).expect("init.rs must create the blade pipeline");
        assert!(
            init[..blade_pos].contains(&format!("!device_caps.{}()", "indirect_draws_supported")),
            "the ground-cover blade pipeline must not be created without \
             `indirect_draws_supported()` — its multi-draw needs multiDrawIndirect (#4888)"
        );
    }
}
