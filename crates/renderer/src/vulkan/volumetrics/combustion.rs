//! Fixed-point emission ABI and host reference for the GPU block decoder.

use super::super::{descriptors, pipeline};
use super::*;
use crate::shader_constants::COMBUSTION_AEROSOL_LINGER_SECONDS;
use crate::vulkan::descriptors::compute_binding;

#[cfg(test)]
use crate::shader_constants::{
    ATTENUATION_MODEL_INVERSE_SQUARE, COMBUSTION_LIGHT_FIXED_SCALE, COMBUSTION_LIGHT_GRID_X,
    COMBUSTION_LIGHT_GRID_Y, COMBUSTION_LIGHT_GRID_Z, COMBUSTION_LIGHT_HALF_EXTENT_XZ_METERS,
    COMBUSTION_LIGHT_HALF_EXTENT_Y_METERS, COMBUSTION_LIGHT_VOLUME_FIXED_SCALE,
    VISIBILITY_MASK_FULL,
};
#[cfg(test)]
pub(crate) use crate::shader_constants::{
    COMBUSTION_LIGHT_CUTOFF_IRRADIANCE, COMBUSTION_LIGHT_MAX_RANGE_METERS,
    COMBUSTION_LIGHT_MIN_RANGE_METERS, COMBUSTION_LIGHT_RANGE_EXTENSION,
    COMBUSTION_SURFACE_LIGHT_BOOST,
};

/// Continue advancing transported smoke after the source entity disappears.
/// Core owns the matching aerosol decay/cutoff contract, avoiding a visible
/// tail cut when the renderer stops the otherwise-idle transport dispatch.
pub(crate) const COMBUSTION_HISTORY_LINGER_SECONDS: f32 = COMBUSTION_AEROSOL_LINGER_SECONDS;

pub(crate) const COMBUSTION_LIGHT_GRID_COUNT: usize =
    crate::shader_constants::COMBUSTION_LIGHT_GRID_COUNT as usize;

/// Twice the vanilla torch reach, including the soft culling window.
#[cfg(test)]
pub(crate) const COMBUSTION_REACH_CANARY_CULL_RADIUS_BU: f32 = 1024.0;

/// A nuclear cloud deliberately creates more luminous bins than an oil
/// fireball. Keep each derived point-light contribution bounded while the
/// source is alive; the broad volume still lights the room through multiple
/// bins, but does not flatten every wall to white before the mushroom shape
/// can be read.
pub(crate) const NUCLEAR_COMBUSTION_SURFACE_LIGHT_SCALE: f32 = 0.22;

/// Fixed-point ABI mirrored by `CombustionLightMoment` in
/// `volumetrics_inject.comp` (std430: eleven tightly packed uints).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GpuCombustionLightMoment {
    pub(crate) weight: u32,
    pub(crate) weighted_x: u32,
    pub(crate) weighted_y: u32,
    pub(crate) weighted_z: u32,
    pub(crate) radiant_r: u32,
    pub(crate) radiant_g: u32,
    pub(crate) radiant_b: u32,
    pub(crate) luminous_volume: u32,
    /// Diagonal raw second moment of normalized cell coordinates, weighted
    /// by the same quantized luma as the centroid (each lane is <= weight).
    pub(crate) weighted_xx: u32,
    pub(crate) weighted_yy: u32,
    pub(crate) weighted_zz: u32,
}

#[cfg(test)]
pub(crate) fn combustion_light_from_moment(
    bin_index: usize,
    moment: GpuCombustionLightMoment,
    camera_world: [f32; 3],
) -> Option<GpuLight> {
    if moment.weight == 0 {
        return None;
    }
    let radiant = [
        moment.radiant_r as f32 / COMBUSTION_LIGHT_FIXED_SCALE,
        moment.radiant_g as f32 / COMBUSTION_LIGHT_FIXED_SCALE,
        moment.radiant_b as f32 / COMBUSTION_LIGHT_FIXED_SCALE,
    ]
    .map(|channel| channel * COMBUSTION_SURFACE_LIGHT_BOOST);
    let luma = byroredux_core::radiometry::linear_srgb_luminance(radiant);
    if !luma.is_finite() || luma < COMBUSTION_LIGHT_CUTOFF_IRRADIANCE {
        return None;
    }

    let grid_x = COMBUSTION_LIGHT_GRID_X as usize;
    let grid_y = COMBUSTION_LIGHT_GRID_Y as usize;
    let bin_x = bin_index % grid_x;
    let yz = bin_index / grid_x;
    let bin_y = yz % grid_y;
    let bin_z = yz / grid_y;
    if bin_z >= COMBUSTION_LIGHT_GRID_Z as usize {
        return None;
    }
    let inverse_weight = 1.0 / moment.weight as f32;
    let within = [
        (moment.weighted_x as f32 * inverse_weight).clamp(0.0, 1.0),
        (moment.weighted_y as f32 * inverse_weight).clamp(0.0, 1.0),
        (moment.weighted_z as f32 * inverse_weight).clamp(0.0, 1.0),
    ];
    let half = [
        COMBUSTION_LIGHT_HALF_EXTENT_XZ_METERS,
        COMBUSTION_LIGHT_HALF_EXTENT_Y_METERS,
        COMBUSTION_LIGHT_HALF_EXTENT_XZ_METERS,
    ];
    let dims = [
        COMBUSTION_LIGHT_GRID_X as f32,
        COMBUSTION_LIGHT_GRID_Y as f32,
        COMBUSTION_LIGHT_GRID_Z as f32,
    ];
    let bins = [bin_x as f32, bin_y as f32, bin_z as f32];
    let position: [f32; 3] = std::array::from_fn(|axis| {
        let offset_metres =
            -half[axis] + (bins[axis] + within[axis]) * 2.0 * half[axis] / dims[axis];
        camera_world[axis] + offset_metres * WORLD_UNITS_PER_METER
    });

    let luminous_volume = moment.luminous_volume as f32 / COMBUSTION_LIGHT_VOLUME_FIXED_SCALE;
    let source_radius_metres = if luminous_volume > 0.0 && luminous_volume.is_finite() {
        (3.0 * luminous_volume / (4.0 * std::f32::consts::PI))
            .cbrt()
            .clamp(0.02, 8.0)
    } else {
        0.02
    };
    let range_metres = (luma / COMBUSTION_LIGHT_CUTOFF_IRRADIANCE).sqrt().clamp(
        COMBUSTION_LIGHT_MIN_RANGE_METERS,
        COMBUSTION_LIGHT_MAX_RANGE_METERS,
    );

    Some(GpuLight {
        position_radius: [
            position[0],
            position[1],
            position[2],
            range_metres * WORLD_UNITS_PER_METER * COMBUSTION_LIGHT_RANGE_EXTENSION,
        ],
        color_type: [radiant[0], radiant[1], radiant[2], 0.0],
        direction_angle: [0.0; 4],
        params: [
            1.0,
            source_radius_metres * WORLD_UNITS_PER_METER,
            VISIBILITY_MASK_FULL as f32,
            ATTENUATION_MODEL_INVERSE_SQUARE as f32,
        ],
    })
}

#[cfg(test)]
pub(crate) fn volume_contains_position(volume: &GpuFogVolume, position: [f32; 3]) -> bool {
    let dx = position[0] - volume.center_shape[0];
    let dy = position[1] - volume.center_shape[1];
    let dz = position[2] - volume.center_shape[2];
    let radius_squared = volume.half_extents_extinction[0] * volume.half_extents_extinction[0]
        + volume.half_extents_extinction[1] * volume.half_extents_extinction[1]
        + volume.half_extents_extinction[2] * volume.half_extents_extinction[2];
    dx * dx + dy * dy + dz * dz <= radius_squared
}

#[cfg(test)]
pub(crate) fn combustion_light_is_inside_authored_source(
    light: &GpuLight,
    source_volumes: &[GpuFogVolume],
    authored_lights: &[GpuLight],
) -> bool {
    let light_position = [
        light.position_radius[0],
        light.position_radius[1],
        light.position_radius[2],
    ];
    source_volumes.iter().any(|volume| {
        let transported = volume.profile_params[0].is_finite()
            && super::fog_clusters::is_transported_profile(volume);
        transported
            && volume_contains_position(volume, light_position)
            && authored_lights.iter().any(|candidate| {
                candidate.color_type[3] <= 1.5
                    && volume_contains_position(
                        volume,
                        [
                            candidate.position_radius[0],
                            candidate.position_radius[1],
                            candidate.position_radius[2],
                        ],
                    )
            })
    })
}

/// One descriptor set per fenced frame slot. The parent cleans up
/// partially created handles on every construction failure.
#[derive(Default)]
pub(super) struct CandidatePass {
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    set_layout: vk::DescriptorSetLayout,
    sets: Vec<vk::DescriptorSet>,
}

impl CandidatePass {
    pub(super) fn build(&mut self, device: &ash::Device, cache: vk::PipelineCache) -> Result<()> {
        const SPV: &[u8] = include_bytes!("../../../shaders/combustion_light_candidates.comp.spv");
        let bindings =
            [3, 7, 18].map(|slot| compute_binding(slot, vk::DescriptorType::STORAGE_BUFFER));
        validate_set_layout(
            0,
            &bindings,
            &[ReflectedShader {
                name: "combustion_light_candidates.comp",
                spirv: SPV,
            }],
            "combustion candidates",
            &[],
        )
        .context("combustion candidate ABI")?;
        let range = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(28);
        // SAFETY: Live device, layout inputs outlive both calls.
        unsafe {
            self.set_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            self.layout = device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[self.set_layout])
                    .push_constant_ranges(&[range]),
                None,
            )?;
        }
        self.pipeline = pipeline::create_compute_pipeline(
            device,
            cache,
            SPV,
            self.layout,
            "Combustion light candidates",
        )?;
        self.pool =
            DescriptorPoolBuilder::from_layout_bindings(&bindings, MAX_FRAMES_IN_FLIGHT as u32)
                .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
                .build(device, "Combustion candidates")?;
        // SAFETY: The pool was sized for one compatible set per slot.
        self.sets = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.pool)
                    .set_layouts(&[self.set_layout; MAX_FRAMES_IN_FLIGHT]),
            )?
        };
        Ok(())
    }

    /// # Safety
    /// All submissions referencing this pass have retired.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: The parent owns all four handles, including during rollback.
        unsafe {
            descriptors::destroy_pass_objects(
                device,
                descriptors::PassHandles {
                    pipeline: &mut self.pipeline,
                    layout: &mut self.layout,
                    pool: &mut self.pool,
                    set_layout: &mut self.set_layout,
                },
            );
        }
        self.sets.clear();
    }
}

impl VolumetricsPipeline {
    /// Bind this slot's current transport image after its fence and before
    /// any use of its scene set. Both the simulation and sampler use GENERAL.
    pub(crate) fn bind_surface_extinction(
        &self,
        device: &ash::Device,
        frame: usize,
        scene: vk::DescriptorSet,
    ) {
        let image = [descriptors::general_sampled_image_info(
            self.transport_sampler,
            self.combustion_state_volumes[frame].view,
        )];
        let write = descriptors::write_combined_image_sampler(scene, 28, &image);
        // SAFETY: Both views and scene set belong to the retired frame slot.
        unsafe { device.update_descriptor_sets(&[write], &[]) };
    }

    /// # Safety
    /// The frame slot is retired, cmd is recording outside a render pass,
    /// and the authored light prefix has been uploaded for this slot.
    pub(crate) unsafe fn publish_fire_lights(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        light_buffer: vk::Buffer,
        sources: &[GpuFogVolume],
    ) {
        let camera = self.combustion_light_grid_centers[frame];
        let scale = if nuclear_source_reaches_grid(sources, camera, self.far_distance_world()) {
            NUCLEAR_COMBUSTION_SURFACE_LIGHT_SCALE
        } else {
            1.0
        };
        let push = [
            camera[0], camera[1], camera[2], scale,
            self.far_distance_world(), LINEAR_DEPTH, LINEAR_SLICE_FRACTION,
        ].map(f32::to_ne_bytes);
        let pass = &self.candidates;
        let set = pass.sets[frame];
        let info = |buffer| {
            [vk::DescriptorBufferInfo::default()
                .buffer(buffer)
                .range(vk::WHOLE_SIZE)]
        };
        let scene = info(light_buffer);
        let fog = info(self.fog_volume_buffers[frame].buffer);
        let moments = info(self.combustion_light_moment_buffers[frame].buffer);
        let writes = [
            write_storage_buffer(set, 3, &scene),
            write_storage_buffer(set, 7, &fog),
            write_storage_buffer(set, 18, &moments),
        ];
        // SAFETY: Only this idle slot's dedicated set is updated. One
        // workgroup owns the full grid and the scene light suffix.
        unsafe {
            device.update_descriptor_sets(&writes, &[]);
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_WRITE,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
            );
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pass.pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                pass.layout,
                0,
                &[set],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                pass.layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                push.as_flattened(),
            );
            device.cmd_dispatch(cmd, 1, 1, 1);
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_WRITE,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::AccessFlags::SHADER_READ,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8196 — bin (5, 1, 4) at fractional coordinates (1/4, 1/2, 3/4)
    /// lies (10, -4, 6) metres from the recorded camera. A cubic metre
    /// of luminous volume has an equivalent sphere radius of 0.62035 m.
    #[test]
    fn candidate_decodes_a_displaced_camera_and_one_cubic_metre() {
        let moment = GpuCombustionLightMoment {
            weight: 4,
            weighted_x: 1,
            weighted_y: 2,
            weighted_z: 3,
            radiant_r: 1024,
            radiant_g: 1024,
            radiant_b: 1024,
            luminous_volume: 65536,
            weighted_xx: 0,
            weighted_yy: 0,
            weighted_zz: 0,
        };
        let light = combustion_light_from_moment(141, moment, [7000.0, -1400.0, 350.0]).unwrap();
        assert_eq!(&light.position_radius[..3], &[7700.0, -1680.0, 770.0]);
        assert_eq!(light.position_radius[3], 1022.0);
        assert_eq!(light.color_type, [0.25, 0.25, 0.25, 0.0]);
        assert_eq!(light.direction_angle, [0.0; 4]);
        assert_eq!(light.params[0], 1.0);
        assert!((light.params[1] - 43.4245).abs() < 0.001);
        assert_eq!(&light.params[2..], &[63.0, 1.0]);
    }

    #[test]
    fn candidate_shader_uses_the_moment_and_light_contracts() {
        let shader = include_str!("../../../shaders/combustion_light_candidates.comp");
        let bindings = include_str!("../../../shaders/include/volumetrics_bindings.glsl");
        let start = bindings.find("struct CombustionLightMoment {").unwrap();
        let end = start + bindings[start..].find("};").unwrap() + 2;
        assert!(shader.contains(&bindings[start..end]));
        for contract in [
            "vec4 cameraScale;",
            "fireLightCount = lightCount - base;",
            "lights[base + rank] = light;",
            "hasAuthoredCompanion(position, authoredCount)",
            "uint capacity = min(64u, MAX_LIGHTS - min(base, MAX_LIGHTS));",
            "lightCount = base + min(capacity, occupied + requested);",
            "vec3 variance = max(",
            "float separation",
            "splitBenefit[index]",
            "if (canSplit && splitRank < spare)",
            "float luminousVolume = luminousVolumeWord / COMBUSTION_LIGHT_VOLUME_FIXED_SCALE;",
            "light.params = vec4(1.0, radiusMetres * WORLD_UNITS_PER_METER,",
            "float(VISIBILITY_MASK_FULL), float(ATTENUATION_MODEL_INVERSE_SQUARE)",
        ] {
            assert!(
                shader.contains(contract),
                "missing candidate contract {contract}"
            );
        }
    }
}
