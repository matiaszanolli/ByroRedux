//! Draw-command → `GpuInstance` translation, draw-batch formation, and the
//! material-table / terrain-tile / composite-param reuploads — extracted
//! from `draw.rs` (#3282 / TD1-2026-08-24-01) to shrink `draw_frame`. This
//! is the single largest sub-block of the pre-split function: the
//! instance-SSBO sort-key contract (`DrawBatch` merge key, indirect-draw
//! command build) and every per-frame UBO upload that must land before the
//! bulk pre-render-pass barrier. The recording order — including the final
//! HOST→VERTEX|FRAGMENT|COMPUTE|DRAW_INDIRECT barrier and the water-caustic
//! pre-clear — is unchanged from the pre-split `draw_frame`.

use super::HairPass;
use crate::vulkan::pipeline::BlendGBuffer;
use super::super::descriptors::memory_barrier;
use crate::vulkan::gpu_timers::TimerPass;
use super::super::material::GpuMaterial;
use super::super::pipeline::PipelineKey;
use super::super::scene_buffer::{
    self, GpuInstance, GpuTerrainTile, INSTANCE_FLAG_ALPHA_BLEND, INSTANCE_FLAG_CAUSTIC_SOURCE,
    INSTANCE_FLAG_DIFFUSE_ALPHA, INSTANCE_FLAG_FLAT_SHADING, INSTANCE_FLAG_LOD_BLOCK,
    INSTANCE_FLAG_MOVED_THIS_FRAME, INSTANCE_FLAG_NON_UNIFORM_SCALE, INSTANCE_FLAG_TERRAIN_SPLAT,
    INSTANCE_RENDER_LAYER_MASK, INSTANCE_RENDER_LAYER_SHIFT, INSTANCE_TERRAIN_TILE_MASK,
    INSTANCE_TERRAIN_TILE_SHIFT,
};
use super::frame_params::{
    CompositeParamsInputs, DrawBatch, FrameDerived, FrameInputs, FrameSlot, build_composite_params, build_sky_cube_params,
    is_caustic_source, is_refractive_glass, morph_gpu_fields_for_draw, morph_slot_backs_mesh,
    rebase_model_matrix, rigid_instance_set_changed, skin_slot_backs_mesh,
    skinned_vertex_address_for_draw, uses_rigid_motion_history,
};
use super::{DrawCommand, FrameTimings, SkyParams, VulkanContext};
use ash::vk;
use std::time::Instant;

/// Fold the discrete material and ambient inputs into the progressive SVGF
/// key. Continuous inputs are left out so they do not keep the whole image at
/// the recovery alpha floor: cloud motion and weather time, and (#6247) the
/// time-of-day sky / fog values in [`svgf_continuous_inputs`] and the
/// per-frame-animated material lanes [`svgf_material_hash`] neutralises.
fn fold_svgf_scene_inputs(mut key: u64, materials: &[GpuMaterial], sky: &SkyParams) -> u64 {
    key = crate::vulkan::caustic::fold_caustic_key_u64(key, materials.len() as u64);
    for material in materials {
        key = crate::vulkan::caustic::fold_caustic_key_u64(key, svgf_material_hash(material));
    }
    key = crate::vulkan::caustic::fold_caustic_key_u64(key, sky.is_exterior as u64);
    key = crate::vulkan::caustic::fold_caustic_key_u64(key, sky.interior_show_sky as u64);
    key = crate::vulkan::caustic::fold_caustic_key_u64(key, sky.sun_texture_index as u64);
    crate::vulkan::caustic::fold_caustic_key_u64(key, sky.dalc_cube.is_some() as u64)
}

/// A material's hash with the lanes the draw rewrites every frame zeroed
/// (#6247): UV offset / scale (texture-transform controllers: waterfalls,
/// conveyor belts), the four material colours, alpha and the shader
/// colour / float (material-colour, alpha and shader controllers), and the
/// emissive multiplier (a playing magic shader's tint). One animated material
/// anywhere in the table re-keyed the whole image every frame. A changed
/// texture, kind, flag or any other lane still re-keys.
fn svgf_material_hash(material: &GpuMaterial) -> u64 {
    let mut stable = *material;
    stable.emissive_mult = 0.0;
    stable.emissive_r = 0.0;
    stable.emissive_g = 0.0;
    stable.emissive_b = 0.0;
    stable.specular_r = 0.0;
    stable.specular_g = 0.0;
    stable.specular_b = 0.0;
    stable.diffuse_r = 0.0;
    stable.diffuse_g = 0.0;
    stable.diffuse_b = 0.0;
    stable.ambient_r = 0.0;
    stable.ambient_g = 0.0;
    stable.ambient_b = 0.0;
    stable.material_alpha = 0.0;
    stable.uv_offset_u = 0.0;
    stable.uv_offset_v = 0.0;
    stable.uv_scale_u = 0.0;
    stable.uv_scale_v = 0.0;
    stable.shader_color_r = 0.0;
    stable.shader_color_g = 0.0;
    stable.shader_color_b = 0.0;
    stable.shader_float = 0.0;
    super::super::material::hash_gpu_material_fields(&stable)
}

/// Fog lanes in [`svgf_continuous_inputs`], in the order the caller passes.
pub(super) const SVGF_FOG_INPUTS: usize = 11;
/// The clock-driven lanes of the cell directional light (colour rgb,
/// direction xyz, cone angle), see [`fold_light_rig_into_scene_key`].
pub(super) const SVGF_DIRECTIONAL_LANES: usize = 7;
/// Every continuous input [`svgf_continuous_inputs`] lays out.
pub(super) const SVGF_CONTINUOUS_INPUTS: usize = SVGF_FOG_INPUTS + 30 + SVGF_DIRECTIONAL_LANES + 22;

/// Fold the light rig into the caustic / SVGF scene key (#2468), and hand the
/// clock-driven lanes of the cell directional back for the drift-tolerant
/// comparison (#6344).
///
/// Every light's floats are folded bit-exactly: a lantern being carried, a
/// light recoloured by a script, or one entering or leaving the visible set
/// moves the caustic pool, and those changes must reset history. The one
/// exception is the first directional light (the cell key at slot 0:
/// `weather_system` re-interpolates the exterior sun's direction and colour
/// from the fractional hour every frame). Folding those lanes exactly re-keyed
/// a daytime exterior every frame, the same symptom #6247 removed from the
/// `SkyParams` copies of the same sun. Its lanes are returned instead, to be
/// compared against last frame through [`svgf_continuous_inputs_jumped`]; its
/// type, position and `params` (visibility mask, attenuation model) stay in the
/// exact fold, and so does any further directional light. A directional that
/// appears or disappears changes `lights.len()` and re-keys as before.
fn fold_light_rig_into_scene_key(
    mut key: u64,
    lights: &[scene_buffer::GpuLight],
) -> (u64, [f32; SVGF_DIRECTIONAL_LANES]) {
    use crate::vulkan::caustic::fold_caustic_key_f32;
    const DIRECTIONAL: f32 = 2.0;
    key = fold_caustic_key_f32(key, lights.len() as f32);
    let drifting = lights.iter().position(|light| light.color_type[3] == DIRECTIONAL);
    let mut lanes = [0.0; SVGF_DIRECTIONAL_LANES];
    for (index, light) in lights.iter().enumerate() {
        for v in light.position_radius {
            key = fold_caustic_key_f32(key, v);
        }
        if Some(index) == drifting {
            let [r, g, b, light_type] = light.color_type;
            let [x, y, z, angle] = light.direction_angle;
            lanes = [r, g, b, x, y, z, angle];
            key = fold_caustic_key_f32(key, light_type);
        } else {
            for v in light.color_type.into_iter().chain(light.direction_angle) {
                key = fold_caustic_key_f32(key, v);
            }
        }
        for v in light.params {
            key = fold_caustic_key_f32(key, v);
        }
    }
    (key, lanes)
}

/// The fog and sky inputs that follow the game clock (#6247). Each is
/// re-interpolated from the fractional hour every frame (`compute_sun_arc`,
/// the TOD colour pair, the weather's fog and DALC), so folding them into the
/// key meant no exterior with the clock running ever accumulated. They are
/// compared against last frame through [`svgf_continuous_inputs_jumped`]
/// instead: the drift is tracked by the accumulators' own bounded history
/// (SVGF's 255-frame age cap, the caustic pool's 0.995 decay), and only a jump
/// (`time.set`, a lightning flash, a cell change) needs the reset.
fn svgf_continuous_inputs(
    fog_inputs: &[f32; SVGF_FOG_INPUTS],
    directional: &[f32; SVGF_DIRECTIONAL_LANES],
    sky: &SkyParams,
) -> [f32; SVGF_CONTINUOUS_INPUTS] {
    let mut out = [0.0; SVGF_CONTINUOUS_INPUTS];
    let dalc = sky.dalc_cube.map(|dalc| {
        let mut lanes = [0.0; 22];
        for (axis, rgb) in [
            dalc.pos_x,
            dalc.neg_x,
            dalc.pos_y,
            dalc.neg_y,
            dalc.pos_z,
            dalc.neg_z,
            dalc.specular,
        ]
        .iter()
        .enumerate()
        {
            lanes[axis * 3..axis * 3 + 3].copy_from_slice(rgb);
        }
        lanes[21] = dalc.fresnel_power;
        lanes
    });
    let sun_shape = [sky.sun_size, sky.sun_intensity, sky.sun_angular_radius];
    let lanes = fog_inputs
        .iter()
        .chain(&sky.zenith_color)
        .chain(&sky.exterior_zenith_color)
        .chain(&sky.horizon_color)
        .chain(&sky.lower_color)
        .chain(&sky.sun_direction)
        .chain(&sky.sun_color)
        .chain(&sun_shape)
        .chain(&sky.sun_illuminance)
        .chain(&sky.portal_sun_radiance)
        .chain(&sky.portal_sun_direction)
        .chain(directional)
        .chain(dalc.iter().flatten());
    let mut written = 0;
    for (slot, value) in out.iter_mut().zip(lanes) {
        *slot = *value;
        written += 1;
    }
    debug_assert_eq!(
        written,
        SVGF_CONTINUOUS_INPUTS - if dalc.is_some() { 0 } else { 22 },
        "SVGF_CONTINUOUS_INPUTS out of step with the lanes"
    );
    out
}

/// Per-frame change in a continuous input that counts as a jump: 1% of the
/// value's magnitude, at least 0.01 absolute (about 0.6 degrees on a unit
/// direction). The running clock moves these by ~0.01% a frame at the
/// default timescale, so drift never trips it. A non-finite lane always does.
const SVGF_CONTINUOUS_JUMP: f32 = 0.01;

fn svgf_continuous_inputs_jumped(
    previous: &[f32; SVGF_CONTINUOUS_INPUTS],
    current: &[f32; SVGF_CONTINUOUS_INPUTS],
) -> bool {
    previous.iter().zip(current).any(|(&a, &b)| {
        let tolerance = SVGF_CONTINUOUS_JUMP * a.abs().max(b.abs()).max(1.0);
        // Negated on purpose: a NaN difference fails `<=` and counts as a jump.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let jumped = !((a - b).abs() <= tolerance);
        jumped
    })
}

/// The rigid-body motion history `build_and_upload_instances` has accumulated by the time it
/// derives the scene history gates.
struct RigidHistory<'a> {
    /// Whether last frame's rigid transforms are a valid history (no camera cut, nothing suppressing it).
    live: bool,
    /// A rigid instance appeared this frame.
    first_sight: bool,
    /// A rigid instance moved this frame.
    moved: bool,
    /// This frame's rigid model matrices, keyed by instance.
    current_models: &'a rustc_hash::FxHashMap<u32, [f32; 16]>,
}

/// The CPU-built instance arrays one frame uploads into the instance SSBOs.
struct InstanceUpload<'a> {
    gpu_instances: &'a [GpuInstance],
    previous_models: &'a [[[f32; 4]; 4]],
    moved_surface_ids: &'a [u32],
}

/// Output of [`VulkanContext::build_and_upload_instances`] — the locals
/// `draw_frame`'s own tail (bookkeeping after `record_geometry_pass`) and
/// the immediately-following `record_geometry_pass` / `record_post_passes`
/// calls still need.
pub(super) struct BuildInstancesOutput {
    pub(super) gpu_instances: Vec<GpuInstance>,
    pub(super) previous_models: Vec<scene_buffer::GpuPreviousModel>,
    pub(super) current_rigid_models: rustc_hash::FxHashMap<u32, [f32; 16]>,
    pub(super) batches: Vec<DrawBatch>,
    pub(super) ui_instance_idx: Option<UiInstanceRange>,
    pub(super) caustic_history_valid: bool,
}

/// The two history-validity gates [`VulkanContext::update_scene_history_gates`] derives.
struct SceneHistoryGates {
    caustic_history_valid: bool,
    svgf_history_valid: bool,
}

impl VulkanContext {
    /// Grow `frame`'s instance SSBOs to hold `needed` instances, rebinding the
    /// caustic pipeline's descriptor when the buffers are replaced (#4199).
    ///
    /// **A failed grow is warned about and leaves the slot as it was**, so a
    /// caller must read the result back from
    /// `scene_buffers.instance_capacity(frame)` rather than assume the request
    /// was met. The frame calls this twice, and both calls are load-bearing:
    /// `begin_frame_recording` first, so the TLAS's `instance_custom_index`
    /// space is the capacity the slot really has (#4833), then
    /// `build_and_upload_instances` with the final count plus the ground-cover
    /// tail and the UI instance, which the map does not cover. The second is
    /// a no-op whenever the first already sufficed.
    ///
    /// Sound at either site for the same reason `ensure_instance_capacity`
    /// documents: both run after `sync_and_acquire_frame`'s fence wait and
    /// before any command that binds this slot's scene set is recorded. The
    /// second site is NOT before everything is recorded: the RGBA copies, the
    /// reservoir clear and all of `dispatch_skin_and_cluster` precede it. None
    /// of those binds `scene_buffers.descriptor_set(frame)` or names
    /// `instance_buffers()[frame]`, and
    /// `nothing_before_the_final_grow_binds_the_scene_set` pins that (#4959).
    /// A pass recorded there that did would be invalidated on every frame the
    /// grow fires, because the scene set has no UPDATE_AFTER_BIND.
    pub(super) fn grow_instance_ssbos(&mut self, frame: usize, needed: usize) {
        let Some(allocator) = self.allocator.as_ref() else {
            return;
        };
        match self
            .scene_buffers
            .ensure_instance_capacity(&self.device, allocator, frame, needed)
        {
            Ok(true) => {
                if let Some(caustic) = self.post.caustic.as_ref() {
                    caustic.rebind_instance_buffer(
                        &self.device,
                        frame,
                        self.scene_buffers.instance_buffers()[frame].buffer,
                        self.scene_buffers.instance_buffer_size(frame),
                    );
                }
            }
            Ok(false) => {}
            Err(e) => log::warn!("Failed to grow instance SSBOs: {e:#}"),
        }
    }

    /// Translate `draw_commands` into `GpuInstance`s + `DrawBatch`es, upload
    /// the instance/material/terrain-tile SSBOs, upload the composite/SVGF/
    /// TAA/water per-frame UBOs, and emit the bulk pre-render-pass barrier.
    /// Extracted verbatim from `draw_frame` — the recording order (including
    /// the final barrier and the water-caustic pre-clear) is unchanged.
    pub(super) fn build_and_upload_instances(
        &mut self,
        slot: FrameSlot,
        inputs: &FrameInputs,
        derived: FrameDerived,
        armed_selected_ray_probe_generation: &mut Option<u32>,
        t: &mut FrameTimings,
    ) -> BuildInstancesOutput {
        let FrameSlot { cmd, frame } = slot;
        let FrameInputs {
            draw_commands,
            pose_dirty,
            ui_texture_handles,
            materials,
            fog_color,
            fog_near,
            fog_far,
            fog_extinction_per_meter,
            fog_single_scatter_albedo,
            fog_scale_height_meters,
            fog_clip,
            fog_power,
            fog_height_reference,
            ..
        } = *inputs;
        let FrameDerived {
            render_origin,
            camera_cut,
            instance_map,
            ..
        } = derived;
        // ── Build instance SSBO + draw batches ────────────────────────
        //
        // Each DrawCommand becomes one GpuInstance in the SSBO. Consecutive
        // commands with the same (pipeline_key, render_layer, mesh_handle) are
        // merged into a single instanced draw call.
        //
        // The two working vectors are held on `self` as scratch buffers
        // (`gpu_instances_scratch`, `batches_scratch`). `mem::take` moves
        // them out so the rest of draw_frame can continue borrowing other
        // fields of `self` without fighting the borrow checker; at the
        // bottom of the function they are moved back, amortizing their
        // capacity across frames. Error-path early returns lose the
        // amortization for one frame only — acceptable since the draw
        // has already failed. See issue #243.
        let ssbo_t0 = Instant::now();
        let mut gpu_instances: Vec<GpuInstance> =
            std::mem::take(&mut self.scratch.gpu_instances_scratch);
        gpu_instances.clear();
        gpu_instances.reserve(draw_commands.len() + 1); // +1 for optional UI quad
        let mut previous_models = std::mem::take(&mut self.scratch.previous_models_scratch);
        previous_models.clear();
        previous_models.reserve(draw_commands.len() + 1);
        let mut current_rigid_models =
            std::mem::take(&mut self.scratch.current_rigid_models_scratch);
        current_rigid_models.clear();
        current_rigid_models.reserve(draw_commands.len());
        let mut batches: Vec<DrawBatch> = std::mem::take(&mut self.scratch.batches_scratch);
        batches.clear();
        // #3675 (PERF-D9-2026-08-30-02) — deliberately NOT
        // `reserve(draw_commands.len())`, unlike the three scratch
        // buffers above. `batches` holds one entry per MERGED draw
        // batch, not one per command — the repo's own baselines put
        // that count 13-19x lower than `draw_commands.len()` (e.g. FO4
        // InstituteBioScience: 296 batches vs 3949 commands). Reserving
        // to the wrong (much larger) quantity forced capacity above the
        // end-of-frame shrink target (`2 * max(working_batches, 512)`,
        // `shrink_scratch_if_oversized` below) on every dense cell,
        // so the shrink fired every frame and the next frame's reserve
        // immediately grew it back — two reallocations plus a memcpy of
        // the live batches, every frame, on the render hot path.
        // `push`'s own amortized O(1) growth (from whatever capacity
        // the shrink policy left it at) is a better fit than a reserve
        // keyed to a quantity 13-19x too large.
        // #2468 — scene-dirty accumulators for the caustic accumulator's
        // parked-camera EMA, gathered inside the loop below where the
        // matrices are already hot rather than in a second pass. Two
        // complementary signals, because they cover disjoint draws:
        //   * `rigid_instance_moved` — the rigid-history compare the loop
        //     already performs, which is free here and catches an occluder
        //     crossing between light and glass, or physics clutter settling.
        //   * `caustic_scene_key` — the placement of the caustic SOURCES
        //     themselves (a glass door swinging open). Those are
        //     alpha-blended, so `uses_rigid_motion_history` excludes them
        //     from the compare above and they need their own key.
        // Skinned actors are covered by `pose_dirty`, and the light rig is
        // folded into the key after the loop.
        // #4007 — a discontinuity signalled from anywhere (including after
        // this build, from `record_post_passes`) suppresses rigid history
        // for exactly one build, then re-arms. Consumed here rather than
        // read-and-left-set so it cannot silently zero motion vectors for
        // the rest of the session.
        let suppress_rigid_history =
            std::mem::take(&mut self.history.suppress_rigid_history_next_build);
        let mut rigid_instance_moved = false;
        // #6250 — the moved stable surface IDs for the scene set's mover
        // list (binding 25): the reservoir records blockers
        // by this identity, and instance indices cannot be resolved across
        // frames (they follow the per-frame sort order), so the taint's
        // prev-occluder arm matches on the stable ID. Same `surface_id`
        // derivation the GpuInstance write uses, masked to the reservoir's
        // 22-bit surface width so the shader-side compare is exact.
        // #6485 — a persistent scratch (capacity amortizes across frames); deduplicated once
        // by `finish_moved_surface_ids` before the upload instead of by a linear `contains`
        // per moved draw.
        let mut moved_surface_ids = std::mem::take(&mut self.scratch.moved_surface_ids_scratch);
        moved_surface_ids.clear();
        // #4943 — a rigid instance with no previous model this build (first
        // sight: spawned, enabled, streamed back in). Its own pixels reject
        // history by mesh ID, but the surfaces around it do not.
        let mut rigid_instance_first_sight = false;
        let rigid_history_live = !camera_cut && !suppress_rigid_history;
        let mut caustic_scene_key = crate::vulkan::caustic::caustic_key_seed();

        // Sort contract for draw_commands is owned by render.rs
        // `build_render_data`. The per-field cluster order is covered
        // by the unit test `render::sort_key_clusters_by_alpha_decal_twosided`
        // (#500 D3-M2). A duplicate debug_assert here drifted out of
        // sync with the real key and was removed rather than kept in
        // lockstep across two crates.
        for draw_cmd in draw_commands {
            let Some(mesh) = self.mesh_registry.get(draw_cmd.mesh_handle) else {
                continue;
            };

            let instance_idx = gpu_instances.len() as u32;
            let m = &draw_cmd.model_matrix;
            let skip_batch = !draw_cmd.in_raster || draw_cmd.is_water;
            let current_model = rebase_model_matrix(m, render_origin);
            let uses_rigid_history =
                uses_rigid_motion_history(draw_cmd.bone_offset, draw_cmd.alpha_blend);
            let previous_source = if uses_rigid_history && rigid_history_live {
                let previous = self.history.previous_rigid_models.get(&draw_cmd.entity_id);
                rigid_instance_first_sight |= previous.is_none();
                previous.unwrap_or(m)
            } else {
                m
            };
            previous_models.push(rebase_model_matrix(previous_source, render_origin));
            // Per-instance motion for the shadow-history taint
            // (`INSTANCE_FLAG_MOVED_THIS_FRAME`): the same rigid compare the
            // scene-static fold uses, or this skinned entity's pose changed.
            let instance_moved = (uses_rigid_history && previous_source != m)
                || pose_dirty.contains(&draw_cmd.entity_id);
            if uses_rigid_history {
                // #2468 — `previous_source` is this entity's last submitted
                // model matrix (or `m` itself on first sight / camera cut),
                // so an inequality here is exactly "this instance moved".
                rigid_instance_moved |= previous_source != m;
                current_rigid_models.insert(draw_cmd.entity_id, *m);
            }
            if is_caustic_source(draw_cmd) {
                for v in current_model.iter().flatten() {
                    caustic_scene_key =
                        crate::vulkan::caustic::fold_caustic_key_f32(caustic_scene_key, *v);
                }
            }

            let flags =
                self.instance_flags(draw_cmd, instance_moved, skip_batch, &mut moved_surface_ids);

            // R1 Phase 6 — `GpuInstance` carries only per-DRAW data
            // now: model + mesh refs + bone_offset + flags +
            // material_id + caustic-source avg_albedo. Every
            // per-material field reads through `materials[material_id]`
            // in the fragment shader.
            //
            // #1628 — fold the diffuse texture's texel-mean into the GI
            // bounce albedo. `draw_cmd.avg_albedo` is the material tint
            // (diffuse_color); multiplying it by the texture's average
            // texel colour gives the true surface mean a textured wall
            // bleeds into the one-bounce GI, instead of the flat tint.
            // The mean is computed once at DDS upload and cached per
            // handle, so this is a cheap lookup + multiply. Untextured /
            // normal-map / BC7 handles return `None` and keep the tint.
            let gi_albedo = match self
                .texture_registry
                .handle_avg_rgb(draw_cmd.texture_handle)
            {
                Some(mean) => [
                    draw_cmd.avg_albedo[0] * mean[0],
                    draw_cmd.avg_albedo[1] * mean[1],
                    draw_cmd.avg_albedo[2] * mean[2],
                ],
                None => draw_cmd.avg_albedo,
            };
            let (skinned_vertex_address, morph_delta_address, morph_weight_address, morph_target_count) =
                self.skin_and_morph_gpu_fields(draw_cmd, mesh);
            gpu_instances.push(GpuInstance {
                // #markarth-precision — rebase the model translation by the
                // camera-relative render origin so `model * pos` stays near 0
                // in the shader (full f32 precision; large worldspace offsets
                // like MarkarthWorld's ~-176000 otherwise quantize fine detail
                // into spikes). The shader adds render_origin back for the
                // absolute world position. Columns 0-2 (rotation/scale) are
                // unchanged; only the translation column (m[12..14]) shifts.
                model: current_model,
                texture_index: draw_cmd.texture_handle,
                bone_offset: draw_cmd.bone_offset,
                vertex_offset: mesh.global_vertex_offset,
                index_offset: mesh.global_index_offset,
                vertex_count: mesh.vertex_count,
                flags,
                material_id: draw_cmd.material_id,
                // Reuse the layout's former padding lane for per-material IOR.
                // caustic_splat.comp names this offset `ior`; other shaders
                // keep treating it as padding, so the std430 ABI is unchanged.
                ior: draw_cmd.ior,
                avg_albedo_r: gi_albedo[0],
                avg_albedo_g: gi_albedo[1],
                avg_albedo_b: gi_albedo[2],
                // Stable across per-frame sort/batch changes. Zero remains
                // reserved for synthetic/default instances.
                surface_id: draw_cmd.entity_id.wrapping_add(1),
                skinned_vertex_address,
                _reserved: [0; 2],
                morph_delta_address,
                morph_weight_address,
                morph_target_count,
                _reserved2a: 0,
                _reserved2b: 0,
                _reserved2c: 0,
            });

            // Frustum-culled draws still need an SSBO entry so RT hit
            // shaders that land on their TLAS instance read the right
            // material / transform (#516).
            //
            // REN-LOW L-8 / #2164 — "transform" needs a caveat. Since the
            // render-origin rebase, `GpuInstance.model` is render-origin
            // *relative*, while the TLAS an RT hit arrives through is
            // absolute. Rotation and scale are therefore usable from a hit
            // shader; translation is NOT. The only current RT reader
            // (`raytrace.glsl::getHitTriNormal`) is translation-invariant,
            // so nothing is wrong today — but a future hit-position
            // reconstruction built on `.model[3]` would land `renderOrigin`
            // (up to ~176k units on MarkarthWorld) from the true hit. Add
            // `+ renderOrigin.xyz` if you ever need absolute position here.
            //
            // Skip batch formation — they
            // have no rasterized pixels this frame. Breaking the batch
            // chain here also avoids accidentally extending a previous
            // batch across a gap in the SSBO layout (`first_instance +
            // instance_count` would point past an off-screen draw).
            //
            // Water surfaces are also skipped here: their `GpuInstance`
            // SSBO slot is populated (so the water pipeline's vertex
            // shader can read the model matrix via `gl_InstanceIndex`),
            // but they render through the dedicated water pipeline in
            // a separate pass below — not through the triangle / blend
            // pipeline batches.
            if skip_batch {
                continue;
            }

            Self::push_or_extend_batch(&mut batches, draw_cmd, mesh, instance_idx);
        }

        // #2913 / REN-D1-01 — pin the AS↔SSBO index contract.
        //
        // `build_instance_map` (above) is documented as the single source of
        // truth that the TLAS `instance_custom_index` and the compacted SSBO
        // position must agree on, but only ONE of its two consumers actually
        // reads it: `build_tlas_instances` indexes `instance_map[i]`, while
        // the SSBO builder above re-derives the same compaction from
        // `gpu_instances.len()` behind its own copy of the predicate. They
        // agree today purely because both spell the `mesh_registry.get()`
        // reject identically, ~800 lines apart in one function. #419 removed
        // the divergence but not the fragility, and nothing `cargo test` can
        // see would catch its return.
        //
        // This is the one point where the two counts must match EXACTLY: the
        // draw loop has finished and the UI quad (which the map does not
        // cover) has not been appended yet. A mismatch means a `continue` was
        // added to the SSBO loop without a matching term in the map's
        // predicate — which silently shifts every later SSBO entry while the
        // TLAS custom indices stay put, so every RT hit reads the wrong
        // `GpuInstance` (wrong model matrix, wrong `material_id`, wrong
        // `surface_id`). That is the severity table's CRITICAL
        // "SSBO index mismatch" row, and it fails silently — garbage
        // material/transform in shadows/reflections/GI, not a crash or a
        // validation error.
        //
        // debug_assert, matching the sibling `previous_models` pin below: the
        // condition is an internal-consistency invariant that can only break
        // via a code change, never via content, so it cannot fire on a user's
        // machine mid-recording the way the content-dependent MAX_INSTANCES
        // check could (#956).
        //
        // #4833 — the map is capped at the slot's instance capacity, which a
        // failed grow leaves below the draw count, while the SSBO builder is
        // not (`upload_instances` drops the tail instead). So the expected
        // mapped count is the compaction's, clipped to that capacity — not
        // the compaction's alone, which would fire on exactly the frame the
        // cap exists for. The capacity read here is the one the map was built
        // against: nothing grows the slot between `begin_frame_recording` and
        // the grow below.
        let mapped_cap = super::super::scene_buffer::instance_map_cap(
            self.scene_buffers.instance_capacity(frame),
        );
        debug_assert_eq!(
            gpu_instances.len().min(mapped_cap),
            instance_map.iter().flatten().count(),
            "AS<->SSBO index contract broken: the SSBO compaction produced {} \
             entries (mappable up to the slot's capacity {mapped_cap}) but \
             build_instance_map mapped {} draw commands. A filter was added to \
             one compaction and not the other (#419 / #2913).",
            gpu_instances.len(),
            instance_map.iter().flatten().count(),
        );

        // Append UI instance (if needed) BEFORE the bulk upload so it's
        // included in the single flush. Avoids the need for a separate raw
        // pointer write + flush that was missing on non-coherent memory (#189).
        // #4722 — this is only the *candidate*: it is captured before the
        // #4199 grow below, so the MAX_INSTANCES ceiling it is checked
        // against here is necessary but not sufficient. The final value is
        // re-clamped against the slot's post-grow capacity after
        // `grow_instance_ssbos` runs.
        let ui_instance_idx_candidate = if self.overlay.ui_quad_handle.is_some() {
            push_ui_instances(&mut gpu_instances, &mut previous_models, ui_texture_handles)
        } else {
            None
        };

        let SceneHistoryGates {
            caustic_history_valid,
            svgf_history_valid,
        } = self.update_scene_history_gates(
            caustic_scene_key,
            inputs,
            derived,
            &[
                fog_color[0],
                fog_color[1],
                fog_color[2],
                fog_near,
                fog_far,
                fog_extinction_per_meter,
                fog_single_scatter_albedo,
                fog_scale_height_meters,
                fog_clip,
                fog_power,
                fog_height_reference,
            ],
            RigidHistory {
                live: rigid_history_live,
                first_sight: rigid_instance_first_sight,
                moved: rigid_instance_moved,
                current_models: &current_rigid_models,
            },
        );


        // #647 / RP-1 — guard against `gl_InstanceIndex` outrunning
        // the `MAX_INSTANCES` SSBO allocation. Post-#992 the mesh_id
        // G-buffer is `R32_UINT` (bit 31 = ALPHA_BLEND_NO_HISTORY,
        // bits 0..30 = id + 1, ceiling 0x7FFFFFFF), and `MAX_INSTANCES`
        // is sized at `0x40000` (262144) to absorb dense Skyrim/FO4
        // city cells (~50K REFRs) with ~5× headroom. The SSBO is
        // sized to `MAX_INSTANCES`, so writes past that index would
        // overrun the GPU-side allocation. `upload_instances` clamps to
        // MAX_INSTANCES in release; we log and continue rather than
        // panicking inside an active command-buffer recording (#956 /
        // REN-D5-NEW-05 — a debug_assert! at this site leaks the
        // in-flight cmd buffer on unwind).
        if gpu_instances.len() > super::super::scene_buffer::MAX_INSTANCES {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                log::error!(
                    "RP-1: visible instance count {} exceeds MAX_INSTANCES ({}). \
                     Instances past the cap are silently dropped. \
                     Bump MAX_INSTANCES or partition draws.",
                    gpu_instances.len(),
                    super::super::scene_buffer::MAX_INSTANCES,
                );
            });
        }
        // #4199 — the instance SSBOs start at a working capacity and grow per
        // slot. This is after `sync_and_acquire_frame`'s fence wait. It is not
        // before everything is recorded for `frame` — `begin_frame_recording`
        // and `dispatch_skin_and_cluster` already have — but it is before
        // anything that binds this slot's scene set or names its instance
        // buffers, which is the window the grow needs (see
        // `ensure_instance_capacity`; pinned by
        // `nothing_before_the_final_grow_binds_the_scene_set`, #4959). A
        // failed grow leaves the slot as it was and the upload below clamps
        // to it.
        // #4413 — plus the ground-cover model tier's tail, which its compute
        // pass writes after this list once the frame has placements.
        let model_tail = self
            .exterior.groundcover_models
            .as_ref()
            .map_or(0, |tier| tier.tail_request());
        self.grow_instance_ssbos(frame, gpu_instances.len() + model_tail);
        // #4726 / UI-D5-2026-09-21-05 — the grow above is the slot's last
        // capacity change this frame; clamp the batch list to what the slot
        // actually holds before anything derives a draw call from it. The
        // batches were formed purely from `gpu_instances` positions, so a
        // failed grow otherwise leaves `dispatch_direct` and the indirect
        // command buffer naming instance slots past the allocated SSBO — an
        // out-of-bounds device read (`robust_buffer_access` is off), every
        // frame for the rest of the scene. The UI overlay's own guard is
        // the narrower sibling, handled just below (#4722).
        let instance_capacity = self.scene_buffers.instance_capacity(frame) as u32;
        // #4722 / UI-D5-2026-09-21-01 — the overlay guard's second half.
        // The candidate was captured before the grow against the
        // MAX_INSTANCES ceiling only; a failed grow leaves the slot's
        // capacity below the draw count while `upload_instances` clamps to
        // the slot (`count = instances.len().min(capacity)`). An index
        // between the slot capacity and MAX_INSTANCES would then submit a
        // `firstInstance` into SSBO slots that were never uploaded — the
        // exact #3601 OOB `ui.vert` read, re-opened by the #4199 grow
        // path. Re-check against the capacity the upload actually clamped
        // to; `None` takes record_overlay's existing "overlay unavailable"
        // skip.
        let ui_instance_idx = ui_instance_within_capacity(ui_instance_idx_candidate, instance_capacity);
        let clamped_batches =
            clamp_batches_to_instance_capacity(&mut batches, instance_capacity);
        if clamped_batches > 0 {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                log::error!(
                    "RP-1/#4726: a failed instance-SSBO grow left {clamped_batches} draw \
                     batches referencing instance slots past the slot's capacity \
                     ({instance_capacity}); they are truncated or dropped to match the \
                     clamped upload."
                );
            });
        }

        finish_moved_surface_ids(&mut moved_surface_ids);
        self.upload_instance_and_draw_buffers(
            slot.frame,
            InstanceUpload {
                gpu_instances: &gpu_instances,
                previous_models: &previous_models,
                moved_surface_ids: &moved_surface_ids,
            },
            materials,
            &batches,
        );
        self.scratch.moved_surface_ids_scratch = moved_surface_ids;

        t.ssbo_build_ns = ssbo_t0.elapsed().as_nanos() as u64;
        // #3467 — drained here rather than measured here: the rebuild runs in
        // `render_one_frame` before `draw_frame` is entered, so this is the
        // first point in the frame that owns a `FrameTimings` to put it in.
        t.geometry_rebuild_ns = self.mesh_registry.take_geometry_rebuild_ns();

        self.prewarm_blend_pipelines(&batches, t);
        let parameter_t0 = Instant::now();

        self.upload_frame_parameters(
            slot,
            inputs,
            derived,
            armed_selected_ray_probe_generation,
            svgf_history_valid,
        );

        // Barrier: make the instance SSBO host write (and any remaining
        // light/camera/bone host writes) visible to the vertex + fragment
        // shaders in the upcoming render pass. Also covers all UBO host
        // writes uploaded above (composite, SVGF, TAA, bloom) — each
        // write completes before this barrier and the barrier's dst_stage
        // includes COMPUTE_SHADER, so every post-render-pass compute
        // consumer that had its UBO folded here needs no per-dispatch
        // HOST→COMPUTE barrier. Fold history: composite (#909 /
        // REN-D1-NEW-03), SVGF (#961 / REN-D10-NEW-04), TAA + bloom
        // (#1397 / NCPS-03). #4182 — defense-in-depth, not a spec
        // requirement: host writes flushed before `queue_submit` are
        // already visible (Vulkan 1.3 §7.9 host-write ordering), and every
        // write here is a mapped write made earlier in `draw_frame`. The
        // barrier guards a future non-coherent memory type or a
        // post-recording host write.
        // HOST → VERTEX|FRAGMENT|COMPUTE|DRAW_INDIRECT (instance SSBO + UBOs)
        // SAFETY: `cmd` is recording. This single HOST_WRITE -> VERTEX|FRAGMENT|COMPUTE|DRAW_INDIRECT barrier makes every host-written buffer this frame (instance SSBO + composite/SVGF/TAA/bloom UBOs) visible to its shader consumers before the render pass. Defense-in-depth (#4182): host writes before submit are already visible per spec §7.9 — this guards a future non-coherent memory type or a post-recording host write.
        unsafe {
            memory_barrier(
                &self.device,
                cmd,
                vk::PipelineStageFlags::HOST,
                vk::AccessFlags::HOST_WRITE,
                vk::PipelineStageFlags::VERTEX_SHADER
                    | vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::COMPUTE_SHADER
                    | vk::PipelineStageFlags::DRAW_INDIRECT,
                vk::AccessFlags::SHADER_READ
                    | vk::AccessFlags::SHADER_WRITE
                    | vk::AccessFlags::UNIFORM_READ
                    | vk::AccessFlags::INDIRECT_COMMAND_READ,
            );
        }

        // #1255 / Phase C of #1210 — clear the water-caustic
        // accumulator BEFORE the main render pass begins. water.frag
        // (the live Phase D/E consumer) atomic-adds into it during
        // the main pass; the post-render-pass barrier below
        // sequences those writes to the composite read.
        // Skipped when the accumulator failed init (None) — graceful
        // degrade matches the rest of the renderer's optional-pipeline
        // policy.
        if let Some(ref wca) = self.post.water_caustic_accum {
            // SAFETY: `cmd` is recording and outside the render pass; `wca` (water-caustic accumulator) and its per-frame buffer are live. The clear is recorded before the main pass that atomic-adds into it, and the post-pass barrier sequences those writes to the composite read.
            unsafe { wca.clear_pre_render_pass(&self.device, cmd, frame) };
        }

        t.parameter_upload_ns = parameter_t0.elapsed().as_nanos() as u64;
        BuildInstancesOutput {
            gpu_instances,
            previous_models,
            current_rigid_models,
            batches,
            ui_instance_idx,
            caustic_history_valid,
        }
    }

    /// The per-instance `GpuInstance::flags` word: the bits every RT hit shader
    /// reads are assembled for every draw, the rasterizer-only bits only for draws
    /// that will be rasterized (#1260, narrowed by #3978). Records the moved
    /// surface into `moved_surface_ids` for the shadow-history taint (#6250).
    /// (#6143, split out of `build_and_upload_instances`.)
    fn instance_flags(
        &self,
        draw_cmd: &DrawCommand,
        instance_moved: bool,
        skip_batch: bool,
        moved_surface_ids: &mut Vec<u32>,
    ) -> u32 {
        let m = &draw_cmd.model_matrix;
        // #1260 / PERF-D3-NEW-05 skipped the ENTIRE flag word for
        // draws that will not be rasterized (`skip_batch`), on the
        // written premise that "the RT hit paths … NEVER read
        // `hitInst.flags`". #3978 (REN-2026-09-06-D12-01): that
        // premise rotted two months later and the skip is now
        // narrowed to the bits that really are rasterizer-only.
        //
        // `include/ray_hit.glsl` — pulled in by `raytrace.glsl`,
        // `shadow_transport.glsl`, `triangle.frag` and `water.frag`
        // — reads the HIT instance's flags at four sites, all added
        // after #1260 landed: FLAT_SHADING + NON_UNIFORM_SCALE in
        // `getHitInterpolatedNormal` (`9ade7506`), DIFFUSE_ALPHA +
        // ALPHA_BLEND in `rayHitHasCoverage` (`5d8bb982`, also read
        // by `shadow_transport.glsl`). Off-frustum instances are
        // exactly the population that stays in the TLAS (see
        // `tlas::build_tlas_instances` — "frustum culling only gates
        // rasterization … off-screen occluders stay in", #516), so
        // they are precisely the instances rays land on. Shipping
        // `flags = 0` for them made an off-screen alpha-blended pane,
        // foliage card or curtain a FULLY OPAQUE blocker for shadow /
        // reflection / GI rays, and skewed the hit normal of every
        // non-uniformly-scaled off-frustum surface — a
        // camera-dependent lighting change on geometry the camera
        // cannot see, the exact artifact class off-screen TLAS
        // retention exists to avoid.
        //
        // So these four are assembled unconditionally (three dot
        // products plus one branch over an already-cached
        // `handle_has_alpha` lookup), and the skip keeps only the
        // bits no `ray_hit.glsl` / `raytrace.glsl` /
        // `shadow_transport.glsl` path reads: CAUSTIC_SOURCE (gated
        // by the meshId G-buffer in `caustic_splat.comp:170-172`,
        // which only contains in-frustum rasterized pixels — #922's
        // half of the original rationale IS still sound),
        // TERRAIN_SPLAT + its packed tile index, and the RENDER_LAYER
        // debug-viz bits. `rt_visible_flag_assembly_tests` below
        // replaces the prose invariant with a source scan of the RT
        // include set — the premise rotted silently precisely because
        // it was only a comment.
        // Detect non-uniform scale from the model matrix column
        // lengths. If the 3 column vectors of the upper-3x3
        // have different lengths, the vertex shader must use
        // inverse-transpose for normals. Otherwise it can skip
        // the expensive inverse (~40 ALU ops). Three dot
        // products is trivial compared to the per-vertex savings.
        // `getHitInterpolatedNormal` takes the same branch for
        // secondary-ray hits, which is why this is not skippable
        // for off-frustum draws (#3978).
        let col0_sq = m[0] * m[0] + m[1] * m[1] + m[2] * m[2];
        let col1_sq = m[4] * m[4] + m[5] * m[5] + m[6] * m[6];
        let col2_sq = m[8] * m[8] + m[9] * m[9] + m[10] * m[10];
        let has_non_uniform_scale = {
            let tol = 0.001;
            (col0_sq - col1_sq).abs() > tol || (col0_sq - col2_sq).abs() > tol
        };
        // Per-instance flags — see INSTANCE_FLAG_* constants in
        // scene_buffer.rs. CPU-side assembly must stay in
        // lockstep with the fragment shader's `flags & N` checks.
        //   bit 0 = non-uniform scale
        //   bit 1 = NiAlphaProperty blend bit
        //   bit 2 = caustic source — real refractive surface
        //           (#922 / REN-D13-NEW-01). Gate matches the
        //           upstream glass classification in
        //           `render::build_render_data` (#515 / #706):
        //           engine-classified `MATERIAL_KIND_GLASS`
        //           (alpha-blend + low metal + low roughness +
        //           not a decal) OR Skyrim+ `MultiLayerParallax`
        //           (kind 11) with a non-zero inner-layer
        //           refraction scale.
        //   bit 3 = terrain splat (set in cell_loader for LAND
        //           entities, #470).
        let mut f = if has_non_uniform_scale {
            INSTANCE_FLAG_NON_UNIFORM_SCALE
        } else {
            0u32
        };
        if draw_cmd.alpha_blend {
            f |= INSTANCE_FLAG_ALPHA_BLEND;
        }
        // A split hair core is not blended, but its authored-test form reads
        // the same texture alpha as its fringe.
        if draw_cmd.alpha_blend || draw_cmd.hair_pass != HairPass::None {
            // #1653 — tells the fragment shader the diffuse carries
            // a GENUINE authored alpha channel. When clear (BC1 and
            // other alpha-less formats) the shader pins texColor.a
            // to 1.0 unless an alpha test is active, so a BC1
            // 3-colour block's index-3 texel (a==0 in opaque
            // regions, an RGB-fidelity encoder choice) can't leak
            // transparency into the discard / decalWeight /
            // finalAlpha paths on a pure-blend mesh. BC1 decodes as
            // BC1_RGBA so its 1-bit punch-through still drives
            // alpha-test cutouts (2aac5351). `handle_has_alpha` is
            // false for BC1_RGBA (`format_has_alpha` excludes it)
            // and true for BC2/BC3/BC7/RGBA, so the FNV picture/
            // table blend keeps its authored alpha. Cheap cached
            // lookup (same map as the gi_albedo mean below), gated
            // on alpha_blend so the opaque majority pays nothing.
            if self
                .texture_registry
                .handle_has_alpha(draw_cmd.texture_handle)
            {
                f |= INSTANCE_FLAG_DIFFUSE_ALPHA;
            }
        }
        // #869 — NiShadeProperty.flags==0 flat-shading:
        // fragment shader replaces interpolated normal with
        // the per-face derivative when this bit is set. Also read
        // by `getHitInterpolatedNormal` for secondary-ray hits,
        // so it is not skippable off-frustum (#3978).
        if draw_cmd.flat_shading {
            f |= INSTANCE_FLAG_FLAT_SHADING;
        }
        if draw_cmd.is_lod {
            f |= INSTANCE_FLAG_LOD_BLOCK;
        }
        // Read on a shadow ray's HIT, so it is assembled for every
        // draw: an off-screen mover still occludes on-screen pixels.
        if instance_moved {
            f |= INSTANCE_FLAG_MOVED_THIS_FRAME;
            // #6250 — the flag only reaches pixels whose ray HITS
            // the mover this frame; the list also covers the pixels
            // it just un-occluded (their prev reservoir recorded it
            // as blocker). Dedup: one entity can submit several
            // draws, and the list is scanned per reprojection, so the duplicates
            // are removed once after the loop (`finish_moved_surface_ids`, #6485).
            let moved_sid =
                draw_cmd.entity_id.wrapping_add(1) & crate::shader_constants::RESERVOIR_SURFACE_MASK;
            moved_surface_ids.push(moved_sid);
        }
        // Rasterizer-only bits from here down — skipped for draws
        // that will not be rasterized (#1260, narrowed by #3978).
        // Every constant below must stay absent from the `flags &`
        // reads in the RT include set, which
        // `rt_visible_flag_assembly_tests` scans for.
        if !skip_batch {
            if is_caustic_source(draw_cmd) {
                f |= INSTANCE_FLAG_CAUSTIC_SOURCE;
            }
            if let Some(tile_idx) = draw_cmd.terrain_tile_index {
                f |= INSTANCE_FLAG_TERRAIN_SPLAT;
                f |= (tile_idx & INSTANCE_TERRAIN_TILE_MASK) << INSTANCE_TERRAIN_TILE_SHIFT;
                // #7152 / TSD-4.3 — a displacement patch carries part of its
                // relief in the geometry: the fragment marches only the rest.
                if self
                    .exterior
                    .terrain_patch
                    .as_ref()
                    .is_some_and(|pass| pass.draws_patch(draw_cmd.mesh_handle))
                {
                    f |= crate::vulkan::scene_buffer::INSTANCE_FLAG_TERRAIN_PATCH;
                }
            }
            // #renderlayer — pack the 2-bit layer discriminant
            // into bits 4..5 for the fragment shader's debug-viz
            // branch (BYROREDUX_RENDER_DEBUG=0x40 tints fragments
            // by layer).
            f |= (draw_cmd.render_layer as u32 & INSTANCE_RENDER_LAYER_MASK)
                << INSTANCE_RENDER_LAYER_SHIFT;
        }
        f
    }

    /// Reupload the terrain tile SSBO when cell load mutated it.
    /// The slab is static until the next cell transition — #497
    /// moved it to a single DEVICE_LOCAL buffer. #3664 keeps only the
    /// live high-water prefix, writes it into the current frame's
    /// reusable staging buffer, and records the copy so the transfer is
    /// ordered before its readers without a queue-fence stall.
    /// The scratch Vec lives on self so its capacity amortizes across
    /// cell loads — `mem::take` moves it out so the fill can run while
    /// `&mut self.scene_buffers` consumes the slice. #496.
    ///
    /// #7221 — split out of the instance upload: it depends on nothing that
    /// upload builds, and the terrain patch compute, which now runs before
    /// the TLAS build, reads these tiles.
    pub(super) fn upload_terrain_tiles_if_dirty(&mut self, cmd: vk::CommandBuffer, frame: usize) {
        let mut tile_scratch: Vec<GpuTerrainTile> =
            std::mem::take(&mut self.scratch.terrain_tile_scratch);
        if self.fill_terrain_tile_scratch_if_dirty(&mut tile_scratch) {
            // #7361 — `fill_terrain_tiles` cleared the dirty flag; it stays cleared only once the copy is
            // recorded AND its frame is submitted (`promote_skip_clear_latches`).
            let recorded = self
                .scene_buffers
                .upload_terrain_tiles(&self.device, cmd, frame, &tile_scratch)
                .map_err(|e| log::warn!("Failed to upload terrain tiles: {e}"))
                .is_ok();
            super::resources::note_terrain_tile_upload(
                &mut self.exterior.terrain_tiles_dirty,
                &mut self.exterior.terrain_tiles_upload_staged,
                recorded,
            );
        }
        self.scratch.terrain_tile_scratch = tile_scratch;
    }

    /// The skinned-vertex and morph-target device addresses of a draw's
    /// `GpuInstance`, zero when the draw has no slot that backs this mesh.
    /// (#6143, split out of `build_and_upload_instances`.)
    fn skin_and_morph_gpu_fields(
        &self,
        draw_cmd: &DrawCommand,
        mesh: &crate::mesh::GpuMesh,
    ) -> (vk::DeviceAddress, vk::DeviceAddress, vk::DeviceAddress, u32) {
        // REN-2026-07-28-02 / #2219 — skinned instances' secondary-ray
        // hit-normal reconstruction needs the deformed (post-skin)
        // vertex positions, not the bind-pose global vertex SSBO
        // `getHitTriNormal` otherwise reads unconditionally. Look up
        // this entity's SkinSlot (populated earlier this frame by the
        // skin-dispatch chain) and query its output buffer's GPU
        // address; `ray_hit.glsl` dereferences it via
        // GL_EXT_buffer_reference for `boneOffset != 0` instances
        // instead of the bind-pose path. Zero for rigid draws and for
        // skinned draws with no slot yet (first-sight frame, or a
        // pool-exhaustion fallback) — the shader's own `boneOffset !=
        // 0` branch means a stray zero address is never dereferenced
        // by a rigid draw, and a skinned draw with no slot yet already
        // has no primed skinned BLAS this frame either, so falling
        // back to the bind-pose hit-normal path is consistent with
        // what the rest of the RT pipeline does for that draw.
        let slot_address = (draw_cmd.bone_offset != 0)
            .then(|| self.skin.slots.get(&draw_cmd.entity_id))
            .flatten()
            // #2402 — the slot must have been sized for THIS mesh. The
            // refit path's capacity reconciliation skips non-RT-capable
            // meshes entirely, so a remap onto one leaves a stale slot
            // live for a few frames; publishing its address would have
            // the fragment shader index a raw device address with the
            // new mesh's (possibly larger) index range.
            // #2402 — this filter must stay IN FRONT of the address read: a
            // slot that no longer backs this mesh must contribute no address,
            // cached or queried.
            .filter(|slot| skin_slot_backs_mesh(slot.vertex_count(), mesh.vertex_count))
            // #3469 — a plain field read. This was a `vkGetBufferDeviceAddress`
            // call per skinned draw per frame, in the innermost
            // O(visible-instance) loop, for an address that is fixed for the
            // buffer's lifetime. `skin_pool_live = 83` on
            // `skyrim_se-WhiterunDragonsreach` and several draws per NPC put it
            // in the hundreds of driver round-trips per frame in that cell.
            .map(|slot| slot.output_address());
        let skinned_vertex_address =
            skinned_vertex_address_for_draw(draw_cmd.bone_offset, slot_address);
        // #3231 — GPU morph-target blending. Same shape as the
        // skinned_vertex_address lookup just above, including the
        // "backs this mesh" safety filter (#2402's hazard applies
        // identically here — see `morph_slot_backs_mesh`'s doc).
        // v1-scoped to skinned meshes only (`bone_offset != 0`),
        // matching MorphSlot's current spawn-time creation site.
        let morph_slot_fields = (draw_cmd.bone_offset != 0)
            .then(|| self.skin.morph_slots.get(&draw_cmd.entity_id))
            .flatten()
            .filter(|slot| {
                morph_slot_backs_mesh(
                    slot.vertex_count(),
                    slot.target_count(),
                    mesh.vertex_count,
                )
            })
            .map(|slot| {
                (
                    slot.delta_address(),
                    slot.weight_address(),
                    slot.target_count(),
                )
            });
        let (morph_delta_address, morph_weight_address, morph_target_count) =
            morph_gpu_fields_for_draw(morph_slot_fields);
        (skinned_vertex_address, morph_delta_address, morph_weight_address, morph_target_count)
    }

    /// Fold a rasterized draw into the batch list: extend the previous batch when
    /// the draw shares its state and is contiguous in the instance SSBO, else
    /// start a new one. (#6143, split out of `build_and_upload_instances`.)
    fn push_or_extend_batch(
        batches: &mut Vec<DrawBatch>,
        draw_cmd: &DrawCommand,
        mesh: &crate::mesh::GpuMesh,
        instance_idx: u32,
    ) {
        // Two-sided is NOT a key axis (#930) — both opaque and
        // blended pipelines declare CULL_MODE as dynamic state, so
        // two-sided rendering uses per-draw `cmd_set_cull_mode`
        // not a separate pipeline. Wireframe IS a key axis (#869)
        // because `polygon_mode` is static pipeline state — LINE
        // and FILL each need their own pipeline.
        let order_dependent_glass = is_refractive_glass(draw_cmd);
        let pipeline_key = if draw_cmd.alpha_blend {
            PipelineKey::Blended {
                src: draw_cmd.src_blend,
                dst: draw_cmd.dst_blend,
                wireframe: draw_cmd.wireframe,
                gbuffer: if draw_cmd.hair_pass == HairPass::Fringe {
                    BlendGBuffer::HairFringe
                } else if order_dependent_glass {
                    BlendGBuffer::PreserveOpaque
                } else {
                    BlendGBuffer::Surface
                },
            }
        } else {
            PipelineKey::Opaque {
                early_tests: draw_cmd.allows_early_fragment_tests(),
                wireframe: draw_cmd.wireframe,
            }
        };

        // Extend the current batch if this draw shares the same
        // state AND is contiguous in the SSBO (no culled draws in
        // the gap). The contiguity check is new with #516 — before
        // the in_raster split the SSBO idx always advanced 1:1
        // with the batch-eligible iterations, so contiguity was
        // implicit. Now an off-screen draw pushes an SSBO entry
        // but skips batch formation, so the next rasterized draw
        // might land at a non-contiguous `instance_idx`.
        // #renderlayer — depth bias is selected from the per-layer
        // ladder via `DrawCommand::render_layer`. `RenderLayer::Decal`
        // subsumes both the legacy `is_decal` and `needs_depth_bias`
        // bits — alpha-tested rugs / posters / fences and true
        // NIF-flagged decals all carry `render_layer == Decal` set
        // at cell-load time.
        let render_layer = draw_cmd.render_layer;

        // #2165 — split-eligibility is a material property, resolved
        // once here at emit time. Part of the batch merge key: a
        // glass draw and a particle draw that happen to agree on
        // every pipeline/depth axis must not fold together, or the
        // merged batch would take one population's path for both.
        if let Some(batch) = batches.last_mut()
            && batch.mesh_handle == draw_cmd.mesh_handle
                && batch.pipeline_key == pipeline_key
                && batch.two_sided == draw_cmd.two_sided
                && batch.render_layer == render_layer
                && batch.z_test == draw_cmd.z_test
                && batch.z_write == draw_cmd.z_write
                && batch.z_function == draw_cmd.z_function
                && batch.order_dependent_glass == order_dependent_glass
                && batch.first_instance + batch.instance_count == instance_idx
            {
                batch.instance_count += 1;
                return;
            }

        // Start a new batch.
        batches.push(DrawBatch {
            mesh_handle: draw_cmd.mesh_handle,
            pipeline_key,
            two_sided: draw_cmd.two_sided,
            render_layer,
            first_instance: instance_idx,
            instance_count: 1,
            index_count: mesh.index_count,
            global_index_offset: mesh.global_index_offset,
            global_vertex_offset: mesh.global_vertex_offset as i32,
            z_test: draw_cmd.z_test,
            z_write: draw_cmd.z_write,
            z_function: draw_cmd.z_function,
            order_dependent_glass,
        });
    }

    /// Fold the light rig, materials and stable ambient / fog inputs into the
    /// caustic, SVGF and ReSTIR scene keys, and derive the history-validity gates
    /// from them (#2468 / #4046 / #5369 / #6247). Updates the `prev_*` keys on
    /// `self`. (#6143, split out of `build_and_upload_instances`.)
    fn update_scene_history_gates(
        &mut self,
        mut caustic_scene_key: u64,
        inputs: &FrameInputs,
        derived: FrameDerived,
        fog_inputs: &[f32; SVGF_FOG_INPUTS],
        rigid: RigidHistory,
    ) -> SceneHistoryGates {
        let FrameInputs { materials, sky_params, pose_dirty, .. } = *inputs;
        let FrameDerived { merged_lights: lights, camera_static, .. } = derived;
        let RigidHistory {
            live: rigid_history_live,
            first_sight: rigid_instance_first_sight,
            moved: rigid_instance_moved,
            current_models: current_rigid_models,
        } = rigid;
        // #2468 — finish the caustic scene key with the light rig. Every
        // splat is a refraction of a specific light through a specific
        // surface, so a lantern being carried, a light being coloured /
        // dimmed by a weather or script change, or a light entering or
        // leaving the visible set all move the pool. `lights` is bounded
        // by the streaming-RIS visible set, so this is a short loop.
        // #6344 — the cell directional's clock-driven lanes are returned for
        // the drift-tolerant comparison below instead of being folded exactly.
        let (rig_key, directional_lanes) = fold_light_rig_into_scene_key(caustic_scene_key, lights);
        caustic_scene_key = rig_key;
        // #5369 — the ReSTIR shadow-ratio EMA's rig key folds only the
        // floats that determine a shadow ray's GEOMETRY: position, type,
        // direction, cone angle, emitter radius (`params.y`) and
        // visibility mask (`params.z`) — never colour/intensity. The
        // Heitz ratio estimator divides the shaded estimate by the
        // current unshadowed sum, so a flickering light cancels in the
        // ratio and needs no history reset; folding colour here (as the
        // caustic key above deliberately does) kept every fire-lit or
        // fluorescent scene pinned at the 0.1 refresh floor — the
        // permanent penumbra speckle this issue reports. The key is
        // order-independent (#5507): `lights` is sorted by an
        // intensity-derived score, so a flicker that swaps two lights must
        // not re-key the rig.
        let restir_rig_key = crate::vulkan::caustic::light_rig_geometry_key(lights);
        // #5767 — materials and stable ambient/fog inputs also determine
        // the filtered indirect-light image, including time-of-day changes.
        // #6247 — only their discrete parts are keyed; the continuous ones
        // reset history on a jump, not on the clock's per-frame drift.
        let material_count = materials.len().min(scene_buffer::MAX_MATERIALS);
        caustic_scene_key =
            fold_svgf_scene_inputs(caustic_scene_key, &materials[..material_count], sky_params);
        let continuous_inputs = svgf_continuous_inputs(fog_inputs, &directional_lanes, sky_params);
        let continuous_jumped =
            svgf_continuous_inputs_jumped(&self.prev_svgf_continuous_inputs, &continuous_inputs);
        self.prev_svgf_continuous_inputs = continuous_inputs;
        // The accumulator's history is valid only when nothing that
        // determines a splat's landing point changed: the camera (the
        // pre-#2468 gate), the light rig or caustic-source placement (the
        // key), rigid instances (the compare in the loop above) or the
        // rigid instance SET (#4943: spawn/despawn/enable/disable, loot
        // pickup), or skinned poses (`pose_dirty` — a walking NPC's torch
        // shadow).
        let rigid_set_changed = rigid_history_live
            && rigid_instance_set_changed(
                rigid_instance_first_sight,
                self.history.previous_rigid_models.len(),
                current_rigid_models.len(),
            );
        // The GPU-only suffix is animated even when every authored light
        // stays put (#5212). Avoid freezing parked history across fire motion.
        let field_active = self.post.volumetrics.as_ref().is_some_and(|v| v.fire_lights_published);
        let caustic_key_static =
            caustic_scene_key == self.prev_caustic_scene_key && !continuous_jumped && !field_active;
        let caustic_scene_static = !(rigid_instance_moved || rigid_set_changed)
            && pose_dirty.is_empty()
            && caustic_key_static;
        // SVGF's progressive gate (#4046) keeps the light-rig / caustic-key
        // and instance-SET terms but not the scene-wide motion terms: an NPC
        // idling anywhere dirtied a pose every frame, which held every
        // pixel's indirect at the 0.2 alpha floor with the camera parked.
        // A mover's own pixels still reject history by mesh ID.
        let svgf_scene_static = !rigid_set_changed && caustic_key_static;
        self.prev_caustic_scene_key = caustic_scene_key;
        self.scene_static_last_build = caustic_scene_static;
        // #5369 — the rig key ignores intensity: a flickering light keeps
        // the direct-light EMA's deep parked history while the caustic/SVGF
        // accumulators above legitimately re-accumulate.
        //
        // A moving occluder (rigid or skinned) no longer clears this
        // scene-wide: any NPC idling anywhere did, every frame, which held
        // every pixel at the 16-frame / 0.1-floor tail with the camera
        // parked (FNV Atomic Wrangler: 106 dirty poses each frame) — the
        // boiling a still camera never lost. Movers now taint only the
        // pixels whose shadow ray hits them (`INSTANCE_FLAG_MOVED_THIS_FRAME`,
        // read in triangle.frag). A set change stays scene-wide: an instance
        // that vanished can no longer be hit.
        let restir_rig_static = !rigid_set_changed && restir_rig_key == self.prev_restir_rig_key && !field_active;
        self.prev_restir_rig_key = restir_rig_key;
        self.restir_rig_static_last_build = restir_rig_static;
        let caustic_history_valid = camera_static && caustic_scene_static;
        let svgf_history_valid = camera_static && svgf_scene_static;
        SceneHistoryGates { caustic_history_valid, svgf_history_valid }
    }

    /// Create any blend pipeline variant this frame's batches need that is not yet
    /// cached, persisting the driver cache when one was compiled. Brackets itself
    /// into `t.pipeline_compile_ns`. (#6143, split out of
    /// `build_and_upload_instances`.)
    fn prewarm_blend_pipelines(&mut self, batches: &[DrawBatch], t: &mut FrameTimings) {
        // Pre-populate the blend pipeline cache for any new (src, dst)
        // combos this frame. Resolved up-front because the hot draw
        // loop only takes `&self.device` for `cmd_bind_pipeline` and
        // can't reborrow `&mut self` to lazy-create. After this loop
        // every `PipelineKey::Blended` has a corresponding cache entry.
        // See #392 / #930 (two-sided dropped from key).
        // #1259 / PERF-D3-NEW-04 — pre-fix this loop did
        // `blend_pipeline_cache.contains_key` per batch (M = blended
        // batch count, typically 300-500 on a Skyrim exterior). After
        // the first few cell-load frames every (src, dst, wireframe)
        // combo is cached and the per-batch lookup always hits —
        // O(M) wasted work per frame in steady state.
        //
        // Two-stage swap: collect distinct keys into the persistent
        // `blend_seen_scratch` HashSet (O(M) inserts, but on a
        // typically-tiny set — the same 3-5 distinct combos repeat
        // across hundreds of batches), then walk the small set once.
        // The subset check after the walk also lets us skip the
        // creation pass entirely when every seen key is cached —
        // the common steady-state path.
        let pipeline_t0 = Instant::now();
        self.scratch.blend_seen_scratch.clear();
        for batch in batches {
            if let PipelineKey::Blended {
                src,
                dst,
                wireframe,
                gbuffer,
            } = batch.pipeline_key
            {
                // Normalize cache key against the device-cap gate so a
                // disabled-wireframe device hits the same slot it would
                // for a regular opaque blend. Matches the gate in
                // `get_or_create_blend_pipeline`. #869.
                let wireframe = wireframe && self.device_caps.fill_mode_non_solid_supported;
                self.scratch.blend_seen_scratch.insert((
                    src,
                    dst,
                    wireframe,
                    gbuffer,
                ));
            }
        }
        // Skip the creation pass when every seen key is already cached
        // (the steady-state fast path — after warmup, no new pipeline
        // creation needed).
        let all_cached = self
            .scratch
            .blend_seen_scratch
            .iter()
            .all(|key| self.blend_pipeline_cache.contains_key(key));
        if !all_cached {
            // Collect missing keys into a local Vec so we can release
            // the borrow on `scratch.blend_seen_scratch` before calling
            // `get_or_create_blend_pipeline` (which takes `&mut self`
            // and would re-borrow scratch via the cache field).
            let missing: Vec<(u8, u8, bool, crate::vulkan::pipeline::BlendGBuffer)> = self
                .scratch
                .blend_seen_scratch
                .iter()
                .filter(|key| !self.blend_pipeline_cache.contains_key(key))
                .copied()
                .collect();
            let mut created = 0usize;
            for (src, dst, wireframe, gbuffer) in missing {
                let variant_t0 = Instant::now();
                match self.get_or_create_blend_pipeline(
                    src,
                    dst,
                    wireframe,
                    gbuffer,
                ) {
                    Ok(_) => created += 1,
                    Err(e) => log::error!(
                        "Failed to create blend pipeline (src={src}, dst={dst}, \
                         gbuffer={gbuffer:?}): {e}; \
                         draws using this combo will fall back to opaque pipeline"
                    ),
                }
                log::info!(
                    "Blend pipeline src={src} dst={dst} wireframe={wireframe} \
                     gbuffer={gbuffer:?}: {:.3} ms",
                    variant_t0.elapsed().as_secs_f64() * 1000.0,
                );
            }
            // A blend variant is compiled from the full triangle.frag the
            // first time its combo becomes visible; against a cold driver
            // cache (any triangle.frag rebuild) that is seconds per variant.
            // Teardown is the only other save point, and a process that is
            // killed never reaches it — so every such run paid the whole
            // compile again (26 s single frames in the water smoke). Persist
            // now: this frame is already the hitch. A warm run creates the
            // same variants but leaves the driver blob unchanged, so the
            // write is skipped then.
            if created > 0 {
                super::helpers::save_pipeline_cache_if_grown(&self.device, self.pipeline_cache);
            }
        }
        t.pipeline_compile_ns = pipeline_t0.elapsed().as_nanos() as u64;
    }

    /// Upload the instance, previous-model, mover-list, material, ray-budget
    /// and indirect-draw buffers for this frame (#309 / #6250). Runs after the
    /// frame's final instance-SSBO grow and batch clamp. Host-visible writes
    /// only — the terrain-tile copy, the one command it used to record, is
    /// `upload_terrain_tiles_if_dirty` since #7221.
    /// (#6143, split out of `build_and_upload_instances`.)
    fn upload_instance_and_draw_buffers(
        &mut self,
        frame: usize,
        upload: InstanceUpload,
        materials: &[GpuMaterial],
        batches: &[DrawBatch],
    ) {
        let InstanceUpload { gpu_instances, previous_models, moved_surface_ids } = upload;
        // Upload all instance data (scene + UI) to the SSBO in one flush.
        if !gpu_instances.is_empty() {
            debug_assert_eq!(gpu_instances.len(), previous_models.len());
            self.scene_buffers
                .upload_instances(&self.device, frame, gpu_instances)
                .unwrap_or_else(|e| log::warn!("Failed to upload instances: {e}"));
            self.scene_buffers
                .upload_previous_models(&self.device, frame, previous_models)
                .unwrap_or_else(|e| log::warn!("Failed to upload previous models: {e}"));
        }
        // #6250 — the mover list rides the same per-frame upload: 260 B
        // whole-buffer rewrite, and an empty scene still publishes count 0
        // so a stale slot can never taint on two-frame-old movers.
        self.scene_buffers
            .upload_moved_surface_ids(&self.device, frame, moved_surface_ids)
            .unwrap_or_else(|e| log::warn!("Failed to upload moved surface ids: {e}"));

        // R1 Phase 4 — upload the deduplicated material table. The
        // fragment shader reads `materials[instance.materialId]` for
        // migrated fields (Phase 4: roughness; Phases 5–6: the rest).
        // Empty table means no draws → no material reads, so the
        // upload is skipped harmlessly.
        if !materials.is_empty() {
            self.scene_buffers
                .upload_materials(&self.device, frame, materials)
                .unwrap_or_else(|e| log::warn!("Failed to upload materials: {e}"));
        }

        // Feed the last retired main-pass timestamp into the hysteretic ray
        // allocator, then upload a fresh per-frame counter + loop limits.
        // Timer brackets are conservative upper bounds and cannot safely be
        // summed; use the slower controlled pass as the quality signal.
        let measured_lighting_ms = self
            .gpu_timers
            .as_ref()
            .map(|timers| {
                let snapshot = timers.last_snapshot();
                snapshot.main_render_ms.max(snapshot.volumetrics_ms)
            })
            .filter(|ms| *ms > 0.0);
        self.scene_buffers
            .reset_ray_budget(
                &self.device,
                frame,
                measured_lighting_ms,
                self.renderer_config.rt_test_ray_quality_tier,
            )
            .unwrap_or_else(|e| log::warn!("Failed to upload adaptive ray budget: {e}"));

        // #7221 — the terrain tile SSBO upload moved to
        // `upload_terrain_tiles_if_dirty`, recorded before the patch compute
        // and the TLAS build at the top of `draw_frame`.

        // Build + upload indirect-draw commands for this frame (#309).
        // One `VkDrawIndexedIndirectCommand` per DrawBatch, laid out in
        // the same order as `batches` so the draw loop can reference a
        // contiguous range of the buffer for each pipeline group.
        // Populated whenever the device can execute indirect draws at all
        // (`DeviceCapabilities::indirect_draws_supported`: `multiDrawIndirect`
        // AND `drawIndirectFirstInstance`, #4827) — the upload is ~N × 20 B
        // for small N, and this keeps the indirect path always ready when it
        // is enabled.
        if !batches.is_empty() && self.device_caps.indirect_draws_supported() {
            let indirect_scratch = &mut self.scratch.indirect_draws_scratch;
            indirect_scratch.clear();
            indirect_scratch.extend(batches.iter().map(|b| vk::DrawIndexedIndirectCommand {
                index_count: b.index_count,
                instance_count: b.instance_count,
                first_index: b.global_index_offset,
                vertex_offset: b.global_vertex_offset,
                first_instance: b.first_instance,
            }));
            // #2504 / D12-2026-08-07-02 — unlike the neighbouring data-SSBO
            // uploads above (stale content there only misrenders), the
            // indirect buffer's contents are fetched and executed by the
            // GPU. A failed upload must force the direct-draw fallback for
            // this frame in `record_geometry_pass` (`use_indirect` reads
            // `indirect_upload_ok`) rather than let `cmd_draw_indexed_
            // indirect` read stale or uninitialized commands.
            self.indirect_upload_ok = self
                .scene_buffers
                .upload_indirect_draws(&self.device, frame, indirect_scratch)
                .map_err(|e| {
                    log::warn!(
                        "Failed to upload indirect draws: {e} — falling back to direct draws this frame"
                    )
                })
                .is_ok();
        }
    }

    /// Upload the per-frame parameter UBOs (composite, SVGF, TAA, exposure meter,
    /// water, selected-ray probe) and record the SKYAL sky-cube bake, all ahead of
    /// the bulk HOST -> shader barrier that covers their writes (#909 / #961 /
    /// #1397). (#6143, split out of `build_and_upload_instances`.)
    fn upload_frame_parameters(
        &mut self,
        slot: FrameSlot,
        inputs: &FrameInputs,
        derived: FrameDerived,
        armed_selected_ray_probe_generation: &mut Option<u32>,
        svgf_history_valid: bool,
    ) {
        let FrameSlot { cmd, frame } = slot;
        let FrameInputs {
            interior_cell_root,
            fog_color,
            fog_near,
            fog_far,
            fog_extinction_per_meter,
            fog_single_scatter_albedo,
            fog_scale_height_meters,
            fog_coverage,
            fog_clip,
            fog_power,
            fog_height_reference,
            sky_params,
            camera_pos,
            fog_volumes,
            underwater,
            water_commands,
            frame_time_delta_ms,
            ..
        } = *inputs;
        let FrameDerived { render_origin, inv_vp_arr, .. } = derived;
        // Stage 1 — frame delta in seconds for the exposure meter's adaptation factor
        // (precomputed host-side; see `exposure::adaptation_alpha`).
        let frame_delta_seconds = frame_time_delta_ms / 1000.0;
        // Upload composite params (fog + sky) up-front so the bulk host
        // barrier below covers this UBO's HOST_WRITE too (#909 /
        // REN-D1-NEW-03). All inputs are available from `draw_frame`'s
        // parameters; the composite pass itself runs much later, after
        // the render pass + SVGF / TAA / SSAO / Bloom, but the barrier
        // doesn't care when the consumer runs as long as it's been
        // emitted before the consumer.
        // Built unconditionally, not inside the `self.post.composite` arm below:
        // the SKYAL sky-cubemap bake consumes the same value, and its ready
        // flag (`GpuCamera::exterior_sky_tint.w`) is derived from the
        // pipeline's presence. Leaving the bake gated on `composite` would
        // make that flag lie whenever composite is absent, and the shader
        // would sample a cube still in `UNDEFINED` layout.
        let dropped_sky_apertures = std::cell::Cell::new(0);
        let composite_inputs = CompositeParamsInputs {
            fog_color,
            fog_near,
            fog_far,
            fog_extinction_per_meter,
            fog_single_scatter_albedo,
            fog_scale_height_meters,
            fog_coverage,
            fog_clip,
            fog_power,
            fog_height_reference,
            sky_params,
            render_debug_flags: self.render_debug_flags,
            render_debug_mode: self.render_debug_mode.shader_value(),
            frame_counter: self.frame_counter,
            volume_far_distance: self
                .post
                .volumetrics
                .as_ref()
                .map_or(super::super::volumetrics::DEFAULT_VOLUME_FAR, |volume| {
                    volume.far_distance_world()
                }),
            froxel_slice_count: self
                .post
                .volumetrics
                .as_ref()
                .map_or(1.0, |volume| volume.extent().depth as f32),
            camera_pos,
            render_origin,
            inv_vp_arr,
            sky_aperture_volumes: fog_volumes,
            dropped_sky_apertures: &dropped_sky_apertures,
            underwater: underwater.grade,
            underwater_surface: underwater.surface,
            water_caustic_active: self.post.water_caustic_accum.is_some(),
            shadow_filter_active: self.shadow_filter_active().is_some(),
            camera_cloud_sun_transmittance: self.camera_cloud_sun_transmittance,
        };
        let composite_params = build_composite_params(composite_inputs);
        // M-LIGHT RLT-IBL-006 — the openings a GI path must cross to read the
        // portal sky in a bounded-aperture interior (binding 27).
        let mut gi_apertures = [super::super::scene_buffer::GpuSkyAperturePlane::default();
            super::super::composite::MAX_SKY_APERTURES];
        let gi_aperture_count = super::sky_apertures::gi_sky_aperture_planes(
            sky_params,
            fog_volumes,
            camera_pos,
            render_origin,
            &mut gi_apertures,
        );
        if let Err(error) =
            self.scene_buffers.upload_sky_apertures(&self.device, frame, &gi_apertures[..gi_aperture_count])
        {
            log::warn!("Failed to upload the GI sky apertures: {error}");
        }
        self.post_state.aperture_overflow_log.note(
            interior_cell_root,
            dropped_sky_apertures.get(),
            composite_params.sky_aperture_count[0] as usize,
        );
        if let Some(ref mut composite) = self.post.composite
            && let Err(e) = composite.upload_params(&self.device, frame, &composite_params) {
                log::warn!("composite upload_params failed: {e}");
            }

        {
            // SKYAL — exteriors bake from the same parameters as the
            // composite background. Interiors keep their composite settings
            // but bake the separate outdoor palette for rays that escape a
            // real window; baking the interior defaults made every such
            // portal display a flat, time-independent sky. Recorded before the
            // geometry pass, because `raytrace.glsl` samples it from the
            // fragment shader inside that pass; `record_bake` owns both
            // layout transitions.
            // Read before the `&mut self.post.sky_cube` borrow below.
            let bindless_set = self.texture_registry.descriptor_set(frame);
            if let Some(ref mut sky_cube) = self.post.sky_cube {
                let sky_cube_params = build_sky_cube_params(composite_inputs, &composite_params);
                let ground_albedo = composite_inputs.sky_params.ground_albedo;
                if let Err(e) =
                    sky_cube.upload_params(&self.device, frame, &sky_cube_params, ground_albedo)
                {
                    log::warn!("sky cubemap upload_params failed: {e}");
                }
                if let Some(ref mut timers) = self.gpu_timers {
                    timers.cmd_start(TimerPass::SkyCube, &self.device, cmd, frame);
                }
                // SAFETY: `cmd` is this frame's primary command buffer, in
                // the recording state; `frame` indexes this frame's own cube,
                // whose previous use was fenced by the frame-in-flight wait
                // that preceded this recording.
                unsafe { sky_cube.record_bake(&self.device, cmd, frame, bindless_set) };
                // #6316 — the cloud-shadow bake, in its own bracket nested in
                // the sky-cube one (which keeps including it).
                if sky_cube.has_cloud_shadow() {
                    if let Some(ref mut timers) = self.gpu_timers {
                        timers.cmd_start(TimerPass::CloudShadow, &self.device, cmd, frame);
                    }
                    // SAFETY: as `record_bake` above, for this slot's map.
                    unsafe { sky_cube.record_cloud_shadow(&self.device, cmd, frame, bindless_set) };
                    if let Some(ref mut timers) = self.gpu_timers {
                        timers.cmd_end(TimerPass::CloudShadow, &self.device, cmd, frame);
                    }
                }
                if let Some(ref mut timers) = self.gpu_timers {
                    timers.cmd_end(TimerPass::SkyCube, &self.device, cmd, frame);
                }
            }
        }

        // SVGF temporal params UBO — uploaded BEFORE the bulk barrier
        // below so its HOST_WRITE → UNIFORM_READ at COMPUTE_SHADER fold
        // into the same execution dependency the bulk barrier already
        // emits for composite. Mirrors the composite-UBO fold from
        // #909 / REN-D1-NEW-03. See #961 / REN-D10-NEW-04. The α state
        // machine is host-side and depends on `svgf_recovery_frames`
        // (advanced at end-of-tick); it does NOT depend on anything
        // produced by the render pass below.
        if !self.post_state.svgf_failed
            && let Some(ref mut svgf) = self.post.svgf {
                // #3995 — `scene_static` is passed in so the recovery window
                // can veto the progressive-accumulation drop.
                // #4046 (REN-2026-09-06-D8-02) — ANDs in `caustic_scene_static`
                // alongside `camera_static`: a light rig change (colour,
                // intensity, radius, position) moves `caustic_scene_key` the
                // same frame it happens, so SVGF drops the parked-camera
                // progressive-accumulation floor instead of lagging behind it
                // by up to the ~4s the 1/(histAge+1) time constant takes to
                // converge. `caustic_history_valid` is exactly
                // `camera_static && caustic_scene_static` — reused here rather
                // than re-ANDing, since both consumers want the identical
                // signal (this is NOT globally overriding `camera_static`
                // itself: `GpuCamera`'s w lane that `triangle.frag` reads for
                // its knee still gets the bare camera flag above).
                let decision = crate::vulkan::svgf::next_svgf_temporal_alpha(
                    self.post_state.svgf_recovery_frames,
                    svgf_history_valid,
                );
                self.post_state.svgf_recovery_frames = decision.next_recovery_frames;
                // SAFETY: `svgf`'s host-visible param buffer for `frame` is live and not in use by an in-flight frame (the fence wait at frame start guarantees the prior use of this slot completed); the host write is made visible to the compute pass by the bulk HOST->COMPUTE barrier below.
                if let Err(e) = unsafe {
                    svgf.upload_params(
                        &self.device,
                        frame,
                        decision.alpha_color,
                        decision.alpha_moments,
                        decision.progressive_accumulation,
                        self.render_debug_flags & crate::shader_constants::DBG_DISABLE_SVGF != 0,
                    )
                } {
                    // #3981 — latch, don't just warn. `record_svgf_pass`'s
                    // `!self.post_state.svgf_failed` gate then skips this frame's
                    // dispatch rather than denoising against a param UBO
                    // holding a previous frame's alpha (or nothing at all on
                    // a slot's first use). `SvgfPipeline::dispatch` records
                    // `ash` commands only and cannot fail, so this upload is
                    // the pass's one real failure point.
                    log::error!(
                        "SVGF parameter upload failed — pass disabled for the \
                         rest of the session: {e}"
                    );
                    self.post_state.svgf_failed = true;
                }
            }

        // TAA UBO — fold into the bulk barrier below (#1397 / NCPS-03).
        // upload_params writes the host-visible param_buffers[frame];
        // the HOST→COMPUTE dependency is covered by the bulk barrier's
        // dst_stage = COMPUTE_SHADER, so no per-dispatch barrier is needed.
        if !self.post_state.taa_failed {
            // The `taa` borrow ends at the `upload_params` call, which is
            // what lets the error arm take `&mut self` for the latch.
            let gamma = self
                .renderer_config
                .rt_test_taa_gamma_bits
                .map_or(crate::vulkan::taa::TAA_VARIANCE_GAMMA, f32::from_bits);
            let upload = self
                .post
                .taa
                .as_mut()
                .map(|taa| taa.upload_params(&self.device, frame, gamma));
            if let Some(Err(e)) = upload {
                // #3981 — the one reachable TAA failure. Everything the
                // failure has to do lives in `latch_taa_failure`.
                self.latch_taa_failure(&e);
            }
        }

        // Exposure-meter UBO (Stage 1) — same bulk-barrier coverage as TAA
        // above. The pass's one fallible step; a failure latches the meter
        // off for the session (exposure freezes at the slots' last value —
        // fixed and auto alike — rather than metering against stale params).
        if !self.post_state.exposure_meter_failed {
            let upload = self
                .post
                .exposure_meter
                .as_mut()
                .map(|meter| {
                    meter.upload_params(
                        &self.device,
                        frame,
                        super::super::exposure_meter::MeterParams {
                            mode: [
                                if self.post_state.exposure_auto { 1.0 } else { 0.0 },
                                self.post_state.exposure_fixed,
                                self.post_state.exposure_compensation_stops,
                                // #4590 — alpha over THIS SLOT's update
                                // interval, not one frame's dt: the meter
                                // reads back the same per-FIF texel it last
                                // wrote N frames ago, so each slot is its
                                // own adaptation chain stepping once every N
                                // frames. A one-frame alpha made the
                                // effective time constant N·τ (1.0 s at the
                                // 0.5 s default, N = 2).
                                super::super::exposure::adaptation_alpha(
                                    frame_delta_seconds
                                        * crate::vulkan::sync::MAX_FRAMES_IN_FLIGHT as f32,
                                    self.post_state.exposure_adaptation_seconds,
                                ),
                            ],
                            limits: [
                                super::super::exposure::MIN_AUTO_EXPOSURE,
                                super::super::exposure::MAX_AUTO_EXPOSURE,
                                0.0,
                                0.0,
                            ],
                        },
                    )
                });
            if let Some(Err(e)) = upload {
                self.latch_exposure_meter_failure(&e);
            }
        }

        // Water material UBO — upload before the shared HOST→FRAGMENT
        // barrier below. The per-draw push constant now carries only the
        // compact array index, so this is the sole material-data upload.
        if let Some(ref mut water) = self.water
            && let Err(error) = water.upload_params(&self.device, frame, water_commands) {
                log::warn!("water parameter upload failed: {error}; skipping water this frame");
            }

        // Bloom UBOs — #2037 / GPU-D5-01: every down/upsample param UBO
        // is a pure function of the (construction-time-fixed) mip
        // extents, so `BloomPipeline::new` writes them once and a
        // resize (which rebuilds the whole pipeline) re-enters that
        // same write. No per-frame upload needed here; only the
        // input_view descriptor update (which depends on the
        // render-pass HDR output) stays in dispatch().

        let selected_ray_probe_request = self
            .diag.pending_selected_ray_probe
            .map(|request| (request.generation, request.pixel));
        if let Err(error) = self.scene_buffers.arm_selected_ray_probe(
            &self.device,
            frame,
            selected_ray_probe_request,
        ) {
            log::warn!("selected-ray probe arm failed: {error}");
        } else {
            *armed_selected_ray_probe_generation =
                selected_ray_probe_request.map(|(generation, _)| generation);
            // #4978 — `dispatch_skin_and_cluster` already ran this frame's
            // TLAS gather, so the manager's SSBO→entity map is the one the
            // probe ray will be traced against. Snapshot it for the slot;
            // readback happens frames later, after the map has moved on.
            let entity_ids = self
                .accel_manager
                .as_ref()
                .filter(|_| self.tlas_built_this_frame)
                .map(|accel| accel.tlas_entity_ids_scratch.as_slice());
            self.diag.selected_ray_probe_entity_maps[frame]
                .capture(*armed_selected_ray_probe_generation, entity_ids);
        }
    }
}

/// The UI instance's candidate index (#3601): `upload_instances` clamps an
/// overflowing `gpu_instances` to the PREFIX `instances[..MAX_INSTANCES]` and
/// the UI instance is always pushed last, so it is exactly the entry an
/// overflowing frame drops. `None` skips the overlay for the frame instead of
/// submitting a `firstInstance` past the SSBO's allocated capacity.
fn ui_instance_candidate(pushed_at: usize, count: usize) -> Option<UiInstanceRange> {
    (count > 0 && pushed_at + count <= super::super::scene_buffer::MAX_INSTANCES)
        .then_some(UiInstanceRange { first: pushed_at as u32, count: count as u32 })
}

/// Append one UI instance per overlay layer, bottom to top (M48 GUI-REG-001): the layers draw as
/// consecutive instances of one quad, and Vulkan rasterizes instances in order, so each blends
/// over the one below. Pushed before the bulk upload so they ride its single flush (#189).
///
/// #3601 (REN-2026-08-30-D11-01) — `upload_instances` clamps an overflowing `gpu_instances` to
/// `instances[..MAX_INSTANCES]` (the PREFIX), and the UI instances are always pushed last, so they
/// are exactly the entries an overflowing frame drops. Submitting their now-uploaded-nowhere index
/// as `firstInstance` anyway would read past the SSBO's allocated capacity — an undefined read
/// (`robust_buffer_access` is not enabled) feeding a bindless `nonuniformEXT` texture index in
/// `ui.frag`. The candidate is `None` then, and the overlay skips the frame; the RP-1 log reports
/// the overflow that caused it.
fn push_ui_instances(
    gpu_instances: &mut Vec<GpuInstance>,
    previous_models: &mut Vec<scene_buffer::GpuPreviousModel>,
    ui_texture_handles: &[u32],
) -> Option<UiInstanceRange> {
    let first = gpu_instances.len();
    for &ui_tex in ui_texture_handles {
        let instance = GpuInstance { texture_index: ui_tex, ..GpuInstance::default() };
        previous_models.push(instance.model);
        gpu_instances.push(instance);
    }
    ui_instance_candidate(first, ui_texture_handles.len())
}

/// The UI overlay's instances: one per layer, consecutive, drawn bottom to top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UiInstanceRange {
    pub(super) first: u32,
    pub(super) count: u32,
}

/// The UI instance's final index (#4722): the candidate re-checked against
/// the capacity the upload actually clamped to, which is the slot's grown
/// capacity (#4199), not `MAX_INSTANCES`. Callers read `capacity` after
/// `grow_instance_ssbos`.
fn ui_instance_within_capacity(candidate: Option<UiInstanceRange>, capacity: u32) -> Option<UiInstanceRange> {
    candidate.filter(|range| range.first + range.count <= capacity)
}

/// #4726 / UI-D5-2026-09-21-05 — clamp scene draw batches to what the slot's
/// instance SSBO actually holds once the frame's grow has resolved.
///
/// `upload_instances` clamps its CPU→GPU copy to `instance_capacity[frame]`
/// when a grow fails, but the batch list is built purely from positions in
/// the CPU-side `gpu_instances` vector; without this pass, every consumer
/// derived from it — the indirect command buffer and `dispatch_direct`'s
/// `cmd_draw_indexed(.., first_instance, instance_count)` — names instance
/// slots past the allocated buffer. Batches are formed in ascending
/// `first_instance` order (the batcher extends or starts runs while walking
/// the SSBO layout), so a batch straddling the capacity edge is truncated
/// and every later one is dropped outright — the same prefix the upload
/// keeps. Returns how many batches were truncated or dropped, for the
/// once-per-process log at the call site.
fn clamp_batches_to_instance_capacity(batches: &mut Vec<DrawBatch>, capacity: u32) -> usize {
    let mut clamped = 0;
    for batch in batches.iter_mut() {
        if batch.first_instance.saturating_add(batch.instance_count) <= capacity {
            continue;
        }
        clamped += 1;
        batch.instance_count = capacity.saturating_sub(batch.first_instance);
    }
    if clamped > 0 {
        batches.retain(|batch| batch.instance_count > 0);
    }
    clamped
}

/// #6485 — sort and dedup the moved-surface IDs collected one-per-moved-draw. An entity submits
/// several draws, and the shader scans the list per reprojection, so each ID must appear once.
/// The sort also makes the over-cap truncation (`RESTIR_MAX_MOVED_SURFACES`, #6493) keep the same
/// IDs every frame instead of whichever draws sorted first, which suits the temporal taint.
fn finish_moved_surface_ids(ids: &mut Vec<u32>) {
    ids.sort_unstable();
    ids.dedup();
}

#[cfg(test)]
mod moved_surface_ids_tests {
    use super::finish_moved_surface_ids;

    #[test]
    fn duplicates_collapse_and_the_order_is_stable() {
        let mut ids = vec![9, 3, 9, 1, 3, 3, 7];
        finish_moved_surface_ids(&mut ids);
        assert_eq!(ids, [1, 3, 7, 9]);
        let mut again = vec![7, 1, 9, 3];
        finish_moved_surface_ids(&mut again);
        assert_eq!(again, ids, "the same movers in any draw order give the same list");
    }

    #[test]
    fn an_empty_list_stays_empty() {
        let mut ids = Vec::new();
        finish_moved_surface_ids(&mut ids);
        assert!(ids.is_empty());
    }

    /// The list is a persistent scratch, not a per-build `Vec::new()`, and the producer no longer
    /// deduplicates with a linear `contains` (#6485).
    #[test]
    fn the_list_is_a_persistent_scratch_without_a_linear_dedup() {
        let src = crate::source_scan::production_text(include_str!("build_and_upload_instances.rs"));
        assert!(src.contains("std::mem::take(&mut self.scratch.moved_surface_ids_scratch)"));
        assert!(src.contains("self.scratch.moved_surface_ids_scratch = moved_surface_ids;"));
        assert!(!src.contains("moved_surface_ids.contains("), "dedup is the sort in finish_moved_surface_ids");
        assert!(!src.contains("let mut moved_surface_ids: Vec<u32> = Vec::new();"));
    }
}

#[cfg(test)]
mod draw_batch_capacity_clamp_tests {
    use super::super::super::pipeline::PipelineKey;
    use super::super::frame_params::DrawBatch;
    use super::clamp_batches_to_instance_capacity;
    use byroredux_core::ecs::components::RenderLayer;

    fn batch(first_instance: u32, instance_count: u32) -> DrawBatch {
        DrawBatch {
            mesh_handle: 0,
            pipeline_key: PipelineKey::Opaque {
                wireframe: false,
                early_tests: false,
            },
            two_sided: false,
            render_layer: RenderLayer::Architecture,
            first_instance,
            instance_count,
            index_count: 3,
            global_index_offset: 0,
            global_vertex_offset: 0,
            z_test: true,
            z_write: true,
            z_function: 0,
            order_dependent_glass: false,
        }
    }

    /// #4726 — the core invariant: after the clamp, no batch may reference
    /// an instance slot at or past the capacity the SSBO upload kept. This
    /// is the scene-draw generalisation of the #3601/#4833 clamps: a failed
    /// grow leaves `upload_instances` silently dropping the tail while the
    /// batch list still spans the full CPU-side range, and
    /// `dispatch_direct`/`cmd_draw_indexed_indirect` read those slots
    /// out-of-bounds (`robust_buffer_access` is off).
    #[test]
    fn no_batch_references_an_instance_past_the_real_capacity() {
        // Simulate a failed grow: 200 instances built, slot holds 120.
        let mut batches = vec![
            batch(0, 100),   // fully inside — untouched
            batch(100, 15),  // ends exactly at 115 — untouched
            batch(115, 10),  // straddles 120 — truncated to 5
            batch(120, 30),  // starts at the edge — dropped
            batch(180, 20),  // far past — dropped
        ];
        let clamped = clamp_batches_to_instance_capacity(&mut batches, 120);
        assert_eq!(clamped, 3, "three batches were truncated or dropped");
        assert_eq!(
            batches
                .iter()
                .map(|b| (b.first_instance, b.instance_count))
                .collect::<Vec<_>>(),
            vec![(0, 100), (100, 15), (115, 5)],
            "the straddler keeps the prefix the upload keeps; everything \
             from the edge on is dropped"
        );
        assert!(
            batches
                .iter()
                .all(|b| b.first_instance + b.instance_count <= 120),
            "the #4726 invariant itself"
        );
    }

    /// A successful grow (capacity ≥ every batch end) must be a no-op —
    /// this is the every-frame case, so it must not even churn the Vec.
    #[test]
    fn a_successful_grow_leaves_the_batches_untouched() {
        let mut batches = vec![batch(0, 100), batch(100, 56)];
        let clamped = clamp_batches_to_instance_capacity(&mut batches, 65_536);
        assert_eq!(clamped, 0);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[1].instance_count, 56);
    }

    /// The empty-frame and zero-capacity edges: an empty batch list is a
    /// no-op, and a degenerate zero capacity drops everything rather than
    /// issuing any draw.
    #[test]
    fn zero_capacity_drops_every_batch() {
        let mut batches = vec![batch(0, 1)];
        assert_eq!(clamp_batches_to_instance_capacity(&mut batches, 0), 1);
        assert!(batches.is_empty());

        let mut empty: Vec<DrawBatch> = Vec::new();
        assert_eq!(clamp_batches_to_instance_capacity(&mut empty, 1024), 0);
        assert!(empty.is_empty());
    }

    /// The clamp must run after the grow and before the indirect upload /
    /// batch consumers derive from the list — pin the wiring site, since
    /// the function itself is only reachable through a live frame recording.
    ///
    /// #6494 — compared inside `build_and_upload_instances`: since #6143 the
    /// indirect upload lives in `upload_instance_and_draw_buffers`, defined
    /// later in the file, so a whole-file `find` held by definition order.
    #[test]
    fn the_clamp_runs_after_the_grow_and_before_the_indirect_upload() {
        use crate::source_scan::function_text;
        let src = crate::source_scan::production_text(include_str!(
            "build_and_upload_instances.rs"
        ));
        let build = function_text(src, "pub(super) fn build_and_upload_instances(");
        let grow = build
            .find("self.grow_instance_ssbos(frame, gpu_instances.len() + model_tail);")
            .expect("the final grow call must exist");
        let clamp = build
            .find("clamp_batches_to_instance_capacity(&mut batches, instance_capacity)")
            .expect("the batch clamp call must exist");
        let upload = build
            .find("self.upload_instance_and_draw_buffers(")
            .expect("the instance / draw-buffer upload call must exist");
        assert!(
            grow < clamp && clamp < upload,
            "the clamp must see the post-grow capacity and run before any \
             consumer derives draw calls from the batch list (#4726)"
        );
        assert!(
            !build.contains("upload_indirect_draws("),
            "the indirect upload must go through `upload_instance_and_draw_buffers`, \
             the call this pin orders"
        );
        assert!(
            function_text(src, "fn upload_instance_and_draw_buffers(")
                .contains(".upload_indirect_draws("),
            "the indirect upload must still be in the helper the clamp precedes"
        );
    }
}

#[cfg(test)]
mod batches_scratch_reserve_tests {
    /// #3675 (PERF-D9-2026-08-30-02) — `batches` (the merged-draw-batch
    /// scratch) must NOT be reserved to `draw_commands.len()`, the
    /// quantity `gpu_instances`/`previous_models`/`current_rigid_models`
    /// correctly use for their own reserves just above it. `batches`'
    /// working set is one entry per MERGED batch — the repo's own
    /// baselines put that 13-19x lower than the command count (e.g. FO4
    /// InstituteBioScience: 296 batches vs 3949 commands). Reserving to
    /// the command count forced capacity above the end-of-frame shrink
    /// target (`2 * max(working_batches, 512)`) on every dense cell, so
    /// the shrink fired every frame and the next frame's reserve grew it
    /// right back — two reallocations plus a memcpy of the live batches,
    /// every frame, on the render hot path. `push`'s own amortized O(1)
    /// growth from whatever capacity the shrink policy left is a better
    /// fit; this pins that the reserve call stays gone. A live test is
    /// impractical here — `build_and_upload_instances` needs a real
    /// `VulkanContext`, and an absent call has no type to ascribe, so this
    /// one stays a source scan (as `the_context_constructor_builds_no_std_hash_map`
    /// in `context/mod.rs` does for the same reason).
    #[test]
    fn batches_scratch_is_not_reserved_to_draw_command_count() {
        // Scoped to the PRODUCTION portion of the file, ending at this
        // test module's own opening line. An unscoped `include_str!`
        // search would match this test's own `.contains("...")` argument
        // string — the needle below is byte-identical to that argument,
        // so an unscoped search would ALWAYS find a match, even with the
        // production reserve call deleted outright (verified: an earlier
        // draft of this test did exactly that and passed regardless).
        let full_src = include_str!("build_and_upload_instances.rs");
        let module_start = full_src
            .find("mod batches_scratch_reserve_tests")
            .expect("this test module must still exist under its own name");
        // Whitespace-collapsed: #3736 moved these under `self.scratch`, and a
        // line-oriented needle would read as "the take is gone" the first time
        // rustfmt reflows the statement rather than when it is deleted.
        let flat = full_src[..module_start]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let src = flat.as_str();

        assert!(
            src.contains(
                "let mut batches: Vec<DrawBatch> = std::mem::take(&mut self.scratch.batches_scratch);"
            ),
            "batches must still be taken from batches_scratch via mem::take (#243) — \
             the needle this test scopes its check around has moved or been renamed"
        );
        assert!(
            !src.contains("batches.reserve(draw_commands.len())"),
            "batches (the merged-draw-batch scratch) must not be reserved to \
             draw_commands.len() — that quantity is 13-19x too large for its \
             actual working set (one entry per merged batch), which fights the \
             end-of-frame shrink policy every frame on dense cells (#3675)"
        );
    }
}

#[cfg(test)]
mod ui_instance_idx_overflow_tests {
    use super::{ui_instance_candidate, ui_instance_within_capacity, UiInstanceRange};

    fn range(first: u32, count: u32) -> Option<UiInstanceRange> {
        Some(UiInstanceRange { first, count })
    }
    use crate::vulkan::scene_buffer::MAX_INSTANCES;

    /// #3601 (REN-2026-08-30-D11-01) — `upload_instances` clamps an
    /// overflowing `gpu_instances` to the PREFIX `instances[..MAX_INSTANCES]`,
    /// and the UI instance is always pushed last, so it is exactly the entry
    /// an overflowing frame drops. The index the candidate carries is `None`
    /// from the first dropped slot on, so `record_presentation_pass` skips the
    /// draw instead of submitting a `firstInstance` that reads past the
    /// SSBO's allocated capacity.
    #[test]
    fn ui_instance_idx_is_clamped_to_none_past_max_instances() {
        assert_eq!(ui_instance_candidate(0, 1), range(0, 1));
        assert_eq!(ui_instance_candidate(MAX_INSTANCES - 1, 1), range(MAX_INSTANCES as u32 - 1, 1));
        assert_eq!(ui_instance_candidate(MAX_INSTANCES, 1), None);
        assert_eq!(ui_instance_candidate(MAX_INSTANCES + 7, 1), None);
        // M48 — a stack of layers is kept or dropped whole: a partly
        // uploaded run would draw the bottom layers without the top ones.
        assert_eq!(ui_instance_candidate(MAX_INSTANCES - 2, 2), range(MAX_INSTANCES as u32 - 2, 2));
        assert_eq!(ui_instance_candidate(MAX_INSTANCES - 1, 2), None);
        assert_eq!(ui_instance_candidate(0, 0), None);
    }

    /// #4722 (UI-D5-2026-09-21-01) — #4199 moved `upload_instances`' clamp
    /// from the MAX_INSTANCES ceiling down to the slot's grown capacity. When
    /// `gpu_instances.len()` lands between the slot's current capacity and
    /// MAX_INSTANCES AND the grow allocation fails, `upload_instances` drops
    /// the tail (the UI instance is pushed last) while a stale `Some(idx)`
    /// still reaches `record_overlay` as `firstInstance` — an OOB `ui.vert`
    /// SSBO read feeding a garbage bindless texture index, the exact #3601
    /// consequence. The value half is the filter: a candidate at or past the
    /// capacity the upload clamped to is dropped, one below it survives.
    #[test]
    fn ui_instance_idx_is_reclamped_to_the_post_grow_slot_capacity() {
        assert_eq!(ui_instance_within_capacity(range(9, 1), 10), range(9, 1));
        assert_eq!(ui_instance_within_capacity(range(10, 1), 10), None);
        assert_eq!(ui_instance_within_capacity(range(11, 1), 10), None);
        assert_eq!(ui_instance_within_capacity(range(8, 2), 10), range(8, 2));
        assert_eq!(ui_instance_within_capacity(range(9, 2), 10), None);
        assert_eq!(ui_instance_within_capacity(None, 10), None);
    }

    /// The order half of #4722, which a value test cannot see: the final value
    /// must be computed AFTER `grow_instance_ssbos` and after the capacity
    /// read the #4726 batch clamp shares, or it filters against the
    /// pre-grow capacity. The pure functions above are what the call sites
    /// use, so this pins only where they are called.
    #[test]
    fn ui_instance_idx_final_clamp_follows_the_grow_and_the_capacity_read() {
        let full_src = include_str!("build_and_upload_instances.rs");
        let module_start = full_src
            .find("mod ui_instance_idx_overflow_tests")
            .expect("this test module must still exist under its own name");
        // #6494 — one function, so the offsets below compare call order, not
        // where helpers happen to be defined.
        let src = crate::source_scan::function_text(
            &full_src[..module_start],
            "pub(super) fn build_and_upload_instances(",
        );
        let clamp_at = src
            .find("let ui_instance_idx = ui_instance_within_capacity(ui_instance_idx_candidate, instance_capacity);")
            .expect("the final ui_instance_idx must clamp the candidate against the post-grow instance_capacity");
        let capacity_at = src
            .find("let instance_capacity = self.scene_buffers.instance_capacity(frame) as u32;")
            .expect("the post-grow capacity read must still exist (#4726)");
        let grow_at = src
            .find("self.grow_instance_ssbos(frame,")
            .expect("the #4199 grow call must still exist");
        assert!(
            grow_at < capacity_at && capacity_at < clamp_at,
            "ordering broke: the re-clamp must sit after the grow and after the \
             capacity read (grow @ {grow_at}, capacity @ {capacity_at}, clamp @ {clamp_at})"
        );
    }
}

#[cfg(test)]
mod rt_visible_flag_assembly_tests {
    /// #3978 (REN-2026-09-06-D12-01) — #1260's `flags = 0` skip for
    /// non-rasterized draws rested on a prose invariant ("the RT hit paths
    /// … NEVER read `hitInst.flags`") that `include/ray_hit.glsl` and
    /// `include/shadow_transport.glsl` invalidated two months later, and a
    /// comment cannot fail a build. This replaces it with a scan: every
    /// `INSTANCE_FLAG_*` the RT include set tests against an instance's
    /// `flags` word must be assembled UNCONDITIONALLY, i.e. above the
    /// `if !skip_batch {` arm that carries the rasterizer-only bits.
    ///
    /// Off-frustum instances stay in the TLAS by design (#516), so they are
    /// exactly the population secondary rays land on while carrying whatever
    /// this assembly shipped for them.
    ///
    /// A live test is impractical here — `build_and_upload_instances` needs a
    /// real `VulkanContext`; this follows the crate's established convention
    /// for that class of function (see the sibling `batches_scratch_reserve_tests`
    /// and `ui_instance_idx_overflow_tests` modules above).
    const RT_INCLUDES: &[(&str, &str)] = &[
        (
            "include/ray_hit.glsl",
            include_str!("../../../shaders/include/ray_hit.glsl"),
        ),
        (
            "include/raytrace.glsl",
            include_str!("../../../shaders/include/raytrace.glsl"),
        ),
        (
            "include/shadow_transport.glsl",
            include_str!("../../../shaders/include/shadow_transport.glsl"),
        ),
        (
            "include/shadow_common.glsl",
            include_str!("../../../shaders/include/shadow_common.glsl"),
        ),
    ];

    /// Every `INSTANCE_FLAG_*` name appearing as `…flags & INSTANCE_FLAG_X`
    /// in one of the RT includes, paired with the file it came from.
    fn rt_read_flag_constants() -> Vec<(&'static str, String)> {
        const NEEDLE: &str = "flags & INSTANCE_FLAG_";
        let mut found = Vec::new();
        for (name, src) in RT_INCLUDES {
            let mut rest = *src;
            while let Some(at) = rest.find(NEEDLE) {
                let tail = &rest[at + NEEDLE.len() - "INSTANCE_FLAG_".len()..];
                let end = tail
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(tail.len());
                found.push((*name, tail[..end].to_string()));
                rest = &tail[end..];
            }
        }
        found
    }

    /// The production `instance_flags` body, split at the
    /// `if !skip_batch {` arm: everything before it is assembled for every
    /// instance, everything inside it only for rasterized ones.
    fn flag_assembly_halves() -> (String, String) {
        let full_src = include_str!("build_and_upload_instances.rs");
        let module_start = full_src
            .find("mod rt_visible_flag_assembly_tests")
            .expect("this test module must still exist under its own name");
        let src = &full_src[..module_start];
        // #6143 — the block is `instance_flags` now, split out of the draw loop.
        let start = src
            .find("fn instance_flags(")
            .expect("the per-instance flag assembly function must still exist");
        let block = &src[start..];
        let split = block
            .find("if !skip_batch {")
            .expect("the rasterizer-only arm must still be spelled `if !skip_batch {`");
        let end = block
            .find("\n        f\n    }")
            .expect("the flag block's terminator must still exist");
        (block[..split].to_string(), block[split..end].to_string())
    }

    #[test]
    fn every_rt_read_instance_flag_is_assembled_unconditionally() {
        let reads = rt_read_flag_constants();
        assert!(
            !reads.is_empty(),
            "the scan found no `flags & INSTANCE_FLAG_*` in the RT include set — \
             the needle has drifted (a rename, or the reads moved to another file), \
             so this test would silently pass on anything (#3978)"
        );

        let (unconditional, raster_only) = flag_assembly_halves();
        for (file, constant) in reads {
            assert!(
                unconditional.contains(&constant),
                "{file} tests `flags & {constant}` on a RAY-HIT instance, but \
                 build_and_upload_instances only assembles that bit inside the \
                 `if !skip_batch` (rasterized-only) arm. Off-frustum instances stay \
                 in the TLAS (#516), so they would reach that read with the bit \
                 clear — move the assembly above the arm (#3978)"
            );
            assert!(
                !raster_only.contains(&constant),
                "{constant} is read by {file} on a ray-hit instance AND assembled \
                 inside the `if !skip_batch` arm — a non-rasterized instance would \
                 ship it clear (#3978)"
            );
        }
    }

    #[test]
    fn the_rasterizer_only_arm_still_carries_the_bits_it_owns() {
        let (_, raster_only) = flag_assembly_halves();
        for constant in [
            "INSTANCE_FLAG_CAUSTIC_SOURCE",
            "INSTANCE_FLAG_TERRAIN_SPLAT",
            "INSTANCE_RENDER_LAYER_SHIFT",
        ] {
            assert!(
                raster_only.contains(constant),
                "{constant} is rasterizer-only state (the caustic gate is mesh-ID \
                 driven per #922; terrain splat and the render-layer debug bits are \
                 read only by the rasterized fragment shader) and must stay inside \
                 the `if !skip_batch` arm — #1260's optimization is narrowed by \
                 #3978, not reverted"
            );
        }
    }
}

#[cfg(test)]
mod rigid_history_suppression_tests {
    /// #4007 (REN-2026-09-06-D13-01) — `signal_temporal_discontinuity`'s
    /// rigid-history limb must be order-independent.
    ///
    /// Its documented contract is that "the first frame after a
    /// discontinuity must not encode object motion against transforms from
    /// the retired scene/camera history", but the `previous_rigid_models
    /// .clear()` that implemented it only held for callers running BEFORE
    /// this function. `draw_frame` ends with `mem::swap(&mut self
    /// .previous_rigid_models, &mut current_rigid_models)`, so a clear
    /// performed later in the same frame — `record_taa_pass` (#3605) and
    /// `record_upscale_pass` (#2519) both signal from inside
    /// `record_post_passes` — was discarded before the next frame's
    /// lookup ever read it. `#3605` established that call site as a normal
    /// place to signal from, so the next caller to signal a *real* scene
    /// discontinuity from there would have got a partial reset with no
    /// diagnostic.
    ///
    /// The latch survives the swap and is consumed by the next build.
    /// `build_and_upload_instances` needs a live `VulkanContext`, so this
    /// is a source scan, matching the two sibling modules above.
    #[test]
    fn rigid_history_lookup_is_gated_on_the_one_shot_suppression_latch() {
        // Scoped to the PRODUCTION portion of the file — an unscoped
        // search would match this test's own `.contains(..)` arguments and
        // pass with the gate deleted (the hazard `batches_scratch_reserve_
        // tests` documents; verified the same way here).
        let full_src = include_str!("build_and_upload_instances.rs");
        let module_start = full_src
            .find("mod rigid_history_suppression_tests")
            .expect("this test module must still exist under its own name");
        // Whitespace-collapsed before matching: #3736 grouped the latch under
        // `self.history`, which pushed this statement past the line limit and
        // rustfmt broke it after the `=`. A line-oriented needle would have
        // read as "the gate is gone" when only its formatting had changed.
        let flat = full_src[..module_start]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let src = flat.as_str();

        assert!(
            src.contains(
                "let suppress_rigid_history = \
                 std::mem::take(&mut self.history.suppress_rigid_history_next_build);"
            ),
            "the latch must be CONSUMED (mem::take), not merely read — leaving it set \
             would zero rigid motion vectors for the rest of the session rather than \
             for the one build after the discontinuity"
        );
        assert!(
            src.contains("let rigid_history_live = !camera_cut && !suppress_rigid_history;")
                && src.contains("if uses_rigid_history && rigid_history_live {"),
            "the previous-transform lookup must be gated on the latch alongside \
             camera_cut — without it a discontinuity signalled from record_post_passes \
             is undone by draw_frame's end-of-frame swap before it takes effect (#4007)"
        );
    }

    /// The producer half: the gate above is inert unless
    /// `signal_temporal_discontinuity` still raises the latch, and unless
    /// `draw_frame` still tells `mark_dispatch_completed` what the frame
    /// actually delivered rather than clearing every pending FSR reset.
    #[test]
    fn both_in_frame_limbs_stay_wired_to_their_order_independent_form() {
        let ctx = include_str!("mod.rs");
        assert!(
            ctx.contains("self.history.suppress_rigid_history_next_build = true;"),
            "signal_temporal_discontinuity must raise the latch alongside \
             previous_rigid_models.clear() — the clear alone is undone by \
             draw_frame's end-of-frame swap for any caller inside the frame"
        );

        let draw = include_str!("draw.rs");
        assert!(
            draw.contains(
                "let fsr_reset_delivered = fsr_frame.is_some_and(|params| params.reset);"
            ),
            "draw_frame must capture the reset flag it actually handed FSR"
        );
        assert!(
            draw.contains(".mark_dispatch_completed(fsr_reset_delivered);"),
            "a completed dispatch may only clear the reset THIS frame delivered — clearing unconditionally swallows a reset raised later in the frame, which is exactly where both record_post_passes callers signal from"
        );
    }
}

#[cfg(test)]
mod svgf_scene_static_signal_tests {
    /// #4046 (REN-2026-09-06-D8-02) — SVGF's progressive-accumulation flag
    /// used to be fed the bare `camera_static` view-proj comparison, which is
    /// purely geometric and cannot see a light that changed colour,
    /// intensity, radius, or position while the camera stayed parked and the
    /// surface stayed put — exactly the signal `caustic_scene_static`
    /// (#2468) already computes one scope earlier, and previously spent only
    /// on the caustic accumulator. `next_svgf_temporal_alpha` must now be
    /// called with `caustic_history_valid` (== `camera_static &&
    /// caustic_scene_static`), not the bare camera flag.
    ///
    /// A live test is impractical here — `build_and_upload_instances` needs a
    /// real `VulkanContext`; this follows the crate's established convention
    /// for that class of function (see the sibling modules above).
    #[test]
    fn svgf_temporal_alpha_is_fed_the_combined_camera_and_light_rig_signal() {
        let src =
            crate::source_scan::production_text(include_str!("build_and_upload_instances.rs"));

        assert!(
            src.contains("let caustic_history_valid = camera_static && caustic_scene_static;"),
            "caustic_history_valid must still be exactly camera_static && \
             caustic_scene_static — this test's premise depends on that identity \
             to justify reusing it for SVGF instead of re-ANDing"
        );

        assert!(
            src.contains("let svgf_history_valid = camera_static && svgf_scene_static;")
                && src
                    .contains("let svgf_scene_static = !rigid_set_changed && caustic_key_static;"),
            "SVGF's gate must AND the camera with the light-rig/caustic key and the \
             instance-set compare — only the scene-wide motion terms are dropped"
        );
        let call_site = src
            .find("crate::vulkan::svgf::next_svgf_temporal_alpha(")
            .expect("the SVGF temporal-alpha call site must still exist under this name");
        let call = &src[call_site..call_site + 200];
        assert!(
            call.contains("svgf_history_valid"),
            "next_svgf_temporal_alpha must be called with svgf_history_valid \
             (camera AND light rig both unchanged), not the bare camera_static flag — \
             regressing this drops GI convergence back to lagging a light-rig change \
             by up to the ~4s 1/(histAge+1) time constant (#4046)"
        );
    }

    /// #4943 (REN-D7-2026-09-27-02) — the signal must also see the rigid
    /// instance SET change, not only instances moving: first sight is
    /// recorded at the history lookup, and the set compare (taken while
    /// rigid history was live) is folded into the caustic, SVGF and ReSTIR
    /// gates.
    #[test]
    fn scene_static_signal_sees_rigid_instance_set_changes() {
        let src =
            crate::source_scan::production_text(include_str!("build_and_upload_instances.rs"));
        assert!(
            src.contains("rigid_instance_first_sight |= previous.is_none();"),
            "a rigid draw with no previous model must be recorded as first sight (#4943)"
        );
        let set_change = src
            .split_once("let rigid_set_changed = rigid_history_live")
            .expect("the rigid instance set compare must still be one shared binding")
            .1
            .split_once(';')
            .unwrap()
            .0;
        assert!(
            set_change.contains("rigid_instance_set_changed(")
                && set_change.contains("rigid_instance_first_sight")
                && set_change.contains("previous_rigid_models.len()")
                && set_change.contains("current_rigid_models.len()"),
            "the set compare must see first sight and both model counts (#4943):\n{set_change}"
        );
        // Every scene-static gate folds the set change in.
        for gate in [
            "let caustic_scene_static = !(rigid_instance_moved || rigid_set_changed)",
            "let svgf_scene_static = !rigid_set_changed",
            "let restir_rig_static = !rigid_set_changed",
        ] {
            assert!(
                src.contains(gate),
                "missing set-change fold: `{gate}` (#4943)"
            );
        }
    }
}

/// #4199 / PERF-D4-2026-09-11-01 — the instance and previous-model SSBOs
/// start at `INITIAL_INSTANCE_CAPACITY` instead of `MAX_INSTANCES`, so every
/// frame has to grow its slot before it uploads, and a grow has to reach every
/// descriptor that names the replaced buffer. A real grow needs a device
/// (verified on-device by forcing a 1 024-entry start on MedTek: both slots
/// grew to 16 384, validation output unchanged, image within run noise), so
/// the wiring is pinned at source level.
#[cfg(test)]
mod instance_capacity_growth_pin {
    fn production(src: &'static str) -> &'static str {
        crate::source_scan::production_text_or_whole(src)
    }

    /// #6494 — each needle is searched inside the one function that owns it. The
    /// grow (`grow_instance_ssbos`) and the upload (`upload_instance_and_draw_buffers`)
    /// are separate helpers since #4833 / #6143, so whole-file offsets only
    /// compared where the two are defined; the order that matters is the two
    /// calls in `build_and_upload_instances`.
    #[test]
    fn instance_buffers_grow_before_upload_and_rebind_the_caustic_set() {
        use crate::source_scan::function_text;
        let src = production(include_str!("build_and_upload_instances.rs"));
        let grow_fn = function_text(src, "pub(super) fn grow_instance_ssbos(");
        let ensure = grow_fn
            .find(".ensure_instance_capacity(")
            .expect("the frame must grow its instance SSBOs before uploading (#4199)");
        let arm = &grow_fn[ensure..];
        assert!(
            arm.contains("Ok(true) =>") && arm.contains(".rebind_instance_buffer("),
            "a grow must rebind the caustic pipeline's set, which also names the buffer"
        );
        assert!(
            function_text(src, "fn upload_instance_and_draw_buffers(")
                .contains(".upload_instances(&self.device, frame, gpu_instances)"),
            "instances must still be uploaded by the helper"
        );
        // #4833 — the grow is a helper, shared with `begin_frame_recording`;
        // the frame builder must still CALL it before it uploads.
        let build = function_text(src, "pub(super) fn build_and_upload_instances(");
        let call = build
            .find("self.grow_instance_ssbos(frame, gpu_instances.len() + model_tail)")
            .expect("build_and_upload_instances must still grow for the final count plus tail");
        let upload = build
            .find("self.upload_instance_and_draw_buffers(")
            .expect("build_and_upload_instances must still upload through the helper");
        assert!(
            call < upload,
            "the final grow must precede the upload, or the upload clamps to the old capacity"
        );
        assert!(
            !build.contains(".upload_instances("),
            "an instance upload outside the helper escapes this order pin"
        );
    }

    /// #4833 (REN-D1-2026-09-24-01) — the TLAS's `instance_custom_index` values
    /// are read back as instance-SSBO indices by every RT hit shader, unbounded.
    /// Since #4199 the SSBO is smaller than `MAX_INSTANCES` and a grow can fail,
    /// so the map the TLAS is built from has to be capped at the capacity the
    /// slot really has, and the grow has to happen BEFORE the map is built — it
    /// used to run only afterwards, in `build_and_upload_instances`, leaving the
    /// map (and the TLAS) naming slots up to the constant `MAX_INSTANCES`.
    /// The call site needs a device, so it is pinned at source level; the map's
    /// own contract is tested in `acceleration/tests/tlas_tests.rs`.
    #[test]
    fn tlas_instance_map_is_built_after_the_grow_and_capped_at_real_capacity() {
        let src = production(include_str!("begin_frame_recording.rs"));
        let grow = src
            .find("self.grow_instance_ssbos(frame, draw_commands.len())")
            .expect("the map must be built against a capacity the frame already tried to grow");
        let map = src
            .find("build_instance_map(")
            .expect("begin_frame_recording must still build the instance map");
        assert!(
            grow < map,
            "the grow must precede the map, or the map is capped at a capacity the \
             grow was about to change (#4833)"
        );
        let cap_def = src
            .find("let map_cap")
            .expect("the map's cap must be computed from the slot's capacity");
        assert!(
            grow < cap_def && cap_def < map,
            "the cap must be read AFTER the grow attempt and before the map is built"
        );
        let cap_expr = &src[cap_def..map];
        assert!(
            cap_expr.contains("instance_map_cap(") && cap_expr.contains("instance_capacity(frame)"),
            "the map cap must be `instance_map_cap` of the slot's actual capacity, not the \
             constant `MAX_INSTANCES` (#4833)"
        );
        let call = &src[map..];
        let args = &call[..call.find("|i|").expect("the keep closure follows the cap")];
        assert!(
            args.contains("map_cap") && !args.contains("MAX_INSTANCES"),
            "build_instance_map must be handed the capacity-derived cap; the literal \
             `MAX_INSTANCES` is the pre-fix bug (#4833). Args were: {args}"
        );
    }

    /// The other half of the same contract: the SSBO builder is not capped by
    /// capacity (the upload drops the tail instead), so the AS↔SSBO consistency
    /// assert has to expect the mapped count clipped to the capacity the map was
    /// built against — or it fires on exactly the frame #4833 exists for.
    #[test]
    fn as_ssbo_consistency_assert_expects_the_capacity_clipped_count() {
        let src = production(include_str!("build_and_upload_instances.rs"));
        let assert_at = src
            .find("debug_assert_eq!(\n            gpu_instances.len().min(mapped_cap),")
            .expect(
                "the #2913 assert must compare against the compaction clipped to the map's cap",
            );
        let before = &src[..assert_at];
        assert!(
            before.contains("instance_map_cap(") && before.contains(".instance_capacity(frame)"),
            "mapped_cap must be the slot's capacity run through `instance_map_cap` (#4833)"
        );
    }

    /// #4959 (REN-D4-2026-09-27-02) — the final grow is NOT before everything
    /// is recorded for the slot: `begin_frame_recording` and all of
    /// `dispatch_skin_and_cluster` record first. A grow that fires rewrites
    /// scene-set bindings 4/18 and swaps `instance_buffers()[frame]`; the scene
    /// set has no UPDATE_AFTER_BIND, so any pass recorded before it that bound
    /// that set (or baked the old buffer into its own) would be invalidated on
    /// exactly the rare exterior frames the grow fires. Pin that nothing on the
    /// pre-grow path does.
    #[test]
    fn nothing_before_the_final_grow_binds_the_scene_set() {
        const FORBIDDEN: [&str; 4] = [
            "scene_buffers.descriptor_set(",
            "scene_buffers.descriptor_sets(",
            "instance_buffers()",
            "previous_model_buffers()",
        ];
        fn check(what: &str, segment: &str) {
            let flat: String = segment.chars().filter(|c| !c.is_whitespace()).collect();
            for needle in FORBIDDEN {
                assert!(
                    !flat.contains(needle),
                    "{what} records before the final instance-SSBO grow and uses \
                     `{needle}`; the grow may rewrite that set / replace that buffer \
                     mid-recording (#4959)"
                );
            }
        }
        use crate::source_scan::function_text as fn_body;

        check(
            "begin_frame_recording",
            production(include_str!("begin_frame_recording.rs")),
        );
        let dispatch = production(include_str!("dispatch_skin_and_cluster.rs"));
        check(
            "dispatch_skin_and_cluster",
            fn_body(dispatch, "pub(super) fn dispatch_skin_and_cluster("),
        );
        check(
            "record_groundcover_bench",
            fn_body(dispatch, "fn record_groundcover_bench("),
        );
        check(
            "record_skinned_blas_refit",
            production(include_str!("skinned_blas_refit.rs")),
        );
        check(
            "assemble_camera_and_lights",
            production(include_str!("assemble_camera_and_lights.rs")),
        );

        // `build_and_upload_instances` itself, up to the grow call.
        let src =
            crate::source_scan::production_text(include_str!("build_and_upload_instances.rs"));
        let body = src
            .find("pub(super) fn build_and_upload_instances(")
            .expect("build_and_upload_instances must exist");
        let grow = body
            + src[body..]
                .find("self.grow_instance_ssbos(frame, gpu_instances.len() + model_tail)")
                .expect("the final grow must still be in build_and_upload_instances");
        let pre_grow = &src[body..grow];
        check("build_and_upload_instances (pre-grow)", pre_grow);
        // #6494 — what #6143 split out of the pre-grow stretch into helpers of
        // this file runs before the grow too, so their bodies are scanned. The
        // list is derived from the calls, so a new helper is covered without
        // editing this test.
        let mut helpers = std::collections::BTreeSet::new();
        for marker in ["self.", "Self::"] {
            for (at, _) in pre_grow.match_indices(marker) {
                let rest = &pre_grow[at + marker.len()..];
                let len = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                let signature = format!("fn {}(", &rest[..len]);
                if rest[len..].starts_with('(') && src.contains(&signature) {
                    helpers.insert(signature);
                }
            }
        }
        for signature in &helpers {
            check(signature, fn_body(src, signature));
        }
        assert!(
            helpers.contains("fn instance_flags(")
                && helpers.contains("fn update_scene_history_gates("),
            "the pre-grow helper scan found {helpers:?}; it must at least reach the \
             #6143 extractions, or it has gone vacuous"
        );

        // draw_frame between the two recording helpers and the final grow,
        // and the model tier — which does name the instance buffer — after it.
        // draw.rs has test modules above `draw_frame`, so it is not cut.
        let draw = include_str!("draw.rs");
        let frame_fn = fn_body(draw, "\n    pub fn draw_frame(");
        let begin = frame_fn
            .find("self.begin_frame_recording(")
            .expect("draw_frame must still begin recording");
        let upload = frame_fn
            .find("self.build_and_upload_instances(")
            .expect("draw_frame must still build and upload instances");
        assert!(begin < upload);
        check("draw_frame (pre-grow)", &frame_fn[begin..upload]);
        let model_tier = frame_fn
            .find("self.record_groundcover_models(")
            .expect("draw_frame must still record the model tier");
        assert!(
            upload < model_tier,
            "the model tier names `instance_buffers()[frame]`; it must record after \
             the final grow (#4959)"
        );
    }

    #[test]
    fn scene_buffers_start_at_the_working_capacity() {
        // Other files carry no copy of these literals, so they are scanned whole;
        // only this file needs its test half cut off.
        let buffers = include_str!("../scene_buffer/buffers.rs");
        assert!(
            buffers.contains("instance_bytes(INITIAL_INSTANCE_CAPACITY)")
                && buffers.contains("previous_model_bytes(INITIAL_INSTANCE_CAPACITY)"),
            "the instance SSBO pair must be allocated at the working capacity (#4199)"
        );
        assert!(
            !buffers.contains("size_of::<GpuInstance>() * MAX_INSTANCES"),
            "the instance SSBO must not return to an eager MAX_INSTANCES allocation (#4199)"
        );

        let upload = include_str!("../scene_buffer/upload.rs");
        assert!(
            upload.contains("let capacity = self.instance_capacity[frame_index];"),
            "uploads must clamp to the slot's capacity, not MAX_INSTANCES (#4199)"
        );

        // The retired buffers must be ticked each frame and drained at teardown.
        let acquire = include_str!("sync_and_acquire_frame.rs");
        assert!(acquire.contains(".tick_retired_instance_buffers(&self.device, alloc);"));
        let descriptors = include_str!("../scene_buffer/descriptors.rs");
        assert!(descriptors.contains("self.retired_instance_buffers\n                .drain("));
    }
}

#[cfg(test)]
mod svgf_scene_input_key_tests {
    use super::{
        SVGF_DIRECTIONAL_LANES, fold_light_rig_into_scene_key, fold_svgf_scene_inputs,
        svgf_continuous_inputs, svgf_continuous_inputs_jumped,
    };
    use crate::vulkan::caustic::caustic_key_seed;
    use crate::vulkan::context::SkyParams;
    use crate::vulkan::material::GpuMaterial;
    use crate::vulkan::scene_buffer::GpuLight;

    const NO_DIRECTIONAL: [f32; SVGF_DIRECTIONAL_LANES] = [0.0; SVGF_DIRECTIONAL_LANES];

    #[test]
    fn material_and_sky_discrete_changes_rekey_progressive_history() {
        let material = GpuMaterial::default();
        let sky = SkyParams::default();
        let key = fold_svgf_scene_inputs(17, &[material], &sky);

        let mut retextured = material;
        retextured.normal_map_index += 1;
        assert_ne!(key, fold_svgf_scene_inputs(17, &[retextured], &sky));
        let mut rekinded = material;
        rekinded.material_kind += 1;
        assert_ne!(key, fold_svgf_scene_inputs(17, &[rekinded], &sky));
        assert_ne!(key, fold_svgf_scene_inputs(17, &[material, material], &sky));

        let mut changed_sky = SkyParams::default();
        changed_sky.sun_texture_index += 1;
        assert_ne!(key, fold_svgf_scene_inputs(17, &[material], &changed_sky));
        changed_sky = SkyParams::default();
        changed_sky.is_exterior = !changed_sky.is_exterior;
        assert_ne!(key, fold_svgf_scene_inputs(17, &[material], &changed_sky));
    }

    /// #6247 — the lanes texture-transform, colour, alpha and shader
    /// controllers (and a magic shader's tint) rewrite every frame do not
    /// re-key the whole image.
    #[test]
    fn per_frame_animated_material_lanes_do_not_rekey_history() {
        let material = GpuMaterial::default();
        let sky = SkyParams::default();
        let key = fold_svgf_scene_inputs(17, &[material], &sky);
        let mut animated = material;
        animated.uv_offset_u += 0.3;
        animated.uv_scale_v += 0.5;
        animated.emissive_r += 0.7;
        animated.emissive_mult += 2.0;
        animated.material_alpha -= 0.4;
        animated.diffuse_g += 0.1;
        animated.shader_float += 0.2;
        assert_eq!(key, fold_svgf_scene_inputs(17, &[animated], &sky));
    }

    /// #6247 — the running clock's per-frame sky / fog drift is not a jump;
    /// a `time.set`-sized change, a weather fog swap or a NaN is.
    #[test]
    fn continuous_sky_and_fog_reset_history_on_a_jump_not_on_drift() {
        let fog = [0.4, 0.5, 0.6, 500.0, 90000.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let parked = || {
            SkyParams {
                sun_direction: [0.0, 0.8, 0.6],
                sun_illuminance: [90000.0, 85000.0, 80000.0],
                ..SkyParams::default()
            }
        };
        let sky = parked();
        let base = svgf_continuous_inputs(&fog, &NO_DIRECTIONAL, &sky);
        assert!(!svgf_continuous_inputs_jumped(&base, &base));

        // One frame of the clock: the sun moves ~0.002 degrees, colours a
        // hundredth of a percent.
        let mut drifted = parked();
        drifted.sun_direction = [0.0, 0.80003, 0.59996];
        drifted.sun_illuminance = [90009.0, 85008.0, 80008.0];
        let drifted = svgf_continuous_inputs(&fog, &NO_DIRECTIONAL, &drifted);
        assert!(!svgf_continuous_inputs_jumped(&base, &drifted));

        let mut jumped = parked();
        jumped.sun_direction = [0.0, 0.6, 0.8];
        let jumped = svgf_continuous_inputs(&fog, &NO_DIRECTIONAL, &jumped);
        assert!(svgf_continuous_inputs_jumped(&base, &jumped));
        let mut fogged = fog;
        fogged[4] = 30000.0;
        let fogged = svgf_continuous_inputs(&fogged, &NO_DIRECTIONAL, &sky);
        assert!(svgf_continuous_inputs_jumped(&base, &fogged));
        let mut broken = fog;
        broken[0] = f32::NAN;
        let broken = svgf_continuous_inputs(&broken, &NO_DIRECTIONAL, &sky);
        assert!(svgf_continuous_inputs_jumped(&base, &broken));
    }

    fn sun(color: [f32; 3], direction: [f32; 3]) -> GpuLight {
        GpuLight {
            position_radius: [0.0; 4],
            color_type: [color[0], color[1], color[2], 2.0],
            direction_angle: [direction[0], direction[1], direction[2], 0.0],
            params: [0.0, 0.0, 7.0, 0.0],
        }
    }

    fn lantern(position: [f32; 3], color: [f32; 3]) -> GpuLight {
        GpuLight {
            position_radius: [position[0], position[1], position[2], 512.0],
            color_type: [color[0], color[1], color[2], 0.0],
            direction_angle: [0.0, 0.0, 0.0, 0.0],
            params: [2.0, 8.0, 7.0, 0.0],
        }
    }

    /// What `build_and_upload_instances` does with the rig: the exact key plus
    /// the continuous-input jump check, composed the way `caustic_key_static`
    /// is (#6344). Returns `(key, continuous_inputs)` for the next frame.
    fn compose(
        lights: &[GpuLight],
        sky: &SkyParams,
    ) -> (u64, [f32; super::SVGF_CONTINUOUS_INPUTS]) {
        let fog = [0.4, 0.5, 0.6, 500.0, 90000.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let (key, directional) = fold_light_rig_into_scene_key(caustic_key_seed(), lights);
        (key, svgf_continuous_inputs(&fog, &directional, sky))
    }

    fn rig_is_static(
        previous: &(u64, [f32; super::SVGF_CONTINUOUS_INPUTS]),
        current: &(u64, [f32; super::SVGF_CONTINUOUS_INPUTS]),
    ) -> bool {
        previous.0 == current.0 && !svgf_continuous_inputs_jumped(&previous.1, &current.1)
    }

    /// #6344 — `weather_system` re-interpolates the exterior sun's direction
    /// and colour every frame, and `collect_lights` uploads it as the cell
    /// directional at slot 0. A frame of clock drift keeps the rig static; a
    /// `time.set`-sized change, a moved or recoloured lantern, a changed
    /// visibility mask and a directional appearing or vanishing do not.
    #[test]
    fn a_drifting_cell_sun_does_not_rekey_the_light_rig_but_a_jump_or_other_light_does() {
        let sky = SkyParams::default();
        let lantern_rig = |sun: GpuLight| [sun, lantern([10.0, 2.0, 0.0], [1.0, 0.6, 0.2])];
        let base = compose(&lantern_rig(sun([0.9, 0.85, 0.8], [0.0, 0.8, 0.6])), &sky);

        // One frame of the clock: the sun moves ~0.002 degrees, colour 0.01 %.
        let drifted =
            compose(&lantern_rig(sun([0.90009, 0.85008, 0.80008], [0.0, 0.80003, 0.59996])), &sky);
        assert!(rig_is_static(&base, &drifted), "one frame of sun drift must not re-key");

        // A time.set-sized jump of the sun still resets history.
        let jumped = compose(&lantern_rig(sun([0.5, 0.45, 0.4], [0.0, 0.6, 0.8])), &sky);
        assert!(!rig_is_static(&base, &jumped));

        // Every other light stays in the exact fold.
        let moved = compose(
            &[
                sun([0.9, 0.85, 0.8], [0.0, 0.8, 0.6]),
                lantern([10.0, 2.0, 0.001], [1.0, 0.6, 0.2]),
            ],
            &sky,
        );
        assert!(!rig_is_static(&base, &moved), "a carried lantern re-keys");
        let recoloured = compose(
            &[
                sun([0.9, 0.85, 0.8], [0.0, 0.8, 0.6]),
                lantern([10.0, 2.0, 0.0], [1.0, 0.6, 0.2001]),
            ],
            &sky,
        );
        assert!(!rig_is_static(&base, &recoloured), "a recoloured lantern re-keys");

        // The directional's non-drifting lanes stay exact.
        let mut masked = sun([0.9, 0.85, 0.8], [0.0, 0.8, 0.6]);
        masked.params[2] = 3.0;
        assert!(!rig_is_static(&base, &compose(&lantern_rig(masked), &sky)));

        // Dusk: the directional vanishes from the rig.
        let night = compose(&[lantern([10.0, 2.0, 0.0], [1.0, 0.6, 0.2])], &sky);
        assert!(!rig_is_static(&base, &night));

        // A second directional light is not the cell key: it stays exact.
        let two = |second: [f32; 3]| {
            compose(
                &[sun([0.9, 0.85, 0.8], [0.0, 0.8, 0.6]), sun([0.2, 0.2, 0.2], second)],
                &sky,
            )
        };
        assert!(!rig_is_static(&two([0.0, 1.0, 0.0]), &two([0.0, 0.99999, 0.0])));
    }

    #[test]
    fn continuously_scrolling_clouds_do_not_rekey_history() {
        let material = GpuMaterial::default();
        let mut sky = SkyParams::default();
        let key = fold_svgf_scene_inputs(23, &[material], &sky);
        sky.cloud_scroll[0] += 0.25;
        sky.weather_time_seconds += 5.0;
        assert_eq!(key, fold_svgf_scene_inputs(23, &[material], &sky));
    }
}

#[cfg(test)]
mod sky_probe_lag_tests {
    /// M-LIGHT RLT-IBL-007 (A6's time-of-day step, owner 2026-11-21): the
    /// probe-lit surfaces and the visible sky never disagree for a frame
    /// after a time-of-day or weather change, because the probe is re-baked
    /// every frame, before the geometry pass that samples it, from the very
    /// `composite_params` the composite paints the background with that
    /// frame. A bake stride, a skip condition or a cached parameter block
    /// would open a lag SKYAL does not record; this pins the zero.
    #[test]
    fn the_sky_probe_bakes_every_frame_from_that_frames_composite_parameters() {
        use crate::source_scan::function_text;
        let src = crate::source_scan::production_text(include_str!("build_and_upload_instances.rs"));
        let build = function_text(src, "pub(super) fn build_and_upload_instances(");
        assert!(
            build.contains("\n        self.upload_frame_parameters(\n"),
            "every frame's instance build uploads its frame parameters, unconditionally"
        );
        let params = function_text(src, "fn upload_frame_parameters(");
        let composite_upload = params
            .find("composite.upload_params(&self.device, frame, &composite_params)")
            .expect("the composite background's parameters are uploaded here");
        let bake = params
            .find(
                "if let Some(ref mut sky_cube) = self.post.sky_cube {\n                \
                 let sky_cube_params = build_sky_cube_params(composite_inputs, &composite_params);",
            )
            .expect(
                "the probe bake must take this frame's composite parameters, with no \
                 condition but the pipeline's presence (RLT-IBL-007)",
            );
        let record = params.find("sky_cube.record_bake(").expect("the bake is recorded here");
        assert!(composite_upload < bake && bake < record);

        // The geometry pass that samples the probe is recorded after this function returns.
        let draw = crate::source_scan::production_text(include_str!("draw.rs"));
        let draw_frame = function_text(draw, "pub fn draw_frame(");
        let instances = draw_frame.find("self.build_and_upload_instances(").expect("instances call");
        let geometry = draw_frame.find("self.record_geometry_pass(").expect("geometry pass call");
        assert!(instances < geometry, "the probe must be baked before the pass that samples it");
    }
}
