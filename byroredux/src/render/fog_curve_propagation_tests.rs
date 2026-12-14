use super::*;
use crate::components::CellLightingRes;
use byroredux_core::ecs::{ActiveCamera, Camera, GlobalTransform, World};

fn run_view(world: &World) -> RenderFrameView {
    let mut draw_commands = Vec::new();
    let mut gpu_lights = Vec::new();
    // M29.6 — bone_world sparse-indexed by SkinSlotPool; bind_inverses
    // moved to a persistent GPU SSBO (not visible at this test layer).
    let mut bone_world = Vec::new();
    let mut skin_offsets = rustc_hash::FxHashMap::default();
    // M29.6 — same `MAX_SKIN_SLOTS` capacity as main.rs.
    let max_skinned = byroredux_renderer::vulkan::scene_buffer::MAX_SKIN_SLOTS as u32;
    let mut skin_slot_pool = byroredux_core::ecs::resources::SkinSlotPool::new(max_skinned);
    let mut material_table = byroredux_renderer::MaterialTable::new();
    let mut water_commands = Vec::new();
    build_render_data(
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
    )
}

/// #5949 — the authored fog colour is decoded to radiance exactly once, at
/// the `build_render_data` boundary (#5773). Pinning the call site (not just
/// `fog_colour_radiance` itself) catches both a dropped decode and a second
/// decode added downstream; either would shift every fog-lit interior ~2.7x.
fn assert_fog_colour_decoded_once(view: &RenderFrameView, authored: [f32; 3]) {
    let once = crate::fog::fog_colour_radiance(authored);
    assert_eq!(
        view.fog_color, once,
        "RenderFrameView.fog_color must be fog_colour_radiance(authored), decoded once"
    );
    assert_ne!(
        view.fog_color, authored,
        "the authored display-space fog colour reached the renderer undecoded"
    );
}

fn world_with_camera() -> World {
    let mut world = World::new();
    let cam = world.spawn();
    world.insert(cam, Transform::IDENTITY);
    world.insert(cam, GlobalTransform::IDENTITY);
    world.insert(cam, Camera::default());
    world.insert_resource(ActiveCamera(cam));
    world
}

#[test]
fn fnv_authored_curve_propagates_to_frame_view() {
    let mut world = world_with_camera();
    world.insert_resource(CellLightingRes {
        ambient: [0.1, 0.1, 0.1],
        directional_color: [0.0; 3],
        directional_dir: [0.0, 1.0, 0.0],
        is_interior: true,
        fog_color: [0.5, 0.4, 0.3],
        fog_near: 64.0,
        fog_far: 8192.0,
        fog_medium: crate::fog::FogMedium::from_legacy_ramp(64.0, 8192.0, None),
        directional_fade: None,
        // Doc Mitchell's House values per the audit fixture.
        fog_clip: Some(4096.0),
        fog_power: Some(2.0),
        fog_far_color: None,
        fog_max: None,
        light_fade_begin: None,
        light_fade_end: None,
        directional_ambient: None,
        specular_color: None,
        specular_alpha: None,
        fresnel_power: None,
        inheritance_flags: None,
    });
    let view = run_view(&world);
    assert_fog_colour_decoded_once(&view, [0.5, 0.4, 0.3]);
    assert_eq!(view.fog_clip, 4096.0);
    assert_eq!(view.fog_power, 2.0);
    assert_eq!(
        view.fog_medium,
        crate::fog::FogMedium::from_legacy_ramp(64.0, 8192.0, None)
    );
}

#[test]
fn missing_curve_yields_zero_so_shader_falls_back_to_linear() {
    let mut world = world_with_camera();
    world.insert_resource(CellLightingRes {
        ambient: [0.1, 0.1, 0.1],
        directional_color: [0.0; 3],
        directional_dir: [0.0, 1.0, 0.0],
        is_interior: true,
        fog_color: [0.5, 0.4, 0.3],
        fog_near: 64.0,
        fog_far: 8192.0,
        fog_medium: crate::fog::FogMedium::from_legacy_ramp(64.0, 8192.0, None),
        directional_fade: None,
        fog_clip: None,
        fog_power: None,
        fog_far_color: None,
        fog_max: None,
        light_fade_begin: None,
        light_fade_end: None,
        directional_ambient: None,
        specular_color: None,
        specular_alpha: None,
        fresnel_power: None,
        inheritance_flags: None,
    });
    let view = run_view(&world);
    assert_fog_colour_decoded_once(&view, [0.5, 0.4, 0.3]);
    assert_eq!(
        view.fog_clip, 0.0,
        "no curve authored → shader pickup must be 0"
    );
    assert_eq!(view.fog_power, 0.0);
    assert!(view.fog_medium.extinction_per_meter > 0.0);
}

#[test]
fn no_cell_lighting_resource_defaults_to_zero() {
    let world = world_with_camera();
    let view = run_view(&world);
    assert_eq!(view.fog_clip, 0.0);
    assert_eq!(view.fog_power, 0.0);
    assert_eq!(view.fog_medium, crate::fog::FogMedium::DISABLED);
}

/// VLM-INT-008 — the frame builder records the aperture-floor decision it applies: an interior
/// takes the floor when it shows the sky, holds a light-shaft volume, or draws window glass or a
/// daylight backdrop. It does not when it has none of these, or the cell is an exterior.
#[test]
fn the_aperture_dust_floor_decision_is_recorded_as_applied() {
    use crate::fog::{ApertureDustFloorApplied, SKY_APERTURE_DUST_FLOOR_PER_METER};
    use byroredux_core::ecs::components::{FogBounds, FogProfile, FogShape, FogSource, FogVolume};
    use byroredux_core::ecs::{Material, MeshHandle};
    use byroredux_renderer::vulkan::material::material_flag::DAYLIGHT_BACKDROP;

    let build_with = |is_interior: bool, show_sky: bool, furnish: &dyn Fn(&mut World)| {
        let mut world = world_with_camera();
        let mut lighting = CellLightingRes::bare(
            [0.1; 3],
            [0.0; 3],
            [0.0, 1.0, 0.0],
            is_interior,
            [0.0; 3],
            0.0,
            0.0,
        );
        lighting.fog_medium = crate::fog::FogMedium::DISABLED;
        world.insert_resource(lighting);
        world.insert_resource(crate::components::InteriorSkyExposureRes(show_sky));
        world.insert_resource(ApertureDustFloorApplied::default());
        // The fog-volume walk reads the clock for one-shot lifetimes.
        world.insert_resource(byroredux_core::ecs::resources::TotalTime(0.0));
        furnish(&mut world);
        let view = run_view(&world);
        let recorded = world.resource::<ApertureDustFloorApplied>().0;
        (recorded, view.fog_medium.extinction_per_meter)
    };
    let build = |is_interior: bool, show_sky: bool| build_with(is_interior, show_sky, &|_| {});
    let floored = (Some(true), SKY_APERTURE_DUST_FLOOR_PER_METER);
    let clear = (Some(false), 0.0);

    assert_eq!(build(true, true), floored, "a Show Sky interior");
    assert_eq!(build(true, false), clear, "a sealed interior stays clear");
    // An exterior takes the haze floor instead, so only the recorded decision is pinned here.
    assert_eq!(build(false, true).0, Some(false));

    // A sealed interior also takes the floor from what stands in it.
    let fog_volume = |profile: FogProfile| {
        move |world: &mut World| {
            let entity = world.spawn();
            world.insert(entity, GlobalTransform::IDENTITY);
            world.insert(
                entity,
                FogVolume {
                    bounds: Some(FogBounds {
                        center: byroredux_core::math::Vec3::ZERO,
                        rotation: byroredux_core::math::Quat::IDENTITY,
                        half_extents: byroredux_core::math::Vec3::splat(64.0),
                        shape: FogShape::Box,
                    }),
                    extinction_per_meter: 0.01,
                    single_scatter_albedo: [0.9; 3],
                    edge_softness: 0.45,
                    profile,
                    emissive_radiance: [0.0; 3],
                    emission_temperature_k: 0.0,
                    source: FogSource::AuthoredMesh,
                },
            );
        }
    };
    let mesh = |material: Material| {
        move |world: &mut World| {
            let entity = world.spawn();
            world.insert(entity, GlobalTransform::IDENTITY);
            world.insert(entity, MeshHandle(1));
            world.insert(entity, material.clone());
        }
    };
    assert_eq!(build_with(true, false, &fog_volume(FogProfile::LightShaft)), floored, "a light shaft");
    assert_eq!(
        build_with(true, false, &fog_volume(FogProfile::Homogeneous)),
        clear,
        "a fog volume that is not a shaft"
    );
    let glass = Material {
        material_kind: byroredux_renderer::MATERIAL_KIND_GLASS,
        ..Default::default()
    };
    assert_eq!(build_with(true, false, &mesh(glass)), floored, "window glass");
    let backdrop = Material {
        effect_shader_flags: DAYLIGHT_BACKDROP,
        ..Default::default()
    };
    assert_eq!(build_with(true, false, &mesh(backdrop)), floored, "a daylight backdrop");
    assert_eq!(build_with(true, false, &mesh(Material::default())), clear, "a plain mesh");
}

/// #7473 — `env.health` held `SkyParamsRes`, `CellLightingRes` and `WeatherDataRes` together, and each
/// pair is taken the other way round every frame. The frame builder also took the sky (for the haze
/// floor) under its lighting guard. This drives a weather tick, a built frame and then the command
/// under the detector, with `SkyParamsRes` → `CellLightingRes`, the settled order
/// (`docs/engine/ecs.md`), recorded first. It runs in CI's `BYRO_LOCK_ORDER_CHECK` lane.
#[test]
fn a_frame_and_env_health_close_no_environment_lock_cycle() {
    use crate::components::{SkyParamsRes, WeatherDataRes};
    if std::env::var_os("BYRO_LOCK_ORDER_CHECK").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let mut world = world_with_camera();
    crate::scene::insert_procedural_fallback_resources(&mut world, [-0.4, 0.8, -0.45]);
    assert!(
        !world.resource::<CellLightingRes>().is_interior && world.try_resource::<WeatherDataRes>().is_some(),
        "an exterior with all three resources: the haze floor and the weather reads both run"
    );
    {
        let _sky = world.resource::<SkyParamsRes>();
        let _lighting = world.resource::<CellLightingRes>();
    }

    crate::systems::weather_system(&world, 0.016);
    run_view(&world);
    let report = crate::commands::build_command_registry().execute(&world, "env.health").lines.join("\n");
    assert!(report.contains("lighting=present sky=present weather=present"), "{report}");
}
