//! Water-material GPU handoff regressions. Authored WATR wave parameters
//! and sun-specular power must survive canonical translation and reach the
//! exact `GpuWaterParams` slots consumed by `water.frag`.

use super::*;
use byroredux_core::ecs::components::groundcover::WindField;
use byroredux_core::ecs::components::water::{WaterFlow, WaterKind, WaterMaterial, WaterPlane};
use byroredux_core::ecs::{ActiveCamera, Camera, GlobalTransform, MeshHandle, TotalTime, World};
use byroredux_scripting::RippleEvent;

fn world_with_water_plane(
    wave_amplitude: f32,
    wave_frequency: f32,
    sun_specular_power: f32,
    uv_scale_c: f32,
    noise_amplitude_scales: [f32; 3],
    depth_weights: [f32; 4],
    effect_controls: [f32; 4],
) -> World {
    let mut world = World::new();

    let cam = world.spawn();
    world.insert(cam, Transform::IDENTITY);
    world.insert(cam, GlobalTransform::IDENTITY);
    world.insert(cam, Camera::default());
    world.insert_resource(ActiveCamera(cam));

    let water = world.spawn();
    world.insert(water, Transform::IDENTITY);
    world.insert(water, GlobalTransform::IDENTITY);
    world.insert(water, MeshHandle(1));
    world.insert(
        water,
        WaterPlane {
            kind: WaterKind::Calm,
            material: WaterMaterial {
                wave_amplitude,
                wave_frequency,
                sun_specular_power,
                uv_scale_c,
                noise_amplitude_scales,
                depth_weights,
                effect_controls,
                underwater_color: [0.12, 0.24, 0.36],
                underwater_fog_near: 14.0,
                underwater_fog_far: 260.0,
                underwater_fog_amount: 0.8,
                reflection_hdr_multiplier: 1.5,
                rain_velocity: 2.0,
                rain_falloff: 1.0,
                rain_dampener: 0.5,
                ..WaterMaterial::default()
            },
            damage_per_second: 0.0,
        },
    );

    world
}

fn run_build_pair(
    world: &World,
) -> (
    Vec<byroredux_renderer::vulkan::context::DrawCommand>,
    Vec<byroredux_renderer::vulkan::water::WaterDrawCommand>,
) {
    let mut draw_commands = Vec::new();
    let mut water_commands = Vec::new();
    let mut gpu_lights = Vec::new();
    let mut bone_world = Vec::new();
    let mut skin_offsets = rustc_hash::FxHashMap::default();
    let max_skinned = byroredux_renderer::vulkan::scene_buffer::MAX_SKIN_SLOTS as u32;
    let mut skin_slot_pool = byroredux_core::ecs::resources::SkinSlotPool::new(max_skinned);
    let mut material_table = byroredux_renderer::MaterialTable::new();
    let _ = build_render_data(
        world,
        &mut draw_commands,
        &mut Vec::new(),
        &mut water_commands,
        &mut gpu_lights,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
        &mut bone_world,
        &mut skin_offsets,
        &mut skin_slot_pool,
        &mut material_table,
        None,
    );
    (draw_commands, water_commands)
}

fn run_build(world: &World) -> Vec<byroredux_renderer::vulkan::water::WaterDrawCommand> {
    run_build_pair(world).1
}

#[test]
fn water_precipitation_uses_the_weather_transition_fraction_at_any_frame_rate() {
    use crate::components::{GameTimeRes, WeatherDataRes, WeatherTransitionRes};
    use crate::env_translate::{ImageSpaceSources, translate_weather};
    use byroredux_plugin::esm::records::weather::{WTHR_RAINY, WTHR_SNOW, WeatherRecord};

    let weather = |classification| {
        translate_weather(
            &WeatherRecord { classification, ..Default::default() },
            None,
            &ImageSpaceSources::empty(),
            None,
        )
    };
    for steps in [1, 8, 240] {
        let mut world =
            world_with_water_plane(0.05, 0.6, 50.0, 1.0 / 512.0, [1.0; 3], [1.0; 4], [1.0; 4]);
        world.insert_resource(GameTimeRes::frozen_at(12.0));
        world.insert_resource(weather(WTHR_SNOW));
        world.insert_resource(WeatherTransitionRes {
            target: weather(WTHR_RAINY),
            elapsed_secs: 0.0,
            duration_secs: 8.0,
            done: false,
        });
        assert_eq!(run_build(&world)[0].params.absorption[3], 0.12);

        for _ in 0..steps {
            crate::systems::weather_system(&world, 4.0 / steps as f32);
        }

        let strength = run_build(&world)[0].params.absorption[3];
        assert!((strength - 0.56).abs() < 1e-5, "{steps} steps to midpoint: {strength}");
        assert_eq!(world.resource::<WeatherDataRes>().precipitation, 0.12);

        crate::systems::weather_system(&world, 5.0);
        assert!(world.resource::<WeatherTransitionRes>().done);
        assert_eq!(run_build(&world)[0].params.absorption[3], 1.0);
    }
}

#[test]
fn mesh_water_reemit_preserves_sorted_slots_for_many_surfaces() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    world.insert_resource(super::water::WaterDrawIndexScratch::default());
    for index in 0..12 {
        let water = world.spawn();
        let position = byroredux_core::math::Vec3::new(index as f32 * 3.0, 0.0, 0.0);
        world.insert(water, Transform::from_translation(position));
        world.insert(
            water,
            GlobalTransform::new(position, byroredux_core::math::Quat::IDENTITY, 1.0),
        );
        world.insert(water, MeshHandle(1));
        world.insert(
            water,
            WaterPlane {
                kind: WaterKind::Calm,
                material: WaterMaterial::default(),
                damage_per_second: 0.0,
            },
        );
    }

    let (draws, water) = run_build_pair(&world);
    assert_eq!(water.len(), 13);
    assert!(byroredux_renderer::vulkan::water::water_commands_match_draw_slots(&water, &draws));
}

/// Particle billboards carry `entity_id = emitter ^ particle_index`, so an
/// unrelated emitter's particle can share a water plane's id. An entity-only
/// re-emit index then flagged the billboard as the water draw: the water
/// pass drew the particle quad, and the plane's own command stayed on the
/// triangle path shading its WATR normal map as albedo at world-unit UVs —
/// the concentric moiré sheet over Riverwood's (4,-11) riverbed.
#[test]
fn water_reemit_ignores_particle_draws_that_share_the_plane_id() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let plane = world
        .query::<WaterPlane>()
        .and_then(|q| q.iter().next().map(|(entity, _)| entity))
        .expect("fixture spawns one plane");
    let emitter_entity = world.spawn();
    let colliding_index = (emitter_entity ^ plane) as usize;
    let mut emitter = byroredux_core::ecs::ParticleEmitter::torch_flame();
    for _ in 0..=colliding_index {
        emitter.particles.push(
            [0.0, 0.0, -5.0],
            [0.0; 3],
            1.0,
            emitter.start_color,
            emitter.start_size,
        );
    }
    world.insert(emitter_entity, emitter);
    world.insert(emitter_entity, byroredux_core::ecs::TextureHandle(9));

    const PARTICLE_QUAD: u32 = 77;
    let mut draws = Vec::new();
    let mut water = Vec::new();
    let max_skinned = byroredux_renderer::vulkan::scene_buffer::MAX_SKIN_SLOTS as u32;
    let _ = build_render_data(
        &world,
        &mut draws,
        &mut Vec::new(),
        &mut water,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
        &mut rustc_hash::FxHashMap::default(),
        &mut byroredux_core::ecs::resources::SkinSlotPool::new(max_skinned),
        &mut byroredux_renderer::MaterialTable::new(),
        Some(PARTICLE_QUAD),
    );

    assert!(
        draws
            .iter()
            .any(|d| d.entity_id == plane && d.mesh_handle == PARTICLE_QUAD),
        "fixture must actually emit a billboard carrying the plane's id"
    );
    assert_eq!(water.len(), 1);
    assert_eq!(
        water[0].mesh_handle, 1,
        "water pass must draw the plane mesh"
    );
    let plane_draw = &draws[water[0].instance_index as usize];
    assert_eq!(plane_draw.entity_id, plane);
    assert!(plane_draw.is_water);
    assert!(
        !draws
            .iter()
            .any(|d| d.mesh_handle == PARTICLE_QUAD && d.is_water),
        "no particle billboard may be routed through the water pass"
    );
}

#[test]
fn authored_wave_and_sun_params_reach_the_water_gpu_record() {
    let world = world_with_water_plane(
        1.5,
        2.0,
        73.0,
        1.0 / 488.0,
        [0.7, 0.6, 0.5],
        [0.9, 0.5, 0.1, 0.2],
        [9.0, 500.0, 0.34, 3.2],
    );
    let water_commands = run_build(&world);

    assert_eq!(water_commands.len(), 1, "expected exactly one water draw");
    let params = &water_commands[0].params;
    assert_eq!(
        params.tune[3], 1.5,
        "WaterMaterial::wave_amplitude must reach GpuWaterParams::tune.w"
    );
    assert_eq!(
        params.misc[1], 2.0,
        "WaterMaterial::wave_frequency must reach GpuWaterParams::misc.y"
    );
    assert_eq!(
        params.misc[3], 73.0,
        "WaterMaterial::sun_specular_power must reach GpuWaterParams::misc.w"
    );
    assert_eq!(
        params.detail[0],
        1.0 / 488.0,
        "WaterMaterial::uv_scale_c must reach the authored NAM4 GPU slot"
    );
    assert_eq!(params.detail[1..4], [0.7, 0.6, 0.5]);
    assert_eq!(params.depth, [0.9, 0.5, 0.1, 0.2]);
    assert_ne!(
        params.normal_falloff[3].to_bits(),
        0,
        "legacy rain controls must be packed into the reserved water lane"
    );
    assert_eq!(params.effects, [9.0, 500.0, 0.34, 3.2]);
    for (actual, expected) in params.tint_reflect.iter().zip([0.975, 1.05, 1.125, 0.85]) {
        assert!(
            (actual - expected).abs() < 1.0e-5,
            "legacy reflection HDR multiplier must reach the water GPU tint"
        );
    }
    assert_eq!([params.scroll_c[2], params.scroll_c[3]], [14.0, 260.0]);
    assert_eq!(params.underwater, [0.12, 0.24, 0.36, 0.8]);
}

#[test]
fn mesh_water_normal_map_fills_missing_noise_layers() {
    let world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .expect("water plane")
        .iter()
        .next()
        .expect("one water plane")
        .0;
    let mut planes = world.query_mut::<WaterPlane>().expect("water storage");
    let plane = planes.get_mut(water).expect("water plane");
    plane.material.normal_map_index = 17;
    plane.material.noise_map_indices = [u32::MAX; 3];
    drop(planes);

    let params = &run_build(&world)[0].params;
    assert_eq!(params.noise_indices[..3], [17, 17, 17]);
}

#[test]
fn mesh_water_keeps_authored_noise_layers_over_normal_map_fallback() {
    let world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .expect("water plane")
        .iter()
        .next()
        .expect("one water plane")
        .0;
    let mut planes = world.query_mut::<WaterPlane>().expect("water storage");
    let plane = planes.get_mut(water).expect("water plane");
    plane.material.normal_map_index = 17;
    plane.material.noise_map_indices = [23, u32::MAX, 29];
    drop(planes);

    let params = &run_build(&world)[0].params;
    assert_eq!(params.noise_indices[..3], [23, 17, 29]);
}

#[test]
fn default_wave_params_are_the_sentinel_the_shader_normalises_against() {
    // `WaterMaterial::default()` (no XCWT / no WATR) must keep resolving
    // to the sentinel `water.frag` treats as "no chop change" — see
    // `sampleScrollingNormal`'s doc comment (0.05 / 0.6).
    let world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water_commands = run_build(&world);

    let params = &water_commands[0].params;
    assert_eq!(params.tune[3], 0.05);
    assert_eq!(params.misc[1], 0.6);
    assert_eq!(params.misc[3], 50.0);
}

#[test]
fn authored_angular_velocity_rotates_surface_scroll_without_rotating_weather() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    world.insert_resource(TotalTime(1.0));
    let mut water_query = world.query_mut::<WaterPlane>().unwrap();
    let (_, plane) = water_query.iter_mut().next().unwrap();
    plane.material.scroll_a = [1.0, 0.0];
    plane.material.angular_velocity = std::f32::consts::FRAC_PI_2;
    drop(water_query);

    let params = &run_build(&world)[0].params;
    assert!(params.scroll[0].abs() < 1.0e-6);
    assert!((params.scroll[1] - 1.0).abs() < 1.0e-6);
}

#[test]
fn weather_wind_reaches_water_scroll_alongside_speedtree_wind_field() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let calm = run_build(&world);
    world.insert_resource(WindField {
        direction: [1.0, 0.0],
        speed: 100.0,
        gust_amplitude: 0.0,
        gust_frequency: 0.0,
    });
    let windy = run_build(&world);
    assert!(windy[0].params.scroll[0] > calm[0].params.scroll[0]);
    assert_eq!(windy[0].params.scroll[1], calm[0].params.scroll[1]);
    assert!(windy[0].params.tune[3] > calm[0].params.tune[3]);
    let expected_scale = 1.0 + (100.0 / 220.0) * 0.5;
    assert!((windy[0].params.tune[3] - 0.05 * expected_scale).abs() < 1e-6);
}

#[test]
fn negative_instantaneous_gust_matches_speedtree_calm_clamp() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let calm = run_build(&world);
    world.insert_resource(TotalTime(1.0));
    world.insert_resource(WindField {
        direction: [1.0, 0.0],
        speed: 0.0,
        gust_amplitude: -100.0,
        gust_frequency: 0.25,
    });

    let trough = run_build(&world);
    assert_eq!(trough[0].params.scroll, calm[0].params.scroll);
    assert_eq!(trough[0].params.tune[3], calm[0].params.tune[3]);
}

#[test]
fn non_unit_weather_direction_is_normalized_for_water_scroll() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let calm = run_build(&world);
    world.insert_resource(WindField {
        direction: [3.0, 4.0],
        speed: 100.0,
        gust_amplitude: 0.0,
        gust_frequency: 0.0,
    });

    let params = &run_build(&world)[0].params;
    let expected = wind_drift_uv(100.0, 1.0, 1.0, WaterMaterial::default().uv_scale_a);
    assert!((params.scroll[0] - calm[0].params.scroll[0] - expected * 0.6).abs() < 1e-6);
    assert!((params.scroll[1] - calm[0].params.scroll[1] - expected * 0.8).abs() < 1e-6);
}

/// The wind term `WaterMaterial::wave_scrolls` adds to water whose motion is
/// its own: the wind's share of the calm drift band (world units/s), times
/// the layer weight, converted by the layer's own UV-per-BU scale.
fn wind_drift_uv(wind_bu_per_s: f32, kind_damping: f32, weight: f32, uv_scale: f32) -> f32 {
    use byroredux_core::ecs::components::groundcover::MAX_WIND_SPEED;
    use byroredux_core::ecs::components::water::{
        WATER_CALM_DRIFT_MAX_BU_PER_S, WATER_CALM_DRIFT_MIN_BU_PER_S,
    };
    let wind = (wind_bu_per_s * kind_damping / MAX_WIND_SPEED).clamp(0.0, 1.0);
    (WATER_CALM_DRIFT_MAX_BU_PER_S - WATER_CALM_DRIFT_MIN_BU_PER_S) * wind * weight * uv_scale
}

#[test]
fn non_finite_weather_gust_keeps_water_params_finite() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    world.insert_resource(WindField {
        direction: [1.0, 0.0],
        speed: f32::NAN,
        gust_amplitude: 10.0,
        gust_frequency: 1.0,
    });

    let params = &run_build(&world)[0].params;
    assert!(params.scroll.iter().all(|value| value.is_finite()));
    assert!(params.tune[3].is_finite());
}

#[test]
fn authored_flow_direction_reaches_gpu_flow_and_scroll_payload() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .expect("water plane")
        .iter()
        .next()
        .expect("one water plane")
        .0;
    let mut plane_q = world
        .query_mut::<WaterPlane>()
        .expect("water plane storage");
    let plane = plane_q.get_mut(water).expect("water plane");
    plane.kind = WaterKind::River;
    plane.material.scroll_a = [0.12, 0.0];
    plane.material.scroll_b = [0.0, 0.06];
    drop(plane_q);
    world.insert(
        water,
        WaterFlow {
            direction: [1.0, 0.0, 0.0],
            speed: 8.0,
        },
    );

    let water_commands = run_build(&world);
    let params = &water_commands[0].params;
    assert_eq!(params.flow, [1.0, 0.0, 0.0, 8.0]);
    assert!(params.scroll[0] > params.scroll[1].abs());
    assert!(params.scroll[2].abs() < 1.0e-6);
    assert!(params.scroll[3] > 0.0);
}

#[test]
fn authored_flowmap_scale_changes_visual_scroll_not_flow_physics() {
    let world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .unwrap()
        .iter()
        .next()
        .map(|(entity, _)| entity)
        .expect("water plane");
    {
        let mut query = world.query_mut::<WaterPlane>().unwrap();
        let material = &mut query.get_mut(water).unwrap().material;
        material.flowmap_scale = 2.5;
        material.scroll_a = [0.2, 0.0];
    }
    let draws = run_build(&world);
    assert_eq!(draws[0].params.scroll[0], 0.5);
    assert_eq!(draws[0].params.flow[3], 0.0);
}

#[test]
fn starfield_absorption_coefficients_reach_water_gpu_params() {
    let world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .unwrap()
        .iter()
        .next()
        .map(|(entity, _)| entity)
        .expect("water plane");
    {
        let mut query = world.query_mut::<WaterPlane>().unwrap();
        let material = &mut query.get_mut(water).unwrap().material;
        material.absorption_coefficients = [0.16558, 0.09624, 0.07627];
        material.depth_amount = 8.0;
    }
    let draws = run_build(&world);
    assert_eq!(draws[0].params.absorption, [0.16558, 0.09624, 0.07627, 0.0]);
    assert_eq!(draws[0].params.optical, [8.0, 0.0, 0.0, 0.0]);
}

#[test]
fn starfield_oceanness_reaches_water_gpu_params() {
    let world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .unwrap()
        .iter()
        .next()
        .map(|(entity, _)| entity)
        .expect("water plane");
    {
        let mut query = world.query_mut::<WaterPlane>().unwrap();
        query.get_mut(water).unwrap().material.concentration = [0.2, 0.4, 0.6, 0.8];
    }
    let draws = run_build(&world);
    assert_eq!(draws[0].params.concentration, [0.2, 0.4, 0.6, 0.8]);
}

#[test]
fn starfield_surface_roughness_reaches_water_gpu_params() {
    let world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .unwrap()
        .iter()
        .next()
        .map(|(entity, _)| entity)
        .expect("water plane");
    {
        let mut query = world.query_mut::<WaterPlane>().unwrap();
        query.get_mut(water).unwrap().material.roughness = 0.22;
    }
    let draws = run_build(&world);
    assert_eq!(draws[0].params.noise_falloff[2], 0.22);
}

#[test]
fn ripple_event_reaches_water_gpu_params() {
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    let water = world
        .query::<WaterPlane>()
        .unwrap()
        .iter()
        .next()
        .map(|(entity, _)| entity)
        .expect("water plane");
    world.insert(
        water,
        RippleEvent {
            actor: water,
            intensity: 0.75,
            position: [10.0, 0.0, 20.0],
        },
    );
    let draws = run_build(&world);
    assert_eq!(draws[0].params.ripple, [10.0, 20.0, 0.75, 19.0]);
}

/// Flowing kinds damp the atmospheric weather transport to
/// `FLOWING_WATER_WEATHER_TRANSPORT` while calm water keeps it whole — the
/// current owns visible transport on rivers (measured on the White River
/// fixture: full-rate weather swept the surface cross-current several
/// times faster than the authored 2.876 BU/s flow). The damping must apply
/// to every composed layer so the aggregate surface motion keeps its shape,
/// and each layer converts the wind drift by its own UV scale.
#[test]
fn flowing_kinds_damp_the_weather_transport_but_calm_keeps_it() {
    let wind = WindField {
        direction: [1.0, 0.0],
        speed: 200.0,
        gust_amplitude: 0.0,
        gust_frequency: 0.0,
    };
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    let defaults = WaterMaterial::default();

    let mut calm = world_with_water_plane(
        1.5, 2.0, 73.0, 1.0 / 488.0, [0.7, 0.6, 0.5], [0.9, 0.5, 0.1, 0.2],
        [9.0, 500.0, 0.34, 3.2],
    );
    calm.insert_resource(wind);
    let params = &run_build(&calm)[0].params;
    assert!(
        close(params.scroll[0], wind_drift_uv(200.0, 1.0, 1.0, defaults.uv_scale_a) + defaults.scroll_a[0]),
        "calm water carries the full wind drift over its authored scroll: {:?}",
        params.scroll
    );
    assert!(
        close(params.scroll_c[0], wind_drift_uv(200.0, 1.0, 0.45, 1.0 / 488.0)),
        "layer C keeps its 0.45 share of the wind drift on calm water: {:?}",
        params.scroll_c
    );

    let mut river = world_with_water_plane(
        1.5, 2.0, 73.0, 1.0 / 488.0, [0.7, 0.6, 0.5], [0.9, 0.5, 0.1, 0.2],
        [9.0, 500.0, 0.34, 3.2],
    );
    river.insert_resource(wind);
    let water_entity = river
        .query::<WaterPlane>()
        .and_then(|q| q.iter().next().map(|(e, _)| e))
        .expect("plane exists");
    {
        let mut pq = river.query_mut::<WaterPlane>().unwrap();
        let plane = pq.get_mut(water_entity).unwrap();
        plane.kind = WaterKind::River;
    }
    let params = &run_build(&river)[0].params;
    let damping = WaterKind::FLOWING_WATER_WEATHER_TRANSPORT;
    assert!(
        close(params.scroll[0], wind_drift_uv(200.0, damping, 1.0, defaults.uv_scale_a) + defaults.scroll_a[0]),
        "a river's layer A carries the damped wind drift: {:?}",
        params.scroll
    );
    assert!(
        close(params.scroll[2], wind_drift_uv(200.0, damping, 0.65, defaults.uv_scale_b) + defaults.scroll_b[0]),
        "layer B keeps its 0.65 share of the damped drift over its authored scroll: {:?}",
        params.scroll
    );
    assert!(
        close(params.scroll_c[0], wind_drift_uv(200.0, damping, 0.45, 1.0 / 488.0)),
        "layer C keeps its 0.45 share of the damped drift: {:?}",
        params.scroll_c
    );
    assert_eq!(
        params.tune[3],
        1.5 * (1.0 + 0.5 * (200.0 / 220.0)),
        "the wind wave amplitude scale stays FULL strength on flowing kinds — \
         only transport is damped"
    );
}

/// #7563 — the frame builder advances the drift clock and uploads each layer's
/// drift, so late in a session under a gusting wind the pattern moves by the
/// velocity in force. `velocity × time` moved it by `time × Δvelocity`.
#[test]
fn the_uploaded_drift_moves_at_the_uploaded_velocity_under_a_gusting_wind() {
    use byroredux_core::ecs::components::water::WaterDriftClock;
    let mut world = world_with_water_plane(
        0.05,
        0.6,
        50.0,
        1.0 / 512.0,
        [1.0; 3],
        [1.0; 4],
        [0.0, 0.0, 1.0, 1.0],
    );
    world.insert_resource(WaterDriftClock::default());
    world.insert_resource(WindField {
        direction: [1.0, 0.0],
        speed: 22.0,
        gust_amplitude: 7.0,
        gust_frequency: 0.19,
    });
    const STEP: f32 = 1.0 / 64.0;
    let start = 3600.0_f32;
    world.insert_resource(TotalTime(start));
    let mut previous = run_build(&world)[0].params;
    for frame in 1..=8 {
        world.insert_resource(TotalTime(start + frame as f32 * STEP));
        let now = run_build(&world)[0].params;
        for axis in 0..2 {
            let moved = now.drift_ab[axis] - previous.drift_ab[axis];
            let expected = now.scroll[axis] * STEP;
            // f32 drift an hour in quantises near 1e-6.
            assert!((moved - expected).abs() < 1.0e-5, "frame {frame} axis {axis}: {moved} vs {expected}");
        }
        assert_eq!(
            [now.drift_c[2], now.drift_c[3]],
            [previous.drift_c[2], previous.drift_c[3]],
            "the ripple speeds must not follow the gust"
        );
        previous = now;
    }
}
