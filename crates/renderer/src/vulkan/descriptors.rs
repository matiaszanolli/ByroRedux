//! Shared descriptor-set and image-barrier helpers.
//!
//! Builders for the three patterns that dominated the renderer:
//!
//! 1. `WriteDescriptorSet` for COMBINED_IMAGE_SAMPLER / STORAGE_IMAGE /
//!    STORAGE_BUFFER / UNIFORM_BUFFER (82+ sites across 10 modules).
//! 2. `ImageMemoryBarrier` for UNDEFINED→GENERAL on a single-mip COLOR
//!    image (the `initialize_layouts` pattern shared by bloom, svgf,
//!    caustic, taa, volumetrics).
//! 3. Descriptor pool construction with size + max-sets boilerplate.
//!
//! Every helper is a pure builder — it produces a `vk::WriteDescriptorSet`
//! / `vk::ImageMemoryBarrier` byte-equivalent to the inline form, so
//! migration sites can swap in without changing barrier sequencing
//! (the project's policy on Vulkan changes that aren't visible to
//! `cargo test` — see the speculative-Vulkan-fixes feedback memo).
//!
//! Note on queue family indices:
//! * `image_barrier_undef_to_general` leaves `src_queue_family_index`
//!   and `dst_queue_family_index` at their `default()` value (0) to
//!   match every existing `initialize_layouts` site. ByroRedux submits
//!   exclusively to graphics queue family 0, so this is functionally
//!   equivalent to `VK_QUEUE_FAMILY_IGNORED` on the dev hardware.
//! * The texture-upload helpers (`image_barrier_undef_to_transfer_dst`
//!   and `image_barrier_transfer_dst_to_shader_read`) explicitly set
//!   `VK_QUEUE_FAMILY_IGNORED` to match the long-standing
//!   `texture::from_rgba` / `record_dds_upload` convention.
//!
//! Tightening barrier helpers to all-IGNORED is a separate change that
//! needs RenderDoc validation; mixing styles here preserves byte-
//! equivalence with the pre-#1046 inline code.

use anyhow::Context;
use ash::vk;

// ── WriteDescriptorSet helpers ──────────────────────────────────────

/// `COMBINED_IMAGE_SAMPLER` write — sampler + view + layout per element
/// in `info`.
#[inline]
pub fn write_combined_image_sampler<'a>(
    dst_set: vk::DescriptorSet,
    binding: u32,
    info: &'a [vk::DescriptorImageInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(dst_set)
        .dst_binding(binding)
        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .image_info(info)
}

/// `COMBINED_IMAGE_SAMPLER` write at a specific array element — the
/// bindless-texture-registry shape (a single `info` landing at
/// `array_element` within binding 0's descriptor array), as opposed to
/// `write_combined_image_sampler`'s "one write starting at element 0"
/// shape.
#[inline]
pub fn write_combined_image_sampler_at<'a>(
    dst_set: vk::DescriptorSet,
    binding: u32,
    array_element: u32,
    info: &'a vk::DescriptorImageInfo,
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(dst_set)
        .dst_binding(binding)
        .dst_array_element(array_element)
        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .image_info(std::slice::from_ref(info))
}

/// `STORAGE_IMAGE` write — view + layout per element in `info`, sampler
/// field unused (storage images don't carry samplers).
#[inline]
pub fn write_storage_image<'a>(
    dst_set: vk::DescriptorSet,
    binding: u32,
    info: &'a [vk::DescriptorImageInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(dst_set)
        .dst_binding(binding)
        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
        .image_info(info)
}

// ── DescriptorImageInfo helpers (#6148) ─────────────────────────────

/// A sampled image in `SHADER_READ_ONLY_OPTIMAL` — the `COMBINED_IMAGE_SAMPLER`
/// element of a pass that reads an attachment or texture.
#[inline]
pub fn sampled_image_info(sampler: vk::Sampler, view: vk::ImageView) -> vk::DescriptorImageInfo {
    image_info(sampler, view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
}

/// A sampled image that lives in `GENERAL` (a compute pass's storage target
/// read back through a sampler: history, mip chains, froxels).
#[inline]
pub fn general_sampled_image_info(sampler: vk::Sampler, view: vk::ImageView) -> vk::DescriptorImageInfo {
    image_info(sampler, view, vk::ImageLayout::GENERAL)
}

/// A depth attachment sampled after its render pass, in
/// `DEPTH_STENCIL_READ_ONLY_OPTIMAL` (SSAO, caustics, SVGF a-trous, composite).
#[inline]
pub fn depth_read_only_image_info(sampler: vk::Sampler, view: vk::ImageView) -> vk::DescriptorImageInfo {
    image_info(sampler, view, vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
}

/// A sampled image in a layout only the caller knows (composite's indirect and
/// shadow-correction inputs fall back to a placeholder view whose layout
/// differs). Prefer the fixed-layout helpers above when the layout is known.
#[inline]
pub fn image_info(sampler: vk::Sampler, view: vk::ImageView, layout: vk::ImageLayout) -> vk::DescriptorImageInfo {
    vk::DescriptorImageInfo::default()
        .sampler(sampler)
        .image_view(view)
        .image_layout(layout)
}

/// A `STORAGE_IMAGE` element: view in `GENERAL`, no sampler.
#[inline]
pub fn storage_image_info(view: vk::ImageView) -> vk::DescriptorImageInfo {
    vk::DescriptorImageInfo::default()
        .image_view(view)
        .image_layout(vk::ImageLayout::GENERAL)
}

// ── DescriptorSetLayoutBinding helpers ───────────────────────────────

/// One single-descriptor layout binding: `binding` of type `ty`, visible to
/// `stages`. The layout-side twin of the `write_*` helpers below (#5593) —
/// before it, ~150 passes restated the same five-line chain, and a copied
/// layout is exactly the drift `reflect::validate_set_layout` (#427) exists to
/// catch after the fact. Generic over the lifetime so a caller may still chain
/// `.immutable_samplers(..)` onto the result.
#[inline]
pub fn layout_binding<'a>(
    binding: u32,
    ty: vk::DescriptorType,
    stages: vk::ShaderStageFlags,
) -> vk::DescriptorSetLayoutBinding<'a> {
    vk::DescriptorSetLayoutBinding::default()
        .binding(binding)
        .descriptor_type(ty)
        .descriptor_count(1)
        .stage_flags(stages)
}

/// [`layout_binding`] for the compute-only bindings that make up most pass
/// layouts (112 of the original ~150 hand-written blocks).
#[inline]
pub fn compute_binding<'a>(
    binding: u32,
    ty: vk::DescriptorType,
) -> vk::DescriptorSetLayoutBinding<'a> {
    layout_binding(binding, ty, vk::ShaderStageFlags::COMPUTE)
}

/// A descriptor buffer binding for the whole of `buffer` (offset 0, `size` bytes).
///
/// The buffer and its bound size always travel together, so the descriptor-write helpers that
/// take several buffers take these instead of a `buffer, size` pair per binding.
#[inline]
pub fn whole_buffer(buffer: vk::Buffer, size: vk::DeviceSize) -> vk::DescriptorBufferInfo {
    vk::DescriptorBufferInfo { buffer, offset: 0, range: size }
}

/// `STORAGE_BUFFER` write.
#[inline]
pub fn write_storage_buffer<'a>(
    dst_set: vk::DescriptorSet,
    binding: u32,
    info: &'a [vk::DescriptorBufferInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(dst_set)
        .dst_binding(binding)
        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
        .buffer_info(info)
}

/// `UNIFORM_BUFFER` write.
#[inline]
pub fn write_uniform_buffer<'a>(
    dst_set: vk::DescriptorSet,
    binding: u32,
    info: &'a [vk::DescriptorBufferInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(dst_set)
        .dst_binding(binding)
        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
        .buffer_info(info)
}

/// `ACCELERATION_STRUCTURE_KHR` write — single TLAS, `descriptor_count = 1`.
///
/// The TLAS handle is carried in `accel` (a
/// `WriteDescriptorSetAccelerationStructureKHR` the caller has already
/// pointed at its `[tlas]` slice); the returned write borrows it via
/// `push_next`, so `accel` and the slice it holds must outlive the write
/// and stay alive through `update_descriptor_sets`. Consolidates the
/// byte-identical per-frame `write_tlas` builders in the scene buffer,
/// caustic, and volumetrics descriptor sets (#1752 / TD2-003) — only the
/// destination set and binding differ between them.
#[inline]
pub fn write_acceleration_structure<'a>(
    dst_set: vk::DescriptorSet,
    binding: u32,
    accel: &'a mut vk::WriteDescriptorSetAccelerationStructureKHR<'_>,
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(dst_set)
        .dst_binding(binding)
        .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
        .descriptor_count(1)
        .push_next(accel)
}

// ── ImageSubresourceRange helpers ────────────────────────────────────

/// `COLOR` aspect, mip 0, single mip, single array layer — the shape
/// every storage-image / single-mip texture barrier uses.
#[inline]
pub fn color_subresource_single_mip() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    }
}

/// `COLOR` aspect, all requested mips and array layers: six layers for a
/// cubemap upload, one for an ordinary DDS upload.
#[inline]
pub fn color_subresource_mips_layers(
    level_count: u32,
    layer_count: u32,
) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count,
        base_array_layer: 0,
        layer_count,
    }
}

/// #5809 — the clamp-to-edge point/linear sampler every full-screen pass
/// creates. Fifteen sites hand-built the same `SamplerCreateInfo` chain
/// (filter pair, three CLAMP_TO_EDGE address modes, optional NEAREST mip
/// mode for history/transport textures); a sampler policy change
/// (anisotropy, debug names, unnormalised coordinates) is now one edit.
/// The two genuinely different samplers (helpers.rs's shadow sampler,
/// texture_registry's wrap/repeat sampler) stay hand-built; the depth-history,
/// placeholder-AO and ground-cover bench samplers are clamp samplers too (#6155).
///
/// # Safety
/// `device` must be a live logical device. The caller owns the returned
/// `vk::Sampler` and must destroy it (in its partial-destroy path) before the
/// device is destroyed, and not while a submission that samples it is pending.
pub(crate) unsafe fn clamp_sampler(
    device: &ash::Device,
    filter: vk::Filter,
    mip: vk::SamplerMipmapMode,
) -> Result<vk::Sampler, anyhow::Error> {
    // SAFETY: the info is fully populated; the caller owns the handle and
    // frees it in its partial-destroy path, same contract every migrated
    // site already documented.
    unsafe {
        device
            .create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(filter)
                    .min_filter(filter)
                    .mipmap_mode(mip)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
            .context("clamp-to-edge sampler")
    }
}

// ── MemoryBarrier (global) helper ───────────────────────────────────

/// Emit a single global-memory pipeline barrier on `cmd`.
///
/// Thin wrapper around `device.cmd_pipeline_barrier` for the pattern
/// shared by all 13 renderer barrier sites: one `vk::MemoryBarrier`
/// (no buffer / image specifics), `DependencyFlags::empty()`, and empty
/// buffer- and image-barrier slices. Replaces the 8-line boilerplate at
/// every call site without changing any access-mask semantics — all flag
/// choices remain at the call site. See #1061 / TD3-103.
///
/// # Safety
/// `cmd` must be a recording command buffer owned by the caller.
/// Correct `src_stage` / `src_access` / `dst_stage` / `dst_access`
/// values are the caller's responsibility — validation layers catch
/// mismatches at runtime.
#[inline]
pub(crate) unsafe fn memory_barrier(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    src_stage: vk::PipelineStageFlags,
    src_access: vk::AccessFlags,
    dst_stage: vk::PipelineStageFlags,
    dst_access: vk::AccessFlags,
) {
    // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
    // covered by the caller contract documented on the function.
    unsafe {
        let barrier = vk::MemoryBarrier::default()
            .src_access_mask(src_access)
            .dst_access_mask(dst_access);
        device.cmd_pipeline_barrier(
            cmd,
            src_stage,
            dst_stage,
            vk::DependencyFlags::empty(),
            std::slice::from_ref(&barrier),
            &[],
            &[],
        );
    }
}

// ── ImageMemoryBarrier helpers ───────────────────────────────────────

/// UNDEFINED → GENERAL on a single-mip COLOR image with access masks
/// matching the shared `initialize_layouts` pattern across
/// bloom/svgf/caustic/taa/volumetrics:
///   src_access = empty
///   dst_access = SHADER_READ | SHADER_WRITE
/// Caller is responsible for the surrounding `cmd_pipeline_barrier`
/// invocation (TOP_OF_PIPE → COMPUTE_SHADER in every call site today).
#[inline]
pub fn image_barrier_undef_to_general(image: vk::Image) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::empty())
        .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE)
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(vk::ImageLayout::GENERAL)
        .image(image)
        .subresource_range(color_subresource_single_mip())
}

/// UNDEFINED → SHADER_READ_ONLY_OPTIMAL one-shot discard-and-transition on
/// a single-mip COLOR image — the mirror shape of
/// [`image_barrier_undef_to_general`] for images whose steady state is
/// sampled rather than read-write bound. #4221 — `gbuffer.rs` and
/// `frame_upscaler.rs` each hand-rolled this identical barrier for their
/// one-time "previous frame" layout initialization (first-frame validation
/// error avoidance); this had nowhere to funnel through since only the
/// UNDEFINED → GENERAL shape had a shared helper.
///   src_access = empty (transition discards prior content; nothing to
///                make visible)
///   dst_access = SHADER_READ
/// NONE is the correct source stage for the surrounding
/// `cmd_pipeline_barrier` call on this transition (Vulkan 1.3 replacement
/// for the deprecated TOP_OF_PIPE-as-source-stage convention, #949/#1100).
#[inline]
pub fn image_barrier_undef_to_shader_read(image: vk::Image) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::empty())
        .dst_access_mask(vk::AccessFlags::SHADER_READ)
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        .image(image)
        .subresource_range(color_subresource_single_mip())
}

/// GENERAL → GENERAL compute-write-to-shader-read handoff on a
/// single-mip COLOR image — the shape shared by svgf/taa/caustic/
/// volumetrics/water_caustic at their compute→composite barrier:
///   src_access = SHADER_WRITE
///   dst_access = SHADER_READ
/// Layout stays GENERAL (composite's descriptor sets sample it as such).
/// Caller owns the surrounding `cmd_pipeline_barrier` stage masks — those
/// legitimately vary per site (COMPUTE_SHADER vs COMPUTE|FRAGMENT, etc).
#[inline]
pub fn image_barrier_general_write_to_read(image: vk::Image) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::SHADER_WRITE)
        .dst_access_mask(vk::AccessFlags::SHADER_READ)
        .old_layout(vk::ImageLayout::GENERAL)
        .new_layout(vk::ImageLayout::GENERAL)
        .image(image)
        .subresource_range(color_subresource_single_mip())
}

/// GENERAL → GENERAL shader-read-to-compute-write handoff on a single-mip
/// COLOR image — the mirror of [`image_barrier_general_write_to_read`] for a
/// history slot that last frame's pass sampled and this frame's pass is
/// about to overwrite:
///   src_access = SHADER_READ
///   dst_access = SHADER_WRITE
/// Layout stays GENERAL. Caller owns the surrounding `cmd_pipeline_barrier`
/// stage masks. A slot whose prior use may have been a clear needs
/// `TRANSFER_WRITE` in its source mask, which this helper deliberately does
/// not add — see [`clear_general_accumulator`].
#[inline]
pub fn image_barrier_general_read_to_write(image: vk::Image) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::SHADER_READ)
        .dst_access_mask(vk::AccessFlags::SHADER_WRITE)
        .old_layout(vk::ImageLayout::GENERAL)
        .new_layout(vk::ImageLayout::GENERAL)
        .image(image)
        .subresource_range(color_subresource_single_mip())
}

/// Zero a GENERAL-layout per-FIF accumulator: barrier in, clear, barrier out.
///
/// The whole sandwich, because the part that keeps getting dropped is not the
/// clear but the *source scope* of the barrier before it. A per-frame-in-flight
/// accumulator's previous use of a given slot is `MAX_FRAMES_IN_FLIGHT` frames
/// ago, and that use may itself have been a clear — a skipped caustic frame, a
/// neutral volumetrics frame, a water pass that ran with no water. So the
/// source scope has to name `TRANSFER` / `TRANSFER_WRITE` or the clear-to-clear
/// edge is unsynchronised (#3646 / #3647). The fence does not cover it: #653
/// established that the masks must be right even where a fence happens to
/// serialise, because the fence is not what the validator or a future
/// frames-in-flight bump relies on.
///
/// That reasoning was worked out once and then hand-copied to three of the four
/// accumulators; `water_caustic` was missed and stayed on a `FRAGMENT`-only
/// source scope for five weeks (#3844). Here `TRANSFER` is added structurally,
/// so a caller cannot forget it — `consumer_stages` names only what reads or
/// writes the image as a shader resource, and the transfer half is not the
/// caller's to get wrong.
///
/// `consumer_stages` is used on both sides: flushed before the clear, waited on
/// after it. Passing the union of a slot's readers and writers is correct and
/// costs only ordering; naming too few is the bug this exists to prevent.
///
/// # Safety
/// `cmd` must be in the recording state, `image` device-owned and already in
/// `GENERAL` (an accumulator's one-time `UNDEFINED` → `GENERAL` transition
/// belongs to its own init path — this never performs it), and `range` must
/// cover only subresources of `image`.
pub unsafe fn clear_general_accumulator(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    range: vk::ImageSubresourceRange,
    clear_value: vk::ClearColorValue,
    consumer_stages: vk::PipelineStageFlags,
) {
    let to_clear = vk::ImageMemoryBarrier::default()
        // TRANSFER_WRITE: the prior visit to this slot may have been a clear.
        .src_access_mask(
            vk::AccessFlags::SHADER_READ
                | vk::AccessFlags::SHADER_WRITE
                | vk::AccessFlags::TRANSFER_WRITE,
        )
        .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
        .old_layout(vk::ImageLayout::GENERAL)
        .new_layout(vk::ImageLayout::GENERAL)
        .image(image)
        .subresource_range(range);
    // SAFETY: caller's contract — `cmd` recording, `image` device-owned and in
    // GENERAL, `range` within it. The barrier is well-formed and transitions
    // GENERAL → GENERAL, so it never discards contents.
    unsafe {
        device.cmd_pipeline_barrier(
            cmd,
            consumer_stages | vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_clear],
        );
    }

    // SAFETY: as above; the barrier just made `image` available for
    // TRANSFER_WRITE in GENERAL, which is a legal layout for a clear.
    unsafe {
        device.cmd_clear_color_image(cmd, image, vk::ImageLayout::GENERAL, &clear_value, &[range]);
    }

    let to_consume = vk::ImageMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
        // Both, not just READ: a slot's next visit may accumulate into it
        // (`imageAtomicAdd`) rather than sample it, and that is a WAW against
        // the zeros written here.
        .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE)
        .old_layout(vk::ImageLayout::GENERAL)
        .new_layout(vk::ImageLayout::GENERAL)
        .image(image)
        .subresource_range(range);
    // SAFETY: as above.
    unsafe {
        device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::TRANSFER,
            consumer_stages,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_consume],
        );
    }
}

/// SHADER_READ_ONLY_OPTIMAL → GENERAL on a single-mip COLOR image that a
/// render pass just finished producing (its documented `final_layout`) and
/// that a compute shader is about to read-modify-write as a storage image.
/// #2796 / REN-D16-01 — `BloomPipeline::apply_to_scene`'s only caller:
/// `composite`'s render pass leaves its scene attachment
/// SHADER_READ_ONLY_OPTIMAL, and nothing else in the frame transitions it
/// before the bloom-apply compute step needs GENERAL for `imageLoad` +
/// `imageStore`.
///   src_access = SHADER_READ
///   dst_access = SHADER_READ | SHADER_WRITE
#[inline]
pub fn image_barrier_shader_read_to_general(image: vk::Image) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::SHADER_READ)
        .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE)
        .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        .new_layout(vk::ImageLayout::GENERAL)
        .image(image)
        .subresource_range(color_subresource_single_mip())
}

/// GENERAL → SHADER_READ_ONLY_OPTIMAL on a single-mip COLOR image after a
/// compute read-modify-write, restoring the layout `frame_upscaler.rs`
/// requires on entry (its documented "composition's output layout"
/// contract — FSR and the native bridge both assume composite's render
/// pass was the last writer). #2796 / REN-D16-01's counterpart to
/// [`image_barrier_shader_read_to_general`].
///   src_access = SHADER_WRITE
///   dst_access = SHADER_READ
#[inline]
pub fn image_barrier_general_to_shader_read(image: vk::Image) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::SHADER_WRITE)
        .dst_access_mask(vk::AccessFlags::SHADER_READ)
        .old_layout(vk::ImageLayout::GENERAL)
        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        .image(image)
        .subresource_range(color_subresource_single_mip())
}

/// Any layout → GENERAL on every array layer of a single-mip COLOR image,
/// ahead of a compute pass that overwrites all of them. #4349 — the sky-cube
/// bake (`CUBE_FACES` layers) and the ground-cover bench bake (one layer per
/// resident cell) each hand-rolled this.
///   src_queue_family = dst_queue_family = QUEUE_FAMILY_IGNORED
///   src_access = `src_access` (empty from UNDEFINED; whatever last read it
///                otherwise)
///   dst_access = SHADER_WRITE
#[inline]
pub fn image_barrier_to_general_write_layers(
    image: vk::Image,
    old_layout: vk::ImageLayout,
    src_access: vk::AccessFlags,
    layer_count: u32,
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .src_access_mask(src_access)
        .dst_access_mask(vk::AccessFlags::SHADER_WRITE)
        .old_layout(old_layout)
        .new_layout(vk::ImageLayout::GENERAL)
        .image(image)
        .subresource_range(color_subresource_mips_layers(1, layer_count))
}

/// GENERAL → SHADER_READ_ONLY_OPTIMAL on every array layer of a single-mip
/// COLOR image — the layered counterpart of
/// [`image_barrier_general_to_shader_read`], following the
/// [`image_barrier_transfer_dst_to_shader_read_layers`] convention of naming
/// `QUEUE_FAMILY_IGNORED` explicitly. The single-layer helper is not
/// rerouted through this one: its callers have always used the zeroed
/// family indices, and both forms mean "no ownership transfer".
///   src_access = SHADER_WRITE
///   dst_access = SHADER_READ
#[inline]
pub fn image_barrier_general_to_shader_read_layers(
    image: vk::Image,
    layer_count: u32,
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .src_access_mask(vk::AccessFlags::SHADER_WRITE)
        .dst_access_mask(vk::AccessFlags::SHADER_READ)
        .old_layout(vk::ImageLayout::GENERAL)
        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        .image(image)
        .subresource_range(color_subresource_mips_layers(1, layer_count))
}

/// UNDEFINED → TRANSFER_DST_OPTIMAL on a (potentially multi-mip) COLOR
/// image. Mirrors the explicit `texture.rs` convention:
///   src_queue_family = dst_queue_family = QUEUE_FAMILY_IGNORED
///   src_access = empty
///   dst_access = TRANSFER_WRITE
/// Used as the first half of a texture upload (UNDEFINED → DST, copy,
/// DST → SHADER_READ).
#[inline]
pub fn image_barrier_undef_to_transfer_dst(
    image: vk::Image,
    mip_count: u32,
) -> vk::ImageMemoryBarrier<'static> {
    image_barrier_undef_to_transfer_dst_layers(image, mip_count, 1)
}

#[inline]
pub fn image_barrier_undef_to_transfer_dst_layers(
    image: vk::Image,
    mip_count: u32,
    layer_count: u32,
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(color_subresource_mips_layers(mip_count, layer_count))
        .src_access_mask(vk::AccessFlags::empty())
        .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
}

/// TRANSFER_DST_OPTIMAL → SHADER_READ_ONLY_OPTIMAL on a (potentially
/// multi-mip) COLOR image. Pair with `image_barrier_undef_to_transfer_dst`.
#[inline]
pub fn image_barrier_transfer_dst_to_shader_read(
    image: vk::Image,
    mip_count: u32,
) -> vk::ImageMemoryBarrier<'static> {
    image_barrier_transfer_dst_to_shader_read_layers(image, mip_count, 1)
}

#[inline]
pub fn image_barrier_transfer_dst_to_shader_read_layers(
    image: vk::Image,
    mip_count: u32,
    layer_count: u32,
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(color_subresource_mips_layers(mip_count, layer_count))
        .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
        .dst_access_mask(vk::AccessFlags::SHADER_READ)
}

// ── Descriptor pool builder ─────────────────────────────────────────

/// Builder for `vk::DescriptorPool` that accumulates `(type, count)`
/// entries and materialises the pool with `build()`. Folds the
/// `DescriptorPoolSize[]` + `DescriptorPoolCreateInfo` + raw
/// `create_descriptor_pool` boilerplate present in 8 pipelines.
///
/// `text`, not `ignore` (#3348): undefined locals and an unimported `vk`, so
/// this can never build — `ignore` still compiled it under
/// `cargo test -- --ignored` and failed there.
/// ```text
/// let pool = DescriptorPoolBuilder::new()
///     .pool(vk::DescriptorType::COMBINED_IMAGE_SAMPLER, n_samplers)
///     .pool(vk::DescriptorType::UNIFORM_BUFFER, n_ubos)
///     .max_sets(n_sets)
///     .build(device, "ssao descriptor pool")?;
/// ```
pub struct DescriptorPoolBuilder {
    sizes: Vec<vk::DescriptorPoolSize>,
    max_sets: u32,
    flags: vk::DescriptorPoolCreateFlags,
}

impl Default for DescriptorPoolBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DescriptorPoolBuilder {
    pub fn new() -> Self {
        Self {
            sizes: Vec::with_capacity(4),
            max_sets: 0,
            flags: vk::DescriptorPoolCreateFlags::empty(),
        }
    }

    /// Append a `(descriptor_type, count)` pool entry. Calling with the
    /// same `ty` twice is allowed (Vulkan sums the counts).
    pub fn pool(mut self, ty: vk::DescriptorType, descriptor_count: u32) -> Self {
        self.sizes.push(vk::DescriptorPoolSize {
            ty,
            descriptor_count,
        });
        self
    }

    /// Derive pool sizes from a layout's bindings (#1030 /
    /// REN-D10-NEW-09/10). Sums `descriptor_count` per
    /// `DescriptorType` across `bindings` then multiplies by
    /// `set_count` (the number of sets that will be allocated from
    /// this pool — typically `MAX_FRAMES_IN_FLIGHT`).
    ///
    /// Lets the layout-bindings array act as the single source of
    /// truth for both `vkCreateDescriptorSetLayout` and pool sizing.
    /// Hand-derived sizes silently lag any binding added to the
    /// layout — the audit caught composite (7 samplers) and svgf
    /// (8+2+1) on that drift. Self-derived sizes prevent it.
    ///
    /// `max_sets` is NOT set here — the caller chooses it separately
    /// (often `set_count` itself, but tests + non-FIF pools can
    /// diverge).
    ///
    /// For pools that back multiple layouts (e.g. bloom's down +
    /// up pyramid layouts share one pool), chain
    /// [`Self::add_layout_bindings`] for each additional layout.
    pub fn from_layout_bindings(
        bindings: &[vk::DescriptorSetLayoutBinding],
        set_count: u32,
    ) -> Self {
        Self::new().add_layout_bindings(bindings, set_count)
    }

    /// Accumulate another layout's bindings into an existing builder.
    /// Lets one pool back multiple layouts (bloom's down + up pyramid
    /// sets, for example) while keeping the "layout is single source
    /// of truth" property of [`Self::from_layout_bindings`]. Entries
    /// with the same `DescriptorType` are merged with the existing
    /// pool sizes (`descriptor_count` summed) rather than emitted as
    /// duplicates — Vulkan requires each pool-sizes entry's type be
    /// unique.
    pub fn add_layout_bindings(
        mut self,
        bindings: &[vk::DescriptorSetLayoutBinding],
        set_count: u32,
    ) -> Self {
        use std::collections::BTreeMap;
        // Per-type totals for this layout. BTreeMap gives a
        // deterministic emission order so a regression test pinning
        // the pool-sizes vec layout stays stable across runs.
        let mut additions: BTreeMap<i32, u32> = BTreeMap::new();
        for b in bindings {
            *additions.entry(b.descriptor_type.as_raw()).or_insert(0) +=
                b.descriptor_count * set_count;
        }
        for (raw_ty, count) in additions {
            let ty = vk::DescriptorType::from_raw(raw_ty);
            if let Some(existing) = self.sizes.iter_mut().find(|s| s.ty == ty) {
                existing.descriptor_count += count;
            } else {
                self.sizes.push(vk::DescriptorPoolSize {
                    ty,
                    descriptor_count: count,
                });
            }
        }
        self
    }

    pub fn max_sets(mut self, n: u32) -> Self {
        self.max_sets = n;
        self
    }

    /// Pool create flags (e.g. `FREE_DESCRIPTOR_SET` for pools that
    /// need per-set `vkFreeDescriptorSets`).
    pub fn flags(mut self, flags: vk::DescriptorPoolCreateFlags) -> Self {
        self.flags = flags;
        self
    }

    /// Materialise the pool. `label` is the `anyhow::Context` annotation
    /// emitted if `create_descriptor_pool` fails.
    pub fn build(
        self,
        device: &ash::Device,
        label: &'static str,
    ) -> anyhow::Result<vk::DescriptorPool> {
        use anyhow::Context;
        let info = vk::DescriptorPoolCreateInfo::default()
            .flags(self.flags)
            .pool_sizes(&self.sizes)
            .max_sets(self.max_sets);
        unsafe {
            // SAFETY: `device` is the caller-provided live logical device;
            // `info` borrows `self.sizes`/`self.max_sets` which outlive this
            // call; the new pool handle is returned for the caller to own.
            device.create_descriptor_pool(&info, None)
        }
        .context(label)
    }

    /// Test-only accessor exposing the accumulated pool sizes so the
    /// `from_layout_bindings_*` regression tests can pin the
    /// derivation without `build()`'ing a real Vulkan pool.
    #[cfg(test)]
    pub(crate) fn sizes(&self) -> &[vk::DescriptorPoolSize] {
        &self.sizes
    }
}

// ── Compute-pass teardown ───────────────────────────────────────────

/// The four objects a compute pass owns beside its images and buffers, borrowed from the pass so
/// [`destroy_pass_objects`] can destroy and null them without the pass's struct changing shape
/// (#6371).
pub struct PassHandles<'a> {
    pub pipeline: &'a mut vk::Pipeline,
    pub layout: &'a mut vk::PipelineLayout,
    pub pool: &'a mut vk::DescriptorPool,
    pub set_layout: &'a mut vk::DescriptorSetLayout,
}

/// Destroy a compute pass's pipeline, pipeline layout, descriptor pool and set layout, in that
/// (reverse-of-creation) order, skipping each null handle and resetting each destroyed one to null.
/// The guard-and-null policy is what lets a pass's `destroy` run on the partially-initialised state
/// `try_or_cleanup!` leaves behind, and makes a second call a no-op. Construction has one home
/// (`pipeline::create_compute_pipeline`); this is teardown's.
///
/// # Safety
///
/// `device` must be the device that created every non-null handle, and no in-flight command buffer
/// may reference the pipeline, or sets allocated from the pool.
pub unsafe fn destroy_pass_objects(device: &ash::Device, handles: PassHandles<'_>) {
    // SAFETY: forwarded verbatim; the contract is this function's own.
    unsafe {
        destroy_pass_object_sets(
            device,
            PassHandleSets {
                pipelines: &mut [handles.pipeline],
                layouts: &mut [handles.layout],
                pool: handles.pool,
                set_layouts: &mut [handles.set_layout],
            },
        )
    }
}

/// [`PassHandles`] for a pass with several pipelines, layouts or set layouts sharing one descriptor
/// pool (bloom's down / up / apply trio, the local grid's sim and phase-bake pipelines).
pub struct PassHandleSets<'a, 'h> {
    pub pipelines: &'a mut [&'h mut vk::Pipeline],
    pub layouts: &'a mut [&'h mut vk::PipelineLayout],
    pub pool: &'h mut vk::DescriptorPool,
    pub set_layouts: &'a mut [&'h mut vk::DescriptorSetLayout],
}

/// [`destroy_pass_objects`] for [`PassHandleSets`]: every pipeline, then every pipeline layout, the
/// pool, then every set layout — the same order and guard-and-null policy, so a pass with several
/// of each tears down through one place too (#6371).
///
/// # Safety
///
/// As [`destroy_pass_objects`], for every handle in the sets.
pub unsafe fn destroy_pass_object_sets(device: &ash::Device, handles: PassHandleSets<'_, '_>) {
    for pipeline in handles.pipelines.iter_mut() {
        if **pipeline != vk::Pipeline::null() {
            // SAFETY: non-null per the guard, created by `device` per the function contract, and not
            // referenced by any in-flight command buffer.
            unsafe { device.destroy_pipeline(**pipeline, None) };
            **pipeline = vk::Pipeline::null();
        }
    }
    for layout in handles.layouts.iter_mut() {
        if **layout != vk::PipelineLayout::null() {
            // SAFETY: non-null per the guard; the pipelines that used it are destroyed first (above),
            // and no in-flight command buffer uses it.
            unsafe { device.destroy_pipeline_layout(**layout, None) };
            **layout = vk::PipelineLayout::null();
        }
    }
    if *handles.pool != vk::DescriptorPool::null() {
        // SAFETY: non-null per the guard; destroying the pool frees its sets, none of which an
        // in-flight command buffer binds per the function contract.
        unsafe { device.destroy_descriptor_pool(*handles.pool, None) };
        *handles.pool = vk::DescriptorPool::null();
    }
    for set_layout in handles.set_layouts.iter_mut() {
        if **set_layout != vk::DescriptorSetLayout::null() {
            // SAFETY: non-null per the guard; its pool and pipeline layouts are destroyed first
            // (above), so nothing still references it.
            unsafe { device.destroy_descriptor_set_layout(**set_layout, None) };
            **set_layout = vk::DescriptorSetLayout::null();
        }
    }
}

#[cfg(test)]
mod pass_teardown_tests {
    /// #6371 — the passes migrated onto [`super::destroy_pass_objects`] tear their pipeline, layout,
    /// pool and set layout down through it, not by hand: the hand-written copies had two guard
    /// policies (SVGF/TAA/caustic null-guarded, SSAO not), and the guarded one is what the
    /// `try_or_cleanup!` partial-init path needs. Passes still on the hand-written form are the
    /// issue's remaining work and are not listed here.
    #[test]
    fn migrated_passes_destroy_through_the_shared_helper() {
        const MIGRATED: &[(&str, &str)] = &[
            ("svgf.rs", include_str!("svgf.rs")),
            ("taa.rs", include_str!("taa.rs")),
            ("ssao.rs", include_str!("ssao.rs")),
            ("caustic.rs", include_str!("caustic.rs")),
            ("sky_cube.rs", include_str!("sky_cube.rs")),
            ("sky_cube/cloud_shadow.rs", include_str!("sky_cube/cloud_shadow.rs")),
            ("sky_cube/filter.rs", include_str!("sky_cube/filter.rs")),
            ("sky_cube/irradiance.rs", include_str!("sky_cube/irradiance.rs")),
            ("compute.rs", include_str!("compute.rs")),
            ("exposure_meter.rs", include_str!("exposure_meter.rs")),
            ("shadow_filter.rs", include_str!("shadow_filter.rs")),
            ("groundcover_models.rs", include_str!("groundcover_models.rs")),
            ("volumetrics.rs", include_str!("volumetrics.rs")),
            ("water.rs", include_str!("water.rs")),
            ("skin_compute.rs", include_str!("skin_compute.rs")),
            ("bloom.rs", include_str!("bloom.rs")),
            ("volumetrics/local_grid.rs", include_str!("volumetrics/local_grid.rs")),
            ("composite.rs", include_str!("composite.rs")),
            ("groundcover/frame.rs", include_str!("groundcover/frame.rs")),
            ("terrain_patch.rs", include_str!("terrain_patch.rs")),
        ];
        for &(name, src) in MIGRATED {
            // `strip_test_modules`, not a cut at the first test module: `sky_cube/filter.rs` declares
            // `#[cfg(test)] mod tests;` above its production code.
            let src = &crate::source_scan::strip_test_modules(src);
            assert!(
                src.contains("destroy_pass_objects(") || src.contains("destroy_pass_object_sets("),
                "{name} no longer destroys its compute-pass objects through descriptors::destroy_pass_objects"
            );
            for hand_written in [
                "destroy_pipeline(self.pipeline,",
                "destroy_pipeline_layout(self.pipeline_layout,",
                "destroy_pipeline_layout(self.layout,",
                "destroy_descriptor_pool(self.descriptor_pool,",
                "destroy_descriptor_pool(self.pool,",
                "destroy_descriptor_set_layout(self.descriptor_set_layout,",
                "destroy_descriptor_set_layout(self.set_layout,",
                "destroy_descriptor_set_layout(self.dsl,",
                "destroy_pipeline(self.apply_pipeline,",
                "destroy_pipeline(self.phase_bake_pipeline,",
                "destroy_descriptor_set_layout(self.apply_dsl,",
            ] {
                assert!(
                    !src.contains(hand_written),
                    "{name} hand-writes `{hand_written}` again; use destroy_pass_objects (#6371)"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5845 — the ground-cover family's pool sizes must derive from the
    /// layout bindings (`from_layout_bindings`), never hand-typed frame
    /// arithmetic: a `descriptor_count(<n> * frames)` silently lags any
    /// binding added to its layout and exhausts the pool at
    /// `allocate_descriptor_sets` on drivers that enforce limits.
    #[test]
    fn groundcover_pools_carry_no_hand_typed_frame_counts() {
        for (name, src) in [
            (
                "construct.rs",
                include_str!("groundcover/construct.rs"),
            ),
            (
                "groundcover_models.rs",
                include_str!("groundcover_models.rs"),
            ),
            (
                "groundcover_bench.rs",
                include_str!("groundcover_bench.rs"),
            ),
        ] {
            assert!(
                !src.contains("descriptor_count("),
                "{name}: pool sizes must come from DescriptorPoolBuilder::from_layout_bindings"
            );
        }
    }

    /// Pin the helper's per-type aggregation. The composite layout
    /// post-#1030 has 7 `COMBINED_IMAGE_SAMPLER` + 1 `UNIFORM_BUFFER`
    /// bindings; deriving from the array must produce exactly those
    /// two entries with the right per-set count.
    #[test]
    fn from_layout_bindings_aggregates_per_type() {
        let bindings: Vec<vk::DescriptorSetLayoutBinding> = (0..7u32)
            .map(|b| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(b)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            })
            .chain(std::iter::once(
                vk::DescriptorSetLayoutBinding::default()
                    .binding(7)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            ))
            .collect();
        let builder = DescriptorPoolBuilder::from_layout_bindings(&bindings, 2);
        let sizes = builder.sizes();
        assert_eq!(sizes.len(), 2, "two distinct DescriptorTypes");
        // BTreeMap iteration order is deterministic across runs;
        // COMBINED_IMAGE_SAMPLER = 1, UNIFORM_BUFFER = 6 — sampler
        // sorts first.
        assert_eq!(sizes[0].ty, vk::DescriptorType::COMBINED_IMAGE_SAMPLER);
        assert_eq!(sizes[0].descriptor_count, 7 * 2);
        assert_eq!(sizes[1].ty, vk::DescriptorType::UNIFORM_BUFFER);
        assert_eq!(sizes[1].descriptor_count, 2);
    }

    /// Multi-descriptor-count bindings (the bindless case) must scale
    /// by the binding's own `descriptor_count`, not collapse to 1.
    #[test]
    fn from_layout_bindings_respects_per_binding_count() {
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(1024) // bindless slot count
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let builder = DescriptorPoolBuilder::from_layout_bindings(&bindings, 1);
        let sizes = builder.sizes();
        assert_eq!(sizes.len(), 1);
        assert_eq!(sizes[0].descriptor_count, 1024);
    }

    /// #4343 — the paired history barriers volumetrics used to hand-roll:
    /// `read_to_write` must be the exact mirror of `write_to_read`, since a
    /// swapped mask pair would silently leave the recycled slot's write
    /// unsynchronised against last frame's read.
    #[test]
    fn general_read_to_write_mirrors_general_write_to_read() {
        let image = vk::Image::null();
        let to_write = image_barrier_general_read_to_write(image);
        let to_read = image_barrier_general_write_to_read(image);
        assert_eq!(to_write.src_access_mask, to_read.dst_access_mask);
        assert_eq!(to_write.dst_access_mask, to_read.src_access_mask);
        assert_eq!(to_write.src_access_mask, vk::AccessFlags::SHADER_READ);
        assert_eq!(to_write.dst_access_mask, vk::AccessFlags::SHADER_WRITE);
        for barrier in [to_write, to_read] {
            assert_eq!(barrier.old_layout, vk::ImageLayout::GENERAL);
            assert_eq!(barrier.new_layout, vk::ImageLayout::GENERAL);
            assert_eq!(barrier.subresource_range.layer_count, 1);
        }
    }

    /// #4349 — the layered bake helpers must cover every array layer the
    /// caller names (six cube faces, one per resident bench cell) rather than
    /// the single layer the unlayered family builds, and must keep the
    /// explicit `QUEUE_FAMILY_IGNORED` pair the migrated sites recorded.
    #[test]
    fn layered_bake_barriers_cover_every_layer() {
        let image = vk::Image::null();
        let to_general = image_barrier_to_general_write_layers(
            image,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::SHADER_READ,
            6,
        );
        assert_eq!(
            to_general.old_layout,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
        );
        assert_eq!(to_general.new_layout, vk::ImageLayout::GENERAL);
        assert_eq!(to_general.src_access_mask, vk::AccessFlags::SHADER_READ);
        assert_eq!(to_general.dst_access_mask, vk::AccessFlags::SHADER_WRITE);

        let to_read = image_barrier_general_to_shader_read_layers(image, 6);
        assert_eq!(to_read.old_layout, vk::ImageLayout::GENERAL);
        assert_eq!(
            to_read.new_layout,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
        );
        assert_eq!(to_read.src_access_mask, vk::AccessFlags::SHADER_WRITE);
        assert_eq!(to_read.dst_access_mask, vk::AccessFlags::SHADER_READ);

        for barrier in [to_general, to_read] {
            assert_eq!(barrier.subresource_range.layer_count, 6);
            assert_eq!(barrier.subresource_range.level_count, 1);
            assert_eq!(barrier.subresource_range.base_array_layer, 0);
            assert_eq!(barrier.src_queue_family_index, vk::QUEUE_FAMILY_IGNORED);
            assert_eq!(barrier.dst_queue_family_index, vk::QUEUE_FAMILY_IGNORED);
        }
        // The single-layer helper keeps its own (zeroed-family) shape.
        assert_eq!(
            image_barrier_general_to_shader_read(image)
                .subresource_range
                .layer_count,
            1
        );
    }

    /// Repeated `DescriptorType` across bindings collapses to a
    /// single pool entry with the summed count — matches Vulkan's
    /// requirement that each pool-sizes entry's type is unique.
    #[test]
    fn from_layout_bindings_dedupes_same_type() {
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(2)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        let builder = DescriptorPoolBuilder::from_layout_bindings(&bindings, 3);
        let sizes = builder.sizes();
        assert_eq!(sizes.len(), 1, "STORAGE_BUFFER × 2 bindings collapses");
        assert_eq!(sizes[0].descriptor_count, (1 + 2) * 3);
    }

    /// The core #1030 regression: adding a binding to the layout
    /// silently bumps the derived pool size. Pin this by adding a
    /// binding and re-deriving — the pre-#1030 hand-derived count
    /// would have stayed at the old value and tripped a startup
    /// pool-allocation failure.
    #[test]
    fn from_layout_bindings_tracks_new_bindings() {
        let mut bindings = vec![vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let before = DescriptorPoolBuilder::from_layout_bindings(&bindings, 2);
        assert_eq!(before.sizes()[0].descriptor_count, 2);
        // Simulate a future contributor adding a binding to the
        // layout without bumping any pool-size hand-count.
        bindings.push(
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        );
        let after = DescriptorPoolBuilder::from_layout_bindings(&bindings, 2);
        assert_eq!(
            after.sizes()[0].descriptor_count,
            4,
            "the new binding must lift the derived pool size automatically"
        );
    }
}

/// #5593 / #5594 / #5595 — the layout-side builders, the shared partial-teardown
/// macro and the `write_*` helpers are the only spellings: a pass that
/// restates its layout, redefines `try_or_cleanup!` or hand-rolls a descriptor
/// write is the copy-drift these helpers were made to end.
#[cfg(test)]
mod hand_rolled_descriptor_code_tests {
    fn rust_sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((path.to_string_lossy().into_owned(), text));
            }
        }
    }

    fn renderer_sources() -> Vec<(String, String)> {
        let mut out = Vec::new();
        rust_sources(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut out,
        );
        out
    }

    #[test]
    fn global_memory_barriers_use_the_shared_helper() {
        let raw_barrier = concat!("vk::MemoryBarrier::", "default()");
        for (path, text) in renderer_sources() {
            if !std::path::Path::new(&path).ends_with("vulkan/descriptors.rs") {
                assert!(
                    !text.contains(raw_barrier),
                    "{path} builds a global memory barrier directly. Use descriptors::memory_barrier (#7495)"
                );
            }
        }
    }

    /// Needles are composed at run time so this test's own text cannot match.
    #[test]
    fn passes_build_layouts_writes_and_teardown_through_the_shared_helpers() {
        let layout = format!("{}{}", "DescriptorSetLayoutBinding::", "default()");
        let write = format!("{}{}", "WriteDescriptorSet::", "default()");
        let macro_def = format!("{}{}", "macro_rules! try_or_", "cleanup");
        let raw_image_info = format!("{}{}", "DescriptorImageInfo::", "default()");
        let mut raw_image_infos = 0;
        for (path, text) in renderer_sources() {
            let production = crate::source_scan::production_text_or_whole(&text);
            let is_descriptors = path.ends_with("vulkan/descriptors.rs");
            // The bindless texture-array layout is the one non-uniform
            // binding (descriptor count + binding flags), and `reflect.rs`'s
            // single hit is a test fixture; both sit outside the builders.
            let layout_exempt = is_descriptors || path.ends_with("texture_registry/descriptors.rs");
            if !layout_exempt {
                assert!(
                    !production.contains(&layout),
                    "{path} hand-writes a layout binding — use descriptors::layout_binding / \
                     compute_binding (#5593)"
                );
            }
            if !is_descriptors {
                assert!(
                    !production.contains(&write),
                    "{path} hand-rolls a WriteDescriptorSet — use the descriptors::write_* \
                     helpers (#5595)"
                );
            }
            if !is_descriptors {
                raw_image_infos += production.matches(raw_image_info.as_str()).count();
            }
            if !path.ends_with("vulkan/mod.rs") {
                assert!(
                    !production.contains(&macro_def),
                    "{path} redefines try_or_cleanup! — use the shared one in vulkan/mod.rs (#5594)"
                );
            }
            // #5809 — a new bare `create_sampler(` outside this file is
            // almost certainly the clamp-to-edge point/linear shape
            // again. Allowlisted: the shadow sampler (helpers.rs), the
            // repeat/wrap sampler (texture_registry), sky_cube's
            // max_lod mip chain, and the REPEAT noise samplers
            // (cloud_noise, volumetrics density-noise).
            let sampler_exempt = matches!(
                path.as_str(),
                p if p.ends_with("vulkan/context/helpers.rs")
                    || p.ends_with("texture_registry/mod.rs")
                    || p.ends_with("vulkan/sky_cube.rs")
                    || p.ends_with("vulkan/cloud_noise.rs")
                    || p.ends_with("vulkan/volumetrics/init.rs")
                    || p.ends_with("sky_cube/filter/tests.rs")
            );
            if !is_descriptors && !sampler_exempt {
                assert!(
                    !production.contains(".create_sampler("),
                    "{path} hand-builds a sampler — use descriptors::clamp_sampler \
                     (or, if genuinely different, extend the allowlist with a \
                     reason) (#5809)"
                );
            }
        }
        // #6148 / #6369 — every image-info shape goes through a descriptors::
        // helper: sampled_image_info / general_sampled_image_info /
        // storage_image_info for the fixed layouts, depth_read_only_image_info
        // for a sampled depth attachment, and image_info when the layout is
        // only known at run time. None is left hand-built outside this file.
        assert_eq!(
            raw_image_infos, 0,
            "{raw_image_infos} hand-built DescriptorImageInfo chains outside descriptors.rs — use the \
             descriptors::*_image_info helpers (#6148/#6369)"
        );
    }

    /// #6064 — an attribute directly after a doc line, with another doc line
    /// after the attribute, means a new item was inserted into the middle of
    /// an existing item's doc block (#5809 spliced `clamp_sampler` into
    /// `memory_barrier`'s, leaving its `# Safety` on the wrong `unsafe fn`).
    #[test]
    fn no_item_is_spliced_into_another_items_doc_block() {
        let src = include_str!("descriptors.rs");
        let lines: Vec<&str> = src.lines().collect();
        for (n, window) in lines.windows(3).enumerate() {
            let [before, attr, after] = [window[0].trim(), window[1].trim(), window[2].trim()];
            assert!(
                !(before.starts_with("///") && attr.starts_with("#[") && after.starts_with("///")),
                "descriptors.rs:{}: `{attr}` sits between two doc lines — an item was spliced into another's doc block",
                n + 2
            );
        }
    }
}
