//! Water-plane re-emit — extracted from `build_render_data` per #1115.
//!
//! Walks every `WaterPlane` entity, locates its already-emitted
//! `DrawCommand` (the main mesh-iteration loop above produced it
//! because water entities carry `MeshHandle`), flips its `is_water`
//! flag so the regular triangle path skips it, and emits a parallel
//! `WaterDrawCommand` whose `instance_index` records that draw's
//! position in `draw_commands`.
//!
//! That position is not the SSBO slot: the renderer compacts out draws
//! whose mesh is not resident, and resolves each water draw through the
//! frame's `instance_map` (`byroredux_renderer::vulkan::water::water_instance_slot`).
//!
//! The draw is located by `(entity, MeshHandle)`, not entity alone.
//! Particle billboards carry `entity_id = emitter ^ particle_index`, so
//! particle 0 of the splash emitter every water plane owns shares the
//! plane's id; an entity-only index picked that billboard, drew the
//! particle quad as water and left the plane on the triangle path.
//!
//! ⚠ **No-resort contract** (#1026 / F-WAT-05) — once the
//! `instance_index` captured below is written, `draw_commands` MUST
//! NOT be re-ordered before the renderer consumes it. The
//! defensive `debug_assert!` lives in `VulkanContext::draw_frame`
//! (using `byroredux_renderer::vulkan::water::water_commands_match_draw_slots`).
//! This function must run AFTER the draw_commands sort and BEFORE
//! the renderer consumes them.

use byroredux_core::ecs::components::water::{WaterFlow, WaterKind, WaterMaterial, WaterPlane};
use byroredux_core::ecs::{EntityId, MeshHandle, Resource, TotalTime, World};
use byroredux_renderer::vulkan::context::DrawCommand;
use byroredux_renderer::vulkan::water::{pack_rain_controls, GpuWaterParams, WaterDrawCommand};
use byroredux_scripting::RippleEvent;
use rustc_hash::FxHashMap;

use crate::components::{GameTimeRes, SkyParamsRes, WeatherDataRes, WeatherTransitionRes};

/// Reused `(entity, mesh handle)`-to-draw-position index for the post-sort
/// water re-emit pass. Mesh-authored water can contribute dozens of
/// surfaces, so production frames build this once in O(draws) instead of
/// rescanning every draw for every water entity (#3141). Keyed by the mesh
/// too because draw `entity_id`s are not unique — see the module doc. Bare
/// test worlds use a local fallback.
#[derive(Default)]
pub(crate) struct WaterDrawIndexScratch {
    indices: FxHashMap<(EntityId, u32), usize>,
}

impl Resource for WaterDrawIndexScratch {}

/// Resolve the normal layers consumed by `water.frag`.
///
/// Cell WATR surfaces fill the three noise slots while they resolve their
/// authored NAM2/NAM3/NAM4 paths. Mesh-bound water follows the older
/// `WaterShaderProperty` path and only has `normal_map_index`, so its noise
/// slots retain the procedural `u32::MAX` sentinel. Use the canonical normal
/// map as the fallback for those missing layers; otherwise mesh water looks
/// procedural even though its authored normal texture was successfully
/// imported and registered.
#[inline]
fn effective_noise_indices(material: &WaterMaterial) -> [u32; 3] {
    material.noise_map_indices.map(|index| {
        if index == u32::MAX {
            material.normal_map_index
        } else {
            index
        }
    })
}

/// Re-emit water planes: flip the `is_water` flag on each plane's
/// already-emitted draw command and produce a matching
/// `WaterDrawCommand` referencing the same SSBO slot.
///
/// The draw index is built once after sorting. This matters now that CELL
/// planes, LOD water, and every mesh water sub-shape can coexist up to the
/// renderer's `MAX_WATER_DRAWS` contract; the old O(draws × water) scan was
/// based on a no-longer-valid three-planes-per-cell assumption (#3141).
pub(super) fn reemit_water_planes(
    world: &World,
    draw_commands: &mut [DrawCommand],
    water_commands: &mut Vec<WaterDrawCommand>,
) {
    let time_secs = world
        .try_resource::<TotalTime>()
        .map(|t| t.0)
        .unwrap_or(0.0);
    // #3207 — the weather scroll/scale pair is the seam WATAL's double-ended
    // design depends on: gameplay (`systems/water.rs`), buoyancy/submersion
    // (`systems/character.rs`), and this renderer all need to agree on which
    // crest is visible. `weather_wave_adjustment` is the declared single
    // source (it also carries the SpeedTree-matching gust/direction guards);
    // recomputing it here let the two ends drift silently on any future
    // retune.
    let (weather_scroll, wind_wave_scale) =
        byroredux_physics::weather_wave_adjustment(world, time_secs);
    // #7563 — add this frame's wind to the drift totals before anything can
    // return early, so a stretch with no water in view is still counted. The
    // copy releases the guard before any query below.
    let drift_clock = world
        .try_resource_mut::<byroredux_core::ecs::components::water::WaterDriftClock>()
        .map(|mut clock| {
            clock.advance_to(time_secs, weather_scroll);
            *clock
        })
        .unwrap_or_default();
    let weather = world.try_resource::<WeatherDataRes>();
    // #7578 — sample water's rain/snow strength from the two weather snapshots
    // at the same transition fraction as the sky. Keep the source intact for
    // the next frame and follow the weather system's resource lock order.
    let precipitation = weather
        .as_ref()
        .map(|w| {
            let source = w.precipitation;
            let blended = world
                .try_resource::<WeatherTransitionRes>()
                .filter(|tr| !tr.done)
                .map_or(source, |tr| {
                    source + (tr.target.precipitation - source) * tr.blend_fraction()
                });
            blended.clamp(0.0, 1.0)
        })
        .unwrap_or(0.0);
    let game_hour = world
        .try_resource::<GameTimeRes>()
        .map(|clock| clock.hour);
    // #5179 — the effective breakpoints live on `SkyParamsRes` (the same
    // blended quad `compute_sun_arc` steers the sun by): during a WTHR
    // cross-fade `WeatherDataRes.tod_hours` still holds the *source*
    // climate, so reading it here made the surface's day/night blend follow
    // the source for the whole fade and step to the target's on promotion.
    // Fall back to the installed weather's own breakpoints for a world where
    // no sky has been published yet.
    let tod_hours = world
        .try_resource::<SkyParamsRes>()
        .map(|sky| sky.tod_hours)
        .or_else(|| weather.as_ref().map(|w| w.tod_hours));
    drop(weather);
    let night_factor = match (game_hour, tod_hours) {
        (Some(hour), Some(hours)) => crate::env_translate::night_factor_for_hour(hour, hours),
        // Interior and synthetic worlds without a weather resource retain
        // the daytime/base palette rather than inventing a second clock.
        _ => 0.0,
    };
    let Some(wq) = world.query::<WaterPlane>() else {
        return;
    };
    // #3678 — `World::query` returning `Some` only means the storage was
    // ever created, and once an exterior or a water interior has been
    // visited it exists for the rest of the process. Without this check
    // every frame of a dry interior after a door transition, and every
    // frame after a streaming unload emptied the resident water set, still
    // paid one hash insert per draw command (3,949 on the FO4
    // InstituteBioScience baseline) to build an index the loop below then
    // iterated zero times against.
    if wq.is_empty() {
        return;
    }
    let mut scratch = world.try_resource_mut::<WaterDrawIndexScratch>();
    let mut fallback = FxHashMap::default();
    let draw_indices = scratch
        .as_mut()
        .map(|scratch| &mut scratch.indices)
        .unwrap_or(&mut fallback);
    draw_indices.clear();
    draw_indices.reserve(draw_commands.len());
    draw_indices.extend(
        draw_commands
            .iter()
            .enumerate()
            .map(|(index, command)| ((command.entity_id, command.mesh_handle), index)),
    );
    let fq = world.query::<WaterFlow>();
    let rq = world.query::<RippleEvent>();
    let Some(mq) = world.query::<MeshHandle>() else {
        return;
    };
    for (entity, plane) in wq.iter() {
        // Volume-only water components carry no mesh and draw nothing.
        let Some(&MeshHandle(mesh_handle)) = mq.get(entity) else {
            continue;
        };
        let Some(&idx) = draw_indices.get(&(entity, mesh_handle)) else {
            // Entity has WaterPlane but no DrawCommand was emitted —
            // typically because the cell loader spawned the water
            // entity but the mesh wasn't yet uploaded, or the
            // entity is frustum-culled out of the regular emit
            // path. Skip silently.
            continue;
        };
        draw_commands[idx].is_water = true;

        let flow = fq.as_ref().and_then(|q| q.get(entity).copied());
        let ripple = rq
            .as_ref()
            .and_then(|q| q.get(entity).copied())
            .map(|event| {
                [
                    event.position[0],
                    event.position[2],
                    event.intensity.clamp(0.0, 1.0),
                    4.0 + event.intensity.clamp(0.0, 1.0) * 20.0,
                ]
            })
            .unwrap_or([0.0; 4]);
        let (flow_dir, flow_speed) = match flow {
            Some(f) => (f.direction, f.speed),
            None => ([1.0, 0.0, 0.0], 0.0),
        };

        // ABI: matches `WaterParams` in `shaders/include/water_params.glsl`.
        // Each vec4 maps to one std140 slot — see
        // `crates/renderer/src/vulkan/water.rs::GpuWaterParams` for
        // the layout contract.
        let mut mat = plane.material;
        // GNAM daytime/nighttime related-water variants are kept on the
        // canonical material and blended here at the same climate-authored
        // TOD factor used by the sky/fog system. This keeps the GPU ABI
        // unchanged while avoiding a hard 06:00/18:00 water transition.
        mat.shallow_color =
            crate::helpers::lerp_f32x3(mat.day_shallow_color, mat.night_shallow_color, night_factor);
        mat.deep_color = crate::helpers::lerp_f32x3(mat.day_deep_color, mat.night_deep_color, night_factor);
        mat.fog_near = mat.day_fog_near + (mat.night_fog_near - mat.day_fog_near) * night_factor;
        mat.fog_far = mat.day_fog_far + (mat.night_fog_far - mat.day_fog_far) * night_factor;
        mat.reflection_tint = crate::helpers::lerp_f32x3(
            mat.day_reflection_tint,
            mat.night_reflection_tint,
            night_factor,
        );
        mat.reflection_tint = mat
            .reflection_tint
            .map(|channel| channel * mat.reflection_hdr_multiplier.max(0.0));
        // Flowing kinds damp the atmospheric transport to
        // `FLOWING_WATER_WEATHER_TRANSPORT` — the flow term owns visible
        // transport there, and a full-rate weather scroll sweeps the
        // surface cross-current several times faster than the authored
        // flow (measured on the White River fixture; see the constant's
        // doc). Calm water keeps the full weather scroll. The same damping
        // is applied by the CPU crest sampler (#3207 coherence).
        let weather_scroll = plane.kind.weather_scroll_for(weather_scroll);
        // Flow-map scale × NAM1 rotation × per-layer weather share — the one
        // prep the CPU crest sampler also calls (#5582), so the uploaded
        // scrolls and the buoyancy crest cannot drift apart.
        let scrolls = mat.wave_scrolls(weather_scroll, time_secs);
        // #7563 — where each layer's pattern is. `scrolls` is only the
        // velocity now (ripple heading, the river's bounded local current).
        let offsets = mat.wave_offsets(plane.kind, &drift_clock, time_secs);
        let ripple_speeds = mat.ripple_scroll_speeds();
        // The wind-driven swell (core owns the numbers; the CPU crest sampler
        // evaluates the same wave): crest height in `optical.z`, heading
        // angle in `optical.w`, zero amplitude for water that has none.
        let swell = mat.swell(weather_scroll);
        let noise_indices = effective_noise_indices(&mat);
        let params = GpuWaterParams {
            timing: [
                time_secs,
                plane.kind as u8 as f32,
                mat.foam_strength,
                mat.ior,
            ],
            flow: [flow_dir[0], flow_dir[1], flow_dir[2], flow_speed],
            shallow: [
                mat.shallow_color[0],
                mat.shallow_color[1],
                mat.shallow_color[2],
                mat.fog_near,
            ],
            deep: [
                mat.deep_color[0],
                mat.deep_color[1],
                mat.deep_color[2],
                mat.fog_far,
            ],
            scroll: [scrolls.a[0], scrolls.a[1], scrolls.b[0], scrolls.b[1]],
            scroll_c: [
                scrolls.c[0],
                scrolls.c[1],
                mat.underwater_fog_near,
                mat.underwater_fog_far,
            ],
            tune: [
                mat.uv_scale_a,
                mat.uv_scale_b,
                mat.shoreline_width,
                mat.wave_amplitude * wind_wave_scale, // #2240 — WATR + shared wind
            ],
            misc: [
                mat.fresnel_f0,
                mat.wave_frequency, // #2240 — WATR-authored ripple rate, consumed by water.vert
                GpuWaterParams::pack_normal_index(mat.normal_map_index),
                mat.sun_specular_power,
            ],
            tint_reflect: [
                mat.reflection_tint[0],
                mat.reflection_tint[1],
                mat.reflection_tint[2],
                mat.reflectivity,
            ],
            noise_indices: [
                noise_indices[0],
                noise_indices[1],
                noise_indices[2],
                mat.opacity.to_bits(),
            ],
            detail: [
                mat.uv_scale_c,
                mat.noise_amplitude_scales[0],
                mat.noise_amplitude_scales[1],
                mat.noise_amplitude_scales[2],
            ],
            // `.y` carries Skyrim WATR.FNAM's Blend Normals gate; keeping it
            // in this existing vec4 preserves the fixed water UBO ABI.
            noise_falloff: [
                mat.noise_falloff,
                if mat.blend_normals { 1.0 } else { 0.0 },
                mat.roughness.clamp(0.0, 1.0),
                mat.specular_radius.max(0.0),
            ],
            normal_falloff: [
                mat.normal_falloff[0],
                mat.normal_falloff[1],
                mat.normal_falloff[2],
                pack_rain_controls(mat.rain_velocity, mat.rain_falloff, mat.rain_dampener),
            ],
            displacement: [
                mat.displacement[0],
                mat.displacement[1],
                mat.displacement[2],
                mat.rain_start_size.max(0.0),
            ],
            depth: mat.depth_weights,
            effects: [
                mat.effect_controls[0],
                mat.effect_controls[1],
                mat.effect_controls[2],
                mat.effect_controls[3] * mat.specular_magnitude,
            ],
            absorption: [
                mat.absorption_coefficients[0],
                mat.absorption_coefficients[1],
                mat.absorption_coefficients[2],
                precipitation
                    * if mat.rain_response.is_finite() {
                        mat.rain_response.clamp(0.0, 4.0)
                    } else {
                        1.0
                    },
            ],
            concentration: mat.concentration,
            ripple,
            underwater: [
                mat.underwater_color[0],
                mat.underwater_color[1],
                mat.underwater_color[2],
                mat.underwater_fog_amount,
            ],
            alpha: mat.alpha_controls,
            // z carries the optional mesh-water flow-map bindless index as
            // integer bits; w carries its authored tile scale. Cell WATR
            // surfaces upload the u32::MAX index and neutral scale.
            uv_offset: [
                mat.uv_offset[0],
                mat.uv_offset[1],
                f32::from_bits(mat.flow_map_index),
                mat.flowmap_scale,
            ],
            // x preserves FO4+/Creation-2 WATR `Depth Amount` independently
            // from the explicit fog ranges; y is the normal encoding; z is
            // the swell's open-water crest height and w its heading
            // (`atan2(dir.y, dir.x)`, radians), both zero without a swell.
            optical: [
                mat.depth_amount,
                f32::from(mat.normal_encoding as u8),
                swell.map_or(0.0, |swell| swell.amplitude),
                swell.map_or(0.0, |swell| swell.direction[1].atan2(swell.direction[0])),
            ],
            drift_ab: [offsets.a[0], offsets.a[1], offsets.b[0], offsets.b[1]],
            drift_c: [offsets.c[0], offsets.c[1], ripple_speeds[0], ripple_speeds[1]],
        };
        water_commands.push(WaterDrawCommand {
            mesh_handle: draw_commands[idx].mesh_handle,
            instance_index: idx as u32,
            params,
        });
        // Silence WaterKind-unused warning on builds where the
        // enum is only consumed by the f32 cast above.
        let _ = WaterKind::Calm;
    }
}
