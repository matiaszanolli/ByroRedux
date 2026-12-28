//! Particle billboard emission — extracted from `build_render_data` per #1115.
//!
//! Each live particle becomes one DrawCommand referencing the unit
//! particle quad mesh (handle passed in from the caller). Model matrix
//! is `translate(world_pos) · face_camera_rot · scale(size)`, so all
//! per-particle dynamics live in the model matrix.
//!
//! Batching depends on blend mode (#1649): **additive** emitters
//! (Gamebryo `dst_blend == ONE == 0` — the default, torch, ember and
//! magic-sparkle presets) are order-independent, so `draw_sort_key`
//! orders them mesh-before-depth and the instanced batch-merge from #272
//! collapses every same-mesh billboard into one indirect draw. **Alpha-
//! over** emitters (e.g. the smoke preset, `dst_blend == 7`) stay on the
//! depth-sorted per-particle path — their compositing order is visible,
//! so they cannot be reordered to batch.
//!
//! Color flows through `emissive_color * emissive_mult` — the
//! fragment shader's emissive add lights the quad with no scene-light
//! dependency. Particles default to additive blending
//! (src=SRC_ALPHA=6, dst=ONE=0) per ParticleEmitter defaults; per-emitter
//! overrides ride through the existing pipeline cache from #392.

use byroredux_core::ecs::components::material::{
    DEFAULT_DIELECTRIC_IOR, DEFAULT_GLASS_BLUR_SCALE, DEFAULT_GLASS_REFRACTION_SCALE,
    DEFAULT_PARALLAX_HEIGHT_SCALE, DEFAULT_PARALLAX_MAX_PASSES,
};
use byroredux_core::ecs::{ParticleEmitter, RenderLayer, TextureHandle, World};
use byroredux_core::math::{Mat4, Quat, Vec3, Vec4};
use byroredux_renderer::vulkan::context::DrawCommand;
use byroredux_renderer::MaterialTable;

use super::camera::FrustumPlanes;
use super::{f32_sortable_u32, quantize_fade};

/// Preserve the per-particle spawn-size variation while applying the
/// emitter's authored grow/fade curve as a scale. The old path interpolated
/// the emitter endpoints directly and silently discarded `ParticleSoA::sizes`.
fn particle_size_at_age(emitter_start: f32, emitter_end: f32, spawn_size: f32, t: f32) -> f32 {
    let curve_size = emitter_start + (emitter_end - emitter_start) * t;
    if emitter_start.is_finite() && emitter_start.abs() > 1.0e-5 && spawn_size.is_finite() {
        spawn_size * (curve_size / emitter_start)
    } else {
        curve_size
    }
}

/// Stable per-particle billboard roll. Lifespan and spawn size are immutable
/// after birth, so the seed does not shimmer as the particle moves; age adds a
/// slow spin that breaks the conspicuous stack of identically oriented flame
/// triangles without changing authored trajectories or blend semantics.
fn particle_roll(entity: u32, life: f32, spawn_size: f32, age: f32) -> f32 {
    let mut hash = entity ^ life.to_bits().rotate_left(11) ^ spawn_size.to_bits().rotate_left(23);
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x7FEB_352D);
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(0x846C_A68B);
    hash ^= hash >> 16;

    let phase = (hash as f32) / (u32::MAX as f32);
    let speed_sample = (hash.rotate_left(13) as f32) / (u32::MAX as f32);
    let direction = if hash & 1 == 0 { 1.0 } else { -1.0 };
    phase * std::f32::consts::TAU + age * direction * (0.18 + 0.54 * speed_sample)
}

/// Emit one DrawCommand per live particle into `draw_commands`.
///
/// Skipped entirely when `particle_quad_handle == None` (no unit-quad
/// mesh registered yet) or when no entity carries `ParticleEmitter`.
///
/// Must run BEFORE the draw_commands sort (the emitted commands need
/// the same sort treatment as the rest of the frame's draws).
pub(super) fn emit_particles(
    world: &World,
    particle_quad_handle: Option<u32>,
    cam_pos: Vec3,
    vp_mat: Mat4,
    frustum: &FrustumPlanes,
    draw_commands: &mut Vec<DrawCommand>,
    material_table: &mut MaterialTable,
) {
    let Some(particle_mesh) = particle_quad_handle else {
        return;
    };
    let Some(eq) = world.query::<ParticleEmitter>() else {
        return;
    };
    let Some(texture_q) = world.query::<TextureHandle>() else {
        return;
    };
    for (entity, em) in eq.iter() {
        if em.particles.is_empty() {
            continue;
        }
        // Never turn a missing sprite into bindless slot zero. Slot zero is
        // a diagnostic/fallback texture, and drawing hundreds of those quads
        // was the source of Railroad HQ's opaque white "fog" bands.
        let Some(texture_handle) = texture_q.get(entity).map(|h| h.0) else {
            continue;
        };
        let particle_count = em.particles.len();
        for i in 0..particle_count {
            let p = em.particles.positions[i];
            let world_pos = Vec3::new(p[0], p[1], p[2]);
            // Face-camera rotation: align the quad's local +Z
            // (its outward normal — see `quad_vertices` which
            // sets normals to (0,0,1)) toward the camera.
            let to_cam = cam_pos - world_pos;
            let face_camera = if to_cam.length_squared() > 1.0e-6 {
                Quat::from_rotation_arc(Vec3::Z, to_cam.normalize())
            } else {
                Quat::IDENTITY
            };
            // LERP color and size against age/life so particles
            // fade out smoothly and grow/shrink as configured.
            let t = (em.particles.ages[i] / em.particles.lifes[i]).clamp(0.0, 1.0);
            // #1795 / D2-NEW-02 — quantize only the color's fade parameter
            // (not `t` itself, which still drives a smooth size LERP below)
            // so same-emitter particles collapse onto a handful of
            // `material_hash` values instead of one per particle per frame.
            let color_t = quantize_fade(t);
            let start_c = em.particles.colors[i];
            let end_c = em.end_color;
            let color = [
                start_c[0] + (end_c[0] - start_c[0]) * color_t,
                start_c[1] + (end_c[1] - start_c[1]) * color_t,
                start_c[2] + (end_c[2] - start_c[2]) * color_t,
                start_c[3] + (end_c[3] - start_c[3]) * color_t,
            ];
            let spawn_size = em.particles.sizes[i];
            let size = particle_size_at_age(em.start_size, em.end_size, spawn_size, t);
            if !size.is_finite()
                || size <= 0.0
                || !frustum.contains_sphere(world_pos, size * std::f32::consts::SQRT_2)
            {
                continue;
            }

            let roll = particle_roll(
                entity,
                em.particles.lifes[i],
                spawn_size,
                em.particles.ages[i],
            );
            let rot = face_camera * Quat::from_rotation_z(roll);
            let model = Mat4::from_scale_rotation_translation(Vec3::splat(size), rot, world_pos);
            let pos_clip = vp_mat * Vec4::new(world_pos.x, world_pos.y, world_pos.z, 1.0);
            let sort_depth = f32_sortable_u32(pos_clip.w);

            let mut cmd = DrawCommand {
                mesh_handle: particle_mesh,
                texture_handle,
                model_matrix: model.to_cols_array(),
                alpha_blend: true,
                src_blend: em.src_blend,
                dst_blend: em.dst_blend,
                two_sided: true, // billboard quads are single-faced; cull-off avoids back-face flicker on extreme angles
                // No NiAlphaProperty on procedural particle billboards —
                // always participate in the depth sort. #3797.
                no_sorter: false,
                // Particles never use wireframe (sprites don't render
                // line-by-line) or flat-shading (no per-face geometry
                // — billboards are screen-aligned quads). #869.
                wireframe: false,
                flat_shading: false,
                is_lod: false,
                is_decal: false,
                // Particles ride emissive + alpha-blend with depth-write
                // off — they never z-fight surfaces, so Architecture
                // (zero bias) is correct. See `RenderLayer::depth_bias`.
                render_layer: RenderLayer::Architecture,
                bone_offset: 0,
                normal_map_index: 0,
                dark_map_index: 0,
                glow_map_index: 0,
                detail_map_index: 0,
                detail_neutral: byroredux_core::ecs::components::material::DEFAULT_DETAIL_NEUTRAL,
                gloss_map_index: 0,
                parallax_map_index: 0,
                parallax_height_scale: DEFAULT_PARALLAX_HEIGHT_SCALE,
                parallax_max_passes: DEFAULT_PARALLAX_MAX_PASSES,
                env_map_index: 0,
                env_mask_index: 0,
                alpha_threshold: 0.0,
                alpha_test_func: 0,
                roughness: 1.0,
                metalness: 0.0,
                // #1248 — generic dielectric default (η = 1.5 → F0 ≈ 0.04).
                // Particles don't author IOR; the default reproduces the
                // pre-#1248 hardcoded vec3(0.04) shader behaviour.
                ior: DEFAULT_DIELECTRIC_IOR,
                // #1249 — Disney diffuse off (particles use the legacy
                // Lambert path; MAT_FLAG_BGSM_PBR never fires here).
                subsurface: 0.0,
                sheen: 0.0,
                sheen_tint: 0.0,
                // #1250 — isotropic GGX (legacy ax = ay = roughness²).
                anisotropic: 0.0,
                // RGB tint is emitted directly. Fade alpha belongs in
                // material_alpha so both additive and alpha-over pipelines
                // weight the sprite correctly without double-dimming RGB.
                emissive_mult: 1.0,
                emissive_color: [color[0], color[1], color[2]],
                specular_strength: 0.0,
                specular_color: [0.0, 0.0, 0.0],
                // Particles ride emissive; identity diffuse + ambient
                // so the tint/ambient multipliers don't interact with
                // the emissive add (#221).
                diffuse_color: [1.0, 1.0, 1.0],
                ambient_color: [1.0, 1.0, 1.0],
                vertex_offset: 0,
                index_offset: 0,
                vertex_count: 0,
                sort_depth,
                in_tlas: false,
                // Per-particle sphere/frustum test above prevents offscreen
                // emitters from inflating command/material counts.
                in_raster: true,
                // Deterministic tiebreaker for same-emitter particles
                // sharing depth bucket and color. XOR keeps the emitter
                // grouping intact while giving each particle its own
                // ordering slot.
                entity_id: entity ^ (i as u32),
                // Particles use identity UV + full alpha — the
                // billboard quad is a unit square and the emitter's
                // per-frame RGBA color already rides on emissive_color
                // / emissive_mult above.
                uv_offset: [0.0, 0.0],
                uv_scale: [1.0, 1.0],
                material_alpha: color[3],
                avg_albedo: [0.0, 0.0, 0.0],
                // Particle sprites are emit-only effects, not PBR surfaces.
                // This avoids the full direct/GI/caustic material path.
                material_kind: byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER,
                // Particles render with depth test on, depth write off
                // (alpha-blended billboards). Default LESSEQUAL.
                // See #398.
                z_test: true,
                z_write: false,
                z_function: 3,
                terrain_tile_index: None,
                // Particles are never Skyrim+ variant shading.
                skin_tint_rgba: [0.0; 4],
                hair_tint_rgb: [0.0; 3],
                multi_layer_envmap_strength: 0.0,
                eye_left_center: [0.0; 3],
                eye_cubemap_scale: 0.0,
                eye_right_center: [0.0; 3],
                multi_layer_inner_thickness: 0.0,
                multi_layer_refraction_scale: 0.0,
                multi_layer_inner_scale: [1.0, 1.0],
                sparkle_rgba: [0.0; 4],
                // #620 — particles never carry an effect-shader
                // falloff cone; identity-pass-through.
                effect_falloff: [1.0, 1.0, 1.0, 1.0, 0.0],
                material_id: 0,
                // Particles ride the emissive accumulator through
                // emissive_color / emissive_mult already; no per-vertex
                // emissive payload (#695).
                vertex_color_emissive: false,
                // #2610 — forward the emitter's authored
                // `BSEffectShaderProperty` bits (BGEM palette remap,
                // `EFFECT_SOFT`, `EFFECT_LIT`, lighting-influence byte).
                // Packed into the canonical `material_flag::EFFECT_*`
                // layout at the importer boundary by
                // `material_flags::pack_effect_shader_flags`, so this is a
                // verbatim forward — never a re-derive from the BGEM.
                // Pre-#2610 this was a hardcoded `0`, dropping every
                // BGEM-authored particle effect flag. The palette bits stay
                // inert while `greyscale_lut_index == 0`: `triangle.frag`
                // gates its palette LUT sample on a non-zero index.
                effect_shader_flags: em.effect_shader_flags,
                // #3590 — forward the LUT the importer boundary resolved
                // (`scene/nif_loader.rs` / `cell_loader::spawn::
                // spawn_particle_emitters`), the same verbatim-forward
                // discipline `effect_shader_flags` above already follows.
                // `0` (the bindless "no LUT" sentinel `triangle.frag` gates
                // its palette sample on) for emitters that authored none.
                // Pre-#3590 this was hardcoded `0` unconditionally, so the
                // palette bits above could never fire on any particle draw.
                greyscale_lut_index: em.greyscale_lut_index,
                supplemental_texture_indices: [0; 20],
                translucency_subsurface_color: [0.0; 3],
                translucency_transmissive_scale: 0.0,
                translucency_turbulence: 0.0,
                // #2221 — particles never carry an animated
                // BSShaderProperty color/scalar controller either.
                shader_color: [0.0; 3],
                shader_float: 0.0,
                glass_fresnel_color: [1.0; 3],
                // #3912 — particles carry no `Material`; the neutral glass
                // scalars are the canonical named defaults, not copies.
                glass_refraction_scale: DEFAULT_GLASS_REFRACTION_SCALE,
                glass_blur_scale: DEFAULT_GLASS_BLUR_SCALE,
                glass_blur_scale_factor: 1.0,
                lighting_effect_1: 0.0,
                lighting_effect_2: 0.0,
                subsurface_rolloff: 0.0,
                rimlight_power: 0.0,
                backlight_power: 0.0,
                fresnel_power: 5.0,
                grayscale_to_palette_scale: 1.0,
                is_water: false,
                hair_pass: Default::default(),
            };
            // #781 / PERF-N4 — dedup material payload. One build + one
            // byte hash via `intern` (#4442 — the hash itself builds the
            // struct since #4201, so a hash-then-closure call built twice).
            cmd.material_id = material_table.intern(cmd.to_gpu_material());
            draw_commands.push(cmd);
        }
    }
}

#[cfg(test)]
mod quantize_fade_tests {
    use super::super::COLOR_FADE_STEPS;
    use super::{
        emit_particles, particle_roll, particle_size_at_age, quantize_fade, FrustumPlanes,
    };
    use byroredux_core::ecs::{ParticleEmitter, TextureHandle, World};
    use byroredux_core::math::{Mat4, Vec3};
    use byroredux_renderer::MaterialTable;

    fn world_with_one_particle(texture: Option<u32>, position: [f32; 3]) -> World {
        let mut world = World::new();
        let entity = world.spawn();
        let mut emitter = ParticleEmitter::torch_flame();
        emitter.particles.push(
            position,
            [0.0; 3],
            1.0,
            emitter.start_color,
            emitter.start_size,
        );
        world.insert(entity, emitter);
        if let Some(texture) = texture {
            world.insert(entity, TextureHandle(texture));
        }
        world
    }

    fn emit(world: &World) -> Vec<byroredux_renderer::vulkan::context::DrawCommand> {
        let mut commands = Vec::new();
        let mut materials = MaterialTable::new();
        emit_particles(
            world,
            Some(77),
            Vec3::new(0.0, 0.0, 5.0),
            Mat4::IDENTITY,
            &FrustumPlanes::from_view_proj(Mat4::IDENTITY),
            &mut commands,
            &mut materials,
        );
        commands
    }

    /// #2610 (FO4-D7-05) — a BGEM-authored emitter's effect-shader flags
    /// must reach the particle `DrawCommand`. The word is packed into the
    /// canonical `material_flag::EFFECT_*` layout at the importer boundary
    /// (`material_flags::pack_effect_shader_flags`); the renderer forwards it
    /// verbatim. Pre-fix this was a hardcoded `0`, so every BGEM particle
    /// palette-remap / soft / lit bit was dropped.
    #[test]
    fn forwards_authored_effect_shader_flags() {
        use byroredux_renderer::vulkan::material::material_flag::{
            EFFECT_LIT, EFFECT_LI_SHIFT, EFFECT_PALETTE_COLOR, EFFECT_SOFT,
        };
        let authored =
            EFFECT_SOFT | EFFECT_LIT | EFFECT_PALETTE_COLOR | (200u32 << EFFECT_LI_SHIFT);
        let world = world_with_one_particle(Some(9), [0.0, 0.0, 0.0]);
        {
            let mut q = world.query_mut::<ParticleEmitter>().unwrap();
            let (e, _) = q.iter_mut().next().map(|(e, _)| (e, ())).unwrap();
            q.get_mut(e).unwrap().effect_shader_flags = authored;
        }
        let commands = emit(&world);
        assert_eq!(commands.len(), 1, "one live particle expected");
        assert_eq!(
            commands[0].effect_shader_flags, authored,
            "authored BGEM effect flags must ride through to the DrawCommand"
        );
    }

    /// The unauthored case stays at `0` — heuristic presets and NIFs with
    /// no `BSEffectShaderProperty` must not fabricate effect bits.
    #[test]
    fn unauthored_effect_shader_flags_stay_zero() {
        let world = world_with_one_particle(Some(9), [0.0, 0.0, 0.0]);
        let commands = emit(&world);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].effect_shader_flags, 0);
    }

    /// #3590 (REN-2026-08-30-D6-03) — the resolved greyscale→palette LUT
    /// bindless index must reach the particle `DrawCommand`, the same
    /// verbatim-forward discipline `effect_shader_flags` above already
    /// follows. Pre-fix this was a hardcoded `0`, so the
    /// `EFFECT_PALETTE_COLOR`/`EFFECT_PALETTE_ALPHA` bits
    /// `forwards_authored_effect_shader_flags` pins could never fire on
    /// any particle draw — the instruction to remap reached the shader,
    /// but the palette to remap through never did.
    #[test]
    fn forwards_authored_greyscale_lut_index() {
        let world = world_with_one_particle(Some(9), [0.0, 0.0, 0.0]);
        {
            let mut q = world.query_mut::<ParticleEmitter>().unwrap();
            let (e, _) = q.iter_mut().next().map(|(e, _)| (e, ())).unwrap();
            q.get_mut(e).unwrap().greyscale_lut_index = 42;
        }
        let commands = emit(&world);
        assert_eq!(commands.len(), 1, "one live particle expected");
        assert_eq!(
            commands[0].greyscale_lut_index, 42,
            "the importer-resolved LUT handle must ride through to the DrawCommand"
        );
    }

    /// The unauthored case stays at `0` (the bindless "no LUT" sentinel
    /// `triangle.frag` gates its palette sample on) — heuristic presets
    /// and NIFs that authored no LUT must not fabricate a texture index.
    #[test]
    fn unauthored_greyscale_lut_index_stays_zero() {
        let world = world_with_one_particle(Some(9), [0.0, 0.0, 0.0]);
        let commands = emit(&world);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].greyscale_lut_index, 0);
    }

    #[test]
    fn snaps_nearby_values_to_the_same_step() {
        // Two ages one frame apart at ~60fps differ by a tiny fraction
        // of `t`; both must quantize to the same step so their
        // `material_hash` collides and dedup fires. #1795 / D2-NEW-02.
        let a = quantize_fade(0.500);
        let b = quantize_fade(0.503);
        assert_eq!(
            a, b,
            "nearby fade values within the same quantization bucket must \
             produce an identical result so material_hash collides"
        );
    }

    #[test]
    fn distinguishes_values_a_full_step_apart() {
        let step = 1.0 / COLOR_FADE_STEPS;
        let a = quantize_fade(0.0);
        let b = quantize_fade(step * 1.5);
        assert_ne!(
            a, b,
            "values more than half a step apart must land in different \
             buckets — the fade must still visibly progress"
        );
    }

    #[test]
    fn endpoints_are_stable() {
        assert_eq!(quantize_fade(0.0), 0.0);
        assert_eq!(quantize_fade(1.0), 1.0);
    }

    #[test]
    fn particle_size_curve_preserves_spawn_variation() {
        assert_eq!(particle_size_at_age(5.0, 10.0, 6.0, 0.0), 6.0);
        assert_eq!(particle_size_at_age(5.0, 10.0, 6.0, 0.5), 9.0);
        assert_eq!(particle_size_at_age(5.0, 10.0, 6.0, 1.0), 12.0);
    }

    #[test]
    fn particle_roll_is_stable_but_not_emitter_synchronized() {
        let a = particle_roll(10, 1.2, 5.0, 0.4);
        assert_eq!(a, particle_roll(10, 1.2, 5.0, 0.4));
        assert_ne!(a, particle_roll(11, 1.2, 5.0, 0.4));
        assert_ne!(a, particle_roll(10, 1.3, 5.0, 0.4));
        assert_ne!(a, particle_roll(10, 1.2, 5.0, 0.6));
    }

    #[test]
    fn output_has_at_most_step_count_plus_one_distinct_values() {
        // Sweep the full input domain in fine increments and assert the
        // output only ever takes one of COLOR_FADE_STEPS + 1 values
        // (0..=COLOR_FADE_STEPS inclusive) — this is the actual dedup
        // guarantee the fix provides.
        let mut seen = std::collections::HashSet::new();
        let mut t = 0.0f32;
        while t <= 1.0 {
            seen.insert(quantize_fade(t).to_bits());
            t += 0.001;
        }
        assert!(
            seen.len() <= COLOR_FADE_STEPS as usize + 1,
            "expected at most {} distinct quantized values, got {}",
            COLOR_FADE_STEPS as usize + 1,
            seen.len()
        );
    }

    #[test]
    fn unresolved_particle_texture_emits_no_white_fallback_quad() {
        assert!(emit(&world_with_one_particle(None, [0.0; 3])).is_empty());
    }

    #[test]
    fn textured_particle_uses_emit_only_material_and_fade_alpha() {
        let commands = emit(&world_with_one_particle(Some(42), [0.0; 3]));
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].texture_handle, 42);
        assert_eq!(
            commands[0].material_kind,
            byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
        );
        assert_eq!(commands[0].material_alpha, 1.0);
        assert!(!commands[0].in_tlas);
    }

    #[test]
    fn offscreen_particle_is_frustum_culled() {
        assert!(emit(&world_with_one_particle(Some(42), [100.0, 0.0, 0.0])).is_empty());
    }
}
