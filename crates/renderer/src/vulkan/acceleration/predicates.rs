//! Predicates and helpers shared across the acceleration submodules.

use super::constants::{
    BLAS_REBUILD_SLACK_BYTES, MAX_BLAS_BUDGET_BYTES, MIN_BLAS_BUDGET_BYTES,
    SKINNED_BLAS_REFIT_JITTER, SKINNED_BLAS_REFIT_THRESHOLD, TLAS_REBUILD_SLACK_BYTES,
    TLAS_SCRATCH_SLACK_BYTES,
};
use crate::vulkan::allocator::SharedAllocator;
use crate::vulkan::bloom::BLOOM_BYTES_PER_PIXEL_X1024;
use crate::vulkan::buffer::GpuBuffer;
use crate::vulkan::caustic::{CAUSTIC_BYTES_PER_PIXEL, WATER_BYTES_PER_PIXEL};
use crate::vulkan::composite::{COMPOSITE_BYTES_PER_PIXEL, FAR_SUN_BYTES_PER_PIXEL};
use crate::vulkan::context::DEPTH_BYTES_PER_PIXEL;
use crate::vulkan::context::DrawCommand;
use crate::vulkan::frame_upscaler::upscale_output_bytes;
use crate::vulkan::gbuffer::GBUFFER_BYTES_PER_PIXEL;
use crate::vulkan::restir::RESERVOIR_BYTES_PER_PIXEL_PER_SLOT;
use crate::vulkan::shadow_filter::SHADOW_FILTER_BYTES_PER_PIXEL;
use crate::vulkan::ssao::SSAO_BYTES_PER_PIXEL;
use crate::vulkan::svgf::SVGF_BYTES_PER_PIXEL;
use crate::vulkan::sync::MAX_FRAMES_IN_FLIGHT;
use crate::vulkan::taa::TAA_BYTES_PER_PIXEL;
use crate::vulkan::upscaling::{FrameExtentSet, VolumetricsConfig};
use crate::vulkan::volumetrics::{
    FROXEL_BYTES_PER_SLOT, froxel_extent, local_grid_reservation_bytes,
};
use anyhow::{Context, Result};
use ash::vk;
use byroredux_core::ecs::storage::EntityId;

/// Describe an opaque indexed triangle list for a device BLAS build or update.
/// The returned geometry contains device addresses and no borrowed host data.
pub(super) fn triangle_geometry(
    vertex_address: vk::DeviceAddress,
    index_address: vk::DeviceAddress,
    vertex_stride: vk::DeviceSize,
    vertex_count: u32,
) -> vk::AccelerationStructureGeometryKHR<'static> {
    let triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .vertex_data(vk::DeviceOrHostAddressConstKHR {
            device_address: vertex_address,
        })
        .vertex_stride(vertex_stride)
        .max_vertex(vertex_count.saturating_sub(1))
        .index_type(vk::IndexType::UINT32)
        .index_data(vk::DeviceOrHostAddressConstKHR {
            device_address: index_address,
        });
    vk::AccelerationStructureGeometryKHR::default()
        .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
        .flags(vk::GeometryFlagsKHR::OPAQUE)
        .geometry(vk::AccelerationStructureGeometryDataKHR { triangles })
}

/// Allocate a BLAS and its backing buffer. The caller owns both on success.
///
/// # Safety
/// The device, allocator and loader must refer to the same live Vulkan
/// device. `size` must be the queried build or compaction size for this BLAS.
/// The caller must destroy the BLAS before freeing its buffer.
pub(super) unsafe fn create_blas_storage(
    loader: &ash::khr::acceleration_structure::Device,
    device: &ash::Device,
    allocator: &SharedAllocator,
    size: vk::DeviceSize,
    label: impl std::fmt::Display,
) -> Result<(vk::AccelerationStructureKHR, GpuBuffer)> {
    let mut buffer = GpuBuffer::create_device_local_uninit(
        device,
        allocator,
        size,
        vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
    )
    .with_context(|| format!("allocate {label} storage"))?;
    let info = vk::AccelerationStructureCreateInfoKHR::default()
        .buffer(buffer.buffer)
        .size(size)
        .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL);
    // SAFETY: the new buffer has AS storage usage and covers the queried size.
    // The caller guarantees that the loader and buffer belong to the live device.
    match unsafe { loader.create_acceleration_structure(&info, None) } {
        Ok(accel) => Ok((accel, buffer)),
        Err(e) => {
            buffer.destroy(device, allocator);
            anyhow::bail!("create {label}: {e}");
        }
    }
}

/// Canonicalize TLAS instance order by (BLAS device address, full entity ID).
///
/// TLAS instance order is not part of the shader-visible identity: the
/// instance custom index still points at the matching compacted SSBO entry.
/// Sorting the emitted instances here keeps the BLAS-reference layout stable
/// when the raster draw list is re-permuted by frustum partitioning or
/// depth-primary alpha sorting. That lets a same-address-set frame use
/// Vulkan UPDATE/refit instead of rebuilding solely because the draw order
/// changed (#3666). Instances sharing a mesh must also keep their entity-to-leaf
/// assignment: sorting only by address lets raster reorderings swap distant
/// transforms between equal-address leaves and progressively degrades refit
/// traversal. `entity_ids_by_ssbo` supplies the full CPU identity; the packed
/// 24-bit custom index remains the current shader payload, never a sort identity.
pub(super) fn sort_tlas_instances_by_blas_address(
    instances: &mut [vk::AccelerationStructureInstanceKHR],
    entity_ids_by_ssbo: &[EntityId],
) {
    instances.sort_unstable_by(|a, b| {
        let a_address = unsafe {
            // SAFETY: callers only pass instances populated from device-built
            // BLAS entries, so `device_handle` is the active union variant.
            a.acceleration_structure_reference.device_handle
        };
        let b_address = unsafe {
            // SAFETY: callers only pass instances populated from device-built
            // BLAS entries, so `device_handle` is the active union variant.
            b.acceleration_structure_reference.device_handle
        };
        a_address.cmp(&b_address).then_with(|| {
            let a_entity = entity_ids_by_ssbo[a.instance_custom_index_and_mask.low_24() as usize];
            let b_entity = entity_ids_by_ssbo[b.instance_custom_index_and_mask.low_24() as usize];
            a_entity.cmp(&b_entity)
        })
    });
}

/// Full-width entity identity of each TLAS instance, in instance order.
///
/// `entity_ids_by_ssbo` is indexed by the instance's 24-bit custom index (its
/// compacted SSBO slot). Used for the [`decide_use_update`] membership compare
/// and for the `last_entity_ids` refresh after a BUILD, so both see the same
/// sequence.
pub(super) fn tlas_instance_entity_ids<'a>(
    instances: &'a [vk::AccelerationStructureInstanceKHR],
    entity_ids_by_ssbo: &'a [EntityId],
) -> impl Iterator<Item = EntityId> + 'a {
    instances.iter().map(move |instance| {
        entity_ids_by_ssbo[instance.instance_custom_index_and_mask.low_24() as usize]
    })
}

/// Convert a column-major `[f32; 16]` model matrix (glam / shader
/// convention) into the row-major 3×4 layout `VkTransformMatrixKHR`
/// expects. The bottom row of an affine model matrix is always
/// `(0, 0, 0, 1)` and Vulkan's TLAS instance struct drops it; we
/// emit only the upper three rows in row-major order.
///
/// Pinned by `column_major_to_vk_transform_*` tests so a future
/// refactor that touches glam's storage convention or accidentally
/// re-transposes the matrix is caught at build time. Pre-#926 this
/// conversion was inline-spelt at the TLAS rebuild site, with no
/// unit test — REN-D8-NEW-11.
#[inline]
pub(super) fn column_major_to_vk_transform(m: &[f32; 16]) -> vk::TransformMatrixKHR {
    vk::TransformMatrixKHR {
        matrix: [
            m[0], m[4], m[8], m[12], // row 0: X axis
            m[1], m[5], m[9], m[13], // row 1: Y axis
            m[2], m[6], m[10], m[14], // row 2: Z axis
        ],
    }
}

/// The 3×4 row-major identity, in the layout Vulkan's TLAS-instance
/// struct stores (the affine bottom row `(0,0,0,1)` is dropped). Used
/// for skinned instances whose BLAS geometry is already in absolute
/// world space — see [`tlas_instance_transform`].
const IDENTITY_VK_TRANSFORM: vk::TransformMatrixKHR = vk::TransformMatrixKHR {
    matrix: [
        1.0, 0.0, 0.0, 0.0, // row 0
        0.0, 1.0, 0.0, 0.0, // row 1
        0.0, 0.0, 1.0, 0.0, // row 2
    ],
};

/// Select the TLAS-instance transform for a draw command (#1487 /
/// REN2-02).
///
/// **Rigid draws** (`bone_offset == 0`) reference a mesh-local BLAS, so
/// the instance transform IS the entity's absolute `model_matrix`:
/// `local_vertex → world` is done by the TLAS instance.
///
/// **Skinned draws** (`bone_offset != 0`) reference a per-entity BLAS
/// refit each frame from the `skin_vertices.comp` output buffer, which
/// already bakes the entity's world placement into every vertex through
/// the bone palette (`boneWorld × bindInverse`, see
/// `skin_vertices.comp:117`). Its geometry is therefore already in
/// absolute world space; applying `model_matrix` on top would transform
/// the placement a SECOND time, putting the actor's RT presence (shadow
/// caster, reflection / GI subject) at `R·w + t` instead of `w` — no
/// shadow at the visual location and a phantom occluder elsewhere. Emit
/// identity so the absolute-world BLAS passes through unchanged.
///
/// #4633 — returns `None` when the model matrix carries a non-finite
/// cell. #4549 gates the NIF readers' inputs and `compose_transforms`
/// gates its products, but a non-finite transform can still re-enter
/// through other producers (a future import path, a runtime system); the
/// driver-facing contract "never emit a non-finite `VkTransformMatrixKHR`"
/// is enforced here at the convergence point, where the caller drops the
/// instance with a rate-limited warning rather than feeding garbage to
/// the acceleration-structure build.
///
/// Note: this is independent of `GpuInstance.model` in the scene SSBO,
/// which stays the entity placement — `getHitTriNormal` (triangle.frag)
/// needs it to rotate the bind-pose vertices it reads from the global
/// vertex SSBO into world space for the RT hit-normal. That bind-pose
/// normal approximation is a separate M29 concern, untouched here.
#[inline]
pub(super) fn tlas_instance_transform(draw_cmd: &DrawCommand) -> Option<vk::TransformMatrixKHR> {
    if draw_cmd.bone_offset != 0 {
        Some(IDENTITY_VK_TRANSFORM)
    } else {
        let transform = column_major_to_vk_transform(&draw_cmd.model_matrix);
        transform
            .matrix
            .iter()
            .all(|cell| cell.is_finite())
            .then_some(transform)
    }
}

/// Dispatch helper: reuse the shared transfer fence when available,
/// otherwise fall back to per-call create/destroy (#302).
pub(super) fn submit_one_time<F>(
    device: &ash::Device,
    queue: &std::sync::Mutex<vk::Queue>,
    pool: vk::CommandPool,
    fence: Option<&std::sync::Mutex<vk::Fence>>,
    f: F,
) -> Result<()>
where
    F: FnOnce(vk::CommandBuffer) -> Result<()>,
{
    match fence {
        Some(f_mutex) => super::super::texture::with_one_time_commands_reuse_fence(
            device, queue, pool, f_mutex, f,
        ),
        None => super::super::texture::with_one_time_commands(device, queue, pool, f),
    }
}

/// Effective per-entity refit limit. The stable entity-ID offset spreads a
/// continuously animating cohort over one second at 60 FPS while keeping the
/// base rebuild cadence unchanged (#3669).
#[inline]
pub(super) fn skinned_blas_refit_limit(entity_id: u32) -> u32 {
    SKINNED_BLAS_REFIT_THRESHOLD.saturating_add(if SKINNED_BLAS_REFIT_JITTER == 0 {
        0
    } else {
        entity_id % SKINNED_BLAS_REFIT_JITTER
    })
}

/// Pure predicate: does a skinned BLAS with refit_count refits
/// since its last fresh BUILD warrant a drop+rebuild this frame for this
/// entity?
/// Pulled out so the threshold logic is unit-testable without a
/// Vulkan context.
#[inline]
pub(super) fn should_rebuild_skinned_blas_after(entity_id: u32, refit_count: u32) -> bool {
    refit_count >= skinned_blas_refit_limit(entity_id)
}

/// #907 — pure check that the caller-supplied vertex / index counts
/// for `refit_skinned_blas` match the counts the original fresh
/// BUILD was sized for. Returns `Ok` when they agree and a
/// human-readable mismatch description otherwise.
///
/// Vulkan
/// `VUID-vkCmdBuildAccelerationStructuresKHR-pInfos-03667` requires
/// `primitiveCount` (== `index_count / 3` here) at UPDATE-mode
/// builds to match the source BUILD's value exactly. `vertex_count`
/// also feeds `max_vertex` on the geometry — changing it shifts the
/// valid-index range and trips related VUIDs around index bounds.
/// Both are pinned defensively even though `primitiveCount` is the
/// only spec-strict one.
///
/// Split out so the check is unit-testable without a Vulkan context
/// (the rest of `refit_skinned_blas` needs an `ash::Device` and a
/// recording command buffer to exercise).
#[inline]
pub(super) fn validate_refit_counts(
    built_vertex_count: u32,
    built_index_count: u32,
    refit_vertex_count: u32,
    refit_index_count: u32,
) -> Result<(), String> {
    if built_vertex_count != refit_vertex_count || built_index_count != refit_index_count {
        return Err(format!(
            "BUILD-time counts (v={built_vertex_count}, i={built_index_count}) \
             differ from refit-time counts (v={refit_vertex_count}, i={refit_index_count}); \
             VUID-vkCmdBuildAccelerationStructuresKHR-pInfos-03667 \
             requires `primitiveCount` at UPDATE to equal the source BUILD's"
        ));
    }
    Ok(())
}

/// #1145 / SAFE-D6-NEW-01 — pure check that the caller-supplied BUILD
/// flags for `refit_skinned_blas` match the flags the original fresh
/// BUILD recorded into `BlasEntry::built_flags`. Returns `Ok` when
/// they agree and a human-readable mismatch description otherwise.
///
/// Vulkan
/// `VUID-vkCmdBuildAccelerationStructuresKHR-pInfos-03667` requires
/// the BUILD flags bit-set at UPDATE to match the source BUILD's
/// exactly. Today every BUILD/UPDATE pair references the same
/// `*_AS_FLAGS` constant by source-code convention; this runtime pin
/// turns a future drift (e.g. a BUILD site mistakenly using
/// `UPDATABLE_AS_FLAGS` (TLAS) where the matching UPDATE uses
/// `SKINNED_BLAS_FLAGS`) from a silent VUID violation into a logged
/// error + safe fresh-BUILD fallback.
///
/// Split out so the check is unit-testable without a Vulkan context.
#[inline]
pub(super) fn validate_refit_flags(
    built_flags: ash::vk::BuildAccelerationStructureFlagsKHR,
    refit_flags: ash::vk::BuildAccelerationStructureFlagsKHR,
) -> Result<(), String> {
    if built_flags != refit_flags {
        return Err(format!(
            "BUILD-time flags ({:?}) differ from refit-time flags ({:?}); \
             VUID-vkCmdBuildAccelerationStructuresKHR-pInfos-03667 \
             requires the flag bit-set at UPDATE to equal the source BUILD's",
            built_flags, refit_flags
        ));
    }
    Ok(())
}

/// Decide whether the next TLAS build can `UPDATE` (refit) or must
/// `BUILD` from scratch. Pulled out as a pure function so the dirty-
/// flag short-circuit logic introduced in #300 can be unit-tested
/// without a Vulkan context.
///
/// Beyond the address layout, a same-address, same-count frame whose entity
/// membership differs also BUILDs (#4948): Vulkan allows transforms to
/// change under UPDATE, but refitting a different entity into an old leaf can
/// destroy traversal quality while remaining legal. `cached_entity_ids` is
/// the sequence recorded at the last BUILD and `current_entity_ids` this
/// frame's canonical sequence ([`tlas_instance_entity_ids`]). SSBO indices can
/// change freely with raster order; only the full-width identity counts.
///
/// Returns `(use_update, did_zip)`:
///   - `use_update` is the gate fed to `build_geometry_info.mode`.
///   - `did_zip` reports whether the per-instance address comparison
///     actually ran. Used by tests to assert the short-circuit fires
///     in the cases the audit cares about.
pub(super) fn decide_use_update(
    needs_full_rebuild: bool,
    tlas_last_gen: u64,
    current_gen: u64,
    cached_addresses: &[vk::DeviceAddress],
    current_addresses: &[vk::DeviceAddress],
    cached_entity_ids: &[EntityId],
    current_entity_ids: impl IntoIterator<Item = EntityId>,
) -> (bool, bool) {
    // Empty current frame → must BUILD (#657). The naive zip-compare
    // would treat two empty lists as identical and pick UPDATE, then
    // submit `mode = UPDATE, src == dst, primitiveCount = 0` against
    // a TLAS that may have been built with a non-empty primitive list
    // last frame. Today this is masked by `needs_full_rebuild = true`
    // at TLAS creation, but the helper's contract should not depend
    // on the caller setting that flag — any future refactor that
    // resets needs_full_rebuild after a successful BUILD without
    // checking instance_count > 0 would otherwise hit this. Cost:
    // one extra BUILD on transition between empty-scene frames (zero
    // measurable impact since `primitiveCount = 0`).
    //
    // The mirror case — empty frame followed by a non-empty frame —
    // also runs a BUILD on both sides (frame N: empty BUILD because
    // the helper returned early here; frame N+1: BUILD because the
    // BLAS-map gen differs from the cached non-empty list). The
    // empty BUILD costs nothing (`primitiveCount = 0`), the non-empty
    // BUILD would have happened on first-frame regardless. Verified
    // correct — no double-work to remove. See REN-D8-NEW-13 (audit
    // 2026-05-09).
    if current_addresses.is_empty() {
        return (false, false);
    }
    let blas_map_dirty = tlas_last_gen != current_gen;
    if needs_full_rebuild || blas_map_dirty {
        // Headed to BUILD regardless — skip the O(N) comparison.
        return (false, false);
    }
    let layout_matches = cached_addresses.len() == current_addresses.len()
        && cached_addresses
            .iter()
            .zip(current_addresses.iter())
            .all(|(a, b)| a == b);
    let membership_matches =
        layout_matches && cached_entity_ids.iter().copied().eq(current_entity_ids);
    (membership_matches, true)
}

/// Build the shared `draw_idx → ssbo_idx` mapping that
/// [`AccelerationManager::build_tlas`] and the SSBO builder in
/// `draw_frame` both honour. `keep(draw_idx)` returns true when the
/// corresponding draw command survives the SSBO filter (typically
/// `mesh_registry.get(handle).is_some()` in the caller). The map written
/// to `out` is `Some(compacted_idx)` for every kept command in enumeration
/// order and `None` for every dropped or capacity-clipped one. See
/// #419 — this is the single source of truth the TLAS
/// `instance_custom_index` and the SSBO position must agree on; before
/// it landed the two filter predicates were independent and could
/// silently diverge.
///
/// `max_kept` enforces the SSBO cap. It must be the instance capacity the
/// frame's slot ACTUALLY has — `min(MAX_INSTANCES, instance_capacity(frame))`
/// after the grow attempt (#4833) — not the constant `MAX_INSTANCES`: since
/// #4199 the SSBO starts smaller and a grow can fail. Beyond the cap `keep`
/// returns are forced to `None` so the TLAS doesn't emit instances whose
/// `instance_custom_index` would point past the SSBO upload — that would
/// produce garbage reads on every shadow / reflection / GI ray hit against
/// an over-cap instance. Caller is
/// expected to have sorted the draw list so cap-clipped tail entries
/// are the lowest-priority ones (RT-only off-frustum occluders per
/// the `!in_raster` prefix in `byroredux::render::draw_sort_key`),
/// so the dropped contribution is bounded to off-screen RT bounces.
///
/// #4193 — `out` is cleared and refilled rather than returned, so the
/// caller can keep one allocation across frames (the #243 scratch
/// convention every neighbouring per-frame buffer already follows).
pub fn build_instance_map(
    out: &mut Vec<Option<u32>>,
    len: usize,
    max_kept: usize,
    mut keep: impl FnMut(usize) -> bool,
) {
    out.clear();
    out.reserve(len);
    let mut next: u32 = 0;
    for i in 0..len {
        if keep(i) && (next as usize) < max_kept {
            out.push(Some(next));
            next += 1;
        } else {
            out.push(None);
        }
    }
}

/// Grow-only policy for BLAS / TLAS scratch buffers. Returns `true`
/// when the current buffer is absent or its capacity is strictly less
/// than the required size — so a cell whose scratch footprint is
/// smaller than the high-water mark reuses the existing allocation
/// instead of churning through `gpu-allocator`. Pulled out as a pure
/// function so the BLAS single-build, BLAS batched-build, and TLAS
/// rebuild call sites can share one decision rule and a unit test can
/// guard against drift. See #60 (BLAS pool) + #424 SIBLING (TLAS pool).
pub(super) fn scratch_needs_growth(
    current_capacity: Option<vk::DeviceSize>,
    required: vk::DeviceSize,
) -> bool {
    match current_capacity {
        Some(cap) => cap < required,
        None => true,
    }
}

/// The scratch capacity a shrink must preserve: the largest
/// `build_scratch_size` across **both** BLAS sets that share
/// `blas_scratch_buffer`.
///
/// The buffer is one allocation serving the static (mesh-keyed) builders
/// *and* the per-entity skinned builder/refitter, so a shrink target
/// derived from `blas_entries` alone can drop it below what a live
/// skinned entity's next `refit_skinned_blas` needs — and that refit
/// path re-queries nothing and grows nothing, it just submits `mode =
/// UPDATE` against the buffer's device address. Walking only the static
/// map is therefore an AS build-scratch overrun, not merely an
/// under-shrink. Both call sites that could fire with skinned BLAS
/// resident are reachable: `recreate_swapchain_core` (window resize,
/// every skinned BLAS survives) and `finish_unload_batch` (the outgoing
/// cell's skinned BLAS are only queued for unload, drained a later
/// frame). See #2460 / AS-D1-NEW-01.
///
/// Callers pass each entry's full scratch requirement —
/// `BlasEntry::scratch_requirement()`, the max of `buildScratchSize` and
/// the driver's `updateScratchSize` (#5195: the spec does not relate the
/// two, and VUID-…-pInfos-12259 bounds an UPDATE by the latter). Static
/// entries never refit, so their requirement is the BUILD size.
pub(super) fn shared_blas_scratch_peak(
    static_sizes: impl IntoIterator<Item = vk::DeviceSize>,
    skinned_sizes: impl IntoIterator<Item = vk::DeviceSize>,
) -> vk::DeviceSize {
    static_sizes
        .into_iter()
        .chain(skinned_sizes)
        .max()
        .unwrap_or(0)
}

/// Decide whether a persisted scratch buffer is disproportionately
/// large and should be shrunk to match the post-eviction peak.
///
/// Returns `true` only when BOTH conditions hold:
/// - Current capacity is more than 2× the new peak requirement, AND
/// - The absolute excess is larger than a 16 MB slack margin.
///
/// The 2× factor absorbs normal build-to-build variance (adjacent cell
/// loads typically have similar high-water marks); the slack margin
/// keeps us from churning through reallocation for small wins. See
/// issue #495 for the failure mode — a single 80–200 MB BLAS build
/// pinning VRAM for the rest of the process lifetime.
pub(super) fn scratch_should_shrink(
    current_capacity: vk::DeviceSize,
    peak_required: vk::DeviceSize,
) -> bool {
    current_capacity > peak_required.saturating_mul(2)
        && current_capacity.saturating_sub(peak_required) > BLAS_REBUILD_SLACK_BYTES
}

/// TLAS-scratch hysteresis decision (#1226). Mirrors
/// [`scratch_should_shrink`]'s `2× + slack` shape but with a
/// TLAS-scratch-calibrated slack: TLAS scratch lives at tens of KB to
/// <1 MB, so the BLAS-scratch 16 MB slack permanently disabled shrink
/// on this path. Pre-fix the TLAS scratch shrink mechanism (#682) was
/// effectively dead code. Pure function so the unit test can pin the
/// threshold math without a live Vulkan device.
pub(super) fn tlas_scratch_should_shrink(
    current_capacity: vk::DeviceSize,
    peak_required: vk::DeviceSize,
) -> bool {
    current_capacity > peak_required.saturating_mul(2)
        && current_capacity.saturating_sub(peak_required) > TLAS_SCRATCH_SLACK_BYTES
}

/// Hysteresis decision for the TLAS instance buffer pair (`#645` /
/// MEM-2-3). Mirrors [`scratch_should_shrink`]'s `2× + slack` shape
/// but with a TLAS-calibrated slack: instance buffers are 64 B/entry
/// and live at MB scale, so the BLAS-scratch's 16 MB slack would
/// effectively never trigger here (a 32 K-instance peak buffer is
/// only 2 MB). 1 MB ≈ 16 K instances — wide enough to absorb
/// adjacent-cell-load variance, narrow enough to actually fire when a
/// big exterior peak settles back into a small interior working set.
///
/// `current_capacity_bytes` is `max_instances × sizeof(VkASInstance)`;
/// `working_set_bytes` is `working_count × sizeof(VkASInstance)`. Pure
/// function so the unit test can pin the threshold math without a
/// live Vulkan device.
pub(super) fn tlas_instance_should_shrink(
    current_capacity_bytes: vk::DeviceSize,
    working_set_bytes: vk::DeviceSize,
) -> bool {
    current_capacity_bytes > working_set_bytes.saturating_mul(2)
        && current_capacity_bytes.saturating_sub(working_set_bytes) > TLAS_REBUILD_SLACK_BYTES
}

/// Shrink a per-frame scratch `Vec` back toward its working set when a
/// past peak frame left it holding far more capacity than the steady
/// state needs. Called at the end of the restore path so scratch
/// vectors behave as "grow fast, shrink on pressure" buffers.
///
/// Shrinks only when current capacity exceeds `2 × max(working_set, floor)` —
/// the 2× hysteresis band prevents thrashing on frame-to-frame variance
/// around the peak, and the `floor` keeps the buffer large enough for
/// the common-case small scenes without repeated reallocation.
///
/// Pulled out as a pure function so the unit test can pin the threshold
/// math without needing a live allocator. See #504 (CPU-side mirror of
/// #495's GPU-side scratch shrink).
pub fn shrink_scratch_if_oversized<T>(vec: &mut Vec<T>, working_set: usize, floor: usize) {
    let target = 2 * working_set.max(floor);
    if vec.capacity() > target {
        vec.shrink_to(target);
    }
}

/// [`shrink_scratch_if_oversized`] for a per-frame scratch `HashMap` —
/// identical `2 × max(working_set, floor)` hysteresis band, same rationale.
///
/// #2486 / D5-01 — the per-frame scratch cluster in `draw_frame` is
/// documented as one amortization group, but the shrink half of the policy
/// was only ever wired to two of its five members. The two rigid-motion
/// history maps are `clear()`-then-`reserve(draw_commands.len())` like the
/// Vecs, so their capacity was the session high-water mark: a single large
/// exterior peak pinned ~20 MB per map for the rest of the session, surviving
/// the walk back into a small interior. Host RAM only — no GPU allocation and
/// no per-frame growth, which is why this is LOW rather than a leak.
///
/// `HashMap::shrink_to` is a lower bound, not an exact resize (the table
/// rounds up to its own capacity policy), so this can only be asserted as
/// "no larger than before, and still able to hold the working set".
pub fn shrink_map_scratch_if_oversized<K, V, S>(
    map: &mut std::collections::HashMap<K, V, S>,
    working_set: usize,
    floor: usize,
) where
    K: std::hash::Hash + Eq,
    S: std::hash::BuildHasher,
{
    let target = 2 * working_set.max(floor);
    if map.capacity() > target {
        map.shrink_to(target);
    }
}

/// Mid-batch BLAS eviction trigger (#510).
///
/// Returns `true` when the *projected* live BLAS footprint
/// (`already_live + pending_this_batch`) is at or above 90% of the
/// configured budget, so the batched-build Phase 1 should pause and
/// evict previous-cell BLAS before creating more result buffers. The
/// 90% threshold leaves headroom for the batch's final few allocations
/// and the scratch buffer; the budget itself is one third of the
/// BLAS-capable DEVICE_LOCAL heap after reservations (#3043,
/// [`blas_budget_for_heap`]) so a breach represents genuine residency
/// pressure, not just a hot spike.
///
/// Pulled out as a pure function so the unit test can pin the
/// threshold math without needing a live Vulkan device.
pub(super) fn should_evict_mid_batch(
    total_live_bytes: vk::DeviceSize,
    pending_bytes: vk::DeviceSize,
    budget_bytes: vk::DeviceSize,
) -> bool {
    let projected = total_live_bytes.saturating_add(pending_bytes);
    // projected >= budget * 0.9 without floats: multiply both sides by 10.
    projected.saturating_mul(10) >= budget_bytes.saturating_mul(9)
}

/// `evict_unused_blas`'s actual reclaim target: the real 100% budget
/// line, in contrast to [`should_evict_mid_batch`]'s 90% early-warning
/// line. `pending_bytes` is the caller's own not-yet-committed
/// allocations this batch (0 for callers with no batch in flight).
///
/// #1792 / PERF-D3-NEW-01 — before this predicate existed,
/// `evict_unused_blas`'s early-return gate and per-candidate loop break
/// both compared `static_blas_bytes` alone against `budget_bytes`,
/// blind to a batch's own in-flight `pending_bytes` (which
/// `should_evict_mid_batch` already accounts for when deciding whether
/// to trigger the call in the first place). On a fresh cell load
/// (`static_blas_bytes == 0`) that left the callee structurally unable
/// to ever evict mid-batch — the trigger could fire, but the function it
/// called was still comparing the pre-batch total, which was never over
/// budget on its own. Pulled into a named predicate (mirroring
/// `should_evict_mid_batch`) so both call sites inside
/// `evict_unused_blas` share one definition and the unit test can pin
/// the threshold math without a live Vulkan device.
pub(super) fn blas_over_budget(
    static_blas_bytes: vk::DeviceSize,
    pending_bytes: vk::DeviceSize,
    budget_bytes: vk::DeviceSize,
) -> bool {
    static_blas_bytes.saturating_add(pending_bytes) > budget_bytes
}

/// Batched-build admission gate (#3979 / REN-2026-09-06-D1-01).
///
/// Returns `true` when `build_blas_batched`'s Phase-1 loop must stop
/// admitting further meshes: the bytes actually RESIDENT on the GPU plus
/// this batch's own not-yet-committed allocations are past the budget, and
/// the last mid-batch eviction attempt reclaimed nothing, so no further
/// iteration can bring the figure back down.
///
/// This is the consumer [`AccelerationManager::resident_static_blas_bytes`]
/// was written for and never got. `#3840` added the resident figure and
/// wired it into [`should_evict_mid_batch`]'s first argument, where it is
/// provably inert: that trigger is the 90% line while the callee's own gate
/// and loop break are the 100% line on the *paper* figure, so every state
/// in which eviction can actually reclaim already satisfies the trigger
/// with the paper figure — substituting the (larger) resident figure only
/// widens the trigger into states where the callee immediately
/// early-returns. Since nothing in the Phase-1 loop ever declined to
/// allocate, the resident figure could not stop one byte from being
/// allocated either, and a batch that evicted early kept allocating
/// against headroom the GPU does not have (eviction credits
/// `static_blas_bytes` immediately, but the allocator free happens
/// `DEFAULT_COUNTDOWN` frames later inside `draw_frame`, which never runs
/// during a streaming batch).
///
/// Eviction genuinely cannot reclaim *inside* a batch — each evicted entry
/// just moves bytes from `static_blas_bytes` into
/// `pending_destroy_static_bytes`, leaving `resident` unchanged — which is
/// precisely why the missing piece has to be admission rather than a
/// resident-based loop break. Ticking the deferred-destroy queue at a batch
/// boundary to "fix" this instead is the #1449 / #1782 use-after-free class:
/// the countdown stands in for a fence wait `build_blas_batched` does not
/// have.
///
/// `eviction_can_still_reclaim` keeps the gate from closing while eviction
/// is still finding candidates (each pass lowers the paper figure and frees
/// real VRAM a few frames later), and starts `true` so a batch that never
/// tripped the eviction trigger is never declined. The resulting policy is
/// #3540's: decline the pass and finish with what is prepared, rather than
/// converge-never.
pub(super) fn blas_admission_exhausted(
    resident_static_bytes: vk::DeviceSize,
    pending_bytes: vk::DeviceSize,
    budget_bytes: vk::DeviceSize,
    eviction_can_still_reclaim: bool,
) -> bool {
    !eviction_can_still_reclaim
        && resident_static_bytes.saturating_add(pending_bytes) > budget_bytes
}

/// One Phase-1 admission decision in `build_blas_batched`: may the next mesh
/// allocate its result buffer? (#4196)
///
/// [`blas_admission_exhausted`] alone was reachable only through the
/// every-`BATCH_EVICTION_CHECK_INTERVAL` block, the sole writer of
/// `eviction_can_still_reclaim`. The dominant production caller submits one
/// batch per placed reference — a single NIF's handful of sub-meshes — so
/// `idx` never reached 64, the flag never left its initial `true`, and the
/// gate never closed. Over budget, each per-REFR batch then pre-evicted the
/// *paper* figure back down and allocated again while the evicted BLAS stayed
/// resident, so real residency grew for the rest of a synchronous load.
///
/// This step is independent of the loop index. Under budget it admits without
/// touching eviction. Over budget, while eviction may still reclaim, it runs
/// `try_evict` (one `evict_unused_blas` pass against the batch's real
/// `pending_bytes`, returning whether it moved any bytes) and records the
/// answer; a pass that reclaims nothing closes the gate exactly as the
/// interval-gated pass does. Each call therefore either makes eviction
/// progress or ends admission, so the loop cannot spin.
///
/// `try_evict` is a closure so the policy is testable without a Vulkan device.
pub(super) fn admit_next_static_blas(
    resident_static_bytes: vk::DeviceSize,
    pending_bytes: vk::DeviceSize,
    budget_bytes: vk::DeviceSize,
    eviction_can_still_reclaim: &mut bool,
    try_evict: impl FnOnce() -> bool,
) -> bool {
    if resident_static_bytes.saturating_add(pending_bytes) <= budget_bytes {
        return true;
    }
    if *eviction_can_still_reclaim {
        *eviction_can_still_reclaim = try_evict();
    }
    !blas_admission_exhausted(
        resident_static_bytes,
        pending_bytes,
        budget_bytes,
        *eviction_can_still_reclaim,
    )
}

/// Decide whether a `DrawCommand` should emit a TLAS instance.
///
/// Three-axis gate (#516 + #1024 + #2297):
/// - `in_tlas == false` excludes particles / UI quads / other
///   draws that are by design rasterized-only.
/// - `is_water == true` excludes water surfaces unconditionally
///   (F-WAT-03). Water reflection / refraction rays must hit opaque
///   geometry under the water, not the water plane itself; even
///   though the cell loader uploads water meshes with
///   `for_rt = false` (no BLAS allocated), this predicate keeps the
///   exclusion explicit on the consumer side so a future BLAS-add
///   on the same mesh handle can't silently reintroduce self-hits.
/// - `material_kind == MATERIAL_KIND_FIRE_REFRACTION` is excluded to
///   match that constant's own documented contract (raster-only: "must
///   not cast shadows, receive GI hits, enter reflections, or
///   synthesize a physics collider" —
///   `scene_buffer::constants::MATERIAL_KIND_FIRE_REFRACTION`). Today
///   the only production producer of `in_tlas == true` draws
///   (`render::static_meshes`) already computes `in_tlas = false` for
///   this kind, so this arm is currently redundant with that upstream
///   gate — kept here as defense-in-depth (#2297 / MAT-D1-NEW-02) so a
///   future producer that forgets the exclusion still can't slip a
///   fire-refraction proxy into the TLAS through this consumer-side
///   choke point, mirroring the `is_water` precedent above.
///
///   `MATERIAL_KIND_EFFECT_SHADER` is deliberately NOT excluded here:
///   `render::static_meshes` retains effect-shader surfaces in the TLAS
///   on purpose, so optical/GI rays can see them even though opaque
///   shadow masks don't (`shadow_mask_for_instance` below routes them
///   to `VISIBILITY_LAYER_EFFECT` for exactly that reason). Excluding
///   it here would silently break that design.
///
/// Pure function so the unit test can pin the contract without a
/// live Vulkan device.
#[inline]
pub(in crate::vulkan) fn draw_command_eligible_for_tlas(draw_cmd: &DrawCommand) -> bool {
    draw_cmd.in_tlas
        && !draw_cmd.is_water
        && draw_cmd.material_kind != crate::vulkan::scene_buffer::MATERIAL_KIND_FIRE_REFRACTION
}

/// Prior writer to the shared `blas_scratch_buffer` within the current
/// frame, as observed by the next AS build/refit step that wants to
/// reuse the same scratch region. Captures the three submission
/// contexts the scratch buffer participates in (see
/// [`requires_scratch_serialize_barrier_before`]).
///
/// **Test-only**: the production sites unconditionally self-emit the
/// barrier; this enum + the predicate below exist purely so the rule
/// is inspectable by the regression test in
/// `acceleration::tests::scratch_barrier_*`. `#[cfg(test)]`-gated so
/// the lib build doesn't carry dead diagnostic code.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScratchUser {
    /// No prior op has touched the shared scratch this frame — first
    /// build/refit since the scratch was allocated or grown. No
    /// `AS_WRITE → AS_WRITE` barrier is required.
    None,
    /// A prior `cmd_build_acceleration_structures` (BUILD) was recorded
    /// on the SAME command buffer earlier this frame
    /// (`build_skinned_blas_batched_on_cmd` per-entity loop, or a
    /// preceding refit). Self-evident scratch hazard — barrier needed.
    SameSubmissionBuild,
    /// A prior refit was recorded on the SAME command buffer (refit
    /// loop in `draw_frame`). Same hazard shape as
    /// `SameSubmissionBuild`; named separately so call sites stay
    /// readable.
    SameSubmissionRefit,
    /// A separate submission emitted a BUILD via `submit_one_time`
    /// (cell-load `build_blas_batched`) earlier this frame and the
    /// host has since fence-waited that submission. Per Vulkan spec,
    /// fence-wait establishes a *host*-side dependency only; the new
    /// submission's commands still need a *device*-side
    /// `AS_WRITE → AS_WRITE` memory dependency for any scratch
    /// reuse. This is the load-bearing case for #983 / REN-D8-NEW-15
    /// — validation layers do NOT catch it because they reason per-
    /// submission.
    CrossSubmissionBuildWithFenceWait,
}

/// Codifies the spec rule that drives `refit_skinned_blas` and
/// `build_skinned_blas_batched_on_cmd` to self-emit
/// [`record_scratch_serialize_barrier`]: any prior writer to the shared
/// scratch — within or across submissions — requires an
/// `AS_WRITE → AS_WRITE` memory dependency before the next AS build /
/// refit that reuses that scratch.
///
/// The predicate is consulted by the regression test below; the
/// production sites unconditionally emit the barrier (no live branch
/// reads the result). The point is to make the
/// "host fence-wait does NOT excuse a device-side barrier" rule
/// inspectable + pinned by a unit test so a future refactor that moves
/// the barrier from callee back to caller-side (because an optimizer
/// noticed same-submission emit-count) is caught — see
/// `AUDIT_CONCURRENCY_2026-05-16.md` Dim 5 / CONC-D5-NEW-01 / #1140.
#[cfg(test)]
#[inline]
pub(super) fn requires_scratch_serialize_barrier_before(prior: ScratchUser) -> bool {
    match prior {
        ScratchUser::None => false,
        ScratchUser::SameSubmissionBuild
        | ScratchUser::SameSubmissionRefit
        | ScratchUser::CrossSubmissionBuildWithFenceWait => true,
    }
}

/// Vulkan-spec compliance check for AS-build scratch addresses.
///
/// Every `scratch_data.device_address` passed to
/// `cmd_build_acceleration_structures` must be a multiple of
/// `VkPhysicalDeviceAccelerationStructurePropertiesKHR::minAccelerationStructureScratchOffsetAlignment`.
/// Pulled out as a pure function so the unit test can pin the math
/// without a live Vulkan device. See #659 / #260 R-05.
///
/// Trivially true when `align <= 1` — used as the no-op path on
/// RT-disabled GPUs (the caller in `device::pick_physical_device`
/// clamps to 1 when the property isn't queryable).
#[inline]
pub(super) fn is_scratch_aligned(scratch_address: vk::DeviceAddress, align: u32) -> bool {
    if align <= 1 {
        return true;
    }
    scratch_address.is_multiple_of(align as vk::DeviceAddress)
}

/// Extra bytes a scratch buffer must reserve, beyond the build-scratch
/// size, so [`align_scratch_address`] can round the buffer's device
/// address up to `align` without the rounded `[addr, addr + scratch)`
/// range overrunning the allocation. At most `align - 1` bytes.
///
/// Pairs with [`align_scratch_address`]: every scratch allocation that
/// later feeds a rounded address into `cmd_build_acceleration_structures`
/// must add this padding to its requested size. `align <= 1`
/// (RT-disabled / no alignment requirement) needs no headroom. The
/// padding is trivial — `align` is typically 128 or 256 — but is
/// load-bearing for correctness on a misaligning driver. See #1386 / #659.
#[inline]
pub(super) fn scratch_alignment_padding(align: u32) -> vk::DeviceSize {
    align.saturating_sub(1) as vk::DeviceSize
}

/// Round a raw scratch device address up to the next multiple of
/// `align`, enforcing
/// `VUID-vkCmdBuildAccelerationStructuresKHR-pInfos-03715` at the use
/// site. The pre-#1386 guard was `debug_assert!` only, which compiles
/// out in release — so a release build could silently submit a
/// misaligned scratch address and corrupt the build. Rounding up at the
/// use site enforces alignment unconditionally, and (unlike a hard
/// `assert!`) degrades gracefully: a misaligning driver still renders.
///
/// The caller MUST have sized the scratch buffer with
/// [`scratch_alignment_padding`] extra bytes; otherwise the returned
/// address plus the build-scratch size can run past the allocation.
///
/// `align <= 1` is the no-op path (RT-disabled GPUs — the caller in
/// `device::pick_physical_device` clamps a non-queryable / zero property
/// to 1). On every desktop driver we support, `gpu-allocator` already
/// returns >= 256 B-aligned GpuOnly addresses, so the round-up is a
/// no-op in practice — it only does work on a future misaligning driver
/// / mobile GPU. Pulled out as a pure function so the unit test can pin
/// the math without a live Vulkan device. See #1386 / #659.
#[inline]
pub(super) fn align_scratch_address(raw: vk::DeviceAddress, align: u32) -> vk::DeviceAddress {
    if align <= 1 {
        return raw;
    }
    let a = align as vk::DeviceAddress;
    let aligned = (raw + (a - 1)) & !(a - 1);
    debug_assert!(
        is_scratch_aligned(aligned, align) && aligned >= raw && aligned - raw < a,
        "align_scratch_address: {raw:#x} -> {aligned:#x} (align {align}) is not a valid round-up"
    );
    aligned
}

/// VRAM the resolution-scaled passes hold before any BLAS is allocated, so the
/// BLAS budget can be taken from what is actually left rather than from the
/// whole heap (#3839).
///
/// Derived from each pass's own published per-unit constant and the shared
/// [`froxel_extent`] helper — never a hand-copied figure, so a pass that
/// re-sizes itself moves this with it. It is deliberately a floor, not a
/// complete VRAM census: textures, geometry pools and the swapchain are not
/// here, because all three are demand-driven or already allocator-visible.
///
/// #3992 completed the render-extent half. It previously carried three of the
/// eleven screen-scaled passes `memory-budget.md` ledgers — about 44 % of the
/// bytes — while its own docstring claimed to cover the ones that "dominate
/// the fixed floor". The largest omission was ReSTIR at 64 B/px, which that
/// page calls "the largest single VRAM addition of the denoiser overhaul". The
/// enumeration now lives in [`render_extent_bytes_per_pixel_x1024`], and the
/// guard on it compares against an independently-written list rather than a
/// magnitude floor, because a floor passes with any number of terms.
///
/// # Two extents, not one (#3988)
///
/// The parameter used to be a bare `render_extent`, and that signature was the
/// bug. **The upscaler's outputs live at the *output* extent**, so there was no
/// extent in scope to bill them against, and the failure's sign is adversarial
/// to the shipped default: switching from `--upscaler taa` to `fsr3/quality`
/// shrinks every render-extent term quadratically while the output-extent term
/// does not shrink at all. The engine's default preset was therefore the one
/// with the largest *relative* under-count — roughly a quarter at 1080p/Quality
/// from the output images alone — which is the failure mode #3839 was written
/// to remove: eviction starting too late on a small-VRAM card, ending in an
/// allocator failure rather than a reclaim.
///
/// `upscaler_sdk_bytes` is the FSR SDK's own `VkDeviceMemory`, allocated by the
/// vendored FFX Vulkan backend *outside* `gpu-allocator`. It is the one
/// allocation in the renderer that nothing else can see, which is why it has to
/// be passed in rather than derived: [`FrameUpscaler::sdk_memory_bytes`] already
/// caches it from the one `memory_usage()` query per swapchain generation.
/// Zero is the honest reading when there is no SDK context.
/// Every render-extent pass's own per-pixel cost, summed (#3992).
///
/// Enumerated in one place so [`screen_scaled_reservation_bytes`] cannot
/// silently cover a shrinking fraction of the passes it claims to. Before
/// #3992 the reservation carried three of the eleven screen-scaled passes
/// `memory-budget.md` ledgers — about 44 % of the bytes — and the guard on it
/// only asserted a magnitude floor, which three terms and two terms both pass.
///
/// Each term reads the owning pass's published constant, so a pass that
/// re-sizes itself moves this with it. Bloom is the one pyramid rather than a
/// flat screen-sized image, hence the 1/1024 scaling.
pub(super) const fn render_extent_bytes_per_pixel_x1024() -> u64 {
    let flat = SVGF_BYTES_PER_PIXEL as u64
        + CAUSTIC_BYTES_PER_PIXEL as u64
        + WATER_BYTES_PER_PIXEL as u64
        + GBUFFER_BYTES_PER_PIXEL as u64
        + TAA_BYTES_PER_PIXEL as u64
        + SSAO_BYTES_PER_PIXEL as u64
        + COMPOSITE_BYTES_PER_PIXEL as u64
        + FAR_SUN_BYTES_PER_PIXEL as u64
        + DEPTH_BYTES_PER_PIXEL as u64
        // #6035 — the reservoir, claim and unshadowed-radiance regions, and
        // the shadow filter's three images, are each per frame in flight.
        + RESERVOIR_BYTES_PER_PIXEL_PER_SLOT * MAX_FRAMES_IN_FLIGHT as u64
        + SHADOW_FILTER_BYTES_PER_PIXEL * MAX_FRAMES_IN_FLIGHT as u64;
    flat * 1024 + BLOOM_BYTES_PER_PIXEL_X1024 as u64
}

pub(super) fn screen_scaled_reservation_bytes(
    extents: FrameExtentSet,
    volumetrics: VolumetricsConfig,
    upscaler_sdk_bytes: vk::DeviceSize,
) -> vk::DeviceSize {
    let pixels = u64::from(extents.render.width) * u64::from(extents.render.height);

    // The froxel grid is per-frame-in-flight resident, and by memory-budget.md's
    // own words "still the largest resolution-scaled allocation in the engine".
    let grid = froxel_extent(extents.render, volumetrics);
    let froxels = u64::from(grid.width) * u64::from(grid.height) * u64::from(grid.depth);
    let froxel_bytes = froxels
        .saturating_mul(FROXEL_BYTES_PER_SLOT)
        .saturating_mul(MAX_FRAMES_IN_FLIGHT as u64);

    // #6837 — the world-space combustion local grid is built with the pipeline:
    // a froxel-resolution irradiance image per slot (twice the froxel width) and
    // the fixed atlas volumes. Neither is in `FROXEL_BYTES_PER_SLOT`; the helper
    // reads the grid's own size functions, so they move with it.
    froxel_bytes
        .saturating_add(local_grid_reservation_bytes(grid))
        // Every render-extent pass, from its own published constant — see
        // `render_extent_bytes_per_pixel_x1024` for the enumeration and why it
        // is one list rather than a chain of terms here.
        .saturating_add(pixels.saturating_mul(render_extent_bytes_per_pixel_x1024()) / 1024)
        // Output-extent terms. `upscale_output_bytes` is the upscaler's own
        // published cost, so a format or frame-in-flight change moves this with
        // it exactly as the three render-extent terms already move.
        .saturating_add(upscale_output_bytes(extents.output))
        .saturating_add(upscaler_sdk_bytes)
}

/// The static-BLAS residency budget: one third of the DEVICE_LOCAL heap that
/// is left after [`screen_scaled_reservation_bytes`], clamped between
/// [`MIN_BLAS_BUDGET_BYTES`] and `MAX_BLAS_BUDGET_BYTES`. The upper bound is
/// essential when a Vulkan implementation reports system RAM as DEVICE_LOCAL:
/// it prevents the BLAS cache from turning that host-memory total into an OOM
/// allowance. Pure so the unit test can pin the math without a live Vulkan
/// device.
///
/// #3839 — `reserved_bytes` used to be absent, and the `/3` was the entire
/// model of "leave room for everything else". That model was written when
/// everything else meant textures, geometry pools and a framebuffer; it now
/// competes with a resolution-scaled floor that reaches ~2.3 GB at native 4K
/// and *grows at runtime* when the window does. Subtracting first keeps the
/// budget honest on the small-VRAM cards where eviction actually has to work —
/// on a 6 GB card at 1080p the old math handed BLAS 2 GB while ~1.1 GB was
/// already committed elsewhere, so nothing evicted until the allocator failed.
#[inline]
pub(super) fn blas_budget_for_heap(
    heap_bytes: vk::DeviceSize,
    reserved_bytes: vk::DeviceSize,
) -> vk::DeviceSize {
    (heap_bytes.saturating_sub(reserved_bytes) / 3)
        .clamp(MIN_BLAS_BUDGET_BYTES, MAX_BLAS_BUDGET_BYTES)
}

/// Measure the DEVICE_LOCAL heap that will actually back a BLAS result buffer.
/// A requirements-only probe uses the same usage flags as the real allocation,
/// and the memory-type selection mirrors gpu-allocator's `GpuOnly` policy. This
/// avoids both summing aliased heaps and treating an unrelated small BAR
/// aperture as the capacity of main VRAM (#3043).
///
/// Returns the raw heap size; [`blas_budget_for_heap`] turns it into a budget.
/// The split exists so a resize can re-derive the budget against a new
/// reservation without re-probing the device (#3839).
pub(super) fn probe_blas_heap_bytes(
    instance: &ash::Instance,
    device: &ash::Device,
    physical_device: vk::PhysicalDevice,
) -> Result<vk::DeviceSize> {
    let create_info = vk::BufferCreateInfo::default()
        .size(256)
        .usage(
            vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    // SAFETY: `device` is live; `create_info` is fully initialized and
    // borrowed only for this call. The returned probe is destroyed below.
    let probe = unsafe {
        device
            .create_buffer(&create_info, None)
            .context("create BLAS memory-requirements probe buffer")?
    };
    // SAFETY: `probe` was just created by `device` and remains live.
    let requirements = unsafe { device.get_buffer_memory_requirements(probe) };
    // SAFETY: requirements have been copied out and no command buffer or
    // allocation references this unbound probe buffer.
    unsafe { device.destroy_buffer(probe, None) };

    // SAFETY: `physical_device` was selected from `instance` and both handles
    // remain live for the renderer context's lifetime.
    let mem_props = unsafe { instance.get_physical_device_memory_properties(physical_device) };
    Ok(
        super::super::device::device_local_heap_bytes_for_memory_type_bits(
            &mem_props,
            requirements.memory_type_bits,
        )
        .unwrap_or(0),
    )
}

/// Build the 8-bit ray-query mask for one TLAS instance.
///
/// Every instance occupies one explicit visibility category. Emitters select
/// arbitrary unions of the same bits, so a legacy architecture-only source,
/// a full physical emitter, and a gameplay query all use one vocabulary.
///
/// #2238 — a real two-layer-refractive `MultiLayerParallax` surface (kind
/// 11, non-zero `multi_layer_refraction_scale`) is also a caustic-refraction
/// SOURCE per the CPU gate (`draw::is_refractive_glass`, shared by
/// `is_caustic_source` and `needs_two_sided_blend_split`), so it needs the
/// same glass layer as literal glass. Left in an opaque layer, an MLP
/// refractor is shadow-masked as opaque while still
/// depositing its own caustic — the shadow ray traceShadowTransmittance
/// issues against its own instance for that caustic never treats it as
/// non-occluding, so the surface can self-illuminate its own back face.
#[inline]
pub(super) fn shadow_mask_for_instance(
    material_kind: u32,
    render_layer: byroredux_core::ecs::components::RenderLayer,
    alpha_blend: bool,
    dst_blend: u8,
    multi_layer_refraction_scale: f32,
) -> u8 {
    // Keep in lockstep with `context::draw::is_refractive_glass` — both
    // answer "is this the same authored refractive-glass-family surface".
    let is_refractive_glass = material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_GLASS
        || (material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_MULTI_LAYER_PARALLAX
            && multi_layer_refraction_scale > 0.0);
    if is_refractive_glass {
        crate::shader_constants::VISIBILITY_LAYER_GLASS as u8
    } else if material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_EFFECT_SHADER
        || material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_FIRE_REFRACTION
        || is_legacy_fx_card(material_kind, alpha_blend, dst_blend)
    {
        crate::shader_constants::VISIBILITY_LAYER_EFFECT as u8
    // Character meshes frequently carry a blended hair, lashes, or clothing
    // submesh alongside their opaque body. A mask is per draw rather than per
    // texel, so classifying every blended actor draw as an effect removed the
    // actor entirely from opaque shadow rays. Preserve the actor bucket for
    // ordinary blended materials; real glass and effect kinds were handled
    // above and remain non-opaque.
    } else if render_layer == byroredux_core::ecs::components::RenderLayer::Actor {
        crate::shader_constants::VISIBILITY_LAYER_DYNAMIC_ACTOR as u8
    } else {
        use byroredux_core::ecs::components::RenderLayer;
        // 2026-09-21 single-sided-wall light-leak fix: alpha-blended
        // NON-actor meshes keep their render layer's opaque visibility
        // bucket. The previous blanket `alpha_blend → EFFECT` divert made
        // every blended kit piece — Nordic-ruin ice/frost wall panels,
        // window and door planes — invisible to shadow rays of every light
        // whose mask excludes EFFECT (all unflagged ESM room lights), so
        // walls read as lit from lights behind them and far-side objects
        // shadowed through (Bleak Falls Barrow 01 census: 636/5594
        // instances shadow-invisible). True non-occluders are separated by
        // MATERIAL KIND above (effect shader, fire refraction, refractive
        // glass) — the authored "not solid" signal — and, for the pre-Skyrim
        // families whose kind is not that signal on its own, by
        // `is_legacy_fx_card` (#4576, #4834). Ordinary alpha-over blends reach
        // here and keep their opaque bucket, and so does non-blended
        // no-lighting geometry.
        match render_layer {
            RenderLayer::Architecture => {
                crate::shader_constants::VISIBILITY_LAYER_ARCHITECTURE as u8
            }
            RenderLayer::Clutter => crate::shader_constants::VISIBILITY_LAYER_STATIC_PROP as u8,
            RenderLayer::Actor => crate::shader_constants::VISIBILITY_LAYER_DYNAMIC_ACTOR as u8,
            // RenderLayer currently combines cutout foliage/fences with true
            // decals. The dedicated layer preserves that distinction in the
            // visibility contract until material import splits the producer.
            RenderLayer::Decal => crate::shader_constants::VISIBILITY_LAYER_FOLIAGE as u8,
        }
    }
}

/// Why `shadow_mask_for_instance` routed an instance away from the bucket
/// its [`RenderLayer`] alone would have chosen (#3305).
///
/// The mask function tests refractive glass, then the effect family, then
/// preserves ordinary actor meshes; every other instance — alpha-blended or
/// not — keeps its render layer's bucket (the 2026-09-11 blend divert was
/// removed 2026-09-21: it made blended wall/door kit pieces shadow-
/// invisible). These are ordered, mutually exclusive causes, not independent
/// flags. Returning the first match is what makes the census counters
/// partition rather than double-count.
///
/// `None` means the render layer decided, which for `RenderLayer::Actor` is
/// `VISIBILITY_LAYER_DYNAMIC_ACTOR` — inside `ALL_OPAQUE`, so the instance
/// casts a shadow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MaskDivertCause {
    RefractiveGlass,
    EffectShader,
    FireRefraction,
}

/// Gamebryo `DstBlendMode::ONE` — additive destination. The engine's own
/// sort slot treats `dst_blend == 0` as the additive branch
/// (`byroredux/src/render/mod.rs`, `blend_pipeline_slot`); 0 is ONE in
/// the Gamebryo enum, not "disabled".
const GAMEBRYO_DST_BLEND_ONE: u8 = 0;

/// The pre-Skyrim "this card is not an occluder" signal: a BLENDED draw that is
/// either `BSShaderNoLightingProperty` (kind 102, FO3/FNV's effect import) or
/// additively blended (Oblivion's kind-0 beam/glow cards).
///
/// #4576 — Skyrim+ authors its effect family as `MATERIAL_KIND_EFFECT_SHADER`,
/// so the kind arms alone suffice there; FO3/FNV and Oblivion do not, and
/// without this the blend-divert removal put ground fog, light beams and glow
/// shells in opaque shadow buckets (4,699 FNV / 2,119 FO3 / 1,011 Oblivion
/// census instances shadowing the floor and cutting volumetric in-scatter at
/// every card).
///
/// #4834 — kind 102 alone is NOT that signal. It is the FO3/FNV "fullbright"
/// shader class and is applied to solid assets as well as FX: a census of the
/// vanilla FNV/FO3 meshes found 1,281 / 415 kind-102 meshes with no blending
/// at all, including aspen foliage, elevator door panels, armor and building
/// shells. Sent to the EFFECT layer they cast no shadow for any light, drop out
/// of volumetric occlusion, and vanish from the caustic and ground-cover rays.
/// #4576's own census counted blended cards, so kind 102 is honoured only
/// together with blending — the state the ground fog, mist, beams and glow
/// shells it targeted actually have. Additive blending was already gated on it.
///
/// `alpha_blend` is `AlphaBlend`-component presence, i.e. the NIF's blended
/// transparency (`has_alpha`), not alpha TEST: a cutout leaf card is not blended.
///
/// One function for [`shadow_mask_for_instance`] and [`mask_divert_cause`], so
/// the diagnostic twin cannot describe a different routing than the mask.
#[inline]
fn is_legacy_fx_card(material_kind: u32, alpha_blend: bool, dst_blend: u8) -> bool {
    alpha_blend
        && (material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_NO_LIGHTING
            || dst_blend == GAMEBRYO_DST_BLEND_ONE)
}

/// The cause, if any, that overrode the render layer for this instance.
///
/// Deliberately re-derives [`shadow_mask_for_instance`]'s routing rather
/// than having that function return a pair: the mask is on the
/// per-instance hot path of every TLAS build and this is diagnostic-only.
/// The two are equivalent foldings of one precedence chain — glass →
/// effect family → actor preservation → layer decides — which
/// `divert_cause_matches_the_mask_it_explains` pins over the full render
/// layer × material kind × alpha × refraction-scale space, so the
/// duplication cannot drift into a lie.
pub(super) fn mask_divert_cause(
    material_kind: u32,
    render_layer: byroredux_core::ecs::components::RenderLayer,
    alpha_blend: bool,
    dst_blend: u8,
    multi_layer_refraction_scale: f32,
) -> Option<MaskDivertCause> {
    let _ = render_layer;
    let is_refractive_glass = material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_GLASS
        || (material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_MULTI_LAYER_PARALLAX
            && multi_layer_refraction_scale > 0.0);
    if is_refractive_glass {
        Some(MaskDivertCause::RefractiveGlass)
    } else if material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_EFFECT_SHADER {
        Some(MaskDivertCause::EffectShader)
    } else if material_kind == crate::vulkan::scene_buffer::MATERIAL_KIND_FIRE_REFRACTION {
        Some(MaskDivertCause::FireRefraction)
    } else if is_legacy_fx_card(material_kind, alpha_blend, dst_blend) {
        // #4576 / #4834 — the same predicate as shadow_mask_for_instance's
        // EFFECT arm, not a copy of it. Labelled EffectShader: blended kind
        // 102 and additive cards ARE effect-family content on their games.
        Some(MaskDivertCause::EffectShader)
    } else {
        None
    }
}

/// Bound the number of missing static BLAS recovery may attempt this frame.
///
/// Required resident entries are protected by `StaticBlasWorkingSet` before
/// recovery. Restoring one can therefore no longer evict another required
/// caster, which caused the #3540 rebuild/evict cycle. The build admission
/// guard still counts all live and deferred allocations; only unused cache
/// entries may be retired to make room. A failed batch stops this frame.
///
/// Stop when required residency itself fills the budget, otherwise allow a
/// bounded attempt. Do NOT estimate missing meshes from the cache-wide mean:
/// a large unused mesh can make an affordable small working set look too
/// expensive and strand its shadows forever without ever attempting eviction.
/// Missing sizes are resolved by the actual builder, not this scheduling gate.
pub fn plan_static_blas_restore(
    missing: usize,
    required_resident_bytes: vk::DeviceSize,
    budget_bytes: vk::DeviceSize,
    per_frame_cap: usize,
) -> usize {
    if required_resident_bytes >= budget_bytes {
        return 0;
    }
    missing.min(per_frame_cap)
}
