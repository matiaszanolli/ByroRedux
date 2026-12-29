//! Scene / lighting / material / script-state commands.
//!
//! `light.dump`, `light.atten`, `door.teleport`, `script.activate`, `mat.list`, `mat.dump`, `mat.set`, `ragdoll`.

use super::shared::*;
use byroredux_core::ecs::components::hair::{HairClass, HairSignal};

/// Dump the active scene lighting resources — cell ambient / directional,
/// sky / sun, current game time. Companion to `tex.missing` for diagnosing
/// "scene is too dark" symptoms without grepping logs (#890 followup —
/// see Markarth investigation 2026-05-10). The output flags the
/// resource-not-present case explicitly so it's obvious whether the
/// engine is on the procedural fallback, a resolved WTHR / CLMT, or a
/// per-cell XCLL/LGTM override.
pub(crate) struct LightDumpCommand;
impl ConsoleCommand for LightDumpCommand {
    fn name(&self) -> &str {
        "light.dump"
    }
    fn description(&self) -> &str {
        "Dump active CellLightingRes + SkyParamsRes + GameTimeRes \
         (diagnoses 'scene is too dark' — see Markarth probe)"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let mut lines = Vec::new();

        // ── CellLightingRes ───────────────────────────────────────────
        match world.try_resource::<crate::components::CellLightingRes>() {
            Some(lit) => {
                lines.push("CellLightingRes:".to_string());
                lines.push(format!(
                    "  ambient            = [{:.3}, {:.3}, {:.3}]",
                    lit.ambient[0], lit.ambient[1], lit.ambient[2]
                ));
                lines.push(format!(
                    "  directional_color  = [{:.3}, {:.3}, {:.3}]",
                    lit.directional_color[0], lit.directional_color[1], lit.directional_color[2]
                ));
                lines.push(format!(
                    "  directional_dir    = [{:.3}, {:.3}, {:.3}]",
                    lit.directional_dir[0], lit.directional_dir[1], lit.directional_dir[2]
                ));
                lines.push(format!("  is_interior        = {}", lit.is_interior));
                lines.push(format!(
                    "  fog                = color=[{:.2}, {:.2}, {:.2}] near={:.1} far={:.1}",
                    lit.fog_color[0], lit.fog_color[1], lit.fog_color[2], lit.fog_near, lit.fog_far
                ));
                // Extended XCLL — surface presence so the user can tell
                // apart "engine fallback" / "LGTM template" / "explicit XCLL".
                lines.push("  XCLL extended:".to_string());
                lines.push(format!(
                    "    directional_fade    = {}",
                    fmt_opt_f32(lit.directional_fade)
                ));
                lines.push(format!(
                    "    fog_clip / fog_power= {} / {}",
                    fmt_opt_f32(lit.fog_clip),
                    fmt_opt_f32(lit.fog_power)
                ));
                lines.push(format!(
                    "    fog_far_color       = {}",
                    fmt_opt_rgb(lit.fog_far_color)
                ));
                lines.push(format!(
                    "    fog_max             = {}",
                    fmt_opt_f32(lit.fog_max)
                ));
                lines.push(format!(
                    "    light_fade_begin/end= {} / {}",
                    fmt_opt_f32(lit.light_fade_begin),
                    fmt_opt_f32(lit.light_fade_end)
                ));
                lines.push(format!(
                    "    directional_ambient = {}",
                    if lit.directional_ambient.is_some() {
                        "present (Skyrim+ 6-axis cube)"
                    } else {
                        "None"
                    }
                ));
                lines.push(format!(
                    "    specular            = color={} alpha={}",
                    fmt_opt_rgb(lit.specular_color),
                    fmt_opt_f32(lit.specular_alpha)
                ));
                lines.push(format!(
                    "    fresnel_power       = {}",
                    fmt_opt_f32(lit.fresnel_power)
                ));
                lines.push(format!(
                    "    LTMP inherits       = {}",
                    lit.inheritance_flags
                        .map(|flags| format!("0x{flags:08x} (resolved)"))
                        .unwrap_or_else(|| "None".to_string())
                ));
            }
            None => {
                lines.push("CellLightingRes: <not present — no cell loaded yet>".to_string());
            }
        }
        lines.push(String::new());

        // ── SkyParamsRes ──────────────────────────────────────────────
        match world.try_resource::<crate::components::SkyParamsRes>() {
            Some(sky) => {
                lines.push("SkyParamsRes:".to_string());
                lines.push(format!(
                    "  sun_direction      = [{:.3}, {:.3}, {:.3}]",
                    sky.sun_direction[0], sky.sun_direction[1], sky.sun_direction[2]
                ));
                lines.push(format!(
                    "  sun_color          = [{:.3}, {:.3}, {:.3}]",
                    sky.sun_color[0], sky.sun_color[1], sky.sun_color[2]
                ));
                lines.push(format!("  sun_intensity      = {:.3}", sky.sun_intensity));
                lines.push(format!("  sun_size           = {:.4}", sky.sun_size));
                lines.push(format!("  is_exterior        = {}", sky.is_exterior));
                lines.push(format!(
                    "  zenith             = [{:.3}, {:.3}, {:.3}]",
                    sky.zenith_color[0], sky.zenith_color[1], sky.zenith_color[2]
                ));
                lines.push(format!(
                    "  horizon            = [{:.3}, {:.3}, {:.3}]",
                    sky.horizon_color[0], sky.horizon_color[1], sky.horizon_color[2]
                ));
                lines.push(format!(
                    "  lower              = [{:.3}, {:.3}, {:.3}]",
                    sky.lower_color[0], sky.lower_color[1], sky.lower_color[2]
                ));
                lines.push(format!(
                    "  clouds (tile/tex)  = [{:.2}/{}] [{:.2}/{}] [{:.2}/{}] [{:.2}/{}]",
                    sky.cloud_tile_scale,
                    sky.cloud_texture_index,
                    sky.cloud_tile_scale_1,
                    sky.cloud_texture_index_1,
                    sky.cloud_tile_scale_2,
                    sky.cloud_texture_index_2,
                    sky.cloud_tile_scale_3,
                    sky.cloud_texture_index_3
                ));
                lines.push(format!(
                    "  sun_texture_index  = {} ({})",
                    sky.sun_texture_index,
                    if sky.sun_texture_index == 0 {
                        "procedural disc fallback"
                    } else {
                        "CLMT FNAM sprite"
                    }
                ));
                lines.push(format!(
                    "  cloud_coverage     = {:.3}  (weather grade below)",
                    sky.weather.cloud_coverage
                ));
                if let Some(base) = world.try_resource::<byroredux_scripting::ImageSpaceBase>() {
                    let grade = base.0;
                    lines.push(format!(
                        "  image_space_base   = sat={:.3} bri={:.3} con={:.3} tint={:.3}/{:.3}/{:.3} w={:.3}",
                        grade.saturation,
                        grade.brightness,
                        grade.contrast,
                        grade.tint_color[0],
                        grade.tint_color[1],
                        grade.tint_color[2],
                        grade.tint_color[3],
                    ));
                } else {
                    lines.push(
                        "  image_space_base   = <absent — identity grade>".to_string(),
                    );
                }
            }
            None => {
                lines.push("SkyParamsRes: <not present — no exterior cell loaded>".to_string());
            }
        }
        lines.push(String::new());

        // ── GameTimeRes ───────────────────────────────────────────────
        match world.try_resource::<crate::components::GameTimeRes>() {
            Some(gt) => {
                let h = gt.hour.rem_euclid(24.0);
                let hour_int = h.floor() as u32;
                let minute_int = ((h - h.floor()) * 60.0).floor() as u32;
                let suffix = if hour_int < 12 { "AM" } else { "PM" };
                let display_hour = match hour_int {
                    0 => 12,
                    1..=12 => hour_int,
                    _ => hour_int - 12,
                };
                lines.push("GameTimeRes:".to_string());
                lines.push(format!("  day           = {}", gt.day));
                lines.push(format!(
                    "  hour          = {:.3} ({}:{:02} {})",
                    gt.hour, display_hour, minute_int, suffix
                ));
                lines.push(format!(
                    "  time_scale    = {:.1}\u{00d7} game-sec/real-sec ({})",
                    gt.time_scale,
                    if gt.is_paused() { "paused" } else { "running" }
                ));
            }
            None => {
                lines.push("GameTimeRes: <not present>".to_string());
            }
        }

        // ── Live physical emitters ───────────────────────────────────
        // Copy the rows out before consulting GlobalTransform/Name/Parent so
        // the command never nests component-storage locks in an order that
        // differs from the scheduler's TypeId ordering contract.
        let mut emitters: Vec<(EntityId, LightSource)> = world
            .query::<LightSource>()
            .map(|q| q.iter().map(|(entity, light)| (entity, *light)).collect())
            .unwrap_or_default();
        emitters.sort_by_key(|(entity, _)| *entity);
        lines.push(String::new());
        lines.push(format!("LightSource emitters: {}", emitters.len()));
        for (entity, light) in emitters {
            let emitter = light.emitter;
            let rgb = emitter.radiant_intensity.get();
            let position = world
                .get::<GlobalTransform>(entity)
                .map(|transform| transform.translation)
                .unwrap_or(Vec3::ZERO);
            let name = resolve_entity_name(world, entity).unwrap_or_else(|| "-".into());

            // Cell-spawned NIF/LIGH emitters are children of the placement
            // root carrying FormIdComponent. Walk that short chain so the
            // dump names authored provenance rather than merely an ECS id.
            let mut cursor = entity;
            let mut source_form = None;
            for _ in 0..16 {
                if let Some(form) = world.get::<FormIdComponent>(cursor) {
                    source_form = Some(format!("{:?}", form.0));
                    break;
                }
                let Some(parent) = world.get::<Parent>(cursor) else {
                    break;
                };
                cursor = parent.0;
            }
            let provenance = source_form
                .map(|form| format!("esm-refr {form}"))
                .unwrap_or_else(|| "nif/synthetic (no FormId ancestor)".into());
            lines.push(format!(
                "  entity={entity} name={name:?} kind={:?} source={provenance}",
                emitter.kind
            ));
            lines.push(format!(
                "    position=[{:.2},{:.2},{:.2}] direction=[{:.4},{:.4},{:.4}]",
                position.x,
                position.y,
                position.z,
                emitter.direction[0],
                emitter.direction[1],
                emitter.direction[2],
            ));
            lines.push(format!(
                "    radiant=[{:.4},{:.4},{:.4}] dimmer={:.3} intensity={:.3} range_m={:.3} cone_cos={:.4}",
                rgb[0],
                rgb[1],
                rgb[2],
                light.dimmer,
                light.intensity,
                emitter.range.get(),
                emitter.outer_cone_cos,
            ));
            lines.push(format!(
                "    attenuation={:?} falloff={:.3} visibility=0x{:02x} legacy_flags=0x{:08x} shadow_flags=0x{:08x}",
                emitter.attenuation,
                emitter.falloff_exponent,
                emitter.visibility.bits(),
                light.flags,
                light.shadow_flags,
            ));
        }

        CommandOutput::lines(lines)
    }
}
/// `light.atten [knee <f>] [legacy on|off]` — live tuning of the
/// point/spot light attenuation model for the REND-#1451 controlled
/// bench. With no args, prints the current state plus the effective
/// brightness at the authored LIGH radius so the bench can be read
/// numerically as well as visually.
///
/// Mutates the `LightTuning` resource; the draw loop pushes it into the
/// renderer (`VulkanContext::light_atten_knee` / `light_atten_legacy`)
/// before the next `draw_frame`, so changes take effect within a frame
/// with no rebuild. Pair with `--bench-hold` + `byro-dbg`.
pub(crate) struct LightAttenCommand;
impl ConsoleCommand for LightAttenCommand {
    fn name(&self) -> &str {
        "light.atten"
    }
    fn description(&self) -> &str {
        "Tune point/spot attenuation live (REND-#1451): light.atten [knee <0..1>] [legacy on|off]"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use crate::components::LightTuning;

        if world.try_resource::<LightTuning>().is_none() {
            return CommandOutput::lines(vec![
                "light.atten: LightTuning resource not present (only available in a live render \
                 session, not the offline --cmd path)."
                    .to_string(),
            ]);
        }

        // Parse "knee <f>" / "legacy on|off" tokens. Unknown tokens are
        // reported rather than silently ignored.
        let mut errors: Vec<String> = Vec::new();
        let tokens: Vec<&str> = args.split_whitespace().collect();
        let mut i = 0;
        while i < tokens.len() {
            match tokens[i].to_ascii_lowercase().as_str() {
                "knee" => match tokens.get(i + 1).and_then(|s| s.parse::<f32>().ok()) {
                    Some(v) if (0.05..=1.0).contains(&v) => {
                        world_resource_set::<LightTuning>(world, |lt| lt.knee_frac = v);
                        i += 2;
                    }
                    _ => {
                        errors.push("knee expects a value in [0.05, 1.0]".to_string());
                        i += 2;
                    }
                },
                "legacy" => match tokens.get(i + 1).map(|s| s.to_ascii_lowercase()) {
                    Some(ref s) if s == "on" || s == "true" || s == "1" => {
                        world_resource_set::<LightTuning>(world, |lt| lt.legacy = true);
                        i += 2;
                    }
                    Some(ref s) if s == "off" || s == "false" || s == "0" => {
                        world_resource_set::<LightTuning>(world, |lt| lt.legacy = false);
                        i += 2;
                    }
                    _ => {
                        errors.push("legacy expects on|off".to_string());
                        i += 2;
                    }
                },
                other => {
                    errors.push(format!("unknown token `{other}`"));
                    i += 1;
                }
            }
        }

        // Read back the current (possibly updated) state and report.
        let (knee, legacy) = {
            let lt = world.try_resource::<LightTuning>().unwrap();
            (lt.knee_frac, lt.legacy)
        };

        let mut lines = Vec::new();
        for e in &errors {
            lines.push(format!("  ! {e}"));
        }
        lines.push("LightTuning (REND-#1451):".to_string());
        lines.push(format!(
            "  knee_frac = {knee:.3}  (authored radius = knee × cull radius)"
        ));
        lines.push(format!(
            "  legacy    = {}  ({})",
            legacy,
            if legacy {
                "pre-fix window-only — 75% at authored radius (the ring)"
            } else {
                "physical falloff × cull window"
            }
        ));

        // Effective brightness at the authored radius for the default
        // falloff shape — the headline number for the bench. Mirrors
        // `pointSpotAtten` in triangle.frag exactly.
        let ext = crate::render::lights::LIGHT_RANGE_EXTENSION;
        let shape = crate::render::lights::FALLOFF_EXPONENT_DEFAULT;
        let f_a = 1.0 / ext; // authored radius as a fraction of the cull radius
        let pct = if legacy {
            let w = (1.0 - f_a * f_a).clamp(0.0, 1.0);
            w.powf(shape)
        } else {
            let dn = f_a / knee;
            let phys = 1.0 / (1.0 + shape * dn * dn);
            // smoothstep(knee, 1.0, f_a)
            let t = ((f_a - knee) / (1.0 - knee)).clamp(0.0, 1.0);
            let cull = 1.0 - t * t * (3.0 - 2.0 * t);
            phys * cull
        };
        lines.push(format!(
            "  → atten at authored radius (shape {shape:.1}, ext {ext:.1}) = {:.0}%",
            pct * 100.0
        ));
        lines.push(
            "  usage: light.atten knee 0.4  |  light.atten legacy on  |  light.atten legacy off"
                .to_string(),
        );

        CommandOutput::lines(lines)
    }
}

/// `fog.haze` — inspect or retune the exterior haze floor (VLM-SH-010 / VLM-SH-011).
///
/// The floor is an engine-supplied minimum outdoor extinction that makes sunlight shafts read on clear
/// weather. `env.health` reports its live value; this command is how a capture compares floor-off and
/// floor-on, and how the owner tunes the default.
pub(crate) struct FogHazeCommand;

impl ConsoleCommand for FogHazeCommand {
    fn name(&self) -> &str {
        "fog.haze"
    }

    fn description(&self) -> &str {
        "Exterior haze floor: fog.haze | fog.haze off | fog.haze default | fog.haze <base_per_m> [horizon_gain]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use crate::fog::ExteriorHazeFloor;
        const USAGE: &str = "usage: fog.haze [off | default | <base_per_m 0..0.05> [horizon_gain 0..20]]";
        if world.try_resource::<ExteriorHazeFloor>().is_none() {
            return CommandOutput::error(
                "fog.haze: ExteriorHazeFloor resource not present (only in a live render session)",
            );
        }
        let tokens: Vec<&str> = args.split_whitespace().collect();
        let next = match tokens.as_slice() {
            [] => None,
            [one] if one.eq_ignore_ascii_case("off") => Some(ExteriorHazeFloor::OFF),
            [one] if one.eq_ignore_ascii_case("default") => Some(ExteriorHazeFloor::DEFAULT),
            [base] | [base, _] => {
                let Some(base) = base.parse::<f32>().ok().filter(|v| (0.0..=0.05).contains(v)) else {
                    return CommandOutput::error(USAGE);
                };
                let gain = match tokens.get(1) {
                    None => world.resource::<ExteriorHazeFloor>().horizon_gain,
                    Some(gain) => match gain.parse::<f32>().ok().filter(|v| (0.0..=20.0).contains(v)) {
                        Some(gain) => gain,
                        None => return CommandOutput::error(USAGE),
                    },
                };
                Some(ExteriorHazeFloor { base_per_meter: base, horizon_gain: gain })
            }
            _ => return CommandOutput::error(USAGE),
        };
        if let Some(next) = next {
            world_resource_set::<ExteriorHazeFloor>(world, |floor| *floor = next);
        }
        let floor = *world.resource::<ExteriorHazeFloor>();
        CommandOutput::lines(vec![format!(
            "fog.haze: base={:.6}/m horizon_gain={:.2} live={:.6}/m (exterior only; `env.health` shows it applied)",
            floor.base_per_meter,
            floor.horizon_gain,
            crate::render::exterior_haze_floor_now(world),
        )])
    }
}

/// `sky.cloud_type` — inspect or override the cloud type (PRD cloud-styles §3.1).
///
/// The weather chooses the type (`env_translate::cloud_type_from_weather`). This command draws the deck
/// at a type of the caller's choosing instead, so a capture can show stratus (0), stratocumulus (0.5)
/// and cumulus (1) under the same coverage, wind and light: the capture sheet of Phase 1's exit.
pub(crate) struct CloudTypeCommand;

impl ConsoleCommand for CloudTypeCommand {
    fn name(&self) -> &str {
        "sky.cloud_type"
    }

    fn description(&self) -> &str {
        "Cloud type override: sky.cloud_type | sky.cloud_type off | sky.cloud_type <0 stratus .. 0.5 stratocumulus .. 1 cumulus>"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use crate::components::{CloudSimState, SkyParamsRes};
        const USAGE: &str = "usage: sky.cloud_type [off | <type 0..1>]";
        if world.try_resource::<CloudSimState>().is_none() {
            return CommandOutput::error(
                "sky.cloud_type: CloudSimState resource not present (only in a live render session)",
            );
        }
        let tokens: Vec<&str> = args.split_whitespace().collect();
        let next = match tokens.as_slice() {
            [] => None,
            [one] if one.eq_ignore_ascii_case("off") => Some(None),
            [value] => match value.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)) {
                Some(value) => Some(Some(value)),
                None => return CommandOutput::error(USAGE),
            },
            _ => return CommandOutput::error(USAGE),
        };
        if let Some(next) = next {
            world_resource_set::<CloudSimState>(world, |sim| sim.cloud_type_override = next);
        }
        // Copy the weather fields we need out of the resource guard before it
        // drops, so we can print them without borrowing restrictions.
        let weather_copy = world.try_resource::<SkyParamsRes>().map(|w| {
            (
                w.weather.cloud_coverage,
                w.weather.cloud_type,
                w.weather.anvil,
                w.weather.zone_coverage,
                w.weather.zone_cloud_type,
                w.weather.zone_anvil,
                w.weather.zone_matched,
                w.weather.precipitation,
                w.weather.thunder_frequency,
                w.weather.wind_speed,
            )
        });
        let chosen = weather_copy.map(|w| w.1);
        let line = |chosen: Option<f32>| match (world.resource::<CloudSimState>().cloud_type_override, chosen) {
            (Some(forced), Some(chosen)) => {
                format!("sky.cloud_type: {forced:.3} forced (the weather chose {chosen:.3})")
            }
            (Some(forced), None) => format!("sky.cloud_type: {forced:.3} forced (no exterior weather loaded)"),
            (None, Some(chosen)) => format!("sky.cloud_type: {chosen:.3} chosen by the weather (no override)"),
            (None, None) => "sky.cloud_type: no override, and no exterior weather loaded".to_string(),
        };
        let mut lines = vec![line(chosen)];
        if let Some((coverage, cloud_type, anvil, zone_cov, zone_type, zone_anvil, zone_matched, precipitation, thunder, wind)) = weather_copy
        {
            lines.push(format!(
                "  coverage={:.3} type={:.3} anvil={:.3}",
                coverage, cloud_type, anvil
            ));
            if zone_matched {
                lines.push(format!(
                    "  zone coverage={:.3} type={:.3} anvil={:.3}",
                    zone_cov, zone_type, zone_anvil
                ));
            } else {
                lines.push("  zone: no profile matched (default)".to_string());
            }
            lines.push(format!(
                "  precipitation=[{:.3},{:.3}] thunder={:.3} wind_speed={:.3}",
                precipitation[0], precipitation[1], thunder, wind
            ));
        }
        CommandOutput::lines(lines)
    }
}

/// `exposure [auto|fixed [<val>]|ev <stops>|speed <sec>]` — Stage 1
/// (RENDERING-PLAN.md) live control of the color-pipeline exposure, for the
/// controlled bench and A/B captures. With no args, prints the current
/// state.
///
/// Mutates the `ExposureTuning` resource; the draw loop pushes it into the
/// renderer before the next `draw_frame`, so changes land within a frame.
/// Pair with `--bench-hold` + `byro-dbg`.
pub(crate) struct ExposureCommand;
impl ConsoleCommand for ExposureCommand {
    fn name(&self) -> &str {
        "exposure"
    }
    fn description(&self) -> &str {
        "Color-pipeline exposure (Stage 1): exposure [auto|fixed [<val>]|ev <stops>|speed <sec>]"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use crate::components::ExposureTuning;

        if world.try_resource::<ExposureTuning>().is_none() {
            return CommandOutput::lines(vec![
                "exposure: ExposureTuning resource not present (only available in a live render \
                 session, not the offline --cmd path)."
                    .to_string(),
            ]);
        }

        let mut errors: Vec<String> = Vec::new();
        let tokens: Vec<&str> = args.split_whitespace().collect();
        let mut i = 0;
        while i < tokens.len() {
            match tokens[i].to_ascii_lowercase().as_str() {
                "auto" => {
                    world_resource_set::<ExposureTuning>(world, |e| e.auto = true);
                    i += 1;
                }
                "fixed" => {
                    // `fixed` alone keeps the current fixed value; `fixed
                    // <val>` sets it. The [0.05, 8.0] window guards typos
                    // while spanning the whole useful range.
                    match tokens.get(i + 1).and_then(|s| s.parse::<f32>().ok()) {
                        Some(v) if (0.05..=8.0).contains(&v) => {
                            world_resource_set::<ExposureTuning>(world, |e| {
                                e.auto = false;
                                e.fixed_exposure = v;
                            });
                            i += 2;
                        }
                        _ if tokens.get(i + 1).is_none() => {
                            world_resource_set::<ExposureTuning>(world, |e| e.auto = false);
                            i += 1;
                        }
                        _ => {
                            errors.push("fixed expects a value in [0.05, 8.0]".to_string());
                            i += 2;
                        }
                    }
                }
                "ev" => match tokens.get(i + 1).and_then(|s| s.parse::<f32>().ok()) {
                    Some(v) if (-6.0..=6.0).contains(&v) => {
                        world_resource_set::<ExposureTuning>(world, |e| {
                            e.compensation_stops = v;
                        });
                        i += 2;
                    }
                    _ => {
                        errors.push("ev expects a compensation in stops, [-6.0, 6.0]".to_string());
                        i += 2;
                    }
                },
                "speed" => match tokens.get(i + 1).and_then(|s| s.parse::<f32>().ok()) {
                    Some(v) if (0.0..=5.0).contains(&v) => {
                        world_resource_set::<ExposureTuning>(world, |e| {
                            e.adaptation_seconds = v;
                        });
                        i += 2;
                    }
                    _ => {
                        errors.push("speed expects seconds in [0.0, 5.0]".to_string());
                        i += 2;
                    }
                },
                other => {
                    errors.push(format!("unknown token `{other}`"));
                    i += 1;
                }
            }
        }

        let (auto, fixed, ev, speed) = {
            let e = world.try_resource::<ExposureTuning>().unwrap();
            (
                e.auto,
                e.fixed_exposure,
                e.compensation_stops,
                e.adaptation_seconds,
            )
        };

        let mut lines = Vec::new();
        for e in &errors {
            lines.push(format!("  ! {e}"));
        }
        lines.push("ExposureTuning (Stage 1, RENDERING-PLAN.md):".to_string());
        lines.push(format!(
            "  mode    = {}  ({})",
            if auto { "auto" } else { "fixed" },
            if auto {
                "EV100 = log2(L·8), exposure = 1.2·2^-EV100 (Frostbite 5.6)"
            } else {
                "fixed constant"
            }
        ));
        lines.push(format!("  fixed   = {fixed:.3}  (used in fixed mode)"));
        lines.push(format!("  ev comp = {ev:+.2} stops  (positive = darker; auto mode)"));
        lines.push(format!(
            "  speed   = {speed:.2} s  (adaptation time constant; 0 = snap)"
        ));
        lines.push(format!(
            "  envelope= [{:.4}, {:.4}]  (auto meter clamp; ev biases past it, fixed bypasses)",
            byroredux_renderer::vulkan::exposure::MIN_AUTO_EXPOSURE,
            byroredux_renderer::vulkan::exposure::MAX_AUTO_EXPOSURE,
        ));
        lines.push(
            "  usage: exposure auto | exposure fixed 1.2 | exposure ev +0.5 | exposure speed 0.3"
                .to_string(),
        );

        CommandOutput::lines(lines)
    }
}

/// `tonemap [aces|agx]` — Stage 1 display-transform selection for the
/// presentation pass. No args prints the current operator.
pub(crate) struct TonemapCommand;
impl ConsoleCommand for TonemapCommand {
    fn name(&self) -> &str {
        "tonemap"
    }
    fn description(&self) -> &str {
        "Display transform (Stage 1): tonemap [aces|agx]"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use crate::components::ExposureTuning;

        if world.try_resource::<ExposureTuning>().is_none() {
            return CommandOutput::lines(vec![
                "tonemap: ExposureTuning resource not present (only available in a live render \
                 session, not the offline --cmd path)."
                    .to_string(),
            ]);
        }

        let mut error = None;
        match args.split_whitespace().next() {
            None => {}
            Some("aces") => {
                world_resource_set::<ExposureTuning>(world, |e| e.agx = false);
            }
            Some("agx") => {
                world_resource_set::<ExposureTuning>(world, |e| e.agx = true);
            }
            Some(other) => {
                error = Some(format!("unknown operator `{other}`; expected aces or agx"));
            }
        }

        let agx = world.try_resource::<ExposureTuning>().unwrap().agx;
        let mut lines = Vec::new();
        if let Some(error) = error {
            lines.push(format!("  ! {error}"));
        }
        lines.push(format!(
            "tonemap = {}  ({})",
            if agx { "agx" } else { "aces" },
            if agx {
                "Minimal AgX (Wrensch 2023, MIT) — desaturating highlights"
            } else {
                "Narkowicz ACES fit — historical default"
            }
        ));
        lines.push("  usage: tonemap aces | tonemap agx".to_string());

        CommandOutput::lines(lines)
    }
}

/// `door.teleport <entity_id>` — fire a cell transition through a
/// door's XTEL destination.
///
/// Pipeline:
///   1. Read [`DoorTeleport`] on the entity → destination form-id +
///      Bethesda-Z-up position / rotation.
///   2. Resolve form-id → parent cell via [`LoadedCellIndex`].
///   3. Queue a [`PendingCellTransition`] for the main loop to consume
///      next frame. The orchestrator unloads the current cell, loads
///      the destination, and repositions the camera.
///
/// The queueing pattern works around the console-command system's
/// `&World`-only access — actual cell load/unload requires `&mut
/// World + &mut VulkanContext` which only the main loop has. The
/// deferred resource is consumed by `step_cell_transition` in
/// `main.rs`.
///
/// Stage 3a scope: interior-cell destinations are wired end-to-end.
/// Exterior destinations queue the request but the orchestrator
/// returns `NotImplemented` (Stage 3b will spin up the streaming
/// state). Either way the command reports its findings.
///
/// Natural usage:
///   1. `cargo run -- --esm FalloutNV.esm --cell GSDocMitchellHouse --bsa "Fallout - Meshes.bsa" --textures-bsa "Fallout - Textures.bsa" --bench-hold`
///   2. `byro-dbg` → `entities DoorTeleport` lists plumbed doors
///   3. `door.teleport <id>` on the back door (links to another interior cell)
///   4. Expect: scene re-loads, camera lands at the destination spawn point.
pub(crate) struct DoorTeleportCommand;
impl ConsoleCommand for DoorTeleportCommand {
    fn name(&self) -> &str {
        "door.teleport"
    }
    fn description(&self) -> &str {
        "Inspect a door's XTEL destination (usage: door.teleport <entity_id>)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let trimmed = args.trim();
        let Ok(entity_id) = trimmed.parse::<EntityId>() else {
            return CommandOutput::line(format!(
                "door.teleport: failed to parse entity id from `{trimmed}` — \
                 usage: door.teleport <entity_id>"
            ));
        };

        // 1. Look up the DoorTeleport component on the target entity.
        let door = world
            .query::<DoorTeleport>()
            .and_then(|q| q.get(entity_id).copied());
        let Some(door) = door else {
            return CommandOutput::line(format!(
                "Entity {entity_id} has no DoorTeleport component — \
                 either it's not a door REFR, or the cell wasn't loaded \
                 from an ESM that authored XTEL on it"
            ));
        };

        let mut lines = vec![
            format!("Door {entity_id} teleport payload:"),
            format!("  destination FormID: {:08X}", door.destination_form_id),
            format!(
                "  destination position (Z-up): ({:.2}, {:.2}, {:.2})",
                door.position_zup[0], door.position_zup[1], door.position_zup[2]
            ),
            format!(
                "  destination rotation (rad):  ({:.4}, {:.4}, {:.4})",
                door.rotation_zup[0], door.rotation_zup[1], door.rotation_zup[2]
            ),
        ];

        // Resolve + queue through the same canonical path normal E-key
        // interaction uses. The command remains a diagnostic frontend, not a
        // second transition implementation that can drift from gameplay.
        match crate::cell_loader::queue_door_transition(world, entity_id) {
            Ok(queued) => {
                lines.push(format!("  destination cell: {}", queued.destination_label));
                lines.push(
                    "  queued: transition will fire on the next frame's main loop tick".into(),
                );
            }
            Err(error) => lines.push(format!("  transition not queued: {error}")),
        }
        CommandOutput::lines(lines)
    }
}
/// `door.list [radius=2000]` — every loaded door with an XTEL destination near
/// the camera, nearest first, with the cell it leads to. Read-only: unlike
/// `door.teleport` it queues nothing, so a harness can pick the door that
/// leads where it wants (the partner of a given interior's exit door) instead
/// of taking whichever one the camera ray happens to hit.
pub(crate) struct DoorListCommand;
impl ConsoleCommand for DoorListCommand {
    fn name(&self) -> &str {
        "door.list"
    }
    fn description(&self) -> &str {
        "List loaded teleport doors near the camera with their destination cell (usage: door.list [radius=2000])"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let radius: f32 = args.trim().parse().unwrap_or(2000.0);
        let Some(cam_entity) = world.try_resource::<ActiveCamera>().map(|a| a.0) else {
            return CommandOutput::line("ActiveCamera resource not present");
        };
        let Some(cam_pos) = world
            .query::<Transform>()
            .and_then(|q| q.get(cam_entity).map(|t| t.translation))
        else {
            return CommandOutput::line(format!("Camera entity {cam_entity} has no Transform"));
        };
        let mut hits: Vec<(f32, EntityId, u32)> = Vec::new();
        if let (Some(doors), Some(gts)) = (
            world.query::<DoorTeleport>(),
            world.query::<GlobalTransform>(),
        ) {
            for (entity, door) in doors.iter() {
                let Some(gt) = gts.get(entity) else { continue };
                let dist = (gt.translation - cam_pos).length();
                if dist <= radius {
                    hits.push((dist, entity, door.destination_form_id));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut lines = vec![format!(
            "{} doors within {radius:.0} units of the camera:",
            hits.len()
        )];
        for (dist, entity, form_id) in hits.iter().take(60) {
            let label = crate::cell_loader::destination_cell_label(world, *form_id)
                .unwrap_or_else(|| "destination not in the loaded plugin set".into());
            lines.push(format!(
                "{dist:>8.1}  door {entity:>6}  -> {form_id:08X}  {label}"
            ));
        }
        CommandOutput::lines(lines)
    }
}

/// XCT-RPT-001 / XCT-RPT-002 (#6852, #6854) — `actor.where <entity|0xREFR>`:
/// where an actor is now and its cross-cell travel state (PRD §3): `routing
/// via door entity <id> toward <cell>`, `offscreen, arrives at day <d>
/// <hh:mm> in <cell>`, `unroutable <reason>`, or `in <cell>` / `not loaded, in
/// <cell>` (Arrived, or never moved), with its pose. A FormID answers even
/// while the actor is not loaded. `actor.where --census` lists every actor the
/// ledger or the router knows, with its home cell, current cell and state.
pub(crate) struct ActorWhereCommand;
impl ConsoleCommand for ActorWhereCommand {
    fn name(&self) -> &str {
        "actor.where"
    }
    fn description(&self) -> &str {
        "Where an actor is now and its cross-cell travel state (usage: actor.where <entity|0xREFR> | actor.where --census)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let token = args.trim();
        let Some(index) = world
            .try_resource::<crate::cell_loader::LoadedCellIndex>()
            .map(|index| std::sync::Arc::clone(&index.0))
        else {
            return CommandOutput::error("actor.where: no load order");
        };
        if token == "--census" {
            return actor_where_census(world, &index);
        }
        let form = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok());
        let form = match form {
            Some(form) => form,
            None => {
                let entity = match super::shared::resolve_console_entity(world, token) {
                    Ok(entity) => entity,
                    Err(error) => return CommandOutput::error(format!("actor.where: {error}")),
                };
                match crate::cell_loader::relocated::local_form(world, entity) {
                    Some(form) => form,
                    None => return CommandOutput::error("actor.where: the entity is no placed reference"),
                }
            }
        };
        CommandOutput::line(actor_where_line(world, &index, form))
    }
}

/// The game time `hours` (since day 0) as `day <d> <hh:mm>`.
fn game_time_label(hours: f64) -> String {
    let day = (hours / 24.0).floor();
    let minutes = ((hours - day * 24.0) * 60.0).round() as i64;
    format!("day {day} {:02}:{:02}", minutes / 60, minutes % 60)
}

/// One actor's `actor.where` state and cell.
fn actor_where_state(world: &World, index: &byroredux_plugin::esm::records::EsmIndex, form: u32) -> (String, String) {
    use crate::cell_loader::relocated;
    let cell = relocated::current_cell(world, index, form).map_or_else(|| "an unknown cell".to_string(), |cell| format!("{cell:?}"));
    let offscreen = world
        .try_resource::<byroredux_scripting::ActorRelocations>()
        .and_then(|ledger| {
            ledger.journey(form).map(|journey| {
                format!(
                    "offscreen, arrives at {} in {:?}",
                    game_time_label(journey.arrives_at_hours),
                    journey.arrival.cell,
                )
            })
        });
    if let Some(state) = offscreen {
        return (state, cell);
    }
    let live = relocated::live_body(world, form);
    if let Some(hop) = live.and_then(|entity| world.get::<relocated::CrossSpaceHop>(entity)) {
        return (format!("routing via door entity {} toward {:?}", hop.door, hop.placement.cell), cell);
    }
    if let Some(reason) = world.try_resource::<relocated::TravelReports>().and_then(|reports| reports.0.get(&form).copied()) {
        return (format!("unroutable {reason}, in"), cell);
    }
    (if live.is_some() { "in".to_string() } else { "not loaded, in".to_string() }, cell)
}

#[cfg(test)]
#[test]
fn actor_where_can_read_a_live_hop_after_the_travel_lock_order() {
    use crate::cell_loader::relocated::CrossSpaceHop;
    use byroredux_core::ecs::components::CellRoot;
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_plugin::esm::records::EsmIndex;
    use byroredux_scripting::{ActorRelocations, CreatedCell, CreatedPlacement};

    let mut world = World::new();
    let door = world.spawn();
    let actor = world.spawn();
    let form = 0x1234;
    let mut pool = FormIdPool::new();
    let id = pool.intern(FormIdPair {
        plugin: PluginId::from_filename("FalloutNV.esm"),
        local: LocalFormId(form),
    });
    world.insert_resource(pool);
    world.insert_resource(ActorRelocations::default());
    world.insert(actor, FormIdComponent(id));
    world.insert(actor, CellRoot(door));
    world.insert(
        actor,
        CrossSpaceHop {
            door,
            placement: CreatedPlacement {
                cell: CreatedCell::Interior { editor_id: "Store".into() },
                position_zup: [0.0; 3],
                rotation_zup: [0.0; 3],
            },
            target: 0x789,
        },
    );
    // Travel routes through the relocation ledger while holding the hop query.
    {
        let _hops = world.query::<CrossSpaceHop>().unwrap();
        let _ledger = world.resource::<ActorRelocations>();
    }
    let (state, _) = actor_where_state(&world, &EsmIndex::default(), form);
    assert!(state.starts_with(&format!("routing via door entity {door}")));
}

fn actor_where_line(world: &World, index: &byroredux_plugin::esm::records::EsmIndex, form: u32) -> String {
    use crate::cell_loader::relocated;
    let (state, cell) = actor_where_state(world, index, form);
    let moved = world
        .try_resource::<byroredux_scripting::ActorRelocations>()
        .is_some_and(|ledger| ledger.placement(form).is_some());
    let pose = match relocated::live_body(world, form).and_then(|entity| world.get::<GlobalTransform>(entity)) {
        Some(t) => Some(t.translation),
        None => relocated::current_placement(world, index, form)
            .map(|p| Vec3::from(byroredux_core::math::coord::zup_to_yup_pos(p.position_zup))),
    }
    .map(|t| format!(" at ({:.0}, {:.0}, {:.0})", t.x, t.y, t.z))
    .unwrap_or_default();
    format!("actor {form:08X}: {state} {cell}{pose}{}", if moved { " (moved from its home cell)" } else { "" })
}

/// XCT-RPT-002 — every actor the ledger or the router knows: moved, on a
/// journey, or unroutable, with a tally the §8 sweep reads.
fn actor_where_census(world: &World, index: &byroredux_plugin::esm::records::EsmIndex) -> CommandOutput {
    let mut forms: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    if let Some(ledger) = world.try_resource::<byroredux_scripting::ActorRelocations>() {
        forms.extend(ledger.iter().map(|(actor, _)| actor));
        forms.extend(ledger.journeys().map(|(actor, _)| actor));
    }
    if let Some(reports) = world.try_resource::<crate::cell_loader::relocated::TravelReports>() {
        forms.extend(reports.0.keys().copied());
    }
    let mut lines = Vec::with_capacity(forms.len() + 1);
    let (mut arrived, mut offscreen, mut routing) = (0usize, 0usize, 0usize);
    let mut unroutable: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for form in forms {
        let home = index
            .cells
            .locate_refr(form)
            .map_or_else(|| "no cell".to_string(), |(cell, _)| format!("{:?}", cell.to_owned()));
        let (state, cell) = actor_where_state(world, index, form);
        if let Some(reason) = state.strip_prefix("unroutable ") {
            *unroutable.entry(reason.trim_end_matches(", in").to_string()).or_default() += 1;
        } else if state.starts_with("offscreen") {
            offscreen += 1;
        } else if state.starts_with("routing") {
            routing += 1;
        } else {
            arrived += 1;
        }
        lines.push(format!("actor {form:08X}: home {home} | {state} {cell}"));
    }
    let reasons = unroutable.iter().map(|(reason, n)| format!("{reason}: {n}")).collect::<Vec<_>>().join("; ");
    lines.insert(
        0,
        format!(
            "census: {} actors — arrived {arrived}, offscreen {offscreen}, routing {routing}, unroutable {}{}",
            lines.len(),
            unroutable.values().sum::<usize>(),
            if reasons.is_empty() { String::new() } else { format!(" ({reasons})") }
        ),
    );
    CommandOutput::lines(lines)
}

/// Where `xct.sweep` sends a placed actor: the first reference outside `home`
/// that one of its packages names. The packages are the ones spawn installs
/// from, the `DPLT` default list beneath the `PKID` stack included (#7734).
fn cross_space_target(
    index: &byroredux_plugin::esm::records::EsmIndex,
    npc: &byroredux_plugin::esm::records::NpcRecord,
    home: &byroredux_plugin::esm::cell::SpaceKey,
) -> Option<u32> {
    byroredux_plugin::equip::ResolvedNpc::resolve(npc, index)
        .package_candidates(index)
        .iter()
        .filter_map(|package| index.packages.get(package))
        .filter_map(|package| package.location_reference())
        .find(|target| index.cells.space_of_refr(*target).is_some_and(|there| there != *home))
}

/// PRD scenario 4 (#6854) — `xct.sweep [limit]`: start, offscreen, the first
/// cross-space package of every placed actor that has one (the §8 census
/// population, at most `limit` actors), from where the actor stands, at the
/// engine's walk speed; an actor that cannot route is recorded **Unroutable**
/// with its reason. Actors with a body are left to their own packages.
/// `docs/smoke-tests/xct-census.sh` then advances the clock and reads
/// `actor.where --census`.
pub(crate) struct XctSweepCommand;
impl ConsoleCommand for XctSweepCommand {
    fn name(&self) -> &str {
        "xct.sweep"
    }
    fn description(&self) -> &str {
        "Send every unloaded actor with a cross-space package on its way, offscreen (usage: xct.sweep [limit])"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use crate::cell_loader::relocated;
        let limit = args.trim().parse::<usize>().unwrap_or(usize::MAX);
        let Some(index) = world
            .try_resource::<crate::cell_loader::LoadedCellIndex>()
            .map(|index| std::sync::Arc::clone(&index.0))
        else {
            return CommandOutput::error("xct.sweep: no load order");
        };
        let cells = &index.cells;
        let (mut swept, mut departed, mut loaded) = (0usize, 0usize, 0usize);
        let mut reasons: std::collections::BTreeMap<&'static str, usize> = std::collections::BTreeMap::new();
        let speed = crate::components::WalkSpeed::or_default(None);
        for &(reference, base) in &index.placement_facts().actors {
            if swept >= limit {
                break;
            }
            let Some(npc) = index.npcs.get(&base).or_else(|| index.creatures.get(&base)) else {
                continue;
            };
            let Some(home) = cells.space_of_refr(reference) else { continue };
            let Some(target) = cross_space_target(&index, npc, &home) else {
                continue;
            };
            if relocated::has_live_entity(world, reference) {
                loaded += 1;
                continue;
            }
            swept += 1;
            let outcome = if !cells.locate_refr(reference).is_some_and(|(_, placed)| placed.is_persistent()) {
                Err("not persistent")
            } else {
                match relocated::current_placement(world, &index, reference) {
                    Some(from) => relocated::depart(world, reference, from, target, speed),
                    None => Err("its home is not in the load order"),
                }
            };
            match outcome {
                Ok(()) => departed += 1,
                Err(reason) => {
                    relocated::report(world, reference, Some(reason));
                    *reasons.entry(reason).or_default() += 1;
                }
            }
        }
        let reasons = reasons.iter().map(|(reason, n)| format!("{reason}: {n}")).collect::<Vec<_>>().join("; ");
        CommandOutput::line(format!(
            "xct.sweep: {swept} actor(s) swept, {departed} on their way, {} unroutable{}; {loaded} loaded actor(s) left to their packages",
            swept - departed,
            if reasons.is_empty() { String::new() } else { format!(" ({reasons})") }
        ))
    }
}

/// `nav.path <from> <to>` — the navmesh route the AI movers would take between
/// two references (entity or `0xREFR`): the resident tile and triangle each
/// lands on and the path's waypoint count, or why there is none
/// ([NAVM Pathfinding §4]).
pub(crate) struct NavPathCommand;
impl ConsoleCommand for NavPathCommand {
    fn name(&self) -> &str {
        "nav.path"
    }
    fn description(&self) -> &str {
        "The navmesh route between two references: where each lands and the waypoint count (usage: nav.path <entity|0xREFR> <entity|0xREFR>)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut parts = args.split_whitespace();
        let (Some(from), Some(to)) = (parts.next(), parts.next()) else {
            return CommandOutput::error("usage: nav.path <entity|0xREFR> <entity|0xREFR>");
        };
        let position = |token: &str| -> Result<Vec3, String> {
            let entity = super::shared::resolve_console_entity(world, token)?;
            world
                .get::<GlobalTransform>(entity)
                .map(|t| t.translation)
                .ok_or_else(|| format!("entity {entity} has no position"))
        };
        let (from, to) = match (position(from), position(to)) {
            (Ok(from), Ok(to)) => (from, to),
            (Err(error), _) | (_, Err(error)) => return CommandOutput::error(format!("nav.path: {error}")),
        };
        let Some(tiles) = world.query::<crate::components::NavmeshTile>() else {
            return CommandOutput::line("nav.path: no navmesh tile storage");
        };
        let probe = crate::systems::navmesh_path::probe_path(&tiles, from, to);
        let land = |at: Option<(u32, usize)>| {
            at.map_or_else(|| "on no resident tile".to_string(), |(navm, tri)| format!("on NAVM {navm:08X} triangle {tri}"))
        };
        CommandOutput::line(format!(
            "from ({:.0}, {:.0}, {:.0}) {} to ({:.0}, {:.0}, {:.0}) {}; {} resident tile(s); {}",
            from.x,
            from.y,
            from.z,
            land(probe.start),
            to.x,
            to.y,
            to.z,
            land(probe.goal),
            probe.resident_tiles,
            probe.waypoints.map_or_else(|| "no path".to_string(), |n| format!("{n} waypoint(s)"))
        ))
    }
}

/// `script.activate <entity_id>` — M47.0 Phase 4 emit site for
/// [`ActivateEvent`].
///
/// Inserts an `ActivateEvent { activator: player }` marker component
/// on the named entity. Consumed by every script that handles
/// `OnActivate` — today, the [`papyrus_demo::rumble_on_activate_system`]
/// is the canonical consumer, but downstream M47.0 demos
/// (quest_advance, mg07_door, …) drain the same marker.
///
/// This command is the diagnostic frontend for the same canonical
/// `ActivateEvent` consumed by normal E-key interaction.
///
/// Usage: `script.activate <entity_id>` — entity_id matches what
/// `entities` / `prid` print.
///
/// The `activator` field on the inserted marker is filled with the
/// [`PlayerEntity`] resource when present (so scripts that gate on
/// "activator == player" still match), or `EntityId(0)` as a benign
/// fallback when no PlayerEntity has been inserted (test fixtures).
///
/// [`ActivateEvent`]: byroredux_scripting::ActivateEvent
/// [`papyrus_demo::rumble_on_activate_system`]: byroredux_scripting::papyrus_demo::rumble_on_activate_system
pub(crate) struct ScriptActivateCommand;
impl ConsoleCommand for ScriptActivateCommand {
    fn name(&self) -> &str {
        "script.activate"
    }
    fn description(&self) -> &str {
        "Emit ActivateEvent on an entity (usage: script.activate <entity_id | 0xREFR>)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        // An entity id, or a placed reference by its FormID (`0x00103E55`), resolved to its live entity.
        let entity_id = match super::shared::resolve_console_entity(world, args.trim()) {
            Ok(entity) => entity,
            Err(error) => {
                return CommandOutput::line(format!(
                    "script.activate: {error} — usage: script.activate <entity_id | 0xREFR>"
                ));
            }
        };

        let activator = match crate::interaction::emit_activate_event(world, entity_id) {
            Ok(activator) => activator,
            Err(error) => {
                return CommandOutput::line(format!("script.activate: {error}"));
            }
        };

        CommandOutput::line(format!(
            "script.activate: ActivateEvent emitted on entity {entity_id} (activator = {activator})"
        ))
    }
}
/// `mat.list [limit]` — tabulate entities carrying a [`Material`], with the
/// RT-relevant scalars at a glance. The companion to `mat.set`: it gives
/// you the entity ids to sweep. Built for the Cornell-box harness
/// (`--cornell`, see [`crate::cornell`]) but works on any loaded scene.
pub(crate) struct MatListCommand;
impl ConsoleCommand for MatListCommand {
    fn name(&self) -> &str {
        "mat.list"
    }
    fn description(&self) -> &str {
        "List entities with a Material + their PBR scalars; optional row limit"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let limit = if args.trim().is_empty() {
            usize::MAX
        } else {
            match args.trim().parse::<usize>() {
                Ok(limit) if limit > 0 => limit,
                _ => return CommandOutput::line("usage: mat.list [positive-limit]"),
            }
        };
        // #3648 SIBLING — snapshot into owned rows so the `Material` query
        // guard is released before the `resolve_entity_name` calls below.
        // Borrowing `&Material` out of `q` kept it live across `Name` ->
        // `StringPool`, recording `Material -> StringPool` against
        // `studio_host::snapshot`'s `StringPool -> Material`.
        let Some(rows) = world.query::<Material>().map(|q| {
            let mut rows: Vec<(EntityId, Material)> =
                q.iter().map(|(e, m)| (e, m.clone())).collect();
            rows.sort_by_key(|(e, _)| *e);
            rows
        }) else {
            return CommandOutput::line("No Material components in the world.");
        };
        if rows.is_empty() {
            return CommandOutput::line("No Material components in the world.");
        }
        let mut lines = vec![format!(
            "{:>5}  {:<20} {:>5} {:>5} {:>5} {:>5} {:>4}  {:<14}",
            "id", "name", "metal", "rough", "alpha", "emul", "kind", "diffuse(rgb)"
        )];
        for (e, m) in rows.iter().take(limit) {
            let e = *e;
            let name = resolve_entity_name(world, e).unwrap_or_else(|| "-".to_string());
            let name: String = name.chars().take(20).collect();
            lines.push(format!(
                "{:>5}  {:<20} {:>5.2} {:>5.2} {:>5.2} {:>5.2} {:>4}  {:.2},{:.2},{:.2}",
                e,
                name,
                m.metalness,
                m.roughness,
                m.alpha,
                m.emissive_mult,
                m.material_kind,
                m.diffuse_color[0],
                m.diffuse_color[1],
                m.diffuse_color[2],
            ));
        }
        CommandOutput::lines(lines)
    }
}

/// `mat.dump <entity|.>` — lossless material/texture inspection at the ECS
/// → renderer boundary. Unlike `mat.list`, this includes the packed shading
/// flags and every canonical texture role with its final path, provenance,
/// bindless handle, descriptor binding, and colour-space interpretation.
pub(crate) struct MatDumpCommand;
impl ConsoleCommand for MatDumpCommand {
    fn name(&self) -> &str {
        "mat.dump"
    }

    fn description(&self) -> &str {
        "Dump one material and every resolved texture role: mat.dump <entity|.>"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let token = args.trim();
        if token.is_empty() {
            return CommandOutput::line("usage: mat.dump <entity_id|.>");
        }
        let entity = match resolve_console_entity(world, token) {
            Ok(entity) => entity,
            Err(error) => return CommandOutput::line(format!("mat.dump: {error}")),
        };
        // #3648 SIBLING — snapshot and drop, for the same reason `mat.list`
        // above does: `resolve_entity_name` below reaches `Name` and
        // `StringPool`, and this guard used to span that call.
        let Some(material): Option<Material> = world
            .get::<Material>(entity)
            .map(|material| material.clone())
        else {
            return CommandOutput::line(format!("mat.dump: entity {entity} has no Material."));
        };

        use byroredux_renderer::vulkan::material::material_flag;
        let flags = material.effect_shader_flags;
        let lobe = if material.material_kind == byroredux_renderer::MATERIAL_KIND_GLASS {
            "glass"
        } else if flags & material_flag::TRANSLUCENCY != 0 {
            "translucency"
        } else if flags & material_flag::PBR_BSDF != 0 {
            "disney-pbr"
        } else {
            "legacy"
        };
        let name = resolve_entity_name(world, entity).unwrap_or_else(|| "-".to_string());
        let mut lines = vec![
            format!("Material {entity} ({name}):"),
            format!(
                "  kind={} flags=0x{flags:08x} lobe={lobe}",
                material.material_kind
            ),
            format!(
                "  flag gates: pbr={} translucency={} model_space_normals={} thin_glass={}",
                flags & material_flag::PBR_BSDF != 0,
                flags & material_flag::TRANSLUCENCY != 0,
                flags & material_flag::MODEL_SPACE_NORMALS != 0,
                flags & material_flag::THIN_GLASS != 0,
            ),
            // HAIR-OBS-001 — the class, its signal, or why it was withheld.
            format!("  {}", material.hair.dump_line()),
            // HAIR-EDGE-003.
            if material.hair.is_fibre() {
                format!("  {}", material.hair_core_threshold().dump_line())
            } else {
                "  hair_core_threshold: none".to_string()
            },
            format!(
                "  PBR: metalness={:.4} roughness={:.4} ior={:.4} glossiness={:.4}",
                material.metalness, material.roughness, material.ior, material.glossiness
            ),
            format!(
                "  alpha={:.4} test={} threshold={:.4} func={} env_scale={:.4}",
                material.alpha,
                material.alpha_test,
                material.alpha_threshold,
                material.alpha_test_func,
                material.env_map_scale,
            ),
            // Raster-depth state exactly as `static_meshes.rs` reads it
            // (#398): diagnosing through-wall / through-door geometry needs
            // these visible from the console, not only in a debugger.
            // `two_sided` is a separate marker component.
            format!(
                "  depth: z_test={} z_write={} z_function={} two_sided={}",
                material.z_test,
                material.z_write,
                material.z_function,
                world.get::<crate::components::TwoSided>(entity).is_some(),
            ),
            format!(
                "  material_path={}",
                material.material_path.as_deref().unwrap_or("<none>")
            ),
        ];

        let handles = world.get::<MaterialTextureHandles>(entity);
        let debug = world.get::<MaterialTextureDebugInfo>(entity);
        let (Some(handles), Some(debug)) = (handles, debug) else {
            lines.push(
                "  texture oracle: unavailable (synthetic/terrain material did not pass through the NIF material resolver)"
                    .to_string(),
            );
            return CommandOutput::lines(lines);
        };

        lines.push(format!(
            "  sampler clamp_mode={} normal_has_alpha={} pom_scale={:.4} pom_passes={:.1}",
            debug.clamp_mode,
            handles.normal_has_alpha,
            handles.parallax_height_scale,
            handles.parallax_max_passes,
        ));

        let p = &debug.paths;
        let s = &debug.sources;
        let h = &handles.textures;
        let texture_contract = |role: &str| match role {
            "environment" => ("sRGB", "cube"),
            "base_color" | "emissive" | "detail" | "dark" | "tint" | "inner_layer"
            | "greyscale_lut" | "emittance_gradient" | "glass_dirt_overlay" | "decal0"
            | "decal1" | "decal2" | "decal3" => ("sRGB", "2D"),
            "opacity" | "roughness" | "metalness" | "occlusion" => ("file", "2D"),
            _ => ("linear", "2D"),
        };
        lines.push(opacity_source_line(
            debug.paths.opacity.as_deref(),
            debug.sources.opacity,
            debug.opacity_held,
        ));
        for (property, path, source, decided, scalar) in [
            (
                "roughness",
                &debug.paths.roughness,
                debug.sources.roughness,
                debug.pbr_sources[0],
                material.roughness,
            ),
            (
                "metalness",
                &debug.paths.metalness,
                debug.sources.metalness,
                debug.pbr_sources[1],
                material.metalness,
            ),
        ] {
            lines.push(pbr_source_line(property, path.as_deref(), source, decided, scalar));
        }
        lines.push(occlusion_source_line(
            debug.paths.occlusion.as_deref(),
            debug.sources.occlusion,
        ));
        lines.push(
            "  textures (role | handle | set binding | color | view | state | source | path):"
                .into(),
        );
        for (((role, path), (source_role, source)), (handle_role, handle)) in
            p.roles().zip(s.roles()).zip(h.roles())
        {
            debug_assert_eq!(role, source_role);
            debug_assert_eq!(role, handle_role);
            let (color, view) = texture_contract(role);
            let binding = if view == "cube" { 1 } else { 0 };
            let state = if matches!(*source, MaterialTextureSource::Absent) {
                "absent"
            } else if *handle == 0 {
                "placeholder"
            } else {
                "present"
            };
            lines.push(format!(
                "    {role:<24} {handle:>5}  set=0 binding={binding}  {color:<6} {view:<4} {state:<11} {:<16} {}",
                source.label(),
                path.as_deref().unwrap_or("<none>")
            ));
        }

        CommandOutput::lines(lines)
    }
}
/// `mat.set <entity_id> <field> <value...>` — live-mutate one field of an
/// entity's [`Material`]. Because [`crate::render::static_meshes`] reads
/// `Material` fresh every frame, the change shows up on the next rendered
/// frame — the core of the Cornell-box material-sweep workflow.
///
/// Scalar fields take one value; `*_color` fields take three (r g b).
/// `material_kind` takes an integer (see `MATERIAL_KIND_*` in the
/// renderer). `color` is an alias for `diffuse_color`.
pub(crate) struct MatSetCommand;
impl MatSetCommand {
    /// Parse `n` whitespace-separated floats from `parts`, erroring if the
    /// count or any parse is wrong, or if any value is non-finite.
    ///
    /// #2489 (NIFAL-D6-2026-08-07-03) — the non-finite rejection is the
    /// load-bearing half. `"NaN".parse::<f32>()` and `"inf".parse::<f32>()`
    /// both succeed, and `mat.set` is the only writer that reaches a resolved
    /// `Material` after `translate_material`, so a typo put a NaN straight
    /// into `GpuMaterial`. That is the exact failure #1535 exists to prevent
    /// on the translate side ("NaN GGX terms poison the lit color and stick
    /// in SVGF/TAA history") — and because it sticks in the temporal history,
    /// it outlives the correction and reads as a renderer bug rather than a
    /// console typo. Rejecting at the parse site covers every arm, colours
    /// included: a NaN `diffuse_color` poisons the frame just as well.
    fn floats(parts: &[&str], n: usize) -> Result<Vec<f32>, String> {
        if parts.len() != n {
            return Err(format!("expected {n} value(s), got {}", parts.len()));
        }
        parts
            .iter()
            .map(|s| {
                let v = s
                    .parse::<f32>()
                    .map_err(|_| format!("`{s}` is not a number"))?;
                if !v.is_finite() {
                    return Err(format!(
                        "`{s}` is not finite — a NaN/inf material scalar poisons the \
                         shading term and persists in SVGF/TAA history after the \
                         value is corrected (#1535 / #2489)"
                    ));
                }
                Ok(v)
            })
            .collect()
    }
}
impl ConsoleCommand for MatSetCommand {
    fn name(&self) -> &str {
        "mat.set"
    }
    fn description(&self) -> &str {
        "Live-edit a Material field: mat.set <entity_id> <field> <value...>"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        const USAGE: &str = "usage: mat.set <entity_id> <field> <value...>\n  \
            fields: metalness|roughness|alpha|glossiness|emissive_mult|specular_strength|\
            env_map_scale|ior|subsurface|sheen|sheen_tint|anisotropic|\
            translucency_transmissive_scale|translucency_turbulence|\
            glass_refraction_scale|glass_blur_scale|glass_blur_scale_factor|\
            lighting_effect_1|lighting_effect_2|subsurface_rolloff|rimlight_power|\
            backlight_power|fresnel_power|grayscale_to_palette_scale|alpha_threshold|\
            parallax_height_scale|parallax_max_passes|detail_neutral (1 value), \
            color|diffuse_color|emissive_color|specular_color|translucency_subsurface_color|\
            glass_fresnel_color (3 values), \
            material_kind|material_flags (1 int), hair (0|1)";
        let mut parts = args.split_whitespace();
        let Some(id_str) = parts.next() else {
            return CommandOutput::line(USAGE);
        };
        let Some(field) = parts.next() else {
            return CommandOutput::line(USAGE);
        };
        let Ok(id) = id_str.parse::<u32>() else {
            return CommandOutput::line(format!("mat.set: bad entity id `{id_str}`\n{USAGE}"));
        };
        let vals: Vec<&str> = parts.collect();

        let Some(mut q) = world.query_mut::<Material>() else {
            return CommandOutput::line("mat.set: no Material storage in the world.");
        };
        let Some(m) = q.get_mut(id) else {
            return CommandOutput::line(format!("mat.set: entity {id} has no Material."));
        };

        // Each arm validates value arity via `floats`, mutates, and reports
        // the new value. Aliases: `color` -> diffuse_color, `*` short forms.
        let set_scalar = |slot: &mut f32, vals: &[&str]| -> Result<String, String> {
            let v = MatSetCommand::floats(vals, 1)?;
            *slot = v[0];
            Ok(format!("{:.4}", v[0]))
        };
        let set_vec3 = |slot: &mut [f32; 3], vals: &[&str]| -> Result<String, String> {
            let v = MatSetCommand::floats(vals, 3)?;
            *slot = [v[0], v[1], v[2]];
            Ok(format!("{:.3},{:.3},{:.3}", v[0], v[1], v[2]))
        };

        let result = match field.to_ascii_lowercase().as_str() {
            // #2489 (NIFAL-D6-2026-08-07-03) — `metalness` / `roughness`
            // carry an engine-wide invariant (`metalness ∈ [0,1]`,
            // `roughness ∈ [0.04,1]`, "fully resolved, no render-time
            // fallback") that the render path relies on by reading them
            // verbatim into `GpuMaterial`. `mat.set` is the only writer that
            // reaches them after `translate_material`, and it stored the
            // parsed value raw — so `mat.set <id> roughness 0`, a plausible
            // typo, landed below the 0.04 floor and diverged the console
            // writer from the translate writer. `resolve_pbr` is the same
            // clamp `translate_material` applies, is idempotent, and cannot
            // reach its NaN-classifier branch here because `floats` already
            // rejected non-finite input. Report the STORED value, not the
            // input, so the console shows the clamp when it fires.
            "metalness" | "metal" => match set_scalar(&mut m.metalness, &vals) {
                Ok(_) => {
                    m.resolve_pbr();
                    Ok(format!("{:.4}", m.metalness))
                }
                Err(e) => Err(e),
            },
            "roughness" | "rough" => match set_scalar(&mut m.roughness, &vals) {
                Ok(_) => {
                    m.resolve_pbr();
                    Ok(format!("{:.4}", m.roughness))
                }
                Err(e) => Err(e),
            },
            // `alpha` documents its own range (0.0 transparent → 1.0 opaque)
            // but has no `resolve_pbr` equivalent, so clamp it here.
            "alpha" => match set_scalar(&mut m.alpha, &vals) {
                Ok(_) => {
                    m.alpha = m.alpha.clamp(0.0, 1.0);
                    Ok(format!("{:.4}", m.alpha))
                }
                Err(e) => Err(e),
            },
            "glossiness" | "gloss" => set_scalar(&mut m.glossiness, &vals),
            "emissive_mult" | "emult" => set_scalar(&mut m.emissive_mult, &vals),
            "specular_strength" | "spec" => set_scalar(&mut m.specular_strength, &vals),
            "env_map_scale" | "env" => set_scalar(&mut m.env_map_scale, &vals),
            // #2249 (REN-D21-03) — `MATERIAL_KIND_FIRE_REFRACTION` overloads
            // `ior` as its authored distortion strength (see REN-D6-01 /
            // `triangle.frag`'s fire-refraction branch); without this arm
            // the Cornell harness had no way to reach the field live, so
            // every fire-refraction gap this session had to be found by
            // static code reading instead of the harness.
            // #2489 — no range clamp here, deliberately: `ior` is the one
            // scalar with two incompatible authored ranges (a physical
            // refractive index ~1.0–2.5 for the dielectric/glass path, and a
            // 0–1 heat-haze distortion strength under
            // `MATERIAL_KIND_FIRE_REFRACTION` — see #2232). `mat.set` cannot
            // know which the caller means, so clamping to either would break
            // the other. The finite check in `floats` is the guard that does
            // apply to both.
            "ior" | "distortion_strength" => set_scalar(&mut m.ior, &vals),
            // #2514 (REN-D21-2026-08-07-02) — the Cornell harness had no
            // way to reach `subsurface`/`sheen`/`sheen_tint`/`anisotropic`
            // (→ `GpuMaterial`'s Disney-BSDF-only params, gated by
            // `MAT_FLAG_PBR_BSDF`) live; no source format authors these
            // (unlike `subsurface_rolloff` etc. above, which have real
            // Skyrim+/FO4 source data), so this is their only producer.
            "subsurface" | "sss" => set_scalar(&mut m.subsurface, &vals),
            "sheen" => set_scalar(&mut m.sheen, &vals),
            "sheen_tint" => set_scalar(&mut m.sheen_tint, &vals),
            "anisotropic" | "aniso" => set_scalar(&mut m.anisotropic, &vals),
            // #2823 (REN-D21-01) — `MAT_FLAG_TRANSLUCENCY` (#1147 Phase 2b
            // SSS lobe) was flag-reachable via `material_flags` but
            // scalar-unreachable: no arm authored
            // `translucency_subsurface_color` / `_transmissive_scale` /
            // `_turbulence`, so they sat at `Material::default()` and the
            // shader's `* mat.translucencyTransmissiveScale` term was
            // always zero. Same gap #2514 closed for the Disney-BSDF
            // scalars above.
            "translucency_transmissive_scale" | "translucency_scale" => {
                set_scalar(&mut m.translucency_transmissive_scale, &vals)
            }
            "translucency_turbulence" | "translucency_turb" => {
                set_scalar(&mut m.translucency_turbulence, &vals)
            }
            // #4023 (REN-2026-09-06-D21-01) — the glass optics group:
            // `to_gpu_material` assigns all four verbatim and the shader reads
            // them, but `cornell/builders.rs`'s `glass()` constructor leaves them at
            // `Material::default()` with no console path to sweep them. Same
            // no-clamp treatment as `ior` above — these are authored blend
            // factors / a refractive scale with no single valid range the
            // console can enforce; `floats`'s finite check is the guard.
            //
            // #4023's comment here called these "the last four shader-consumed
            // `GpuMaterial` scalars with no `mat.set` arm". That was wrong, and
            // wrong the same way #2514's and #2823's framing had been: ten more
            // `f32` lanes were still unreachable. They are all below now, and
            // `every_shader_consumed_material_scalar_is_console_reachable`
            // enumerates the struct rather than trusting a claim like that one,
            // so the next lane is covered when it is declared.
            "glass_refraction_scale" => set_scalar(&mut m.glass_refraction_scale, &vals),
            "glass_blur_scale" => set_scalar(&mut m.glass_blur_scale, &vals),
            "glass_blur_scale_factor" => set_scalar(&mut m.glass_blur_scale_factor, &vals),
            "glass_fresnel_color" => set_vec3(&mut m.glass_fresnel_color, &vals),
            // #4316 (REN-2026-09-14-D21-01) — the soft / rim / back lighting
            // lobes. `MAT_FLAG_SOFT_LIGHTING`, `_RIM_LIGHTING` and
            // `_BACK_LIGHTING` could already be set through `material_flags`,
            // but the scalars those lobes read could not, and Cornell's
            // constructors leave them at `Material::default()`. `lighting.glsl`
            // takes the wrap width from `subsurfaceRolloff > 0 ?
            // subsurfaceRolloff : lightingEffect1` and the rim exponent from
            // `rimlightPower > 0 ? rimlightPower : lightingEffect2`, so with
            // both lanes at 0 the lobes could be switched on but only in their
            // degenerate "nothing authored" state. Unclamped: these are
            // authored Skyrim+/FO4 shader-property values (see the
            // `Material` field docs), and the shader, not the console, owns
            // what each range means.
            "lighting_effect_1" => set_scalar(&mut m.lighting_effect_1, &vals),
            "lighting_effect_2" => set_scalar(&mut m.lighting_effect_2, &vals),
            "subsurface_rolloff" => set_scalar(&mut m.subsurface_rolloff, &vals),
            "rimlight_power" => set_scalar(&mut m.rimlight_power, &vals),
            "backlight_power" => set_scalar(&mut m.backlight_power, &vals),
            "fresnel_power" => set_scalar(&mut m.fresnel_power, &vals),
            "grayscale_to_palette_scale" => set_scalar(&mut m.grayscale_to_palette_scale, &vals),
            // #4316, beyond the seven that issue listed — the alpha-test
            // threshold and the two parallax lanes are shader-consumed
            // (`ray_hit.glsl` reads `alphaThreshold`, `parallaxHeightScale`
            // and `parallaxMaxPasses`; `shadow_transport.glsl` reads the
            // first) and were equally unreachable. `parallax_max_passes` is
            // an iteration budget the shader itself clamps to [4, 12], so
            // there is nothing for the console to enforce here either.
            "alpha_threshold" => set_scalar(&mut m.alpha_threshold, &vals),
            "parallax_height_scale" => set_scalar(&mut m.parallax_height_scale, &vals),
            "parallax_max_passes" => set_scalar(&mut m.parallax_max_passes, &vals),
            // #4422 — the encoded-space detail-combine neutral (FaceTint
            // 65/255 vs MODULATE2X 128/255).
            "detail_neutral" => set_scalar(&mut m.detail_neutral, &vals),
            "color" | "diffuse_color" | "diffuse" => set_vec3(&mut m.diffuse_color, &vals),
            "emissive_color" => set_vec3(&mut m.emissive_color, &vals),
            "specular_color" => set_vec3(&mut m.specular_color, &vals),
            "translucency_subsurface_color" | "translucency_color" => {
                set_vec3(&mut m.translucency_subsurface_color, &vals)
            }
            "material_kind" | "kind" => {
                if vals.len() != 1 {
                    Err(format!("expected 1 value, got {}", vals.len()))
                } else {
                    match vals[0].parse::<u32>() {
                        Ok(k) => {
                            m.material_kind = k;
                            Ok(k.to_string())
                        }
                        Err(_) => Err(format!("`{}` is not an integer", vals[0])),
                    }
                }
            }
            // #2477 (REN-D21-2026-08-07-01) — the Cornell harness had no
            // way to reach `effect_shader_flags` (→ `GpuMaterial.
            // material_flags`) live, so `MAT_FLAG_PBR_BSDF` and every
            // other `material_flag::*` bit (translucency, model-space
            // normals, …) could only be probed by rebuilding a scene
            // constructor, not swept from the console like every other
            // field. Raw `u32` — same convention as `material_kind`
            // above — so any bit combination in
            // `byroredux_renderer::vulkan::material::material_flag` is
            // reachable, e.g. `mat.set <id> material_flags 32` sets
            // MAT_FLAG_PBR_BSDF (1 << 5).
            "material_flags" | "flags" => {
                if vals.len() != 1 {
                    Err(format!("expected 1 value, got {}", vals.len()))
                } else {
                    match vals[0].parse::<u32>() {
                        Ok(f) => {
                            m.effect_shader_flags = f;
                            Ok(f.to_string())
                        }
                        Err(_) => Err(format!("`{}` is not an integer", vals[0])),
                    }
                }
            }
            // HAIR-OBS-004 — an A/B switch on one live material. The class
            // it sets says it came from here, so a dump cannot mistake it
            // for one the content authored.
            "hair" => match vals.as_slice() {
                ["0"] => {
                    m.hair = HairClass::Surface;
                    Ok("0".to_string())
                }
                ["1"] => {
                    m.hair = HairClass::Fibre(HairSignal::Console);
                    Ok("1".to_string())
                }
                _ => Err("hair takes 0 or 1".to_string()),
            },
            other => Err(format!("unknown field `{other}`")),
        };

        // #3836 — `build_render_data` caches the scene-wide EFFECT_SOFT answer
        // against the Material/ParticleEmitter structural generations, and an
        // in-place field write like the `material_flags` arm above moves
        // neither. Drop the storage write lock first, then invalidate: the
        // cache is a resource, and taking a resource lock while holding a
        // storage lock is the ordering this codebase avoids.
        drop(q);
        if result.is_ok()
            && let Some(mut cache) = world.try_resource_mut::<crate::render::SceneEffectSoftCache>()
            {
                cache.invalidate();
            }

        match result {
            Ok(shown) => CommandOutput::line(format!("mat.set: entity {id} {field} = {shown}")),
            Err(e) => CommandOutput::line(format!("mat.set: {e}\n{USAGE}")),
        }
    }
}
/// `ragdoll <entity_id>` — flip an actor from bind-pose to a live Havok
/// ragdoll simulated on our Rapier solver (M41.x). The entity is the
/// actor placement root carrying a `RagdollTemplate` (attached at NPC
/// spawn from the skeleton's parsed Havok articulation). Seeds each body
/// from the bone's current pose, builds the multibody, and tags the actor
/// `RagdollActive`; the writeback system then crumples the skinned mesh.
pub(crate) struct RagdollCommand;
impl ConsoleCommand for RagdollCommand {
    fn name(&self) -> &str {
        "ragdoll"
    }
    fn description(&self) -> &str {
        "Ragdoll an actor (usage: ragdoll <entity_id>)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let trimmed = args.trim();
        let Ok(actor) = trimmed.parse::<EntityId>() else {
            return CommandOutput::line(format!(
                "ragdoll: failed to parse entity id from `{trimmed}` — usage: ragdoll <entity_id>"
            ));
        };
        match crate::ragdoll::activate_ragdoll(world, actor) {
            Ok(n) => CommandOutput::line(format!(
                "ragdoll: entity {actor} now simulating {n} bodies on Rapier"
            )),
            Err(e) => CommandOutput::line(format!("ragdoll: {e}")),
        }
    }
}

/// `mat.dump`'s opacity and occlusion lines: the property's source and its
/// value or path (SMM-OBS-001; the four sources of the PRD §3.1). Both roles
/// carry a Constant as a generated texture. `absent` says what shades without a
/// source.
fn texture_role_source_line(
    property: &str,
    path: Option<&str>,
    source: MaterialTextureSource,
    absent: &str,
) -> String {
    use crate::asset_provider::constant_texture::constant_texture_value;
    let Some(path) = path else {
        return format!("  {property}: absent ({absent})");
    };
    if !matches!(source, MaterialTextureSource::Mat) {
        return format!("  {property}: Override {path} (from {})", source.label());
    }
    match constant_texture_value(path) {
        Some(value) => format!(
            "  {property}: Constant {:.4} ({value}/255)",
            f32::from(value) / 255.0
        ),
        None => format!("  {property}: Map {path}"),
    }
}

/// [`texture_role_source_line`] for opacity, naming the rule that holds an
/// authored value unused.
fn opacity_source_line(
    path: Option<&str>,
    source: MaterialTextureSource,
    held: Option<byroredux_nif::import::OpacityHeld>,
) -> String {
    let rule = held.map(|h| format!("; {}", h.rule())).unwrap_or_default();
    texture_role_source_line("opacity", path, source, &format!("base-colour alpha{rule}"))
}

fn occlusion_source_line(path: Option<&str>, source: MaterialTextureSource) -> String {
    texture_role_source_line("occlusion", path, source, "no material occlusion")
}

/// `mat.dump`'s roughness and metalness lines, as [`opacity_source_line`].
/// `scalar` is the canonical value the material holds: the fallback under an
/// Absent property.
fn pbr_source_line(
    property: &str,
    path: Option<&str>,
    source: MaterialTextureSource,
    decided: Option<byroredux_nif::import::PbrSource>,
    scalar: f32,
) -> String {
    use byroredux_nif::import::PbrSource;
    if let Some(path) = path {
        return if matches!(source, MaterialTextureSource::Mat) {
            format!("  {property}: Map {path}")
        } else {
            format!("  {property}: Override {path} (from {})", source.label())
        };
    }
    match decided {
        Some(PbrSource::Constant(value)) => format!("  {property}: Constant {value:.4}"),
        Some(PbrSource::Override) => {
            format!("  {property}: Override {scalar:.4} (authored on the material)")
        }
        Some(PbrSource::Map | PbrSource::Absent) | None => {
            format!("  {property}: absent (scalar {scalar:.4})")
        }
    }
}

#[cfg(test)]
mod xct_sweep_tests {
    use super::cross_space_target;
    use byroredux_plugin::esm::cell::{CellData, PlacedRef, SpaceKey};
    use byroredux_plugin::esm::records::{
        EsmIndex, FlstRecord, NpcRecord, PackLocation, PackLocationTarget, PackRecord,
    };

    /// #7734 — an actor whose only package comes from its `DPLT` default list
    /// is swept like one that lists it in `PKID`.
    #[test]
    fn a_default_list_package_gives_the_sweep_its_target() {
        const TARGET: u32 = 0x40;
        const PACK: u32 = 0x50;
        const LIST: u32 = 0x60;
        let mut index = EsmIndex::default();
        index.cells.cells.insert(
            "away".into(),
            CellData {
                editor_id: "Away".into(),
                references: vec![PlacedRef::at(TARGET, 0x32, [0.0; 3], [0.0; 3])],
                ..Default::default()
            },
        );
        index.packages.insert(
            PACK,
            PackRecord {
                form_id: PACK,
                location: Some(PackLocation {
                    location_type: 0,
                    target: PackLocationTarget::NearReference(TARGET),
                    radius: 0,
                }),
                ..Default::default()
            },
        );
        index.form_lists.insert(
            LIST,
            FlstRecord { form_id: LIST, entries: vec![PACK], ..Default::default() },
        );
        let npc = NpcRecord { form_id: 0x70, default_package_list: Some(LIST), ..Default::default() };

        let home = SpaceKey::Interior("home".into());
        assert_eq!(cross_space_target(&index, &npc, &home), Some(TARGET));
        // A destination in the actor's own space is not a crossing.
        let there = SpaceKey::Interior("away".into());
        assert_eq!(cross_space_target(&index, &npc, &there), None);
    }
}

#[cfg(test)]
mod opacity_source_line_tests {
    use super::*;
    use byroredux_nif::import::OpacityHeld;

    /// SMM-OBS-001 — each of the four sources, for roughness and metalness.
    #[test]
    fn mat_dump_names_each_pbr_source() {
        use byroredux_nif::import::PbrSource;
        use MaterialTextureSource::{Absent, Mat, NifTextureSet};
        let line = |path, source, decided| {
            pbr_source_line("roughness", path, source, decided, 0.85)
        };
        assert_eq!(
            line(Some("textures\\a_rough.dds"), Mat, Some(PbrSource::Map)),
            "  roughness: Map textures\\a_rough.dds"
        );
        assert_eq!(
            line(None, Absent, Some(PbrSource::Constant(0.25))),
            "  roughness: Constant 0.2500"
        );
        assert!(line(Some("n.dds"), NifTextureSet, Some(PbrSource::Override))
            .starts_with("  roughness: Override n.dds (from "));
        assert_eq!(
            line(None, Absent, Some(PbrSource::Override)),
            "  roughness: Override 0.8500 (authored on the material)"
        );
        for decided in [Some(PbrSource::Absent), None] {
            assert_eq!(line(None, Absent, decided), "  roughness: absent (scalar 0.8500)");
        }
    }

    #[test]
    fn mat_dump_names_each_occlusion_source() {
        use MaterialTextureSource::{Absent, Mat, NifTextureSet};
        let constant = crate::asset_provider::constant_texture::constant_texture_path(64);
        assert_eq!(
            occlusion_source_line(Some("textures\\a_ao.dds"), Mat),
            "  occlusion: Map textures\\a_ao.dds"
        );
        assert_eq!(
            occlusion_source_line(Some(&constant), Mat),
            "  occlusion: Constant 0.2510 (64/255)"
        );
        assert!(occlusion_source_line(Some("n.dds"), NifTextureSet)
            .starts_with("  occlusion: Override n.dds (from "));
        assert_eq!(
            occlusion_source_line(None, Absent),
            "  occlusion: absent (no material occlusion)"
        );
    }

    #[test]
    fn mat_dump_names_each_opacity_source() {
        use MaterialTextureSource::{Absent, Mat, NifTextureSet};
        let constant = crate::asset_provider::constant_texture::constant_texture_path(64);
        assert_eq!(
            opacity_source_line(Some("textures\\a_opacity.dds"), Mat, None),
            "  opacity: Map textures\\a_opacity.dds"
        );
        assert_eq!(
            opacity_source_line(Some(&constant), Mat, None),
            "  opacity: Constant 0.2510 (64/255)"
        );
        assert!(opacity_source_line(Some("n.dds"), NifTextureSet, None)
            .starts_with("  opacity: Override n.dds (from "));
        assert_eq!(
            opacity_source_line(None, Absent, None),
            "  opacity: absent (base-colour alpha)"
        );
        assert_eq!(
            opacity_source_line(None, Absent, Some(OpacityHeld::NoHasOpacity)),
            "  opacity: absent (base-colour alpha; SMM-OPA-006: HasOpacity is not true)"
        );
    }
}

#[cfg(test)]
mod mat_set_tests {
    use super::*;

    /// Regression for #2477 (REN-D21-2026-08-07-01): `mat.set` had no arm
    /// reaching `Material::effect_shader_flags`, so `MAT_FLAG_PBR_BSDF`
    /// (and every other `material_flag::*` bit) could only be probed by
    /// rebuilding a scene constructor, not swept live like every other
    /// field. `material_flags` (raw `u32`, same convention as
    /// `material_kind`) must write straight through.
    #[test]
    fn material_flags_arm_writes_effect_shader_flags() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        let out = MatSetCommand.execute(&world, &format!("{e} material_flags 32"));
        let joined = out.lines.join("\n");
        assert!(joined.contains("material_flags = 32"), "got: {joined}");

        let q = world.query::<Material>().unwrap();
        assert_eq!(
            q.get(e).unwrap().effect_shader_flags,
            32,
            "mat.set material_flags must write straight into \
             Material::effect_shader_flags (#2477)"
        );
    }

    #[test]
    fn material_flags_arm_rejects_non_integer() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        let out = MatSetCommand.execute(&world, &format!("{e} material_flags not_a_number"));
        let joined = out.lines.join("\n");
        assert!(joined.contains("not an integer"), "got: {joined}");
    }

    /// Regression for #2514 (REN-D21-2026-08-07-02): `mat.set` had no arm
    /// reaching `subsurface`/`sheen`/`sheen_tint`/`anisotropic` — no
    /// source format authors these Disney-BSDF-only scalars, so `mat.set`
    /// was their only possible producer and it didn't reach them either,
    /// leaving the fields dead end-to-end.
    #[test]
    fn disney_lobe_arms_write_their_material_fields() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        for (field, slot_check) in [
            ("subsurface", "subsurface"),
            ("sheen", "sheen"),
            ("sheen_tint", "sheen_tint"),
            ("anisotropic", "anisotropic"),
        ] {
            let out = MatSetCommand.execute(&world, &format!("{e} {field} 0.42"));
            let joined = out.lines.join("\n");
            assert!(
                joined.contains(&format!("{field} = 0.4200")),
                "field {slot_check}: got {joined}"
            );
        }

        let q = world.query::<Material>().unwrap();
        let m = q.get(e).unwrap();
        assert_eq!(m.subsurface, 0.42);
        assert_eq!(m.sheen, 0.42);
        assert_eq!(m.sheen_tint, 0.42);
        assert_eq!(m.anisotropic, 0.42);
    }

    /// Regression for #4316 (REN-2026-09-14-D21-01): the soft / rim / back
    /// lighting lobes were flag-reachable through `material_flags` but their
    /// scalars were not, so the Cornell harness could switch the lobes on and
    /// still only ever see their degenerate defaults.
    #[test]
    fn soft_and_rim_lighting_arms_write_their_material_fields() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        for field in [
            "lighting_effect_1",
            "lighting_effect_2",
            "subsurface_rolloff",
            "rimlight_power",
            "backlight_power",
            "fresnel_power",
            "grayscale_to_palette_scale",
            "alpha_threshold",
            "parallax_height_scale",
            "parallax_max_passes",
        ] {
            let out = MatSetCommand.execute(&world, &format!("{e} {field} 0.42"));
            let joined = out.lines.join("\n");
            assert!(
                joined.contains(&format!("{field} = 0.4200")),
                "field {field}: got {joined}"
            );
        }

        let q = world.query::<Material>().unwrap();
        let m = q.get(e).unwrap();
        assert_eq!(m.lighting_effect_1, 0.42);
        assert_eq!(m.lighting_effect_2, 0.42);
        assert_eq!(m.subsurface_rolloff, 0.42);
        assert_eq!(m.rimlight_power, 0.42);
        assert_eq!(m.backlight_power, 0.42);
        assert_eq!(m.fresnel_power, 0.42);
        assert_eq!(m.grayscale_to_palette_scale, 0.42);
        assert_eq!(m.alpha_threshold, 0.42);
        assert_eq!(m.parallax_height_scale, 0.42);
        assert_eq!(m.parallax_max_passes, 0.42);
    }

    /// #2514, #2823, #4023 and #4316 were the same gap found four times: a
    /// group of `Material` scalars the shader reads that `mat.set` could not
    /// author, so the Cornell harness could not sweep them. Each fix listed
    /// the group it had just closed and asserted it was the last one; each
    /// was wrong, because nothing enumerated the struct.
    ///
    /// This does enumerate it. The field list is read out of the `Material`
    /// declaration itself, so a scalar added tomorrow is covered the day it is
    /// declared rather than the next time someone audits the console. A new
    /// field with no arm fails here with the name to add.
    ///
    /// Reachability is checked by running the command, not by scanning for an
    /// arm: an arm that parses the name and writes the wrong slot still fails
    /// the paired `*_write_their_material_fields` tests above, and an arm that
    /// exists but is unreachable (shadowed by an earlier pattern) fails here.
    #[test]
    fn every_shader_consumed_material_scalar_is_console_reachable() {
        // A compile error if the component moves — which is the loud failure,
        // not a silent one.
        const MATERIAL_SRC: &str =
            include_str!("../../../crates/core/src/ecs/components/material.rs");

        // `Material` is the only scalar-bearing type here and its declaration
        // starts at column zero, so the block runs to the first column-zero
        // `}` — the same slice `material.rs`'s own field-doc test takes.
        let start = MATERIAL_SRC
            .find("pub struct Material {")
            .expect("the Material component must still be declared here");
        let body = &MATERIAL_SRC[start..];
        let end = body
            .find("\n}\n")
            .expect("the Material declaration must still close at column zero");

        let fields: Vec<&str> = body[..end]
            .lines()
            .filter_map(|line| line.trim().strip_prefix("pub "))
            .filter_map(|rest| rest.strip_suffix(": f32,"))
            .collect();
        // If the declaration is ever reshaped so this scan matches nothing,
        // the test would pass vacuously. Pin that it found the bulk of them.
        assert!(
            fields.len() >= 20,
            "the f32 scan found only {} fields — the Material declaration has been \
             reshaped and this test is no longer reading it",
            fields.len(),
        );

        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        let mut unreachable = Vec::new();
        for field in &fields {
            let out = MatSetCommand.execute(&world, &format!("{e} {field} 0.42"));
            if out.lines.join("\n").contains("unknown field") {
                unreachable.push(*field);
            }
        }
        assert!(
            unreachable.is_empty(),
            "these shader-consumed `Material` scalars have no `mat.set` arm, so the \
             Cornell harness cannot sweep them away from `Material::default()`: {}. \
             Add an arm (and a `USAGE` entry) for each — see the #4316 block in \
             `MatSetCommand::execute`.",
            unreachable.join(", "),
        );
    }

    /// Regression for #2823 (REN-D21-01): `MAT_FLAG_TRANSLUCENCY` was
    /// flag-reachable via `material_flags 64` but scalar-unreachable — no
    /// arm authored `translucency_subsurface_color` /
    /// `_transmissive_scale` / `_turbulence`, so the shader's `*
    /// mat.translucencyTransmissiveScale` term was always zero regardless
    /// of the flag.
    #[test]
    fn translucency_arms_write_their_material_fields() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        let out =
            MatSetCommand.execute(&world, &format!("{e} translucency_transmissive_scale 0.75"));
        let joined = out.lines.join("\n");
        assert!(
            joined.contains("translucency_transmissive_scale = 0.7500"),
            "got: {joined}"
        );

        let out = MatSetCommand.execute(&world, &format!("{e} translucency_turbulence 0.3"));
        let joined = out.lines.join("\n");
        assert!(
            joined.contains("translucency_turbulence = 0.3000"),
            "got: {joined}"
        );

        let out = MatSetCommand.execute(
            &world,
            &format!("{e} translucency_subsurface_color 0.1 0.2 0.3"),
        );
        let joined = out.lines.join("\n");
        assert!(
            joined.contains("translucency_subsurface_color = 0.100,0.200,0.300"),
            "got: {joined}"
        );

        let q = world.query::<Material>().unwrap();
        let m = q.get(e).unwrap();
        assert_eq!(m.translucency_transmissive_scale, 0.75);
        assert_eq!(m.translucency_turbulence, 0.3);
        assert_eq!(m.translucency_subsurface_color, [0.1, 0.2, 0.3]);
    }

    /// Regression for #2489 (NIFAL-D6-2026-08-07-03): non-finite input is
    /// rejected rather than silently stored. `"NaN"`/`"inf"` both parse as
    /// `f32`, and `mat.set` is the only writer reaching a resolved
    /// `Material`, so this was the one path that could put the exact value
    /// #1535 guards against on the translate side into `GpuMaterial` — where
    /// it sticks in SVGF/TAA history after the value is corrected.
    #[test]
    fn non_finite_scalars_are_rejected_not_stored() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());
        let before = world.query::<Material>().unwrap().get(e).unwrap().roughness;

        for literal in ["NaN", "nan", "inf", "-inf", "infinity"] {
            let out = MatSetCommand.execute(&world, &format!("{e} roughness {literal}"));
            let joined = out.lines.join("\n");
            assert!(
                joined.contains("not finite"),
                "`{literal}` must be reported as non-finite, got: {joined}"
            );
            let m = world.query::<Material>().unwrap();
            let after = m.get(e).unwrap().roughness;
            assert_eq!(
                after, before,
                "`{literal}` must leave roughness untouched, got {after}"
            );
        }

        // Colours go through the same parse site — a NaN tint poisons the
        // frame just as well as a NaN scalar.
        let out = MatSetCommand.execute(&world, &format!("{e} diffuse_color 1 NaN 1"));
        assert!(out.lines.join("\n").contains("not finite"));
    }

    /// HAIR-OBS-001 / -004 — the dump names the class and its source, and the
    /// console toggle says the class came from the console.
    #[test]
    fn mat_set_hair_toggles_the_class_and_mat_dump_names_it() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());
        let dump = |world: &World| {
            MatDumpCommand
                .execute(world, &e.to_string())
                .lines
                .join("\n")
        };

        assert!(dump(&world).contains("hair_class: surface (none)"));
        MatSetCommand.execute(&world, &format!("{e} hair 1"));
        assert!(dump(&world).contains("hair_class: fibre (none, mat.set)"));
        MatSetCommand.execute(&world, &format!("{e} hair 0"));
        assert!(dump(&world).contains("hair_class: surface (none)"));
        let refused = MatSetCommand.execute(&world, &format!("{e} hair 2"));
        assert!(refused.lines.join("\n").contains("hair takes 0 or 1"));
    }

    /// Regression for #2489: the canonical PBR scalars must land inside the
    /// documented invariant ranges (`metalness ∈ [0,1]`,
    /// `roughness ∈ [0.04,1]`, `alpha ∈ [0,1]`) whether the writer is
    /// `translate_material` or the console, and the console must report the
    /// stored value so the clamp is visible.
    #[test]
    fn out_of_range_pbr_scalars_are_clamped_to_the_resolve_pbr_invariant() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        // (field, input, expected stored value)
        for (field, input, expected) in [
            ("roughness", "0", 0.04_f32), // the plausible typo from the issue
            ("roughness", "5", 1.0),
            ("metalness", "-1", 0.0),
            ("metalness", "3", 1.0),
            ("alpha", "-0.5", 0.0),
            ("alpha", "2", 1.0),
        ] {
            let out = MatSetCommand.execute(&world, &format!("{e} {field} {input}"));
            let joined = out.lines.join("\n");
            assert!(
                joined.contains(&format!("{field} = {expected:.4}")),
                "{field} {input} must report the clamped value {expected:.4}, got: {joined}"
            );
            let q = world.query::<Material>().unwrap();
            let stored = match field {
                "roughness" => q.get(e).unwrap().roughness,
                "metalness" => q.get(e).unwrap().metalness,
                _ => q.get(e).unwrap().alpha,
            };
            assert_eq!(stored, expected, "{field} {input} stored out of range");
        }

        // In-range values pass through untouched.
        MatSetCommand.execute(&world, &format!("{e} roughness 0.37"));
        assert_eq!(
            world.query::<Material>().unwrap().get(e).unwrap().roughness,
            0.37
        );
    }

    /// #2489 — `ior` is deliberately NOT range-clamped: it carries a
    /// physical refractive index (~1.5 for glass) on the dielectric path and
    /// a 0–1 distortion strength under `MATERIAL_KIND_FIRE_REFRACTION`
    /// (#2232). Clamping to either range would corrupt the other.
    #[test]
    fn ior_keeps_its_dual_range_but_still_rejects_non_finite() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        MatSetCommand.execute(&world, &format!("{e} ior 1.5"));
        assert_eq!(world.query::<Material>().unwrap().get(e).unwrap().ior, 1.5);
        MatSetCommand.execute(&world, &format!("{e} ior 0.25"));
        assert_eq!(world.query::<Material>().unwrap().get(e).unwrap().ior, 0.25);

        let out = MatSetCommand.execute(&world, &format!("{e} ior NaN"));
        assert!(out.lines.join("\n").contains("not finite"));
        assert_eq!(world.query::<Material>().unwrap().get(e).unwrap().ior, 0.25);
    }

    /// Regression for #4023: the Cornell harness's `glass()` constructor sets
    /// only `diffuse_color`/`material_kind`/`alpha`/roughness/metalness/`ior`,
    /// leaving the four shader-consumed `glass_*` scalars at
    /// `Material::default()` with no console arm to reach them. `to_gpu_material`
    /// reads all four verbatim, so a glass-path bisect needs `mat.set` to be
    /// able to sweep them.
    #[test]
    fn glass_scalars_and_fresnel_color_are_reachable_and_unclamped() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, Material::default());

        for (field, input, expected) in [
            ("glass_refraction_scale", "0.85", 0.85_f32),
            ("glass_blur_scale", "2.5", 2.5_f32),
            ("glass_blur_scale_factor", "0.0", 0.0_f32),
        ] {
            let out = MatSetCommand.execute(&world, &format!("{e} {field} {input}"));
            assert!(
                out.lines
                    .join("\n")
                    .contains(&format!("{field} = {expected:.4}")),
                "{field} {input} must round-trip unclamped"
            );
            let q = world.query::<Material>().unwrap();
            let stored = match field {
                "glass_refraction_scale" => q.get(e).unwrap().glass_refraction_scale,
                "glass_blur_scale" => q.get(e).unwrap().glass_blur_scale,
                _ => q.get(e).unwrap().glass_blur_scale_factor,
            };
            assert_eq!(stored, expected, "{field} {input} was clamped or dropped");
        }

        MatSetCommand.execute(&world, &format!("{e} glass_fresnel_color 0.2 0.4 0.6"));
        assert_eq!(
            world
                .query::<Material>()
                .unwrap()
                .get(e)
                .unwrap()
                .glass_fresnel_color,
            [0.2, 0.4, 0.6]
        );

        // Same non-finite guard every other scalar arm gets, via `floats`.
        let out = MatSetCommand.execute(&world, &format!("{e} glass_refraction_scale NaN"));
        assert!(out.lines.join("\n").contains("not finite"));
        assert_eq!(
            world
                .query::<Material>()
                .unwrap()
                .get(e)
                .unwrap()
                .glass_refraction_scale,
            0.85
        );
    }

    /// Phase 1's capture sheet draws every type under the same weather: the override sets it, a bad
    /// value is refused and changes nothing, and `off` hands the choice back to the weather.
    #[test]
    fn sky_cloud_type_overrides_the_weather_and_refuses_bad_values() {
        use crate::components::CloudSimState;
        let mut world = World::new();
        assert!(CloudTypeCommand.execute(&world, "").lines.join("\n").contains("not present"));
        world.insert_resource(CloudSimState::default());
        let forced = |world: &World| world.resource::<CloudSimState>().cloud_type_override;

        let shown = CloudTypeCommand.execute(&world, "").lines.join("\n");
        assert!(shown.contains("no override") && shown.contains("no exterior weather"), "{shown}");
        assert_eq!(forced(&world), None, "a bare query changes nothing");

        CloudTypeCommand.execute(&world, "0.5");
        assert_eq!(forced(&world), Some(0.5));
        for bad in ["nan", "-0.1", "1.5", "x", "0 1"] {
            let out = CloudTypeCommand.execute(&world, bad);
            assert!(out.lines.join("\n").contains("usage"), "{bad}: {:?}", out.lines);
            assert_eq!(forced(&world), Some(0.5), "{bad}");
        }
        let mut sky = crate::env_translate::procedural_fallback_sky([0.0, 1.0, 0.0]);
        sky.weather.cloud_type = 0.25;
        world.insert_resource(sky);
        let shown = CloudTypeCommand.execute(&world, "").lines.join("\n");
        assert!(shown.contains("0.500 forced") && shown.contains("chose 0.250"), "{shown}");
        CloudTypeCommand.execute(&world, "off");
        assert_eq!(forced(&world), None);
    }

    /// VLM-SH-011: the floor is retunable at run time; a bad value is refused and changes nothing.
    #[test]
    fn fog_haze_retunes_the_floor_and_refuses_bad_values() {
        use crate::fog::ExteriorHazeFloor;
        let mut world = World::new();
        world.insert_resource(ExteriorHazeFloor::DEFAULT);
        let current = |world: &World| *world.resource::<ExteriorHazeFloor>();

        let shown = FogHazeCommand.execute(&world, "").lines.join("\n");
        assert!(shown.contains("base=0.000600") && shown.contains("horizon_gain=6.00"), "{shown}");
        assert_eq!(current(&world), ExteriorHazeFloor::DEFAULT, "a bare query changes nothing");

        FogHazeCommand.execute(&world, "off");
        assert_eq!(current(&world), ExteriorHazeFloor::OFF);
        FogHazeCommand.execute(&world, "0.002 4");
        assert_eq!(current(&world), ExteriorHazeFloor { base_per_meter: 0.002, horizon_gain: 4.0 });
        FogHazeCommand.execute(&world, "0.001");
        assert_eq!(
            current(&world),
            ExteriorHazeFloor { base_per_meter: 0.001, horizon_gain: 4.0 },
            "a single value keeps the gain"
        );
        for bad in ["nan", "-0.1", "0.5", "0.001 99", "0.001 x", "0.001 2 3", "wat"] {
            let out = FogHazeCommand.execute(&world, bad);
            assert!(out.lines.join("\n").contains("usage"), "{bad}: {:?}", out.lines);
            assert_eq!(current(&world), ExteriorHazeFloor { base_per_meter: 0.001, horizon_gain: 4.0 }, "{bad}");
        }
        FogHazeCommand.execute(&world, "default");
        assert_eq!(current(&world), ExteriorHazeFloor::DEFAULT);
    }
}
