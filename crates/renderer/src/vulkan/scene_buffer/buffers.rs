//! `SceneBuffers` storage + lifecycle (`new` / `destroy` / accessors).
//!
//! Per-FIF descriptor sets + bindless texture array. `new()` does the full
//! allocation chain; the upload + descriptor-write methods live in their own
//! siblings.

use crate::vulkan::descriptors::layout_binding;
use byroredux_core::ecs::components::MAX_BONES_PER_MESH;

use super::super::allocator::SharedAllocator;
use super::super::buffer::{GpuBuffer, StagingGuard, StagingPool};
use super::super::descriptors::{
    write_storage_buffer, write_uniform_buffer, DescriptorPoolBuilder,
};
use super::super::sync::MAX_FRAMES_IN_FLIGHT;
use super::ray_budget::AdaptiveRayBudget;
use super::*;
use anyhow::{Context, Result};
use ash::vk;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct LightHeader {
    /// Light count for this frame. Rust never reads it back — the value
    /// is byte-copied straight to the SSBO via the std430-packed write
    /// in `upload::upload_lights`, where the shader consumes it as the
    /// scene-buffer header. Annotate to silence dead-code (TD2-203).
    #[allow(dead_code)]
    pub(super) count: u32,
    // First word is the GPU-published field-light count, zero on upload.
    pub(super) _pad: [u32; 3],
    // Include the invalid-light sentinel, and preserve the 16-byte alignment
    // of the following GpuLight array (MAX_LIGHTS == 1023).
    pub(super) previous_to_current: [u32; MAX_LIGHTS + 1],
}

/// #7385 — which per-frame SSBO uploads are inside an overflow episode that has already been logged.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct OverflowEpisodes {
    pub(super) lights: bool,
    pub(super) instances: bool,
    pub(super) previous_models: bool,
    pub(super) indirect_draws: bool,
}

/// Per-frame scene buffers and their descriptor sets.
pub struct SceneBuffers {
    /// One SSBO per frame-in-flight (header + light array).
    pub(super) light_buffers: Vec<GpuBuffer>,
    pub(super) light_history: super::light_history::LightHistory,
    /// Sibling dirty-gate for [`SceneBuffers::upload_lights`] — light
    /// buffers are only a few KB/frame so the win is small, but this
    /// closes the one per-frame SSBO upload that was still
    /// unconditional while `upload_instances`/`upload_materials`/
    /// `upload_indirect_draws` had already gained the gate.
    /// See #2036 / PERF-D4-01 and #878 for the template.
    pub(super) last_uploaded_light_hash: [Option<u64>; MAX_FRAMES_IN_FLIGHT],
    /// Most recent pre-cap light count and the prefix retained by the GPU
    /// SSBO. Unlike the upload hash these are refreshed on every call so the
    /// RT integrity snapshot cannot hide a repeated overflow behind the dirty
    /// upload gate.
    pub(super) last_light_counts: (u32, u32),
    /// #6493 — `(submitted, kept)` moved surface IDs from the latest
    /// `upload_moved_surface_ids`, for the RT integrity snapshot.
    pub(super) last_moved_surface_counts: (u32, u32),
    /// #6493 — the mover list is over its cap and that episode has been
    /// logged; cleared when the count falls back under the cap.
    pub(super) moved_surface_overflow_logged: bool,
    /// #7385 — the per-frame clamped uploads' overflow episodes (see
    /// `overflow_episode_starts`): one warn per episode, not one per frame.
    pub(super) overflow_episodes: OverflowEpisodes,
    /// One UBO per frame-in-flight (camera data).
    pub(super) camera_buffers: Vec<GpuBuffer>,
    /// DEVICE_LOCAL | STORAGE_BUFFER bone palette per frame-in-flight.
    /// Bound as descriptor binding 3 (current frame) and binding 12
    /// (previous frame, the OTHER slot in the ring — see SH-3 / #641).
    /// Post-M29.5 this buffer is exclusively a compute-write target:
    /// each frame's `skin_palette.comp` dispatch writes
    /// `palette[i] = bone_world[i] * bind_inverses[i]`, gated by the
    /// COMPUTE_SHADER_WRITE → (COMPUTE_SHADER_READ | VERTEX_SHADER_READ)
    /// barrier emitted from `draw_frame`. Slot 0 is always identity
    /// because [`build_render_data`] pushes identity to slot 0 of both
    /// M29.5 input arrays, so the GPU produces `identity × identity =
    /// identity` for that slot every frame.
    pub(super) bone_device_buffers: Vec<GpuBuffer>,
    /// M29.5 — per-frame raw bone-world matrices SSBO (staging pair).
    /// CPU writes one mat4 per palette slot here ([`upload_bone_inputs`]);
    /// [`record_bone_inputs_copy`] transfers staging → device before the
    /// `skin_palette.comp` dispatch reads it as `set 0, binding 0`. Same
    /// `MAX_TOTAL_BONES`-slot sizing as the existing palette pair.
    pub(super) bone_world_staging_buffers: Vec<GpuBuffer>,
    /// M29.5 — DEVICE_LOCAL companion of [`bone_world_staging_buffers`].
    /// Bound as the `BoneWorldBuffer` input to `skin_palette.comp`. Not
    /// bound on any raster descriptor set; the compute pass produces the
    /// palette consumed by every other consumer.
    pub(super) bone_world_device_buffers: Vec<GpuBuffer>,
    /// M29.6 — persistent inverse-bind-pose matrices SSBO. Single
    /// DEVICE_LOCAL buffer (NOT per-frame-in-flight) sized for
    /// `MAX_TOTAL_BONES × mat4` ≈ 12.6 MB. Written once per skinned-mesh
    /// first-sight via [`upload_pending_bind_inverses`]; read by
    /// `skin_palette.comp` (set 0 binding 1). Slot S's data lives at
    /// byte offset `S × MAX_BONES_PER_MESH × 64`; the slot pool
    /// ([`SkinSlotPool`]) maps each entity to a stable slot, so the
    /// bytes uploaded at first-sight remain correct for the lifetime
    /// of the entity.
    ///
    /// Slot 0 is the global identity slot. The first-sight upload at
    /// pool init (or build_render_data's seed) writes an identity
    /// matrix here so `palette[0] = bone_world[0] × bind_inverses[0]
    /// = identity × identity = identity`.
    pub(super) bind_inverses_persistent: GpuBuffer,
    /// M29.6 — HOST_VISIBLE staging buffer for first-sight
    /// `bind_inverses` uploads. Sized for
    /// `MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME × MAX_BONES_PER_MESH
    /// × mat4 ≈ 12.6 MB` (#2791 — was stale at "144 KB", 87× too small,
    /// from before the constant's #1284 re-bump; since #5583 the cap is
    /// `MAX_SKIN_SLOTS`, 1364). The renderer
    /// writes up to this many pending uploads into consecutive slots
    /// here, then records one `cmd_copy_buffer` per upload (each
    /// targeting a different slot offset in
    /// [`bind_inverses_persistent`]).
    pub(super) bind_inverse_upload_staging: GpuBuffer,
    /// M29.5 — highest byte offset covered by the sparse regions most
    /// recently written into the bone-world staging buffer by
    /// [`upload_bone_worlds`]. [`record_bone_world_copy`] uses this to size
    /// its visibility barrier; the actual copy regions are stored alongside
    /// it. M29.6 cleanup dropped the bind_inverse leg, so this covers only
    /// bone_world.
    pub(super) bone_input_upload_bytes: Vec<vk::DeviceSize>,
    /// Per-frame sparse copy regions for the bone-world staging→device
    /// transfer. Regions are full slot strides and are populated only for
    /// slots whose CPU pose is newer than this frame-in-flight buffer.
    pub(super) bone_world_copy_regions: Vec<Vec<vk::BufferCopy>>,
    /// #3991 — how many of `bone_world_copy_regions[frame]` this frame
    /// recorded, held until `queue_submit` succeeds.
    ///
    /// `record_bone_world_copy` used to mark the slots written as it recorded
    /// the copy, which is record-time state standing in for a submit-time
    /// fact. `draw_frame` has three `Err` sites below that point on which the
    /// command buffer is discarded, and a slot marked written for a copy that
    /// never ran keeps this frame-in-flight's device buffer on the previous
    /// pose indefinitely. `promote_bone_world_writes` applies the latch after
    /// the submit; `discard_bone_world_promotion` drops it.
    pub(super) bone_world_pending_promotion: Vec<usize>,
    /// Full bone-world span needed by `skin_palette.comp`'s dense dispatch.
    /// This is intentionally separate from `bone_input_upload_bytes`, which
    /// describes the sparse transfer range and may be zero on a clean frame.
    pub(super) bone_world_dispatch_bytes: Vec<vk::DeviceSize>,
    /// Per-slot write state for the sparse bone-world transfer. The high bit
    /// marks a slot pending; the low `MAX_FRAMES_IN_FLIGHT` bits record which
    /// per-frame device buffers have received the current pose.
    pub(super) bone_world_slot_states: Vec<u8>,
    /// Bones each palette slot's entity binds, indexed by slot ID: the copy of
    /// `SkinSlotPool::slot_bound_bones` that [`Self::upload_bone_worlds`] took
    /// this frame. The staging copy moves this many bones of a dirty slot, not
    /// the whole `MAX_BONES_PER_MESH` stride (BPP-UPL-001). Slot 0 is the
    /// reserved identity and always moves its full stride.
    pub(super) bone_world_slot_bound: Vec<u16>,
    /// Per-slot identity-padding seed state: bit `f` set means frame-in-flight
    /// `f`'s device `bone_world` buffer has not yet had this slot's padding
    /// (`[bound, MAX_BONES_PER_MESH)`) set to identity since the slot was last
    /// assigned. Raised by [`Self::queue_bone_world_padding_seeds`], cleared
    /// by [`Self::promote_bone_world_writes`] once the seeding copy is
    /// submitted (BPP-UPL-004).
    pub(super) bone_world_seed_states: Vec<u8>,
    /// Per frame-in-flight: the identity-padding copies `record_bone_world_copy`
    /// recorded, and the slots they cover. Held until the submit succeeds
    /// (same latch as `bone_world_pending_promotion`, #3991).
    pub(super) bone_world_seed_regions: Vec<Vec<vk::BufferCopy>>,
    pub(super) bone_world_seed_slots: Vec<Vec<u32>>,
    /// Bound-bone count of each first-sight bind-inverse upload staged this
    /// frame, parallel to the `pending` list `upload_pending_bind_inverses`
    /// took. `record_pending_bind_inverse_copies` sizes its copies from it.
    pub(super) bind_inverse_upload_lens: Vec<u16>,
    /// One SSBO per frame-in-flight (per-instance data for instanced drawing).
    /// Each entry contains model matrix + texture index + bone offset.
    pub(super) instance_buffers: Vec<GpuBuffer>,
    /// Vertex-only previous rigid transforms, indexed exactly like
    /// [`Self::instance_buffers`]. A separate buffer preserves the compact
    /// instance ABI used by fragment and ray-query paths.
    pub(super) previous_model_buffers: Vec<GpuBuffer>,
    /// #4199 — how many instances each slot's instance / previous-model pair
    /// can currently hold. Starts at `INITIAL_INSTANCE_CAPACITY` and grows per
    /// slot in `ensure_instance_capacity`, so the two slots may differ for the
    /// frame between one growing and the other catching up.
    pub(super) instance_capacity: [usize; MAX_FRAMES_IN_FLIGHT],
    /// #4199 — instance / previous-model buffers replaced by a grow. The
    /// slot's own command buffer has finished when a grow runs, but the
    /// countdown keeps the free on the same footing as every other retired
    /// GPU buffer in the renderer rather than reasoning about it per site.
    pub(super) retired_instance_buffers: crate::deferred_destroy::DeferredDestroyQueue<GpuBuffer>,
    /// One UBO per frame-in-flight holding the per-TOD-interpolated
    /// 6-axis directional ambient cube (`GpuDalcCube`). Sourced from
    /// Skyrim WTHR.DALC; the cube's `flags.x` gates the consumer so
    /// non-Skyrim cells fall back to the legacy AMBIENT_AO_FLOOR path
    /// in triangle.frag. See #993 / REN-AMBIENT-DALC.
    pub(super) dalc_buffers: Vec<GpuBuffer>,
    /// One SSBO per frame-in-flight ([`super::super::material::GpuMaterial`]
    /// table). Indexed by `GpuInstance.materialId`. Phase 4 (R1)
    /// migrates one field (`roughness`) onto this path; Phases 5–6
    /// migrate the rest and finally drop the redundant per-instance
    /// copies. Sized for [`MAX_MATERIALS`] entries.
    pub(super) material_buffers: Vec<GpuBuffer>,
    /// Per-frame-in-flight content hash of the most recent
    /// successful `upload_materials` write. The next call computes
    /// the hash of the new slice and skips the
    /// `copy_nonoverlapping + flush_if_needed` pair when it matches
    /// — a static interior cell where `build_render_data` produces
    /// a byte-identical materials slice each frame is the steady-
    /// state case. `None` until the first upload so the cold path
    /// is unconditional. See #878 / DIM8-01.
    pub(super) last_uploaded_material_hash: [Option<u64>; MAX_FRAMES_IN_FLIGHT],
    /// Sibling dirty-gate for [`SceneBuffers::upload_instances`] —
    /// MedTek ships ~805 KB/frame of GpuInstance data, static
    /// interiors recompute the same byte-identical slice each frame.
    /// See #1134 / PERF-D8-NEW-01 and #878 for the template.
    pub(super) last_uploaded_instance_hash: [Option<u64>; MAX_FRAMES_IN_FLIGHT],
    pub(super) last_uploaded_previous_model_hash: [Option<u64>; MAX_FRAMES_IN_FLIGHT],
    /// One `INDIRECT_BUFFER`-usage buffer per frame-in-flight for
    /// `vkCmdDrawIndexedIndirect`. Holds
    /// `VkDrawIndexedIndirectCommand` entries uploaded CPU-side each
    /// frame. The draw loop collapses consecutive batches sharing
    /// `(pipeline_key, is_decal)` into one indirect draw call reading
    /// a contiguous range of this buffer. See #309.
    pub(super) indirect_buffers: Vec<GpuBuffer>,
    /// Sibling dirty-gate for [`SceneBuffers::upload_indirect_draws`] —
    /// the indirect command list is derived from the same per-frame
    /// batches as instances and materials, so it's byte-identical under
    /// the same "static interior" conditions those two already exploit.
    /// See #1809 / PERF-D4-NEW-03 and #1134 / #878 for the template.
    pub(super) last_uploaded_indirect_hash: [Option<u64>; MAX_FRAMES_IN_FLIGHT],
    /// Single DEVICE_LOCAL SSBO holding `MAX_TERRAIN_TILES`
    /// `GpuTerrainTile` entries. Rewritten only at cell transitions
    /// via [`SceneBuffers::upload_terrain_tiles`] — a staging copy
    /// into GPU memory. Pre-#497 this was double-buffered HOST_VISIBLE,
    /// which wasted 32 KB of scarce BAR heap for read-only data. All
    /// frame-in-flight descriptor sets point at the same buffer since
    /// there are no per-frame contents. Fragment shader reads
    /// `terrainTiles[tile_idx]` when `INSTANCE_FLAG_TERRAIN_SPLAT` is
    /// set on the instance. See #470 / #497.
    pub(super) terrain_tile_buffer: GpuBuffer,
    /// Pool-backed staging guards retained per frame-in-flight until that
    /// slot's fence retires. This avoids both transient allocations and
    /// reusing a staging allocation while an older frame still reads it.
    /// The guards return their buffers to the pool on the next use, each
    /// labelled with its own `VkBuffer` create size, which the guard
    /// carries (#4881). Labelling by a later upload's size let best-fit hand
    /// an undersized buffer back (#4790); by the acquire request, labels
    /// decayed and the pool's budget stopped bounding real bytes (#4881).
    pub(super) terrain_tile_staging_buffers: Vec<Option<StagingGuard>>,
    pub(super) terrain_tile_staging_pool: StagingPool,
    /// Single HOST_VISIBLE buffer holding `MAX_FRAMES_IN_FLIGHT` ray-budget
    /// counter slots, one per frame-in-flight, each [`RAY_BUDGET_STRIDE`]
    /// bytes apart so they satisfy `minStorageBufferOffsetAlignment` on
    /// every common device. Each frame's descriptor set writes binding 11
    /// at `offset = frame * RAY_BUDGET_STRIDE`. The CPU uploads a
    /// [`GpuRayBudget`] before each render pass; the fragment shader
    /// atomically increments its first word per IOR ray pair and consumes
    /// the next words as adaptive direct/GI loop limits. The tail is a
    /// diagnostic-only RT-LOD counter block, zero-cost unless explicitly
    /// enabled through the test configuration.
    ///
    /// Pre-fix this was `Vec<GpuBuffer>` with one allocation per frame
    /// for a single u32 — `gpu-allocator` rounded each up to the
    /// alignment-padded sub-allocation size and could reserve a fresh
    /// 64 KB host-visible block to satisfy the layout. The single shared
    /// buffer collapses both frames into one ~512 B sub-allocation.
    /// See #683 / MEM-2-8.
    pub(super) ray_budget_buffer: GpuBuffer,
    /// One bounded selected-ray debug record per frame-in-flight. Host-cached
    /// readback memory is armed by the CPU, written by `triangle.frag`, and
    /// drained only after the slot fence signals.
    pub(super) selected_ray_probe_buffers: Vec<GpuBuffer>,
    /// #6250 — this build's moved stable surface IDs, one small host-visible
    /// SSBO per frame-in-flight (binding 25): `[0]` = count, `[1..]` = IDs.
    /// Rewritten every frame by `upload_moved_surface_ids` for the ReSTIR
    /// mover taint's prev-occluder arm.
    pub(super) moved_surface_buffers: Vec<GpuBuffer>,
    /// M-LIGHT RLT-IBL-003: the exactly integrated split-sum environment
    /// BRDF table (binding 26), shared by every frame and written once at
    /// creation — read-only, so one buffer serves all frames in flight.
    pub(super) env_brdf_lut_buffer: GpuBuffer,
    /// M-LIGHT RLT-IBL-006: the interior sky aperture planes per frame in
    /// flight (binding 27): a `uvec4` header (`x` = count) and up to
    /// `MAX_COMPOSITE_SKY_APERTURES` planes, rewritten every frame.
    pub(super) sky_aperture_buffers: Vec<GpuBuffer>,
    pub(super) ray_budget_controller: AdaptiveRayBudget,
    /// Descriptor pool for scene descriptor sets.
    pub(super) descriptor_pool: vk::DescriptorPool,
    /// Layout for set 1: binding 0 = SSBO (lights), binding 1 = UBO (camera),
    /// binding 2 = TLAS (RT only), binding 3 = SSBO (bone palette),
    /// binding 4 = SSBO (instance data), …, binding 12 = SSBO (previous-frame
    /// bone palette — SH-3 / #641, vertex-stage only, points at the
    /// frame-in-flight ring's other slot so motion vectors on skinned
    /// vertices reflect actual joint motion rather than zero).
    pub descriptor_set_layout: vk::DescriptorSetLayout,
    /// One descriptor set per frame-in-flight.
    pub descriptor_sets: Vec<vk::DescriptorSet>,
    /// Tracks whether the TLAS binding has been written for each frame.
    pub tlas_written: Vec<bool>,
}

/// Build the scene descriptor-set-layout bindings (set=1) consumed by
/// the main raster pipeline. Pure data — no Vulkan device required —
/// so this is the seam that `cargo test` reflection tests can call
/// against the include_bytes!'d `triangle.vert.spv` / `triangle.frag.spv`
/// without spinning up a real device. Production `SceneBuffers::new`
/// routes through the same function so test and runtime can't drift.
///
/// Binding 2 (TLAS) is always present: RT is a device-selection requirement
/// (#3759), so the former rt-disabled permutation that omitted it was
/// unreachable and was removed (#4894).
pub(crate) fn build_scene_descriptor_bindings() -> Vec<vk::DescriptorSetLayoutBinding<'static>> {
    let mut bindings = vec![
        layout_binding(
            0,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // Camera UBO is read by both vertex (viewProj) and fragment (cameraPos, sceneFlags).
        layout_binding(
            1,
            vk::DescriptorType::UNIFORM_BUFFER,
            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
        ),
    ];
    bindings.push(layout_binding(
        2,
        vk::DescriptorType::ACCELERATION_STRUCTURE_KHR,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 3: bone palette for raster skinning and secondary-hit frames.
    bindings.push(layout_binding(
        3,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 4: instance data SSBO (vertex + fragment — instanced drawing + PBR materials).
    bindings.push(layout_binding(
        4,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 5: cluster grid SSBO (fragment shader — clustered lighting).
    bindings.push(layout_binding(
        5,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 6: cluster light indices SSBO (fragment shader — clustered lighting).
    bindings.push(layout_binding(
        6,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 7: SSAO texture (fragment shader — ambient occlusion).
    bindings.push(layout_binding(
        7,
        vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 8: global vertex SSBO (fragment shader — RT reflection UV lookup).
    bindings.push(layout_binding(
        8,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 9: global index SSBO (fragment shader — RT reflection UV lookup).
    bindings.push(layout_binding(
        9,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 10: terrain tile SSBO (fragment shader — LAND splat layer
    // texture indices, one entry per terrain entity). #470.
    bindings.push(layout_binding(
        10,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 11: RT mipmap ray budget counter (fragment shader — u32 atomic).
    // The CPU zeroes this before each render pass; Phase-3 glass fragments
    // atomicAdd to claim a budget slot and skip IOR refraction once exhausted.
    bindings.push(layout_binding(
        11,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 12: previous-frame bone palette SSBO (vertex shader —
    // skinned-vertex motion vectors, SH-3 / #641). Bound to the OTHER
    // slot in the `bone_buffers` frame-in-flight ring, so reading it
    // yields the palette uploaded last frame. Pre-#641 the vertex
    // shader composed `fragPrevClipPos = prevViewProj * worldPos`
    // using the CURRENT-frame skinned worldPos — every actor pixel
    // had a motion vector encoding only camera + rigid motion, and
    // SVGF / TAA reprojected the wrong source pixel on intra-mesh
    // disocclusions (forearm crossing torso). Same indices/weights as
    // binding 3, so the per-mesh bone offset stamped on the
    // `GpuInstance` still resolves correctly as long as the offset
    // assignment is stable across the two frames.
    bindings.push(layout_binding(
        12,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::VERTEX,
    ));
    // Binding 13: material table SSBO (fragment — R1 Phase 4).
    // The fragment stage reads `materials[instance.materialId]`
    // for migrated per-material fields. Vertex stage isn't a
    // consumer today; widen the stage mask if a future migration
    // (e.g. M29.5 GPU skinning) needs material data in the vertex
    // pipeline.
    bindings.push(layout_binding(
        13,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 14: DALC ambient cube UBO (fragment — #993 / REN-AMBIENT-DALC).
    // 6-axis directional ambient sourced from Skyrim WTHR.DALC,
    // axis-swapped + per-TOD-lerped engine-side. `GpuDalcCube.flags.x`
    // gates use; when zero, triangle.frag falls back to the legacy
    // AMBIENT_AO_FLOOR path so non-Skyrim cells render unchanged.
    bindings.push(layout_binding(
        14,
        vk::DescriptorType::UNIFORM_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 15: soft-particle depth-history texture (fragment shader —
    // effect-shader FX feather their alpha against last frame's opaque
    // depth). PARTIALLY_BOUND (binding >= 5), so it's valid even on the
    // first frames before `write_depth_history` runs.
    bindings.push(layout_binding(
        15,
        vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Bindings 16/17: ReSTIR-DI direct-shadow reservoir SSBOs (fragment —
    // Bitterli 2020). 16 = current frame's write target, 17 = previous
    // frame's read (temporal history); ping-ponged across the
    // frame-in-flight slots host-side (`ReservoirBuffers`). Screen-sized,
    // owned outside `SceneBuffers` and written in via
    // `write_reservoir_buffers` (the SSAO / depth-history precedent). The
    // fragment shader gates use on `!DBG_DISABLE_RESTIR`; the legacy WRS
    // path stays compiled for live A/B.
    bindings.push(layout_binding(
        16,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    bindings.push(layout_binding(
        17,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 18: previous rigid-instance model matrices (vertex shader).
    // Entries align with binding 4's current-frame instance array after
    // sorting/batching, so gl_InstanceIndex addresses both without relying on
    // last frame's unstable draw order.
    bindings.push(layout_binding(
        18,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::VERTEX,
    ));
    // Binding 19: one bounded selected-light visibility-ray probe record.
    bindings.push(layout_binding(
        19,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 20: SKYAL baked sky cubemap (fragment — `raytrace.glsl`
    // resolves a shading ray that escapes the BVH against it instead of
    // against one flat colour). Owned by `SkyCubePipeline`, written in via
    // `write_sky_cube` — the SSAO / depth-history precedent. The bake is an
    // optional pass, so PARTIALLY_BOUND (binding >= 5) applies and the
    // shader gates every read on `exteriorSkyTint.w` rather than on the
    // binding being present.
    bindings.push(layout_binding(
        20,
        vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 21: E/PI spherical-harmonic sky projection. Same optional
    // ownership and readiness contract as the cube at binding 20.
    bindings.push(layout_binding(
        21,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 22: ReSTIR reservoir ownership claim words (fragment —
    // `atomicMin`, #5765). The tail of binding 16's buffer, owned by
    // `ReservoirBuffers` and written in by `write_reservoir_buffers`.
    bindings.push(layout_binding(
        22,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 23: the claim winner's unshadowed direct radiance (fragment,
    // write-only) — the U the shadow filter pass multiplies by its
    // filtered-minus-raw shadow ratio. Another tail of binding 16's buffer.
    bindings.push(layout_binding(
        23,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 24: SKYAL cloud-shadow map — direct-sun transmittance through
    // the sky's cloud layers per world position (`exteriorCloudSunTransmittance`).
    // Owned by `SkyCubePipeline` with the cube at binding 20 and written in by
    // `write_sky_cube`; same optional ownership and `exteriorSkyTint.w`
    // readiness contract.
    bindings.push(layout_binding(
        24,
        vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 25: the ReSTIR mover taint's moved-surface-ID set (#6250) —
    // `[0]` = count, `[1..]` = the stable surface IDs flagged
    // `INSTANCE_FLAG_MOVED_THIS_FRAME` this build. `triangle.frag` matches
    // last frame's recorded occluder against
    // it, so a mover's first moving frame (and a teleport) taints the pixels
    // it un-occludes. Always written at descriptor creation, contents
    // rewritten per frame by `upload_moved_surface_ids`.
    bindings.push(layout_binding(
        25,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 26: the split-sum environment BRDF table (M-LIGHT RLT-IBL-003,
    // `include/env_brdf_lut.glsl`). Always written at descriptor creation:
    // the environment term reads it on every lit surface. A 1024-entry
    // constant array in the shader instead cost the main pass +2 to +8.5 ms.
    bindings.push(layout_binding(
        26,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Binding 27: the interior sky aperture planes (M-LIGHT RLT-IBL-006) a GI
    // path in a bounded-aperture interior must cross to read the portal sky.
    // Always written at descriptor creation; a zero count reads "no openings".
    bindings.push(layout_binding(
        27,
        vk::DescriptorType::STORAGE_BUFFER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // Current frame's transported extinction for selected fire shadow segments.
    bindings.push(layout_binding(
        28,
        vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        vk::ShaderStageFlags::FRAGMENT,
    ));
    // The radiance cache's update pass (radiance_cache_update.comp) walks the same GI path as
    // triangle.frag from compute, so every binding that walk reaches is visible there too.
    const PATH_WALK_BINDINGS: [u32; 13] = [0, 1, 2, 3, 4, 8, 9, 11, 13, 14, 20, 24, 27];
    for binding in &mut bindings {
        if PATH_WALK_BINDINGS.contains(&binding.binding) {
            binding.stage_flags |= vk::ShaderStageFlags::COMPUTE;
        }
    }
    bindings
}

/// Binding 27's size: a 16 B header and `MAX_COMPOSITE_SKY_APERTURES` planes.
pub(super) const SKY_APERTURE_BUFFER_BYTES: vk::DeviceSize = (16
    + crate::shader_constants::MAX_COMPOSITE_SKY_APERTURES as usize
        * std::mem::size_of::<super::gpu_types::GpuSkyAperturePlane>())
    as vk::DeviceSize;

/// All per-frame-in-flight and shared scene render buffers, plus their sizes.
///
/// Allocated by [`allocate_scene_render_buffers`]; consumed by
/// [`SceneBuffers::new`] for descriptor writes and seeding before being
/// decomposed into the final [`SceneBuffers`] struct fields.
struct SceneRenderBuffers {
    light_buffers: Vec<GpuBuffer>,
    light_buf_size: vk::DeviceSize,
    camera_buffers: Vec<GpuBuffer>,
    camera_buf_size: vk::DeviceSize,
    bone_device_buffers: Vec<GpuBuffer>,
    // M29.5 — see `SceneBuffers::{bone_world,bind_inverse}_*_buffers`
    // docstrings. Same `bone_buf_size` sizing as the palette pair —
    // mat4 × MAX_TOTAL_BONES — so the dense per-slot layout stays
    // parallel between inputs and output.
    bone_world_staging_buffers: Vec<GpuBuffer>,
    bone_world_device_buffers: Vec<GpuBuffer>,
    // M29.6 — single persistent SSBO + small staging (replaces the
    // M29.5 per-frame `bind_inverse_*_buffers` pair).
    bind_inverses_persistent: GpuBuffer,
    bind_inverse_upload_staging: GpuBuffer,
    bone_buf_size: vk::DeviceSize,
    instance_buffers: Vec<GpuBuffer>,
    moved_surface_buffers: Vec<GpuBuffer>,
    env_brdf_lut_buffer: GpuBuffer,
    sky_aperture_buffers: Vec<GpuBuffer>,
    instance_buf_size: vk::DeviceSize,
    previous_model_buffers: Vec<GpuBuffer>,
    previous_model_buf_size: vk::DeviceSize,
    indirect_buffers: Vec<GpuBuffer>,
    material_buffers: Vec<GpuBuffer>,
    material_buf_size: vk::DeviceSize,
    dalc_buffers: Vec<GpuBuffer>,
    dalc_buf_size: vk::DeviceSize,
    terrain_tile_buffer: GpuBuffer,
    terrain_tile_buf_size: vk::DeviceSize,
    // #683 / MEM-2-8 — single shared buffer with per-frame stride slots.
    ray_budget_buffer: GpuBuffer,
    selected_ray_probe_buffers: Vec<GpuBuffer>,
}

/// Byte size of an instance SSBO holding `capacity` entries.
pub(super) fn instance_bytes(capacity: usize) -> vk::DeviceSize {
    (std::mem::size_of::<GpuInstance>() * capacity) as vk::DeviceSize
}

/// Byte size of a previous-model SSBO holding `capacity` entries.
pub(super) fn previous_model_bytes(capacity: usize) -> vk::DeviceSize {
    (std::mem::size_of::<GpuPreviousModel>() * capacity) as vk::DeviceSize
}

/// Allocate all Vulkan buffers needed by the scene render pipeline.
///
/// Creates per-frame-in-flight SSBO/UBO buffers (lights, camera, bones,
/// instances, materials, indirect draw, DALC cube) and shared buffers
/// (terrain tile SSBO, ray-budget counter). Separated from
/// [`SceneBuffers::new`] so the allocation phase can be read independently
/// from the descriptor-setup phase. See #1052 / TD9-009.
fn allocate_scene_render_buffers(
    device: &ash::Device,
    allocator: &SharedAllocator,
) -> Result<SceneRenderBuffers> {
    // ── Buffer sizes ──────────────────────────────────────────────────────
    let light_buf_size = (std::mem::size_of::<LightHeader>()
        + std::mem::size_of::<GpuLight>() * MAX_LIGHTS) as vk::DeviceSize;
    let camera_buf_size = std::mem::size_of::<GpuCamera>() as vk::DeviceSize;
    let dalc_buf_size = std::mem::size_of::<GpuDalcCube>() as vk::DeviceSize;
    // Bone palette: 4 × vec4 (mat4) per slot, std430 layout.
    let bone_buf_size = (std::mem::size_of::<[[f32; 4]; 4]>() * MAX_TOTAL_BONES) as vk::DeviceSize;
    // Instance SSBO: per-instance model matrix + texture index + bone offset.
    // #4199 — allocated at the working capacity, not `MAX_INSTANCES`; a slot
    // grows in `SceneBuffers::ensure_instance_capacity` when a frame needs more.
    let instance_buf_size = instance_bytes(INITIAL_INSTANCE_CAPACITY);
    let previous_model_buf_size = previous_model_bytes(INITIAL_INSTANCE_CAPACITY);
    // Material SSBO: deduplicated `GpuMaterial` table (R1 Phase 4).
    let material_buf_size = (std::mem::size_of::<super::super::material::GpuMaterial>()
        * MAX_MATERIALS) as vk::DeviceSize;
    // Indirect buffer: one VkDrawIndexedIndirectCommand (20 B) per batch. #309.
    let indirect_buf_size = (std::mem::size_of::<vk::DrawIndexedIndirectCommand>()
        * MAX_INDIRECT_DRAWS) as vk::DeviceSize;
    // Terrain tile SSBO: 240 B per slot × MAX_TERRAIN_TILES. LAND texture
    // indices, terrain metadata, and ground-cover palette data share the row.
    let terrain_tile_buf_size =
        (std::mem::size_of::<GpuTerrainTile>() * MAX_TERRAIN_TILES) as vk::DeviceSize;

    // ── Per-frame-in-flight buffers ───────────────────────────────────────
    let mut light_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut camera_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    // #921 / REN-D12-NEW-04 — split bone palette into HOST_VISIBLE staging
    // + DEVICE_LOCAL storage. Descriptors bind the device buffers; the
    // staging buffer is written by `upload_bones` and transferred each
    // frame by `record_bone_copy`.
    let mut bone_device_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    // M29.5 / M29.6 — see `SceneBuffers::{bone_world_*,bind_inverses_persistent,bind_inverse_upload_staging}`.
    let mut bone_world_staging_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut bone_world_device_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut instance_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut moved_surface_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    // RLT-IBL-003 — the environment BRDF table, written once.
    const _: () = assert!(
        super::env_brdf_lut::ENV_BRDF_LUT.len()
            == 2 * (crate::shader_constants::ENV_BRDF_LUT_SIZE * crate::shader_constants::ENV_BRDF_LUT_SIZE)
                as usize
    );
    let mut env_brdf_lut_buffer = GpuBuffer::create_host_visible(
        device,
        allocator,
        std::mem::size_of_val(&super::env_brdf_lut::ENV_BRDF_LUT) as vk::DeviceSize,
        vk::BufferUsageFlags::STORAGE_BUFFER,
    )?;
    env_brdf_lut_buffer.write_mapped(device, &super::env_brdf_lut::ENV_BRDF_LUT)?;
    // RLT-IBL-006 — the aperture planes, one buffer per frame in flight.
    let mut sky_aperture_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    for _ in 0..MAX_FRAMES_IN_FLIGHT {
        let mut buffer = GpuBuffer::create_host_visible(
            device,
            allocator,
            SKY_APERTURE_BUFFER_BYTES,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        buffer.write_mapped(device, &[0u32; 4])?;
        sky_aperture_buffers.push(buffer);
    }
    // #6250 — (1 count word + the id cap) × 4 B per frame-in-flight slot.
    let moved_surface_buf_size = (1 + crate::shader_constants::RESTIR_MAX_MOVED_SURFACES)
        as vk::DeviceSize
        * std::mem::size_of::<u32>() as vk::DeviceSize;
    let mut previous_model_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut indirect_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut material_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut dalc_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    let mut selected_ray_probe_buffers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
    for _ in 0..MAX_FRAMES_IN_FLIGHT {
        light_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            light_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?);
        camera_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            camera_buf_size,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        )?);
        // Post-M29.5 the palette buffer is pure compute-write +
        // shader-read — no TRANSFER_DST flag because the legacy
        // staging→device copy is gone (palette built directly by
        // `skin_palette.comp` from the bone_world + bind_inverses
        // staging+device pairs below).
        bone_device_buffers.push(GpuBuffer::create_device_local_uninit(
            device,
            allocator,
            bone_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?);
        // M29.5 — bone_world + bind_inverses input pair for skin_palette.comp.
        // Same MAX_TOTAL_BONES × mat4 sizing as the palette pair so the
        // shader's parallel `[slot]` indexing stays trivial.
        bone_world_staging_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            bone_buf_size,
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?);
        bone_world_device_buffers.push(GpuBuffer::create_device_local_uninit(
            device,
            allocator,
            bone_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?);
        instance_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            instance_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?);
        previous_model_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            previous_model_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?);
        indirect_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            indirect_buf_size,
            vk::BufferUsageFlags::INDIRECT_BUFFER,
        )?);
        material_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            material_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?);
        dalc_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            dalc_buf_size,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        )?);
        selected_ray_probe_buffers.push(GpuBuffer::create_host_readback(
            device,
            allocator,
            std::mem::size_of::<GpuSelectedRayProbe>() as vk::DeviceSize,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?);
        // #6250 — the mover taint's moved-surface-ID set: 1 count word +
        // RESTIR_MAX_MOVED_SURFACES ids, host-visible and rewritten whole
        // every frame.
        moved_surface_buffers.push(GpuBuffer::create_host_visible(
            device,
            allocator,
            moved_surface_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?);
        // Ray budget counter is a SINGLE shared buffer (created below)
        // with per-frame slots at `frame * RAY_BUDGET_STRIDE`. #683 / MEM-2-8.
    }

    // ── Shared (single-allocation) buffers ────────────────────────────────
    // #683 / MEM-2-8 — single shared buffer covering all frame slots.
    let ray_budget_buffer = GpuBuffer::create_host_visible(
        device,
        allocator,
        RAY_BUDGET_STRIDE * MAX_FRAMES_IN_FLIGHT as vk::DeviceSize,
        vk::BufferUsageFlags::STORAGE_BUFFER,
    )?;
    // Terrain tile SSBO: single DEVICE_LOCAL buffer, uploaded via staging at
    // cell load. Shared across all FIF descriptor sets since contents are
    // static until the next cell transition. See #497.
    let terrain_tile_buffer = GpuBuffer::create_device_local_uninit(
        device,
        allocator,
        terrain_tile_buf_size,
        vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
    )?;

    // M29.6 — single persistent bind_inverses SSBO. Same MAX_TOTAL_BONES
    // × mat4 sizing as the palette buffer; written once per skinned
    // mesh on first-sight and read by skin_palette.comp at the slot's
    // offset every frame thereafter. Replaces the M29.5 per-frame
    // host→device upload of NIF-static data, which grew with the
    // skinned high-water mark up to this 12.6 MB buffer every frame.
    // TRANSFER_SRC: its slot 0 holds `MAX_BONES_PER_MESH` identity matrices
    // (`seed_persistent_bind_inverses_identity`), the source of every
    // identity-padding copy (BPP-UPL-004).
    let bind_inverses_persistent = GpuBuffer::create_device_local_uninit(
        device,
        allocator,
        bone_buf_size,
        vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::TRANSFER_SRC,
    )?;
    // M29.6 — small (relative to `bind_inverses_persistent`) HOST_VISIBLE
    // staging that holds up to MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME ×
    // MAX_BONES_PER_MESH × mat4 bytes of pending first-sight uploads.
    // #2791 (REN-D5-04) — this was stale at "16 × 144 × 64 ≈ 144 KB", from
    // before `MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME`'s #1284 re-bump.
    // At the current constant (`MAX_SKIN_SLOTS` = 1364, #5583):
    // 1364 × 144 × 64 B ≈ 12.6 MB — the second-largest host-visible
    // allocation this function makes. See the constant's own doc in
    // `constants.rs` for the sizing history.
    let bind_inverse_staging_size = (MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME
        * MAX_BONES_PER_MESH
        * std::mem::size_of::<[[f32; 4]; 4]>())
        as vk::DeviceSize;
    let bind_inverse_upload_staging = GpuBuffer::create_host_visible(
        device,
        allocator,
        bind_inverse_staging_size,
        vk::BufferUsageFlags::TRANSFER_SRC,
    )?;

    Ok(SceneRenderBuffers {
        light_buffers,
        light_buf_size,
        camera_buffers,
        camera_buf_size,
        bone_device_buffers,
        bone_world_staging_buffers,
        bone_world_device_buffers,
        bind_inverses_persistent,
        bind_inverse_upload_staging,
        bone_buf_size,
        instance_buffers,
        moved_surface_buffers,
        env_brdf_lut_buffer,
        sky_aperture_buffers,
        instance_buf_size,
        previous_model_buffers,
        previous_model_buf_size,
        indirect_buffers,
        material_buffers,
        material_buf_size,
        dalc_buffers,
        dalc_buf_size,
        terrain_tile_buffer,
        terrain_tile_buf_size,
        ray_budget_buffer,
        selected_ray_probe_buffers,
    })
}

/// Create scene descriptor set layout, pool, allocate per-FIF sets, and
/// write the initial buffer-backed descriptors into them.
///
/// Returns `(layout, pool, sets)`. Separated from [`SceneBuffers::new`] so
/// the descriptor-wiring phase can be read independently from the allocation
/// phase. See #1052 / TD9-009.
///
/// # Safety
/// Calls `vkCreateDescriptorSetLayout`, `vkAllocateDescriptorSets`, and
/// `vkUpdateDescriptorSets` — all safe as long as `device` is valid and the
/// buffer handles in `bufs` are live for the duration of the sets' lifetimes.
/// [`SceneBuffers::destroy`] drops the pool before the layout and before the
/// device, satisfying the invariant.
fn create_scene_descriptors(
    device: &ash::Device,
    bufs: &SceneRenderBuffers,
) -> Result<(
    vk::DescriptorSetLayout,
    vk::DescriptorPool,
    Vec<vk::DescriptorSet>,
)> {
    // ── Descriptor set layout ─────────────────────────────────────────────
    let bindings = build_scene_descriptor_bindings();
    // Mark bindings 5+6 (cluster data) as PARTIALLY_BOUND so they are
    // valid even when unwritten (cluster cull pipeline may fail to create).
    let binding_flags: Vec<vk::DescriptorBindingFlags> = bindings
        .iter()
        .map(|b| {
            if b.binding >= 5 {
                vk::DescriptorBindingFlags::PARTIALLY_BOUND
            } else {
                vk::DescriptorBindingFlags::empty()
            }
        })
        .collect();
    let mut binding_flags_info =
        vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&binding_flags);
    // Validate against triangle.vert/frag SPIR-V before creating the layout
    // (#427). water.vert/water.frag are pinned here too (#1561 STARTUP-
    // VALIDATION): they reuse this set=1 layout (CameraUBO binding 1,
    // InstanceBuffer binding 4, TLAS binding 2) so any drift between the
    // water shaders and the hand-written layout is caught at startup.
    super::super::reflect::validate_set_layout(
        1,
        &bindings,
        &[
            super::super::reflect::ReflectedShader {
                name: "triangle.vert",
                spirv: super::super::pipeline::TRIANGLE_VERT_SPV,
            },
            super::super::reflect::ReflectedShader {
                name: "triangle.frag",
                spirv: super::super::pipeline::TRIANGLE_FRAG_SPV,
            },
            super::super::reflect::ReflectedShader {
                name: "water.vert",
                spirv: super::super::water::WATER_VERT_SPV,
            },
            super::super::reflect::ReflectedShader {
                name: "water.frag",
                spirv: super::super::water::WATER_FRAG_SPV,
            },
        ],
        "scene (set=1)",
        &[],
    )
    .expect("scene descriptor layout drifted against triangle/water shaders (see #427, #1561)");
    let layout_info = vk::DescriptorSetLayoutCreateInfo::default()
        .bindings(&bindings)
        .push_next(&mut binding_flags_info);
    let descriptor_set_layout = unsafe {
        // SAFETY: `device` is the live logical device; `layout_info` and the slices it
        // borrows (`bindings`, the chained `binding_flags_info`) outlive this call; the
        // None allocation callback is valid.
        device
            .create_descriptor_set_layout(&layout_info, None)
            .context("Failed to create scene descriptor set layout")?
    };

    // ── Descriptor pool + set allocation ─────────────────────────────────
    // Pool sizes derived from `bindings` so the pool can never drift from
    // the layout (#1030 / REN-D10-NEW-09).
    let descriptor_pool =
        match DescriptorPoolBuilder::from_layout_bindings(&bindings, MAX_FRAMES_IN_FLIGHT as u32)
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
            .build(device, "Failed to create scene descriptor pool")
        {
            Ok(pool) => pool,
            Err(e) => {
                // RL-13 / #203 — the layout above was created successfully; free
                // it before returning so a pool-create failure doesn't leak it.
                // SAFETY: `descriptor_set_layout` is a live handle just created
                // above and referenced by nothing yet.
                unsafe { device.destroy_descriptor_set_layout(descriptor_set_layout, None) };
                return Err(e);
            }
        };

    let layouts = vec![descriptor_set_layout; MAX_FRAMES_IN_FLIGHT];
    let alloc_info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(descriptor_pool)
        .set_layouts(&layouts);
    // SAFETY: `device` is live; `alloc_info` borrows `descriptor_pool` (just built
    // above) and `layouts` (owned by `descriptor_set_layout`), both device-owned and
    // live; the pool was sized for MAX_FRAMES_IN_FLIGHT sets, matching `layouts.len()`.
    let descriptor_sets = match unsafe { device.allocate_descriptor_sets(&alloc_info) }
        .context("Failed to allocate scene descriptor sets")
    {
        Ok(sets) => sets,
        Err(e) => {
            // RL-13 / #203 — free the pool + layout before returning so a
            // set-allocation failure doesn't leak them. SAFETY: both handles
            // were created above and are unreferenced by any command buffer.
            unsafe {
                device.destroy_descriptor_pool(descriptor_pool, None);
                device.destroy_descriptor_set_layout(descriptor_set_layout, None);
            }
            return Err(e);
        }
    };

    // ── Write descriptors ─────────────────────────────────────────────────
    for (i, &set) in descriptor_sets.iter().enumerate() {
        let light_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.light_buffers[i].buffer,
            offset: 0,
            range: bufs.light_buf_size,
        }];
        let camera_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.camera_buffers[i].buffer,
            offset: 0,
            range: bufs.camera_buf_size,
        }];
        // #921 — descriptors point at the DEVICE buffers; staging copies
        // happen on the recording command buffer via `record_bone_copy`.
        let bone_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.bone_device_buffers[i].buffer,
            offset: 0,
            range: bufs.bone_buf_size,
        }];
        // Previous-frame bone palette (SH-3 / #641): the OTHER ring slot.
        let bone_prev_idx = (i + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT;
        let bone_prev_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.bone_device_buffers[bone_prev_idx].buffer,
            offset: 0,
            range: bufs.bone_buf_size,
        }];
        let instance_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.instance_buffers[i].buffer,
            offset: 0,
            range: bufs.instance_buf_size,
        }];
        let previous_model_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.previous_model_buffers[i].buffer,
            offset: 0,
            range: bufs.previous_model_buf_size,
        }];
        let terrain_tile_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.terrain_tile_buffer.buffer,
            offset: 0,
            range: bufs.terrain_tile_buf_size,
        }];
        // #683 / MEM-2-8 — slot into the shared buffer at this frame's stride.
        let ray_budget_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.ray_budget_buffer.buffer,
            offset: (i as vk::DeviceSize) * RAY_BUDGET_STRIDE,
            range: std::mem::size_of::<GpuRayBudget>() as vk::DeviceSize,
        }];
        let material_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.material_buffers[i].buffer,
            offset: 0,
            range: bufs.material_buf_size,
        }];
        let dalc_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.dalc_buffers[i].buffer,
            offset: 0,
            range: bufs.dalc_buf_size,
        }];
        let selected_ray_probe_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.selected_ray_probe_buffers[i].buffer,
            offset: 0,
            range: std::mem::size_of::<GpuSelectedRayProbe>() as vk::DeviceSize,
        }];
        // #6250 — the moved-surface set: the whole small buffer, count and
        // ids, always bound (a zero count reads as "no movers").
        let moved_surface_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.moved_surface_buffers[i].buffer,
            offset: 0,
            range: (1 + crate::shader_constants::RESTIR_MAX_MOVED_SURFACES) as vk::DeviceSize
                * std::mem::size_of::<u32>() as vk::DeviceSize,
        }];
        let env_brdf_lut_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.env_brdf_lut_buffer.buffer,
            offset: 0,
            range: std::mem::size_of_val(&super::env_brdf_lut::ENV_BRDF_LUT) as vk::DeviceSize,
        }];
        let sky_aperture_buf_info = [vk::DescriptorBufferInfo {
            buffer: bufs.sky_aperture_buffers[i].buffer,
            offset: 0,
            range: SKY_APERTURE_BUFFER_BYTES,
        }];
        let writes = [
            write_storage_buffer(set, 0, &light_buf_info),
            write_uniform_buffer(set, 1, &camera_buf_info),
            write_storage_buffer(set, 3, &bone_buf_info),
            write_storage_buffer(set, 4, &instance_buf_info),
            write_storage_buffer(set, 10, &terrain_tile_buf_info),
            write_storage_buffer(set, 11, &ray_budget_buf_info),
            write_storage_buffer(set, 12, &bone_prev_buf_info),
            write_storage_buffer(set, 13, &material_buf_info),
            write_uniform_buffer(set, 14, &dalc_buf_info),
            write_storage_buffer(set, 18, &previous_model_buf_info),
            write_storage_buffer(set, 19, &selected_ray_probe_buf_info),
            write_storage_buffer(set, 25, &moved_surface_buf_info),
            write_storage_buffer(set, 26, &env_brdf_lut_buf_info),
            write_storage_buffer(set, 27, &sky_aperture_buf_info),
        ];
        unsafe {
            // SAFETY: `device` is live; `set` is one of the just-allocated device-owned
            // descriptor sets; every `writes` entry borrows a `*_buf_info` whose buffer is
            // a live `bufs` allocation, and all borrows stay valid for the whole call. No
            // descriptor copies.
            device.update_descriptor_sets(&writes, &[]);
        }
    }

    Ok((descriptor_set_layout, descriptor_pool, descriptor_sets))
}

impl SceneBuffers {
    /// Create scene buffers and descriptor infrastructure.
    ///
    /// Delegates to [`allocate_scene_render_buffers`] (buffer allocation) and
    /// [`create_scene_descriptors`] (layout + pool + writes), then seeds the
    /// bone-palette identity slot and the DALC UBO default before returning the
    /// fully-initialised [`SceneBuffers`]. See #1052 / TD9-009.
    pub fn new(device: &ash::Device, allocator: &SharedAllocator) -> Result<Self> {
        let mut bufs = allocate_scene_render_buffers(device, allocator)?;
        let (descriptor_set_layout, descriptor_pool, descriptor_sets) =
            create_scene_descriptors(device, &bufs)?;

        // ── Seed initial buffer data ──────────────────────────────────────
        // Post-M29.5 the bone palette buffer no longer needs a startup
        // identity seed: `build_render_data` always pushes slot-0
        // identity to both M29.5 input arrays, so the per-frame
        // `skin_palette.comp` dispatch writes
        // `palette[0] = identity × identity = identity` unconditionally.
        // First-frame consumers (raster + skin_vertices.comp) see the
        // freshly-written palette since their stage barrier waits on
        // COMPUTE_SHADER_WRITE → SHADER_READ inside the same command
        // buffer.
        //
        // Seed DALC UBOs with the disabled-default cube so frame 0's
        // fragment read on binding 14 sees a valid `flags.x = 0`
        // (shader's fallback path). Overwritten via `upload_dalc` when
        // a Skyrim WTHR.DALC becomes active. See #993.
        let default_dalc = GpuDalcCube::default();
        for buf in &mut bufs.dalc_buffers {
            if let Err(e) = buf.write_mapped(device, std::slice::from_ref(&default_dalc)) {
                // RL-13 / #203 — `bufs`' GpuBuffers free via their `Drop` on
                // this early return, but the raw descriptor layout + pool from
                // `create_scene_descriptors` are not yet owned by `Self` and
                // would leak. Free them explicitly. SAFETY: both handles are
                // live (just created above) and unreferenced by any command
                // buffer.
                unsafe {
                    device.destroy_descriptor_pool(descriptor_pool, None);
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                }
                return Err(e);
            }
        }
        let disabled_probe = GpuSelectedRayProbe::default();
        for buf in &mut bufs.selected_ray_probe_buffers {
            if let Err(e) = buf.write_mapped(device, std::slice::from_ref(&disabled_probe)) {
                // SAFETY: same raw-handle ownership window as the DALC seed above.
                unsafe {
                    device.destroy_descriptor_pool(descriptor_pool, None);
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                }
                return Err(e);
            }
        }
        // #6250 — seed every moved-surface slot with a zero count so the
        // first frames' mover taint reads "no movers" rather than garbage.
        for buf in &mut bufs.moved_surface_buffers {
            if let Err(e) = buf.write_mapped(device, &[0u32]) {
                // SAFETY: same raw-handle ownership window as the DALC seed above.
                unsafe {
                    device.destroy_descriptor_pool(descriptor_pool, None);
                    device.destroy_descriptor_set_layout(descriptor_set_layout, None);
                }
                return Err(e);
            }
        }

        log::info!(
            "Scene buffers created: {} frames, {} max lights ({} bytes/frame)",
            MAX_FRAMES_IN_FLIGHT,
            MAX_LIGHTS,
            bufs.light_buf_size,
        );

        // M29.5 — bone_input upload tracker mirrors `bone_upload_bytes`
        // but covers the bone_world + bind_inverses staging pair. Seeded
        // at 0 (no initial identity slot for the inputs — the palette's
        // identity-slot seed flows from the existing `bone_device_buffers`
        // path; the M29.5 inputs are only meaningful when there's
        // skinned content present, which by definition writes them).
        let bone_input_upload_bytes = vec![0; MAX_FRAMES_IN_FLIGHT];
        let bone_world_copy_regions = (0..MAX_FRAMES_IN_FLIGHT).map(|_| Vec::new()).collect();
        let bone_world_pending_promotion = vec![0usize; MAX_FRAMES_IN_FLIGHT];
        let bone_world_dispatch_bytes = vec![0; MAX_FRAMES_IN_FLIGHT];
        let bone_world_slot_bound = vec![0u16; MAX_TOTAL_BONES / MAX_BONES_PER_MESH];
        let bone_world_seed_states = vec![0u8; MAX_TOTAL_BONES / MAX_BONES_PER_MESH];
        let bone_world_seed_regions = (0..MAX_FRAMES_IN_FLIGHT).map(|_| Vec::new()).collect();
        let bone_world_seed_slots = (0..MAX_FRAMES_IN_FLIGHT).map(|_| Vec::new()).collect();
        let mut bone_world_slot_states = vec![0; MAX_TOTAL_BONES / MAX_BONES_PER_MESH];
        // Slot 0 is the global identity fallback and is never present in
        // `pose_dirty` (the pool reserves it), so explicitly seed it as
        // pending to initialize every per-frame bone-world buffer.
        bone_world_slot_states[0] = 0x80;

        Ok(Self {
            light_buffers: bufs.light_buffers,
            light_history: Default::default(),
            camera_buffers: bufs.camera_buffers,
            bone_device_buffers: bufs.bone_device_buffers,
            bone_world_staging_buffers: bufs.bone_world_staging_buffers,
            bone_world_device_buffers: bufs.bone_world_device_buffers,
            bind_inverses_persistent: bufs.bind_inverses_persistent,
            bind_inverse_upload_staging: bufs.bind_inverse_upload_staging,
            bone_input_upload_bytes,
            bone_world_copy_regions,
            bone_world_pending_promotion,
            bone_world_dispatch_bytes,
            bone_world_slot_states,
            bone_world_slot_bound,
            bone_world_seed_states,
            bone_world_seed_regions,
            bone_world_seed_slots,
            bind_inverse_upload_lens: Vec::new(),
            instance_buffers: bufs.instance_buffers,
            previous_model_buffers: bufs.previous_model_buffers,
            instance_capacity: [INITIAL_INSTANCE_CAPACITY; MAX_FRAMES_IN_FLIGHT],
            retired_instance_buffers: crate::deferred_destroy::DeferredDestroyQueue::new(),
            dalc_buffers: bufs.dalc_buffers,
            material_buffers: bufs.material_buffers,
            indirect_buffers: bufs.indirect_buffers,
            terrain_tile_buffer: bufs.terrain_tile_buffer,
            terrain_tile_staging_buffers: (0..MAX_FRAMES_IN_FLIGHT).map(|_| None).collect(),
            terrain_tile_staging_pool: StagingPool::new(device.clone(), allocator.clone()),
            ray_budget_buffer: bufs.ray_budget_buffer,
            selected_ray_probe_buffers: bufs.selected_ray_probe_buffers,
            moved_surface_buffers: bufs.moved_surface_buffers,
            env_brdf_lut_buffer: bufs.env_brdf_lut_buffer,
            sky_aperture_buffers: bufs.sky_aperture_buffers,
            ray_budget_controller: AdaptiveRayBudget::default(),
            descriptor_pool,
            descriptor_set_layout,
            descriptor_sets,
            tlas_written: vec![false; MAX_FRAMES_IN_FLIGHT],
            last_uploaded_material_hash: [None; MAX_FRAMES_IN_FLIGHT],
            last_uploaded_instance_hash: [None; MAX_FRAMES_IN_FLIGHT],
            last_uploaded_previous_model_hash: [None; MAX_FRAMES_IN_FLIGHT],
            last_uploaded_indirect_hash: [None; MAX_FRAMES_IN_FLIGHT],
            last_uploaded_light_hash: [None; MAX_FRAMES_IN_FLIGHT],
            last_light_counts: (0, 0),
            last_moved_surface_counts: (0, 0),
            moved_surface_overflow_logged: false,
            overflow_episodes: OverflowEpisodes::default(),
        })
    }
}
