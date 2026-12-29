//! Per-worldspace setup helpers: cloud-sprite resolution, climate TOD
//! breakpoints, weather-pipeline initialization, procedural fallback
//! resources, and exterior streaming radius.
//!
//! Each entry point is called once per worldspace load from
//! [`super::setup_scene`]. Split out of the parent `scene.rs` to keep
//! it under ~1000 lines.

use byroredux_core::ecs::components::groundcover::WindField;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_core::math::Vec3;
use byroredux_renderer::VulkanContext;
use std::hash::{BuildHasher, Hasher};

use crate::asset_provider::TextureProvider;
use crate::cell_loader;
use crate::components::{
    CellLightingRes, CloudSimState, GameTimeRes, InstalledOutdoorEnvironment, SkyParamsRes,
    WeatherDataRes, WeatherSurfaceState, WeatherTransitionRes,
};
use crate::streaming::{self, WorldStreamingState};
use crate::streaming_helpers::{
    consume_streaming_payload, reconcile_lod_rings, StreamingPayloadOutcome,
};

// Reference cloud sprite width — Bethesda's typical authoring
// resolution. Per-layer baselines (`CLOUD_TILE_SCALE_*`) assume this
// width; an authored cloud DDS at any other resolution is rescaled
// inversely so a 1024² cloud tiles half as often as a 512² and a
// 256² tiles twice as often, preserving on-screen blob density across
// WTHR records that ship sharper or coarser cloud layers. See #529.
// Defined in the renderer's shader-constant table since #4230, because
// `sky.glsl` needs it too.
use byroredux_renderer::shader_constants::CLOUD_REF_WIDTH;

/// Pick a new starting part of the periodic cloud field for each session.
/// A fixed seed permits repeatable captures; retain the state across cells.
fn init_cloud_sim(world: &mut World) {
    if world.try_resource::<CloudSimState>().is_some() {
        return;
    }
    let seed = std::env::var("BYRO_CLOUD_SEED")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| std::collections::hash_map::RandomState::new().build_hasher().finish());
    world.insert_resource(cloud_sim_from_seed(seed));
}

fn cloud_sim_from_seed(seed: u64) -> CloudSimState {
    // SplitMix64 distributes even adjacent capture seeds across the field.
    fn mix(x: u64) -> u64 {
        byroredux_core::hash::splitmix64_finalize(x)
    }
    let coordinate = |x: u64| {
        (mix(x) >> 11) as f64 / ((1u64 << 53) as f64)
            * crate::systems::weather::CLOUD_DECK_DRIFT_WRAP_M
    };
    CloudSimState {
        deck_drift_m: [coordinate(seed), coordinate(seed.wrapping_add(0x9e3779b97f4a7c15))],
        ..Default::default()
    }
}

/// Build the initial [`GameTimeRes`], honoring the `BYRO_HOUR` env var for
/// offline / cinematic renders. When `BYRO_HOUR` is set to a value in
/// `[0, 24)`, the starting hour is overridden and `time_scale` is frozen to
/// `0.0` so the requested time-of-day stays put for a deterministic capture
/// (e.g. a golden-hour screenshot via `--bench-frames`/`--screenshot`).
/// Unset or unparseable → the normal advancing default. Env-var convention
/// matches `BYRO_DEBUG_PORT` / `RUST_LOG`; no extra CLI threading needed.
fn initial_game_time() -> GameTimeRes {
    match std::env::var("BYRO_HOUR")
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|h| (0.0..24.0).contains(h))
    {
        Some(hour) => {
            log::info!("BYRO_HOUR override: starting hour {hour:.2}, time frozen (time_scale=0)");
            GameTimeRes::frozen_at(hour)
        }
        None => GameTimeRes::default(),
    }
}

pub(crate) fn ensure_game_time(world: &mut World) {
    if world.try_resource::<GameTimeRes>().is_none() {
        world.insert_resource(initial_game_time());
    }
}

fn bootstrap_game_hour(world: &World) -> f32 {
    world
        .try_resource::<GameTimeRes>()
        .map_or_else(|| initial_game_time().hour, |time| time.hour)
}

/// Cloud layer tile-scale baselines for a 512² authored sprite. Higher
/// indices = higher-altitude, finer-grained cloud decks. Pre-#529 these
/// were inline literals at every WTHR layer site.
// Shared with `sky.glsl`'s per-layer cloud mip offset (#4230), so it is
// defined once in the renderer's shader-constant table.
pub(crate) use byroredux_renderer::shader_constants::CLOUD_TILE_SCALE_LAYER_0;
pub(crate) const CLOUD_TILE_SCALE_LAYER_1: f32 = 0.20;
pub(crate) const CLOUD_TILE_SCALE_LAYER_2: f32 = 0.25;
pub(crate) const CLOUD_TILE_SCALE_LAYER_3: f32 = 0.30;

/// Derive a per-WTHR cloud tile scale from the authored DDS width.
///
/// `cloud_tile_scale = baseline * CLOUD_REF_WIDTH / authored_width`
///
/// Falls back to `baseline` when the DDS header is unparseable or the
/// width comes back as zero — keeps the visual identical to pre-#529
/// behaviour for any cloud sprite at the 512² reference resolution.
///
/// Pure helper so the math has a unit test without standing up Vulkan.
pub(crate) fn cloud_tile_scale_for_dds(dds_bytes: &[u8], baseline: f32) -> f32 {
    match byroredux_renderer::vulkan::dds::parse_dds(dds_bytes) {
        Ok(meta) if meta.width > 0 => baseline * CLOUD_REF_WIDTH / meta.width as f32,
        _ => baseline,
    }
}

/// Diagnostic snapshot of an authored cloud DDS — width × height,
/// compressed/uncompressed, mip-chain depth — for the
/// `resolve_cloud_layer` log line. Returned as a pre-formatted string
/// so the log site can stay terse.
///
/// Added for #730 / EXT-RENDER-2: the user reported visible texel
/// boundaries on FNV WastelandNV clouds despite the bindless sampler
/// being LINEAR/LINEAR/REPEAT/anisotropic, and asked for the cloud
/// sprite's actual dimensions in the bootstrap log so the next
/// streaming session reveals whether the artefact is "tiny DDS
/// magnified hard" vs. "missing mip chain in `from_rgba`" (which
/// hard-codes `mip_levels(1)`).
fn cloud_dds_diag(dds_bytes: &[u8]) -> String {
    match byroredux_renderer::vulkan::dds::parse_dds(dds_bytes) {
        Ok(meta) => format!(
            "{}×{} {} mips={}",
            meta.width,
            meta.height,
            if meta.compressed { "BC" } else { "RGBA" },
            meta.mip_count,
        ),
        Err(_) => "unparseable DDS".to_string(),
    }
}

/// Resolve a single WTHR cloud layer end-to-end:
///   path → archive extract → DDS upload → (handle, tile_scale).
///
/// Returns `(0, 0.0)` (texture handle 0 = fallback, scale 0.0 = shader
/// branch-skips the layer) when the path is absent, the texture isn't
/// in any loaded archive, or the DDS upload fails. The tile scale is
/// derived per-WTHR from the authored DDS width via
/// [`cloud_tile_scale_for_dds`] so cloud density tracks the sprite's
/// authored resolution rather than a fixed per-layer constant. See #529.
///
/// Collapses 4 near-identical match blocks (one per layer) that were
/// drifting in log message wording and error handling.
fn resolve_cloud_layer(
    path: Option<&str>,
    baseline_scale: f32,
    layer_label: &str,
    tex_provider: &TextureProvider,
    ctx: &mut VulkanContext,
) -> (u32, f32) {
    let Some(path) = path else {
        return (0, 0.0);
    };
    // Peek the DDS to derive cloud_tile_scale from the authored width
    // (#529). The handle itself is resolved through `resolve_texture`
    // below — sharing the same `strip_build_prefix` + `acquire_by_path`
    // canonicalization every other texture consumer uses (#528 /
    // FNV-CELL-2). Pre-fix the cloud path called `texture_registry.load_dds`
    // directly with the raw archive path, so a future TOD-crossfade
    // system resolving the same cloud sprite through `resolve_texture`
    // would key on the stripped path and miss the cache — re-uploading
    // every cloud layer on the crossfade tick.
    let Some(dds_bytes) = tex_provider.extract(path) else {
        log::debug!(
            "Cloud layer {} texture '{}' not in archives",
            layer_label,
            path
        );
        return (0, 0.0);
    };
    let scale = cloud_tile_scale_for_dds(&dds_bytes, baseline_scale);
    let diag = cloud_dds_diag(&dds_bytes);
    // Drop the peeked bytes — `resolve_texture` will re-extract on the
    // cache-miss path (cloud loads run once per cell transition, so the
    // duplicate extract is irrelevant). On the cache-hit path (e.g. a
    // future TOD crossfade re-entering the same WTHR) the registry
    // bumps the existing slot's refcount via `acquire_by_path` without
    // re-extracting.
    drop(dds_bytes);
    let h = crate::asset_provider::resolve_texture(ctx, tex_provider, Some(path));
    if h == ctx.texture_registry.fallback() {
        log::warn!(
            "Cloud layer {} '{}' resolved to fallback — disabling layer",
            layer_label,
            path,
        );
        return (0, 0.0);
    }
    log::info!(
        "Cloud layer {} '{}' → handle {} (tile_scale {:.3}, {})",
        layer_label,
        path,
        h,
        scale,
        diag,
    );
    (h, scale)
}

/// Insert exterior worldspace lighting + sky resources into the world,
/// driven by the (already-resolved) climate + default-weather sitting
/// on the streaming context. Worldspace-wide concern, run once at
/// streaming bootstrap rather than per cell load.
///
/// Falls back to a procedural Mojave-style warm desert sky when the
/// worldspace has no climate / no default weather (common for stub
/// worldspaces and bare-DLC parses). Pre-#M40 this was inlined in the
/// `--grid` CLI arm next to the bulk loader; factoring it out lets
/// the streaming system bootstrap reuse it.
/// Which prior-worldspace sky-texture handles [`apply_worldspace_weather`]
/// must `drop_texture` when it re-acquires a new set (#1339). Takes the
/// previous `SkyParamsRes::texture_indices()` (the 4 cloud layers + CLMT
/// sun sprite) or `None` on the first worldspace entry. Skips `0`
/// (procedural / absent layer) and the registry `fallback` slot — the same
/// skip rule as the cell-unload texture sweep. Pure so the release set is
/// unit-testable without a `VulkanContext`.
fn sky_textures_to_release(prev: Option<[u32; 5]>, fallback: u32) -> Vec<u32> {
    prev.into_iter()
        .flatten()
        .filter(|&h| h != 0 && h != fallback)
        .collect()
}

pub(crate) fn apply_worldspace_weather(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    wctx: &cell_loader::ExteriorWorldContext,
) {
    apply_environment(
        world,
        ctx,
        tex_provider,
        wctx,
        wctx.climate.as_ref(),
        wctx.default_weather.as_ref(),
        wctx.default_weather_source,
    );
    install_ground_cover(world, tex_provider, wctx);
}

/// Install the canonical lighting / sky / weather resources for one
/// resolved `(climate, weather)` pair.
///
/// Split out of [`apply_worldspace_weather`] (#2451) because the pair is
/// not always the worldspace's: a cell with an `XCCM` override supplies
/// its own, via [`apply_cell_weather`]. Everything here is
/// climate-scoped — the sky textures, the TOD breakpoints, the weather
/// crossfade. Ground cover stays with the worldspace wrapper: it is
/// keyed by the worldspace name chain, not by the climate in effect.
fn apply_environment(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    wctx: &cell_loader::ExteriorWorldContext,
    climate: Option<&byroredux_plugin::esm::records::ClimateRecord>,
    default_weather: Option<&byroredux_plugin::esm::records::WeatherRecord>,
    source: crate::env_translate::WeatherSource,
) {
    let image_spaces = crate::env_translate::ImageSpaceSources {
        worldspaces: &wctx.record_index.cells.worldspaces,
        worldspace_key: &wctx.worldspace_key,
        image_spaces: &wctx.record_index.image_spaces,
        modifiers: &wctx.record_index.imagespace_modifiers,
    };
    install_environment(
        world,
        ctx,
        tex_provider,
        climate,
        default_weather,
        source,
        &wctx.record_index.weathers,
        &image_spaces,
        Some(wctx.record_index.game),
    );
}

/// The one funnel every outdoor-environment install goes through: pick the weather (a script's
/// forced one over the climate's `default_weather`, #6028), record what the install is built from
/// ([`InstalledOutdoorEnvironment`]), and install. Recording here, not at each caller, keeps the
/// record true however the environment arrived: a worldspace bootstrap, a cell's `XCCM`, a
/// Show-Sky interior, or a forced-weather re-apply.
#[allow(clippy::too_many_arguments)] // The record chain's pieces, passed apart so each caller lends what it holds.
fn install_environment(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    climate: Option<&byroredux_plugin::esm::records::ClimateRecord>,
    default_weather: Option<&byroredux_plugin::esm::records::WeatherRecord>,
    source: crate::env_translate::WeatherSource,
    weathers: &std::collections::HashMap<u32, byroredux_plugin::esm::records::WeatherRecord>,
    image_spaces: &crate::env_translate::ImageSpaceSources<'_>,
    game: Option<GameKind>,
) {
    let weather = forced_or(world, weathers, default_weather);
    // The record chain's own source is kept as given, a force or not: a re-apply hands it back in
    // (`apply_forced_weather_in_interior`), so a `Forced` stored here would outlive the release.
    // `weather_source_line` names a forced weather from `forced_weather` (VLM-REG-006, #7572).
    world.insert_resource(InstalledOutdoorEnvironment {
        climate: climate.map(|c| c.form_id),
        default_weather: default_weather.map(|w| w.form_id),
        forced_weather: forced_weather_form(world),
        source,
    });
    apply_environment_with_sources(world, ctx, tex_provider, climate, weather, image_spaces, game);
}

/// Whether the weather a script has forced differs from the one the installed environment was
/// built against, i.e. whether the sky needs re-installing. With no environment recorded yet,
/// nothing was built against a forced weather.
fn forced_weather_changed(world: &World) -> bool {
    let installed = world
        .try_resource::<InstalledOutdoorEnvironment>()
        .map(|installed| installed.forced_weather)
        .unwrap_or(None);
    installed != forced_weather_form(world)
}

/// The weather form a script forced (ObScript `ForceWeather` / `SetWeather`), `None` when
/// none holds.
fn forced_weather_form(world: &World) -> Option<u32> {
    world
        .try_resource::<byroredux_scripting::obscript_state::ForcedWeather>()
        .and_then(|forced| forced.weather)
}

/// The weather a script forced replaces the climate's own `default_weather`. Every
/// environment install takes its weather through this, the exterior's and a Show-Sky
/// interior's alike (#6028).
fn forced_or<'a>(
    world: &World,
    weathers: &'a std::collections::HashMap<u32, byroredux_plugin::esm::records::WeatherRecord>,
    default_weather: Option<&'a byroredux_plugin::esm::records::WeatherRecord>,
) -> Option<&'a byroredux_plugin::esm::records::WeatherRecord> {
    forced_weather_form(world)
        .and_then(|form| weathers.get(&form))
        .or(default_weather)
}

/// Switch the exterior to the weather a script forced, or back to the climate's own when the override
/// is released: ObScript `ForceWeather` / `SetWeather` ("switch to the specified weather at once"),
/// `ReleaseWeatherOverride`. The sky is re-installed only when the forced weather differs from the one
/// the installed environment was built against ([`InstalledOutdoorEnvironment`]); an interior does the
/// same through [`apply_forced_weather_in_interior`] (#6309). The switch snaps: the worldspace-change
/// cross-fade is collapsed to its target. `true` when the sky was re-installed.
pub(crate) fn apply_forced_weather(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    wctx: &cell_loader::ExteriorWorldContext,
    applied: crate::components::AppliedWeather,
) -> bool {
    if !forced_weather_changed(world) {
        return false;
    }
    let forced = forced_weather_form(world);
    let previous = world
        .try_resource::<InstalledOutdoorEnvironment>()
        .and_then(|installed| installed.forced_weather);
    let climate = applied
        .climate
        .and_then(|form| wctx.record_index.climates.get(&form))
        .or(wctx.climate.as_ref());
    // The weather the cell's own chain resolved (VLM-REG: a region's table included), not the
    // climate's default, so releasing a force returns to what the cell would have had.
    let (default, source) = match applied.weather.and_then(|form| wctx.record_index.weathers.get(&form)) {
        Some(weather) => (Some(weather), applied.source),
        None => (
            climate
                .and_then(|c| crate::env_translate::resolve_default_weather(c, &wctx.record_index.weathers))
                .map(|(wthr, _)| wthr)
                .or(wctx.default_weather.as_ref()),
            crate::env_translate::WeatherSource {
                class: crate::env_translate::WeatherSourceClass::Climate,
                climate: climate.map(|c| c.form_id),
                ..Default::default()
            },
        ),
    };
    log::info!("Forced weather {previous:08X?} -> {forced:08X?}: re-applying the exterior sky");
    apply_environment(world, ctx, tex_provider, wctx, climate, default, source);
    // `ForceWeather` "forces the weather to immediately switch" (GECK): no 8 s fade.
    collapse_weather_transition(world);
    true
}

/// The loaded interior (its index and lower-cased cell EDID) when a forced-weather change is
/// waiting to be applied to it, else `None`. Cheap, so the per-frame step can ask it before paying
/// for an archive provider (#6309).
pub(crate) fn interior_forced_weather_pending(
    world: &World,
) -> Option<(std::sync::Arc<byroredux_plugin::esm::records::EsmIndex>, String)> {
    if !forced_weather_changed(world) {
        return None;
    }
    if !world
        .try_resource::<CellLightingRes>()
        .is_some_and(|lighting| lighting.is_interior)
    {
        return None;
    }
    // Both are absent mid-transition, and in loose-NIF / exterior modes.
    let index = std::sync::Arc::clone(&world.try_resource::<cell_loader::LoadedCellIndex>()?.0);
    let cell = world
        .try_resource::<cell_loader::CurrentCellContext>()?
        .cell_editor_id
        .to_ascii_lowercase();
    Some((index, cell))
}

/// [`apply_forced_weather`] for a player standing in an interior (#6309). The streaming step that
/// calls it in an exterior session does not run here, so a `ForceWeather` / `ReleaseWeatherOverride`
/// issued indoors never reached the sky: a Show-Sky interior kept the climate default, and an
/// ordinary interior's window-portal palette (`SkyParamsRes`) kept the weather it entered with.
///
/// A Show-Sky cell re-runs its own install ([`apply_show_sky_interior_climate`]). Any other interior
/// re-installs the outdoor environment it inherited, from the climate and default weather recorded in
/// [`InstalledOutdoorEnvironment`] (the exterior's streaming state that held them is gone), through
/// the same funnel and the same snap. Does nothing until an interior is fully loaded (its
/// `CurrentCellContext` is absent mid-transition). `true` when the sky was re-installed.
///
/// The funnel writes the *exterior's* cell lighting, sun gate and base image space (a cell load
/// follows it with `apply_interior_cell_lighting`, which puts the room's own back; this call has
/// nothing after it). The room's three are therefore set aside around the install and restored,
/// so only the outdoor lanes (`SkyParamsRes`, `WeatherDataRes`) take the new weather (#6406).
pub(crate) fn apply_forced_weather_in_interior(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
) -> bool {
    let Some((index, cell_editor_id)) = interior_forced_weather_pending(world) else {
        return false;
    };
    let installed = world
        .try_resource::<InstalledOutdoorEnvironment>()
        .map(|installed| *installed)
        .unwrap_or_default();
    log::info!(
        "Forced weather {:08X?} -> {:08X?}: re-applying the interior's outdoor sky",
        installed.forced_weather,
        forced_weather_form(world),
    );
    let show_sky_cell = index
        .cells
        .cells
        .get(&cell_editor_id)
        .filter(|cell| cell.show_sky.unwrap_or(false));
    let room = InteriorOwnedState::take(world);
    let reapplied = show_sky_cell.is_some_and(|cell| {
        apply_show_sky_interior_climate(world, ctx, tex_provider, &index, cell)
    });
    if !reapplied {
        let climate = installed.climate.and_then(|form| index.climates.get(&form));
        let default = installed.default_weather.and_then(|form| index.weathers.get(&form));
        let image_spaces = crate::env_translate::ImageSpaceSources {
            worldspaces: &index.cells.worldspaces,
            worldspace_key: "",
            image_spaces: &index.image_spaces,
            modifiers: &index.imagespace_modifiers,
        };
        install_environment(
            world,
            ctx,
            tex_provider,
            climate,
            default,
            installed.source,
            &index.weathers,
            &image_spaces,
            Some(index.game),
        );
    }
    room.restore(world);
    collapse_weather_transition(world);
    true
}

/// What an interior cell owns that an environment install overwrites with the exterior's: its
/// lighting (XCLL / LGTM), the Show-Sky gate and its base image space (`XCIM`). Set aside around a
/// mid-session install and put back after it (#6406); `weather_system` leaves all three alone only
/// while the lighting is still `is_interior`.
struct InteriorOwnedState {
    lighting: Option<CellLightingRes>,
    sky_exposure: Option<bool>,
    image_space: Option<byroredux_scripting::ImageSpaceBase>,
}

impl InteriorOwnedState {
    fn take(world: &mut World) -> Self {
        Self {
            lighting: world.remove_resource::<CellLightingRes>(),
            sky_exposure: world
                .try_resource::<crate::components::InteriorSkyExposureRes>()
                .map(|exposure| exposure.0),
            image_space: world
                .try_resource::<byroredux_scripting::ImageSpaceBase>()
                .map(|base| *base),
        }
    }

    fn restore(self, world: &mut World) {
        if let Some(lighting) = self.lighting {
            world.insert_resource(lighting);
        }
        if let Some(exposure) = self.sky_exposure {
            world.insert_resource(crate::components::InteriorSkyExposureRes(exposure));
        }
        if let Some(base) = self.image_space {
            world.insert_resource(base);
        }
    }
}

fn apply_environment_with_sources(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    climate: Option<&byroredux_plugin::esm::records::ClimateRecord>,
    default_weather: Option<&byroredux_plugin::esm::records::WeatherRecord>,
    image_spaces: &crate::env_translate::ImageSpaceSources<'_>,
    game: Option<GameKind>,
) {
    // Bootstrap sun direction from the canonical sun model (EXAL step 4):
    // `tod_hours` + the engine south-tilt drive `compute_sun_arc` — the same
    // model `weather_system` runs every frame — so the initial resources seed
    // consistently instead of with an arbitrary vector. `weather_system`
    // overwrites this on frame 1 from the live game hour. Q1 settled that the
    // sun-path is engine-defined (no authored latitude exists); see
    // docs/engine/exal.md §9.
    use crate::systems::weather::{compute_sun_arc, DEFAULT_TOD_HOURS};
    // The clock survives worldspace transitions. Seed the replacement sky
    // from that live hour rather than flashing back to the process default
    // until `weather_system` runs on the next frame.
    let bootstrap_hour = bootstrap_game_hour(world);
    // #1339 / #1770 — capture the prior worldspace's sky-texture handles BEFORE
    // either branch re-acquires (the WTHR path bumps a refcount per cloud/sun
    // layer; the procedural fallback installs a texture-less sky). Released
    // after the new `SkyParamsRes` is installed on BOTH branches, so handles
    // shared with the new worldspace stay resident (acquire-new-then-release-
    // old). Worldspace-scoped, survive per-cell unload (#1199); this re-acquire
    // is the only release point. First call: `None`.
    let prev_sky_textures = world
        .try_resource::<SkyParamsRes>()
        .map(|s| s.texture_indices());
    // #2511 / REN-D18-NEW-02 — collapse any transition still in flight
    // from a PRIOR worldspace change before this one installs a new
    // transition (WTHR branch) or replaces `WeatherDataRes` outright
    // (procedural-fallback branch). See the function doc for the two
    // failure modes this prevents.
    collapse_weather_transition(world);
    // M47.2 — `Weather.GetCurrentWeather()` answers with this weather.
    if let Some(mut current) = world.try_resource_mut::<byroredux_scripting::CurrentWeather>() {
        current.0 = default_weather.map(|wthr| wthr.form_id);
    }
    if let Some(wthr) = default_weather {
        let sun_dir = compute_sun_arc(
            bootstrap_hour,
            crate::env_translate::climate_tod_hours(climate),
        )
        .0;
        // Canonical day-slot lighting (EXAL boundary). The per-frame
        // `weather_system` then advances through the stored NAM0 table.
        let lighting = crate::env_translate::translate_exterior_cell_lighting(wthr, sun_dir);
        // Resolve the 4 WTHR cloud layers + CLMT sun sprite — the only
        // VulkanContext-coupled step (#529 derives tile_scale from the
        // authored DDS width; #478 resolves the FNAM sun sprite). The
        // translate stays pure (EXAL §3): handles in, canonical out.
        let cloud_layers = [
            resolve_cloud_layer(
                wthr.cloud_textures[0].as_deref(),
                CLOUD_TILE_SCALE_LAYER_0,
                "0",
                tex_provider,
                ctx,
            ),
            resolve_cloud_layer(
                wthr.cloud_textures[1].as_deref(),
                CLOUD_TILE_SCALE_LAYER_1,
                "1",
                tex_provider,
                ctx,
            ),
            resolve_cloud_layer(
                wthr.cloud_textures[2].as_deref(),
                CLOUD_TILE_SCALE_LAYER_2,
                "2",
                tex_provider,
                ctx,
            ),
            resolve_cloud_layer(
                wthr.cloud_textures[3].as_deref(),
                CLOUD_TILE_SCALE_LAYER_3,
                "3",
                tex_provider,
                ctx,
            ),
        ];
        let sun_sprite = resolve_sun_sprite(climate, tex_provider, ctx);
        let sky = crate::env_translate::translate_sky(
            wthr,
            sun_dir,
            crate::env_translate::SkyTextures {
                cloud_layers,
                sun_sprite,
            },
            // #5179 — seed the published breakpoints from the same climate
            // the WATR-side `translate_weather` seeds `WeatherDataRes` with,
            // so the sky resource carries the effective dawn/dusk bands from
            // the first frame (`weather_system` keeps them republished,
            // blending across a WTHR cross-fade).
            crate::env_translate::climate_tod_hours(climate),
            // CLD-ZONE-001/003 — zone profile lookup by (game, worldspace),
            // inheriting through the WNAM chain.
            game,
            Some(image_spaces.worldspace_key),
            Some(&image_spaces.worldspaces),
        );
        log::info!(
            "WTHR '{}': zenith={:?} horizon={:?} sun={:?} ambient={:?} sunlight={:?} fog_color={:?} fog_day={:.0}\u{2013}{:.0}",
            wthr.editor_id,
            sky.zenith_color,
            sky.horizon_color,
            sky.sun_color,
            lighting.ambient,
            lighting.directional_color,
            lighting.fog_color,
            lighting.fog_near,
            lighting.fog_far,
        );
        world.insert_resource(lighting);
        world.insert_resource(sky);
        // #1339 — release the prior worldspace's sky textures now that the
        // new set is acquired + installed. `drop_texture` decrements the
        // refcount: a handle shared with the new worldspace drops back to
        // its prior count (stays resident); one unique to the old worldspace
        // hits 0 and frees its bindless slot + VkImage. Without this, every
        // interior→exterior / exterior→exterior worldspace transition leaked
        // up to 5 textures (4 cloud layers + 1 CLMT sun sprite).
        let sky_fallback = ctx.texture_registry.fallback();
        for handle in sky_textures_to_release(prev_sky_textures, sky_fallback) {
            ctx.texture_registry.drop_texture(&ctx.device, handle);
        }
        // #803 — cloud scroll lives on `CloudSimState`, which survives
        // cell transitions. Seed the field on first
        // exterior load only; subsequent loads reuse the existing
        // accumulator so clouds resume drift across interior visits.
        init_cloud_sim(world);
        // Surface response is simulation state, not authored WTHR data.
        // Seed it once so rain/snow survives cell streaming and the interior
        // visits that deliberately preserve worldspace weather.
        world.init_resource::<WeatherSurfaceState>();
        // Full NAM0 table + per-climate TOD breakpoints + Skyrim DALC cube
        // (Z-up→Y-up once) + the exterior's base image space (this weather's
        // IMSP, else the worldspace's inherited INAM, #4914/#4416, plus the
        // FO3/FNV weather IMAD per time of day), all
        // resolved at the EXAL boundary — the translation is the single
        // authority for the whole WeatherDataRes.
        let new_weather = crate::env_translate::translate_weather(
            wthr,
            climate,
            image_spaces,
            game,
        );
        // First-time bootstrap: insert directly. A subsequent worldspace
        // change (door-walking interior↔exterior, M40 Phase 2) will
        // trigger the 8-second crossfade via WeatherTransitionRes.
        // #4902 — the provisional default an interior-only boot installed is
        // not a weather the player saw: replace it directly as well.
        if take_weather_crossfade_eligibility(world) {
            world.insert_resource(WeatherTransitionRes {
                target: new_weather,
                elapsed_secs: 0.0,
                duration_secs: 8.0,
                done: false,
            });
        } else {
            world.insert_resource(new_weather);
            ensure_game_time(world);
        }
    } else {
        // Procedural fallback — warm Mojave desert sky. Same defaults
        // the bulk loader used pre-#M40 when a worldspace had no
        // climate / weather. Factored out (#542 / M33-10) so the
        // procedural-fallback branch also installs `GameTimeRes` +
        // a synthetic `WeatherDataRes` — without those,
        // `weather_system` early-returns and the fallback sun stays
        // pinned at its initial direction forever, freezing exterior
        // lighting on any cell whose worldspace failed to resolve a
        // climate / weather (corrupt ESM, broken plugin, bespoke
        // synthetic test cell).
        let sun_dir = compute_sun_arc(bootstrap_hour, DEFAULT_TOD_HOURS).0;
        insert_procedural_fallback_resources(world, sun_dir);
        // A resolved (if climateless) worldspace now owns the environment.
        world.remove_resource::<crate::components::ProvisionalOutdoorEnvironment>();
        // #1770 — the procedural fallback installs a texture-less sky, so it
        // must release the prior worldspace's sky handles too. Without this, a
        // transition into a climateless worldspace (corrupt/partial ESM, mod
        // worldspace with no CLMT, synthetic cell) leaked up to 5 textures
        // (4 cloud layers + CLMT sun sprite). Mirrors the WTHR branch's
        // acquire-new-then-release-old; the procedural sky has all-zero indices
        // so every prior unique handle correctly drops to 0 and frees.
        let sky_fallback = ctx.texture_registry.fallback();
        for handle in sky_textures_to_release(prev_sky_textures, sky_fallback) {
            ctx.texture_registry.drop_texture(&ctx.device, handle);
        }
    }

    // #2827 / REN-D18-01 — both branches above seed the sky palette /
    // fog / `sun_intensity` at a fixed TOD_DAY-equivalent slot (only the
    // sun *direction* honours `bootstrap_hour`, #7a851ab9); `weather_system`
    // corrects the mismatch, but only on the NEXT scheduler tick. At boot
    // (`setup_scene` → `scheduler.run` before the first render) that's
    // invisible. On a mid-session call — `step_cell_transition` /
    // `step_streaming`'s XCCM override / `debug_load.rs` — the scheduler
    // already ran for this frame; without a resample here, the seeded
    // values are exactly what that frame renders: a full-intensity
    // noon-palette sky with whatever sun direction the live hour actually
    // computed (including the below-horizon night sentinel). A `dt = 0.0`
    // tick advances no clock and no in-flight crossfade (`elapsed_secs +=
    // 0.0`), so this renders the correct live-hour TOD sample of exactly
    // the weather that was just installed (or the crossfade's own t = 0
    // starting sample) — the same idiom `commands::time::resample_lighting`
    // already uses for the console clock commands. Harmless at boot: the
    // scheduler's own `weather_system(world, dt)` runs moments later and
    // simply resamples again from the (by-then-ticked) clock.
    crate::systems::weather_system(world, 0.0);
    // #6026 — `resolve_cloud_layer` / `resolve_sun_sprite` only *queue* their
    // DDS (`resolve_texture` reserves a bindless slot pointing at the fallback
    // checkerboard); the engine has no per-frame flush, so the owner of the
    // batch must drain it. The exterior callers are followed by a cell load that
    // flushes, but a Show-Sky interior's `finish` runs after `load_references`'
    // flush and a mid-session `ForceWeather` re-apply is followed by nothing —
    // there the clouds would sample the checkerboard for the life of the cell
    // (and `finish`'s #3320 `debug_assert` trips). Flushing here, once, covers
    // every caller; with nothing queued (a cache hit) it is one integer read.
    super::flush_pending_loose_textures(ctx);
}

fn show_sky_interior_climate<'a>(
    show_sky: bool,
    cell_climate_override: Option<u32>,
    climates: &'a std::collections::HashMap<u32, byroredux_plugin::esm::records::ClimateRecord>,
    weathers: &'a std::collections::HashMap<u32, byroredux_plugin::esm::records::WeatherRecord>,
) -> Option<(
    &'a byroredux_plugin::esm::records::ClimateRecord,
    &'a byroredux_plugin::esm::records::WeatherRecord,
)> {
    if !show_sky {
        return None;
    }
    let climate_id =
        crate::env_translate::resolve_cell_climate(cell_climate_override, None, climates)?;
    let climate = climates.get(&climate_id)?;
    let (weather, _) = crate::env_translate::resolve_default_weather(climate, weathers)?;
    Some((climate, weather))
}

/// Apply the authored XCCM climate to an interior that exposes the outdoor
/// sky. The environment installer is shared with exterior cell overrides so
/// cloud textures, TOD lighting and weather transitions follow the same path.
pub(crate) fn apply_show_sky_interior_climate(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    index: &byroredux_plugin::esm::records::EsmIndex,
    cell: &byroredux_plugin::esm::cell::CellData,
) -> bool {
    let show_sky = cell.show_sky.unwrap_or(false);
    let climate_id = cell.climate_override;
    // Skyrim / FO4: `XCCM` names a region, and the interior takes its weather from that region's
    // own table (VLM-REG-009); every interior that does so in the vanilla masters shows the sky
    // (Skyrim 214 of 214, FO4 79 of 79). Pre-Skyrim `XCCM` is a climate and takes the path below.
    let region_pick = cell.sky_region.filter(|_| show_sky).and_then(|region| {
        let globals = world.try_resource::<byroredux_scripting::Globals>();
        let global_value = |form: u32| {
            cell_loader::weather_global_value(globals.as_deref(), &index.globals, form)
        };
        crate::env_translate::resolve_interior_region_weather(
            &crate::env_translate::InteriorSkyInputs {
                regions: &index.regions,
                climates: &index.climates,
                weathers: &index.weathers,
                worldspaces: &index.cells.worldspaces,
                worldspace_climates: &index.cells.worldspace_climates,
            },
            region,
            &global_value,
        )
    });
    let (climate, weather, source) = if let Some(pick) = region_pick {
        (pick.climate, pick.weather.expect("a region pick always carries its weather"), pick.source)
    } else if let Some((climate, weather)) =
        show_sky_interior_climate(show_sky, climate_id, &index.climates, &index.weathers)
    {
        (
            Some(climate),
            weather,
            crate::env_translate::WeatherSource {
                class: crate::env_translate::WeatherSourceClass::CellClimate,
                climate: Some(climate.form_id),
                ..Default::default()
            },
        )
    } else {
        if show_sky {
            if let Some(climate_id) = climate_id
                && let Some(climate) = index.climates.get(&climate_id) {
                    log::warn!(
                        "Show-Sky interior '{}' climate {:08X} has no default weather — keeping the current sky",
                        cell.editor_id,
                        climate.form_id,
                    );
                }
            if let Some(region) = cell.sky_region {
                log::warn!(
                    "Show-Sky interior '{}' names region {:08X} with no usable Weather table — keeping the current sky",
                    cell.editor_id,
                    region,
                );
            }
        }
        return false;
    };

    // `apply_environment_with_sources` samples the weather immediately, so
    // set the interior gate before it resamples the sky for the first frame.
    world.insert_resource(crate::components::InteriorSkyExposureRes(true));
    let image_spaces = crate::env_translate::ImageSpaceSources {
        worldspaces: &index.cells.worldspaces,
        worldspace_key: "",
        image_spaces: &index.image_spaces,
        modifiers: &index.imagespace_modifiers,
    };
    // A weather a script holds wins over the climate's default here too (#6028).
    install_environment(
        world,
        ctx,
        tex_provider,
        climate,
        Some(weather),
        source,
        &index.weathers,
        &image_spaces,
        Some(index.game),
    );
    true
}

/// Re-resolve the weather in effect for the cell the player just entered, re-applying sky +
/// weather when it differs from what is installed (#2451 / EXAL-03 — the per-cell `XCCM` hook —
/// and the Volumetric Lighting PRD's region weather, VLM-REG).
///
/// The weather is chosen by [`crate::env_translate::resolve_cell_weather`]: the cell's own `XCCM`
/// climate, else the weather table of the regions whose polygons cover the cell, else the
/// worldspace climate's default. `applied` is what currently drives the installed resources
/// (`WorldStreamingState::applied_weather`, seeded at bootstrap); `evaluated_grid`
/// (`WorldStreamingState::climate_override_grid`) is the grid cell last evaluated: each cell is
/// resolved once, success or failure (#5529). Returns `true` when the environment was re-applied.
///
/// Crossing into a new cell also releases a forced weather that was set without the override lock
/// (VLM-REG-014, [`release_unlocked_forced_weather`]); the forced-weather step that runs next
/// re-installs the cell's own weather.
///
/// Runs a resolve only once per grid cell, so the common frame costs one `Option` compare. The
/// re-apply goes through [`apply_environment`], so a change gets the same 8-second
/// `WeatherTransitionRes` cross-fade and acquire-new-then-release-old sky-texture handling as a
/// worldspace change; it does not snap (VLM-REG-007). Ground cover is deliberately not
/// re-installed: it is keyed by the worldspace name chain.
pub(crate) fn apply_cell_weather(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    wctx: &cell_loader::ExteriorWorldContext,
    player_grid: (i32, i32),
    applied: &mut crate::components::AppliedWeather,
    evaluated_grid: &mut Option<(i32, i32)>,
) -> bool {
    let crossing = evaluated_grid.is_some();
    if !claim_climate_evaluation(evaluated_grid, player_grid) {
        return false;
    }
    if crossing {
        release_unlocked_forced_weather(world);
    }
    let index = &wctx.record_index;
    let cell = index
        .cells
        .exterior_cells
        .get(&wctx.worldspace_key)
        .and_then(|cells| cells.get(&player_grid));
    let resolved = {
        let globals = world.try_resource::<byroredux_scripting::Globals>();
        let global_value = |form: u32| {
            cell_loader::weather_global_value(globals.as_deref(), &index.globals, form)
        };
        crate::env_translate::resolve_cell_weather(
            &crate::env_translate::CellWeatherInputs {
                regions: &index.regions,
                climates: &index.climates,
                weathers: &index.weathers,
                worldspace_form: index
                    .cells
                    .worldspaces
                    .get(&wctx.worldspace_key)
                    .map_or(0, |w| w.form_id),
                worldspace_climate: wctx.climate.as_ref().map(|c| c.form_id),
            },
            cell.and_then(|c| c.climate_override),
            player_grid,
            &global_value,
        )
    };
    let next = crate::components::AppliedWeather {
        climate: resolved.climate.map(|c| c.form_id),
        weather: resolved.weather.map(|w| w.form_id),
        source: resolved.source,
    };
    if resolved.climate.is_some() && resolved.weather.is_none() {
        // The climate resolves, but its weather list is empty or points at WTHR records this load
        // order never supplied. Applying it would drop the sky into the procedural fallback —
        // further from the author's intent than the sky already showing. Leave `applied`
        // untouched so a different cell is still re-evaluated; this cell is not retried
        // (`evaluated_grid`, #5529).
        log::warn!(
            "Cell ({},{}) climate {:08X?} resolves no weather — keeping the current sky",
            player_grid.0,
            player_grid.1,
            next.climate,
        );
        return false;
    }
    if next.climate == applied.climate && next.weather == applied.weather {
        // The same weather by a different record: only the diagnostic changes.
        if next.source != applied.source {
            if let Some(mut installed) = world.try_resource_mut::<InstalledOutdoorEnvironment>() {
                installed.source = next.source;
            }
            applied.source = next.source;
        }
        return false;
    }

    log::info!(
        "Cell ({},{}) weather change: climate {:08X?} → {:08X?}, weather {:08X?} → {:08X?} ('{}', source {}{})",
        player_grid.0,
        player_grid.1,
        applied.climate,
        next.climate,
        applied.weather,
        next.weather,
        resolved.weather.map(|w| w.editor_id.as_str()).unwrap_or("<none>"),
        next.source.class.label(),
        next.source.region.map(|r| format!(" region {r:08X}")).unwrap_or_default(),
    );
    apply_environment(world, ctx, tex_provider, wctx, resolved.climate, resolved.weather, next.source);
    *applied = next;
    true
}

/// Release a forced weather that was set without the override lock, so the weather the cell's own
/// chain resolves takes over at the next cell crossing (VLM-REG-014). The locked form (ObScript
/// `ForceWeather <w> 1`, `weather.force <w> lock`) is left until `ReleaseWeatherOverride`
/// (VLM-REG-006): the GECK's "If OverrideWeatherFlag is 1, the weather will not change again until
/// ReleaseWeatherOverride is called". Returns whether a force was released.
fn release_unlocked_forced_weather(world: &mut World) -> bool {
    let Some(mut forced) = world.try_resource_mut::<byroredux_scripting::obscript_state::ForcedWeather>() else {
        return false;
    };
    if forced.weather.is_some() && !forced.locked {
        *forced = byroredux_scripting::obscript_state::ForcedWeather::default();
        return true;
    }
    false
}

/// #5529 — whether [`apply_cell_weather`] should evaluate
/// `player_grid`, recording it as evaluated when it should.
///
/// The override is a pure function of the grid cell: `wctx`'s CELL / CLMT /
/// WTHR data never changes within a `WorldStreamingState`'s lifetime. So one
/// evaluation per grid cell is the whole answer, and a *failed* evaluation
/// (an `XCCM` that is no parsed CLMT, or a CLMT with no resolvable default
/// weather) must not be retried until the player leaves the cell — retrying
/// it re-ran the resolve, the stand-in weather EDID scan and a `warn!`
/// on every frame the player stood there. `evaluated_grid` is the same
/// grid-keyed cache shape `applied_region_ambient` uses (#3679).
fn claim_climate_evaluation(evaluated_grid: &mut Option<(i32, i32)>, player_grid: (i32, i32)) -> bool {
    if *evaluated_grid == Some(player_grid) {
        return false;
    }
    *evaluated_grid = Some(player_grid);
    true
}

/// Re-resolve the REGN ambient-sound directive (EX-16 items 1 + 5,
/// #2372's `RegionAmbientRes`) for the exterior tile the player is
/// currently in. Background music is the music controller's
/// (`crate::music`), which reads the same region.
///
/// #3679 — `RegionAmbientRes::resolve` bottoms out in
/// `select_active_region_sound`, which collects and sorts a fresh `Vec`;
/// unlike [`apply_cell_weather`] it is NOT cheap enough to run
/// unconditionally every frame. `applied_region_ambient` (owned by the
/// caller's `WorldStreamingState`, same shape as `applied_climate_form`)
/// caches the resolved value against the `player_grid` it was resolved
/// for; `resolve()` only runs again once the player has actually left that
/// grid cell — the answer is otherwise identical, since `wctx`'s REGN/XCLR
/// data doesn't change within a `WorldStreamingState`'s lifetime (see the
/// field's own doc). The `RegionAmbientRes` *write* to the `World` is still
/// separately change-guarded below so a cache-refresh that resolves to the
/// same directive doesn't churn the resource. Called outside the grid-changed
/// guard in `step_streaming`, mirroring the climate override's own
/// placement — a session that starts (or a save that loads) inside a
/// region-tagged cell must get its ambient directive applied immediately,
/// not only on the first subsequent crossing.
pub(crate) fn apply_cell_region_ambient(
    world: &mut World,
    wctx: &cell_loader::ExteriorWorldContext,
    player_grid: (i32, i32),
    applied_region_ambient: &mut Option<((i32, i32), crate::components::RegionAmbientRes)>,
) {
    let ambient = match applied_region_ambient {
        Some((cached_grid, cached)) if *cached_grid == player_grid => *cached,
        _ => {
            let region_form_ids: &[u32] = wctx
                .record_index
                .cells
                .exterior_cells
                .get(&wctx.worldspace_key)
                .and_then(|cells| cells.get(&player_grid))
                .map(|cell| cell.regions.as_slice())
                .unwrap_or(&[]);
            let resolved = crate::components::RegionAmbientRes::resolve(
                region_form_ids,
                &wctx.record_index.regions,
            );
            *applied_region_ambient = Some((player_grid, resolved));
            resolved
        }
    };
    let previous = world
        .try_resource::<crate::components::RegionAmbientRes>()
        .map(|existing| *existing);
    if previous == Some(ambient) {
        return;
    }
    // Region music is the music controller's (`crate::music`): it follows the exterior context's
    // grid and resolves the region itself (MUS-SRC-002).
    world.insert_resource(ambient);
}

/// #3194 — sanitise a resolved `WindField` once, at the single install
/// site ([`install_ground_cover`]), so every consumer (SpeedTree billboard
/// sway, render-side water scroll, physics-side water scroll) inherits one
/// well-formed value instead of each re-deriving its own non-finite/
/// negative-gust guard. `f32::clamp` is NaN-transparent, so a malformed
/// field left unsanitised would otherwise propagate a NaN world rotation
/// onto every tree (EX-05). Falls back to dead calm rather than a
/// partially-poisoned field.
fn sanitize_wind(wind: WindField) -> WindField {
    if wind.is_well_formed() {
        wind
    } else {
        WindField::CALM
    }
}

/// EXAL ground-cover translate site (#2369, design §7).
///
/// Runs after both weather branches so the wind field reads whichever
/// `WeatherDataRes` was actually installed — WTHR-derived or procedural
/// fallback — rather than duplicating the translation per branch.
///
/// Both resources are *derived*: the palette from the worldspace identity, the
/// wind from the live weather. Neither is
/// saved; both are re-resolved on load, which is why they sit in the save
/// guard's `NOT_SAVED_BY_DESIGN` list rather than the registry.
///
/// The blade species are the engine's own, selected by climate (design
/// §12.12). `GRAS` records do not become blade species: their models are card
/// clumps, rocks, ferns and kelp rather than blades, and they belong to the
/// authored-model tier (#4413), resolved here into `AuthoredCover` for the
/// same climate. `GroundCoverPalette::resolve` guarantees a non-empty
/// palette, so the scatter pass never sees an empty one.
fn install_ground_cover(
    world: &mut World,
    tex_provider: &TextureProvider,
    wctx: &cell_loader::ExteriorWorldContext,
) {
    use crate::groundcover_translate::{
        resolve_palette_for_chain, resolve_wind, resolve_wind_with_direction,
    };

    let (wind_speed, wind_direction, grass_dimmer) = world
        .try_resource::<WeatherDataRes>()
        .map(|w| {
            (
                w.wind_speed,
                w.weather
                    .wind_direction_authored
                    .then_some(w.weather.wind_direction),
                w.grass_dimmer,
            )
        })
        .unwrap_or((0, None, 1.0));
    // Classify over the full WNAM ancestry, not the leaf name: FO3's
    // `MegatonWorld` carries no geographic signal of its own and reads as
    // temperate, when Megaton is a Capital Wasteland settlement.
    let chain = crate::env_translate::worldspace_name_chain(
        &wctx.record_index.cells.worldspaces,
        &wctx.worldspace_key,
    );
    let palette = resolve_palette_for_chain(&chain);
    let wind = sanitize_wind(match wind_direction {
        Some(direction) => {
            resolve_wind_with_direction(&wctx.worldspace_key, wind_speed, Some(direction))
        }
        None => resolve_wind(&wctx.worldspace_key, wind_speed),
    });
    log::info!(
        target: "engine::groundcover",
        "Ground cover for '{}' (chain {:?}): climate {:?}, {} engine blade species \
         ({} GRAS records), wind {:.1} u/s along [{:.2}, {:.2}]",
        wctx.worldspace_key,
        chain,
        palette.climate,
        palette.species.len(),
        wctx.record_index.grasses.len(),
        wind.speed,
        wind.direction[0],
        wind.direction[1],
    );
    // #4413 — the authored-model tier: every GRAS record draws its own
    // model, weighted for the same climate the blade palette resolved.
    match crate::groundcover_translate::resolve_authored_cover(
        &wctx.record_index.grasses,
        &wctx.record_index.cells.landscape_grasses,
        wctx.record_index.game,
        palette.climate,
    ) {
        Some(mut cover) => {
            // The blade tier takes its colour from these records' own textures.
            crate::cell_loader::spawn::authored_cover_colour::fill_mean_colours(
                world,
                tex_provider,
                &mut cover,
            );
            log::info!(
                target: "engine::groundcover",
                "Authored ground cover for '{}': {} of {} GRAS records placeable, grid {} units, {}",
                wctx.worldspace_key,
                cover.records.len(),
                wctx.record_index.grasses.len(),
                cover.grid_spacing,
                if cover.localised {
                    "placed on the textures that list them (LTEX.GNAM)"
                } else {
                    "no LTEX.GNAM links: placed by climate everywhere"
                },
            );
            world.insert_resource(cover);
        }
        None => {
            world.remove_resource::<byroredux_core::ecs::components::groundcover::AuthoredCover>();
        }
    }
    world.insert_resource(palette);
    world.insert_resource(wind);
    // #4057 — seed the per-weather dimmer here for the same reason the wind is
    // seeded here: `weather_system` only ever gets `&World`, so it can update
    // the resource but not create it. Entering a worldspace is the one moment
    // that has `&mut World`.
    world.insert_resource(
        byroredux_core::ecs::components::groundcover::GroundCoverDimmer::from_authored(
            grass_dimmer,
        ),
    );
}

/// Collapse any `WeatherTransitionRes` still in flight from a prior
/// worldspace change. `WeatherTransitionRes` is a one-shot cross-fade —
/// nothing removes it once installed; `weather_system` only latches
/// `done = true` on completion (never `remove_resource`, since systems
/// only get `&World`) and `cell_loader/unload.rs` deliberately leaves it
/// worldspace-scoped (#1199). Without this collapse, a second worldspace
/// transition landing inside the 8-second fade window hits one of two
/// bugs:
///
/// - **WTHR branch retarget**: installing a fresh `WeatherTransitionRes`
///   clobbers the in-flight one while the live `WeatherDataRes` is still
///   the *original* pre-fade source (it's never progressively blended,
///   only swapped on completion) — the rendered weather pops backward
///   from `lerp(src, oldTarget, t)` to `src` on the switch frame.
/// - **Procedural-fallback branch**: replacing `WeatherDataRes` with the
///   procedural sky leaves the in-flight transition installed;
///   `weather_system` keeps blending the procedural sky toward the
///   *previous* worldspace's target and, on completion, permanently
///   overwrites the procedural fallback with that stale target.
///
/// Called at the top of [`apply_worldspace_weather`], before either
/// branch touches `WeatherDataRes` / `WeatherTransitionRes`. If a
/// transition is genuinely in flight (`done == false`), finishes it
/// early by promoting `target` into `WeatherDataRes` via the same field
/// copy `weather_system` uses on natural completion — a same-frame snap
/// rather than an indefinite stale blend — then removes the transition
/// resource outright (a real `remove_resource`, not a `done` latch,
/// since this call site holds `&mut World`). A no-op when no transition
/// is present. See REN-D18-NEW-02 / #2511.
fn collapse_weather_transition(world: &mut World) {
    let in_flight = world
        .try_resource::<WeatherTransitionRes>()
        .is_some_and(|tr| !tr.done);
    if in_flight {
        crate::systems::weather::promote_weather_transition_target(world);
    }
    world.remove_resource::<WeatherTransitionRes>();
}

/// Resolve the CLMT FNAM sun-sprite path to a bindless handle. `0` = use
/// the composite shader's procedural disc (no climate / no path / load
/// failure). The only `VulkanContext`-coupled half of sky setup besides
/// the cloud layers; kept here so `env_translate::translate_sky` stays
/// pure. See #478.
fn resolve_sun_sprite(
    climate: Option<&byroredux_plugin::esm::records::ClimateRecord>,
    tex_provider: &TextureProvider,
    ctx: &mut VulkanContext,
) -> u32 {
    climate
        .and_then(|c| c.sun_texture.as_deref())
        .filter(|s| !s.is_empty())
        .and_then(|path| {
            let dds = tex_provider.extract(path)?;
            // #3334 sibling — `extract` looks up through
            // `normalize_texture_path` but `load_dds` keys the registry on
            // whatever string it is handed, so an authored `Data\Textures\…`
            // CLMT `FNAM` would cache under a doubled root that no
            // `resolve_texture` caller could ever hit. Canonicalise once, the
            // same way the texture resolve path does.
            let path = crate::asset_provider::canonical_texture_key(path);
            let alloc = ctx.allocator.as_ref().unwrap();
            match ctx.texture_registry.load_dds(
                &ctx.device,
                alloc,
                &ctx.graphics_queue,
                ctx.transfer_pool,
                &path,
                &dds,
            ) {
                Ok(h) => {
                    log::info!("Sun texture '{}' → handle {}", path, h);
                    Some(h)
                }
                Err(e) => {
                    log::warn!(
                        "Sun DDS load failed '{}': {} — using procedural disc",
                        path,
                        e
                    );
                    None
                }
            }
        })
        .unwrap_or(0)
}

/// Procedural fallback sky + lighting + game-time resources for a
/// worldspace with no resolved climate / weather record. The canonical
/// values live behind the EXAL boundary
/// ([`crate::env_translate::procedural_fallback_cell_lighting`] /
/// `_sky` / `_weather`); this function is the orchestration that installs
/// them plus `GameTimeRes` and the survives-transitions `CloudSimState`,
/// so `weather_system` runs the sun arc each frame instead of
/// early-returning. See #542 / M33-10.
///
/// REN-D18-01: `GameTimeRes` is seeded only on the first call (mirroring
/// `CloudSimState` immediately below and the WTHR branch's own first-load
/// guard in `apply_worldspace_weather`) — an unconditional insert here
/// snapped the global clock back to `initial_game_time()`'s fixed hour on
/// every transition into a climateless worldspace, popping time-of-day /
/// sun direction / fog mid-session on corrupt ESMs, climate-less mod
/// worldspaces, and synthetic test cells (vanilla content always resolves
/// a CLMT and never re-enters this branch after first load).
pub(crate) fn insert_procedural_fallback_resources(world: &mut World, sun_dir: [f32; 3]) {
    world.insert_resource(crate::env_translate::procedural_fallback_cell_lighting(
        sun_dir,
    ));
    insert_procedural_outdoor_environment(world, sun_dir);
}

/// #4902 — an interior reached with no worldspace sky yet (a direct `--cell`
/// boot) gets the same canonical procedural outdoor environment a climateless
/// exterior installs, once, so `weather_system` advances it and every consumer
/// (window portals, Show Sky, apertures, the portal sun) reads one canonical
/// resource instead of re-deriving the fallback in the render loop. The
/// interior's own `CellLightingRes` is untouched. A no-op whenever a
/// worldspace sky already survives from an earlier exterior (#1199).
///
/// Marked [`ProvisionalOutdoorEnvironment`] so the first real worldspace
/// weather replaces it directly rather than cross-fading from it.
pub(crate) fn install_interior_outdoor_defaults(world: &mut World) {
    if world.try_resource::<SkyParamsRes>().is_some() {
        return;
    }
    use crate::systems::weather::{compute_sun_arc, DEFAULT_TOD_HOURS};
    let (sun_dir, sun_intensity) = compute_sun_arc(bootstrap_game_hour(world), DEFAULT_TOD_HOURS);
    insert_procedural_outdoor_environment(world, sun_dir);
    // The live arc's intensity, so the first frame (before `weather_system`
    // runs) already matches what it will write.
    world.resource_mut::<SkyParamsRes>().sun_intensity = sun_intensity;
    world.insert_resource(crate::components::ProvisionalOutdoorEnvironment);
}

/// Whether a newly resolved worldspace weather should cross-fade from the
/// current `WeatherDataRes` (true) or replace it directly (false), consuming
/// the [`ProvisionalOutdoorEnvironment`] marker either way. A cross-fade needs
/// a weather the player actually saw: none at all is a first bootstrap, and
/// the provisional interior-boot default (#4902) is a stand-in, not a sky
/// that was ever outdoors.
///
/// [`ProvisionalOutdoorEnvironment`]: crate::components::ProvisionalOutdoorEnvironment
pub(crate) fn take_weather_crossfade_eligibility(world: &mut World) -> bool {
    let provisional = world
        .remove_resource::<crate::components::ProvisionalOutdoorEnvironment>()
        .is_some();
    world.try_resource::<WeatherDataRes>().is_some() && !provisional
}

/// The outdoor half of the procedural fallback: sky, weather table and the
/// simulation state that survives transitions, plus the game clock.
fn insert_procedural_outdoor_environment(world: &mut World, sun_dir: [f32; 3]) {
    world.insert_resource(crate::env_translate::procedural_fallback_sky(sun_dir));
    // #803 — same survives-transitions pattern as the WTHR path: seed
    // CloudSimState only on the first exterior load.
    init_cloud_sim(world);
    world.init_resource::<WeatherSurfaceState>();
    world.insert_resource(crate::env_translate::procedural_fallback_weather());
    ensure_game_time(world);
}

/// How much of the initial exterior radius must be ready before control
/// returns to the render loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExteriorBootstrapMode {
    /// Wait only for the arrival cell. The rest of the radius stays queued
    /// and is applied by the normal per-frame streaming budget.
    ForegroundFirst,
    /// Wait for every requested cell before a deterministic benchmark or replay.
    FullRadius,
}

impl ExteriorBootstrapMode {
    pub(crate) fn from_cli_args(args: &[String]) -> Self {
        if args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--bench-frames" | "--replay-manifest"))
        {
            Self::FullRadius
        } else {
            Self::ForegroundFirst
        }
    }
}

fn bootstrap_waiting(
    mode: ExteriorBootstrapMode,
    pending: &std::collections::HashMap<(i32, i32), u64>,
    center: (i32, i32),
) -> bool {
    match mode {
        ExteriorBootstrapMode::ForegroundFirst => pending.contains_key(&center),
        ExteriorBootstrapMode::FullRadius => !pending.is_empty(),
    }
}

/// Stream the initial radius around the player's spawn cell. Returns the
/// camera-spawn point (center cell terrain mid-height + 200 units, or
/// `Vec3::ZERO` when there's no center cell).
///
/// Every cell is dispatched through the streaming worker. In
/// [`ExteriorBootstrapMode::ForegroundFirst`] this blocks only for the
/// center cell—the exterior equivalent of one coherent interior-cell
/// transaction—then leaves the surrounding radius to the steady-state
/// per-frame budget. [`ExteriorBootstrapMode::FullRadius`] preserves the
/// old deterministic benchmark behavior.
///
/// Both bootstrap modes consume payloads through
/// [`consume_streaming_payload`]. Its synchronous driver and steady-state's
/// resumable driver share the underlying import helper, exterior apply job,
/// reference pipeline, cache semantics, temporal invalidation, and generation
/// gate.
pub(crate) fn stream_initial_radius(
    world: &mut World,
    ctx: &mut VulkanContext,
    state: &mut WorldStreamingState,
    cx: i32,
    cy: i32,
    mode: ExteriorBootstrapMode,
) -> Vec3 {
    if state.persistent_root.is_none() && state.persistent_apply.is_none() {
        let wctx = state.wctx.clone();
        if let Some(job) = crate::cell_loader::begin_worldspace_persistent_cell(
            wctx.as_ref(),
            (cx, cy),
            state.radius_load,
            world,
        ) {
            state.persistent_root = Some(job.cell_root());
            state.persistent_apply = Some(job);
        }
    }
    if mode == ExteriorBootstrapMode::FullRadius
        && let Some(job) = state.persistent_apply.take() {
            let wctx = state.wctx.clone();
            let mut budget = crate::cell_loader::FrameTimeBudget::unlimited();
            match job.advance(
                wctx.as_ref(),
                world,
                ctx,
                state.tex_provider.as_ref(),
                Some(&mut state.mat_provider),
                &mut budget,
            ) {
                crate::cell_loader::PersistentCellApplyProgress::Complete => {}
                crate::cell_loader::PersistentCellApplyProgress::Pending(_) => {
                    unreachable!("an unlimited persistent-CELL budget cannot yield")
                }
            }
        }

    let deltas = streaming::compute_streaming_deltas(
        &state.loaded,
        (cx, cy),
        state.radius_load,
        state.radius_unload,
    );

    // Dispatch every cell in the initial radius. Generation counter
    // ticks per request so a future re-load on the same cell (e.g.
    // after a scripted teleport in M40 Phase 2) can distinguish stale
    // payloads from the new one.
    //
    // Snapshot the NifImportRegistry's cached keys once for the
    // batch so the worker can skip already-cached models (#862). On
    // initial-radius dispatch the cache is normally empty, so this
    // typically returns an empty set and the worker parses
    // everything — but the same plumbing handles a warm cache after
    // a future M40 Phase 2 hot-reload.
    let cached_keys = world
        .resource::<crate::cell_loader::NifImportRegistry>()
        .snapshot_keys();
    state.queue_loads(
        deltas.to_load,
        cached_keys,
        crate::cell_loader::references::preview_snapshot(world),
    );

    // Block for the selected foreground contract. Loads normally arrive
    // closest-first because the delta list is ordered and the worker is FIFO,
    // but the loop keys its stop condition to the center coordinate rather
    // than relying on that implementation detail.
    let mut center = Vec3::ZERO;
    let center_coord = (cx, cy);
    while bootstrap_waiting(mode, &state.pending, center_coord) {
        let payload = match state.payload_rx.recv() {
            Ok(p) => p,
            Err(_) => {
                log::error!(
                    "Streaming worker disconnected mid-bootstrap with {} pending cells",
                    state.pending.len()
                );
                break;
            }
        };
        if let StreamingPayloadOutcome::Applied {
            coord,
            center: Some(cell_center),
        } = consume_streaming_payload(world, ctx, state, payload)
            && coord == center_coord {
                center = cell_center;
            }
    }
    if mode == ExteriorBootstrapMode::ForegroundFirst && !state.pending.is_empty() {
        log::info!(
            "Exterior foreground ready at ({cx},{cy}); {} peripheral cells continue streaming",
            state.pending.len(),
        );
    }

    // EXAL progressive bootstrap: interactive loads return as soon as the
    // foreground cell is coherent, then the normal per-frame driver fills
    // terrain and the game-specific object LOD ring on idle frames. Bench
    // mode preserves the deterministic contract by settling every ring here.
    match mode {
        ExteriorBootstrapMode::ForegroundFirst => {
            state.lod_reconcile_pending = true;
        }
        ExteriorBootstrapMode::FullRadius => {
            // Bootstrap is the deterministic full-radius contract: no attempt
            // cap and no deadline, so the ring is complete before the first frame.
            let progress = reconcile_lod_rings(world, ctx, state, (cx, cy), usize::MAX, None);
            debug_assert!(
                progress.complete,
                "unlimited LOD bootstrap must settle every provider"
            );
            state.lod_reconcile_pending = false;
            // #6092 — a bootstrap that filled the pool still owes the held-back
            // quads: leave the re-arm flag for the per-frame step to clear.
            state.lod_starved = matches!(
                crate::streaming_helpers::lod_settle_verdict(&progress),
                crate::streaming_helpers::LodSettleVerdict::Starved(_)
            );
        }
    }

    // MRS-ALC-001 — the last point every exterior load reaches under its cover
    // (or before the first boot frame); the radius that streams in afterwards
    // returns nothing.
    crate::memory_report::allocator::return_free_memory(
        crate::memory_report::allocator::ReturnPoint::ExteriorArrival,
    );
    center
}

/// Assemble a [`WorldStreamingState`] from an already-resolved
/// [`cell_loader::ExteriorWorldContext`] and stream its initial footprint —
/// the runtime-setup half of [`begin_exterior_streaming`], split out so a
/// caller that must validate the worldspace *before* committing to a
/// destructive teardown (`save_io::execute_pending_save_loads`, SAVE-D6-02)
/// can build the context first, teardown only on success, and hand the
/// already-built context straight in here instead of paying a second parse.
///
/// `preserved_persistent_root` — EX-14/15 item C2 (#2369): when `Some`, the
/// caller has already determined (via
/// [`cell_loader::persistent_root_survives_crossing`]) that this crossing
/// resolves to the SAME persistent CELL the entity is already the root of,
/// and has detached it from the old streaming state *before* draining so it
/// survived. Installing it here — before [`stream_initial_radius`] runs —
/// makes that fn's existing `persistent_root.is_none()` guard skip the
/// fresh persistent-CELL spawn entirely, instead of building one and
/// silently leaking the old one underneath it. `None` (every caller except
/// the two worldspace-crossing paths) is the ordinary always-rebuild
/// behavior.
#[allow(clippy::too_many_arguments)] // Explicit world-streaming handoff boundary.
pub(crate) fn assemble_exterior_streaming(
    world: &mut World,
    ctx: &mut VulkanContext,
    wctx: cell_loader::ExteriorWorldContext,
    tex_provider: TextureProvider,
    mat_provider: crate::asset_provider::MaterialProvider,
    grid: (i32, i32),
    radius: i32,
    bootstrap_mode: ExteriorBootstrapMode,
    preserved_persistent_root: Option<EntityId>,
) -> (WorldStreamingState, Vec3) {
    // #3415 / FNV-2026-08-27-D1-01 — the exterior half of `LoadedCellIndex`.
    // `queue_door_transition` (player activation AND the `door.teleport`
    // console command) resolves a door's XTEL destination REFR to its parent
    // cell through this resource, and it was inserted at exactly one site in
    // the tree: inside `load_cell_with_masters`, the INTERIOR entry point.
    // On a `--grid` boot it was therefore absent for the whole session, and
    // every exterior door on FNV's reference open-world route failed with
    // "no LoadedCellIndex resource" — swallowed as a `log::warn!` at
    // `interaction.rs`, so the door simply did nothing.
    //
    // This is the funnel every exterior entry point goes through (boot
    // `--grid`, `begin_exterior_streaming` for the transition orchestrator's
    // Exterior arm / `dbgload` / the save-reload path), so one insert here
    // covers all of them. `LoadedPluginSet`, the other prerequisite the same
    // function needs, was already installed on both arms.
    //
    // An `Arc` refcount bump, not a re-parse: the context already owns the
    // parsed index. Inserted BEFORE `wctx` is moved into
    // `WorldStreamingState` below.
    world.insert_resource(cell_loader::LoadedCellIndex(std::sync::Arc::clone(
        &wctx.record_index,
    )));
    cell_loader::load_order::install_form_resolver(
        world,
        cell_loader::load_order::GlobalFormIdResolver::from_load_order_with_records_and_factions(
            &wctx.load_order,
            &wctx.record_index.record_types,
            &wctx.record_index.factions,
        ).with_disposition(&wctx.record_index),
        std::sync::Arc::clone(&wctx.load_order),
    );
    crate::scene::populate_scene_runtime(world, &wctx.record_index);
    crate::asset_provider::populate_idle_clip_runtime(world, &wctx.record_index, &tex_provider);
    crate::asset_provider::populate_object_graphs(world, &tex_provider);
    crate::asset_provider::populate_skyrim_walk_clip(world, &wctx.record_index, &tex_provider);
    crate::asset_provider::prepare_archetype_idles(world);
    // P2 combat tail — the Draugr combat takes (attack/hit/death), beside
    // the walk clip and under the same idempotence + silent-downgrade
    // contract (`docs/engine/p2-combat-anim-sound-fixture.md`).
    crate::asset_provider::populate_draugr_combat_clips(world, &wctx.record_index, &tex_provider);
    // The bootstrap install records the forced weather it is built from
    // (`InstalledOutdoorEnvironment`): a force a script issues before the
    // first `step_streaming` differs from it and is installed then (#6028).
    apply_worldspace_weather(world, ctx, &tex_provider, &wctx);
    let mut state = {
        let pool = world.resource::<crate::worker_pool::WorkerPool>();
        WorldStreamingState::new(wctx, tex_provider, mat_provider, radius, &pool)
    };
    // `step_streaming_session` reports the initial radius once it has finished
    // applying. The record index was
    // parsed before this point, so the delta starts here, not at the parse.
    state.memory_at_boundary = crate::memory_report::MemoryMark::now();
    state.initial_load_open = true;
    // Size the geometry-pool reserve for the radius about to stream: the ground
    // (terrain, water, terrain LOD) must always fit, then actors, before props.
    ctx.mesh_registry
        .set_pool_reserve(crate::streaming_helpers::exterior_pool_reserve(
            state.radius_unload,
            state.wctx.record_index.game,
        ));
    if let Some(root) = preserved_persistent_root {
        state.persistent_root = Some(root);
        log::info!(
            "EX-14/15 item C2: persistent CELL identity unchanged across this worldspace \
             crossing — {root:?} survives instead of draining + rebuilding (#2369)"
        );
    }
    state.last_player_grid = Some(grid);
    state.spawn_lod_water(world, ctx);
    state.spawn_authored_cover(world, ctx);
    let cam_center = stream_initial_radius(world, ctx, &mut state, grid.0, grid.1, bootstrap_mode);
    // #3536 — deliberately scoped to Skyrim's vanilla MQ101 ("Unbound") quest
    // + SCEN, a M47.2 scripting demo slice (`docs/engine/m47-2-design.md`),
    // not a general per-game hook. The two literals are that quest's and
    // scene's FormIDs; no other title gets forced quest-alias stubs here.
    // See `LC-2026-08-27-D5-02` before broadening this into a per-game
    // table (`terrain_lod_layout` / `ObjectLodScheme` are the shape to copy
    // if a second scoped scene needs a second arm).
    if state.wctx.record_index.game == byroredux_plugin::esm::reader::GameKind::Skyrim {
        crate::scene::materialize_scene_actor_alias_stubs(
            world,
            &state.wctx.record_index,
            &state.wctx.load_order,
            0x0003_372B,
            0x000B_ECD4,
        );
    }
    (state, cam_center)
}

/// Build the worldspace context for `masters`/`esm_path` and start
/// streaming it, centered on `grid` with `radius`. This is the exact
/// sequence boot's `--grid` mode, `App::step_cell_transition`'s Exterior
/// arm, and the `dbgload` exterior console command each ran as separately
/// maintained copies before exterior save/load (EX-09/17 item 4)
/// consolidated them into one call, so a fourth caller
/// (`save_io::execute_pending_save_loads`'s reload path) doesn't add a
/// fifth.
///
/// Also stamps [`cell_loader::CurrentExteriorContext`] onto `world` so a
/// later `save` can capture the worldspace/grid/radius identity this
/// session is actually streaming — the one piece none of the three
/// pre-existing callers needed until save/load did.
///
/// Deliberately does NOT touch `CurrentCellRoot`/interior teardown or
/// camera placement: the four call sites disagree on when (or whether)
/// those run, so each still owns its own sequencing around this call.
#[allow(clippy::too_many_arguments)] // Consolidates the former caller-specific sequences.
pub(crate) fn begin_exterior_streaming(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: TextureProvider,
    mat_provider: crate::asset_provider::MaterialProvider,
    masters: &[String],
    esm_path: &str,
    wrld_override: Option<&str>,
    grid: (i32, i32),
    radius: i32,
    bootstrap_mode: ExteriorBootstrapMode,
) -> anyhow::Result<(WorldStreamingState, Vec3)> {
    let wctx = cell_loader::build_exterior_world_context(
        masters,
        esm_path,
        grid.0,
        grid.1,
        radius,
        wrld_override,
        world.try_resource::<byroredux_scripting::Globals>().as_deref(),
    )?;
    let worldspace_key = wctx.worldspace_key.clone();
    let (state, cam_center) = assemble_exterior_streaming(
        world,
        ctx,
        wctx,
        tex_provider,
        mat_provider,
        grid,
        radius,
        bootstrap_mode,
        // Boot / `--grid`-mode start and the `dbgload` debug console
        // command are one-shot resets, not routine gameplay crossings —
        // no prior streaming state to compare identity against anyway.
        None,
    );
    world.insert_resource(cell_loader::CurrentExteriorContext {
        worldspace_key,
        esm_path: esm_path.to_string(),
        masters: masters.to_vec(),
        grid,
        radius_load: state.radius_load,
        radius_unload: state.radius_unload,
    });
    Ok((state, cam_center))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #6026 — the sky installer queues cloud / sun-sprite DDS uploads that
    /// nothing else drains for a Show-Sky interior or a mid-session
    /// `ForceWeather`. Needs a `VulkanContext` to run, so pin the source: the
    /// flush follows the last queueing call inside `apply_environment_with_sources`
    /// (the one owner), and nothing else in the file queues sky textures.
    #[test]
    fn the_environment_installer_flushes_the_sky_textures_it_queues() {
        let source = include_str!("world_setup.rs");
        let production = byroredux_core::source_scan::production_text(source);
        let start = production
            .find("\nfn apply_environment_with_sources(")
            .expect("installer present");
        let end = start
            + production[start..]
                .find("\nfn show_sky_interior_climate")
                .expect("installer end marker present");
        let body = &production[start..end];
        let last_queue = body.rfind("resolve_sun_sprite(").expect("sun sprite queued");
        let flush = body
            .rfind("flush_pending_loose_textures(ctx)")
            .expect("installer must flush the textures it queues (#6026)");
        assert!(flush > last_queue, "the flush must come after the last queued texture");

        let outside = [&production[..start], &production[end..]].concat();
        for call in ["resolve_cloud_layer(", "resolve_sun_sprite("] {
            let calls = outside.replace(&format!("fn {call}"), "");
            assert!(
                !calls.contains(call),
                "{call} queues a DDS upload outside the flushing installer"
            );
        }
    }

    /// #5529 — a grid cell is evaluated once: the repeat frames of a failed
    /// override (no `applied_climate` change to short-circuit on) are
    /// refused, and a different cell is evaluated afresh.
    #[test]
    fn a_climate_override_is_evaluated_once_per_grid_cell() {
        let mut evaluated = None;
        assert!(claim_climate_evaluation(&mut evaluated, (3, -2)), "first frame in a cell");
        for _ in 0..3 {
            assert!(
                !claim_climate_evaluation(&mut evaluated, (3, -2)),
                "later frames in the same cell must not re-resolve or re-warn"
            );
        }
        assert!(claim_climate_evaluation(&mut evaluated, (4, -2)), "next cell");
        assert!(
            claim_climate_evaluation(&mut evaluated, (3, -2)),
            "returning to an earlier cell evaluates it again"
        );
    }

    /// #4902 — a direct interior boot installs the canonical outdoor
    /// environment once (sky, weather table, provisional marker) and leaves
    /// the room's own lighting alone; a surviving worldspace sky is never
    /// replaced.
    #[test]
    fn interior_boot_installs_the_canonical_outdoor_environment_once() {
        use crate::components::ProvisionalOutdoorEnvironment;

        let mut world = World::new();
        let mut room = crate::env_translate::procedural_fallback_cell_lighting([0.0, 1.0, 0.0]);
        room.is_interior = true;
        room.ambient = [0.01, 0.02, 0.03];
        world.insert_resource(room);
        world.insert_resource(GameTimeRes::frozen_at(12.0));

        install_interior_outdoor_defaults(&mut world);
        let sky = world.resource::<SkyParamsRes>();
        assert!(sky.is_exterior);
        let (noon_dir, noon_intensity) =
            crate::systems::weather::compute_sun_arc(12.0, crate::systems::weather::DEFAULT_TOD_HOURS);
        assert_eq!(sky.sun_direction, noon_dir);
        assert_eq!(sky.sun_intensity, noon_intensity);
        drop(sky);
        assert!(world.try_resource::<WeatherDataRes>().is_some());
        assert!(world.try_resource::<ProvisionalOutdoorEnvironment>().is_some());
        let lit = world.resource::<crate::components::CellLightingRes>();
        assert!(lit.is_interior, "the room keeps its own lighting");
        assert_eq!(lit.ambient, [0.01, 0.02, 0.03]);
        drop(lit);

        // An exterior sky survives into later interiors (#1199): no-op.
        world.remove_resource::<ProvisionalOutdoorEnvironment>();
        world.resource_mut::<SkyParamsRes>().zenith_color = [0.9, 0.1, 0.1];
        install_interior_outdoor_defaults(&mut world);
        assert_eq!(world.resource::<SkyParamsRes>().zenith_color, [0.9, 0.1, 0.1]);
        assert!(world.try_resource::<ProvisionalOutdoorEnvironment>().is_none());
    }

    /// #4902 — the first real worldspace after an interior-only boot replaces
    /// the provisional default directly; only a weather the player saw
    /// cross-fades.
    #[test]
    fn only_a_seen_weather_cross_fades() {
        use crate::components::ProvisionalOutdoorEnvironment;

        let mut world = World::new();
        assert!(!take_weather_crossfade_eligibility(&mut world), "first bootstrap");

        world.insert_resource(crate::env_translate::procedural_fallback_weather());
        world.insert_resource(ProvisionalOutdoorEnvironment);
        assert!(
            !take_weather_crossfade_eligibility(&mut world),
            "the interior-boot default must be replaced, not faded from"
        );
        assert!(world.try_resource::<ProvisionalOutdoorEnvironment>().is_none());

        assert!(
            take_weather_crossfade_eligibility(&mut world),
            "a real weather already shown cross-fades as before"
        );
    }

    #[test]
    fn interactive_bootstrap_waits_only_for_foreground_cell() {
        let center = (4, -2);
        let mut pending = std::collections::HashMap::from([(center, 1), ((5, -2), 2)]);
        assert!(bootstrap_waiting(
            ExteriorBootstrapMode::ForegroundFirst,
            &pending,
            center,
        ));

        pending.remove(&center);
        assert!(
            !bootstrap_waiting(ExteriorBootstrapMode::ForegroundFirst, &pending, center,),
            "peripheral requests must not extend the interactive loading gate"
        );
        assert_eq!(pending.len(), 1, "peripheral work remains queued");
    }

    #[test]
    fn deterministic_bootstrap_waits_for_the_full_radius() {
        let center = (4, -2);
        let mut pending = std::collections::HashMap::from([(center, 1), ((5, -2), 2)]);
        pending.remove(&center);
        assert!(bootstrap_waiting(
            ExteriorBootstrapMode::FullRadius,
            &pending,
            center,
        ));
        pending.clear();
        assert!(!bootstrap_waiting(
            ExteriorBootstrapMode::FullRadius,
            &pending,
            center,
        ));
    }

    #[test]
    fn bench_and_replay_cli_select_full_radius_bootstrap() {
        let interactive = vec!["byroredux".to_string(), "--grid".to_string()];
        assert_eq!(
            ExteriorBootstrapMode::from_cli_args(&interactive),
            ExteriorBootstrapMode::ForegroundFirst
        );

        let bench = vec![
            "byroredux".to_string(),
            "--bench-frames".to_string(),
            "60".to_string(),
        ];
        assert_eq!(
            ExteriorBootstrapMode::from_cli_args(&bench),
            ExteriorBootstrapMode::FullRadius
        );
        let replay = ["byroredux", "--grid", "-17,0", "--replay-manifest", "route.json"]
            .map(String::from);
        assert_eq!(
            ExteriorBootstrapMode::from_cli_args(&replay),
            ExteriorBootstrapMode::FullRadius
        );
    }

    /// #3194 — a well-formed `WindField` passes through unchanged. Wind's
    /// SpeedTree/water consumers must still see the authored direction and
    /// gust shape, not always-CALM.
    #[test]
    fn sanitize_wind_passes_through_well_formed_field() {
        let wind = WindField::from_weather_byte(180, [0.6, 0.8]);
        assert!(wind.is_well_formed());
        assert_eq!(sanitize_wind(wind), wind);
    }

    /// #3194 — a non-finite `WindField` (the shape a hand-authored, modded,
    /// or future procedurally-driven resource could produce) must not reach
    /// any consumer: `f32::clamp` is NaN-transparent, so an unguarded NaN
    /// gust would poison `strength` → `Quat::from_rotation_z` →
    /// `GlobalTransform.rotation` on every SpeedTree entity.
    #[test]
    fn sanitize_wind_substitutes_calm_for_non_finite_field() {
        let malformed = WindField {
            direction: [1.0, 0.0],
            speed: f32::NAN,
            gust_amplitude: 10.0,
            gust_frequency: 0.2,
        };
        assert!(!malformed.is_well_formed());
        assert_eq!(sanitize_wind(malformed), WindField::CALM);
    }

    /// #3194 — a negative authored speed is equally malformed (the field's
    /// contract is a magnitude, not a signed velocity) and must fall back
    /// to calm rather than reach SpeedTree/water as a reversed gust.
    #[test]
    fn sanitize_wind_substitutes_calm_for_negative_speed() {
        let malformed = WindField {
            direction: [1.0, 0.0],
            speed: -5.0,
            gust_amplitude: 0.0,
            gust_frequency: 0.0,
        };
        assert!(!malformed.is_well_formed());
        assert_eq!(sanitize_wind(malformed), WindField::CALM);
    }

    /// #1339 / D3-03 — on a worldspace re-acquire, every real prior sky
    /// texture (cloud 0-3 + CLMT sun) must be released, but `0` (absent /
    /// procedural) and the shared `fallback` slot must be skipped so we
    /// don't over-release a slot the renderer still points at.
    #[test]
    fn sky_release_keeps_only_real_handles() {
        let fallback = 99u32;
        // [cloud0, cloud1, cloud2, cloud3, sun]; 0 = absent layer.
        let prev = Some([10, 0, 11, fallback, 12]);
        let mut got = sky_textures_to_release(prev, fallback);
        got.sort_unstable();
        assert_eq!(
            got,
            vec![10, 11, 12],
            "only real, non-fallback sky handles are released"
        );
    }

    /// First worldspace entry (startup) — no prior `SkyParamsRes`, so
    /// nothing to release. Guards against an over-release / panic on boot.
    #[test]
    fn sky_release_none_is_empty() {
        assert!(sky_textures_to_release(None, 99).is_empty());
    }

    /// A worldspace whose WTHR authored no cloud/sun textures (all-zero
    /// indices) releases nothing.
    #[test]
    fn sky_release_all_absent_is_empty() {
        assert!(sky_textures_to_release(Some([0, 0, 0, 0, 0]), 99).is_empty());
    }

    /// #1770 — climateless-worldspace transition: the `else` (procedural
    /// fallback) branch of `apply_worldspace_weather` installs a texture-less
    /// sky, so NONE of the prior worldspace's handles are shared with the new
    /// one and every real prior handle must be released. Pins the release set
    /// the else-branch fix now drops (the branch previously released nothing,
    /// leaking up to 5 textures per such transition). The GPU call site is a
    /// structural mirror of the WTHR branch covered above.
    #[test]
    fn sky_release_climateless_transition_frees_all_real_handles() {
        let fallback = 99u32;
        let prev = Some([10, 11, 12, 13, 14]); // a fully-authored prior worldspace sky
        let mut got = sky_textures_to_release(prev, fallback);
        got.sort_unstable();
        assert_eq!(
            got,
            vec![10, 11, 12, 13, 14],
            "a transition into a texture-less procedural sky must release every prior sky handle",
        );
    }

    /// REN-D18-01 — a second (or later) call to `insert_procedural_fallback_resources`
    /// within the same session (re-entering a climateless worldspace mid-session)
    /// must NOT reset `GameTimeRes` back to its initial hour. Pre-fix, the insert
    /// was unconditional, popping time-of-day every such transition even though
    /// the neighboring `CloudSimState` insert already used the correct
    /// survives-transitions guard.
    #[test]
    fn insert_procedural_fallback_resources_preserves_advanced_game_time() {
        let mut world = World::new();
        let mut expected = GameTimeRes::new(18.0, 90.0);
        expected.advance_hours(24.0);
        expected.pause();
        world.insert_resource(expected);

        insert_procedural_fallback_resources(&mut world, [0.0, 1.0, 0.0]);

        let time = world
            .try_resource::<GameTimeRes>()
            .expect("insert_procedural_fallback_resources must leave a GameTimeRes installed");
        assert_eq!(
            *time, expected,
            "a later call must not reset an already-advanced game clock (REN-D18-01)"
        );
    }

    #[test]
    fn bootstrap_hour_prefers_the_persistent_live_clock() {
        let mut world = World::new();
        world.insert_resource(GameTimeRes::new(21.75, 30.0));
        assert_eq!(bootstrap_game_hour(&world), 21.75);
    }

    /// The very first call (no prior `GameTimeRes`) must still seed one —
    /// otherwise `weather_system` early-returns forever on a climateless
    /// worldspace with no clock to read.
    #[test]
    fn insert_procedural_fallback_resources_seeds_game_time_on_first_call() {
        let mut world = World::new();
        assert!(world.try_resource::<GameTimeRes>().is_none());

        insert_procedural_fallback_resources(&mut world, [0.0, 1.0, 0.0]);

        assert!(
            world.try_resource::<GameTimeRes>().is_some(),
            "first entry into a climateless worldspace must still seed GameTimeRes"
        );
    }

    /// Minimal `WeatherDataRes` fixture for `collapse_weather_transition`
    /// tests, distinguished by `fog[1]` (day-far) and `wind_speed` so a
    /// wrongly-applied or wrongly-skipped promotion is easy to detect.
    fn mk_weather(day_far: f32, wind_speed: u8) -> WeatherDataRes {
        WeatherDataRes {
            sky_colors: [[[0.0_f32; 3]; 6]; 10],
            fog: [100.0, day_far, 200.0, 30000.0],
            fog_media: [
                crate::fog::FogMedium::from_legacy_ramp(100.0, day_far, None),
                crate::fog::FogMedium::from_legacy_ramp(200.0, 30000.0, None),
            ],
            tod_hours: [6.0, 10.0, 18.0, 22.0],
            skyrim_dalc_per_tod: None,
            wind_speed,
            precipitation: 0.0,
            cloud_layer_velocities: [[0.0; 2]; 4],
            cloud_layer_velocities_authored: [false; 4],
            cloud_layer_colors: [[[1.0; 3]; 4]; 4],
            cloud_layer_alphas: [[1.0; 4]; 4],
            weather: crate::components::WeatherSkyState::default(),
            grass_dimmer: 1.0,
            // #sunlight-dimmer — fixtures exercise no HNAM dimming.
            sunlight_dimmer: 1.0,
            image_space: Default::default(),
        }
    }

    /// #2511 / REN-D18-NEW-02 — a transition still in flight (`done ==
    /// false`) when a second worldspace change lands must be finished
    /// early: `target` promotes into the live `WeatherDataRes` and the
    /// transition resource is fully removed (not just latched `done`),
    /// so neither of the two documented failure modes (backward colour
    /// pop, or blending toward a since-replaced target forever) can
    /// occur.
    #[test]
    fn collapse_weather_transition_promotes_in_flight_target_and_removes_resource() {
        let mut world = World::new();
        world.insert_resource(mk_weather(60000.0, 0));
        let mut target = mk_weather(12345.0, 7);
        target.precipitation = 0.75;
        world.insert_resource(WeatherTransitionRes {
            target,
            elapsed_secs: 4.0, // mid-fade, well short of duration_secs
            duration_secs: 8.0,
            done: false,
        });

        collapse_weather_transition(&mut world);

        let wd = world
            .try_resource::<WeatherDataRes>()
            .expect("WeatherDataRes must survive collapse");
        assert_eq!(
            wd.fog[1], 12345.0,
            "in-flight target must be promoted into WeatherDataRes, not left at the stale source"
        );
        assert_eq!(wd.wind_speed, 7, "wind_speed must promote alongside fog");
        assert_eq!(
            wd.precipitation, 0.75,
            "precipitation must promote with the target weather"
        );
        assert!(
            world.try_resource::<WeatherTransitionRes>().is_none(),
            "an in-flight transition must be fully removed, not left resident as a dormant \
             `done` latch — otherwise the NEXT worldspace change collapses this stale copy again"
        );
    }

    /// A transition already latched `done == true` (a natural completion
    /// that already promoted its target on a prior frame) must be
    /// removed WITHOUT re-promoting — re-applying it would silently
    /// clobber whatever the live `WeatherDataRes` has moved on to since.
    #[test]
    fn collapse_weather_transition_does_not_reapply_a_done_transition() {
        let mut world = World::new();
        world.insert_resource(mk_weather(60000.0, 0));
        world.insert_resource(WeatherTransitionRes {
            target: mk_weather(99999.0, 9), // stale target — must NOT reappear
            elapsed_secs: 8.0,
            duration_secs: 8.0,
            done: true,
        });

        collapse_weather_transition(&mut world);

        let wd = world
            .try_resource::<WeatherDataRes>()
            .expect("WeatherDataRes must survive collapse");
        assert_eq!(
            wd.fog[1], 60000.0,
            "a dormant `done` transition must not be re-promoted over the live weather"
        );
        assert!(
            world.try_resource::<WeatherTransitionRes>().is_none(),
            "a dormant transition must still be removed so it can't be collapsed again later"
        );
    }

    /// No transition present (the common case, or first-ever worldspace
    /// load with no `WeatherDataRes` yet either) — collapse must be a
    /// silent no-op, not a panic.
    #[test]
    fn collapse_weather_transition_is_a_noop_without_a_transition() {
        let mut world = World::new();
        collapse_weather_transition(&mut world);
        assert!(world.try_resource::<WeatherDataRes>().is_none());
        assert!(world.try_resource::<WeatherTransitionRes>().is_none());

        world.insert_resource(mk_weather(60000.0, 0));
        collapse_weather_transition(&mut world);
        let wd = world.try_resource::<WeatherDataRes>().unwrap();
        assert_eq!(
            wd.fog[1], 60000.0,
            "an untouched WeatherDataRes must be left as-is"
        );
    }

    // ── apply_cell_region_ambient (#3679: per-grid-cell resolve cache) ──

    use crate::cell_loader::ExteriorWorldContext;
    use byroredux_plugin::esm::cell::CellData;
    use byroredux_plugin::esm::records::{
        EsmIndex, RegionDataEntry, RegionDataKind, RegionDataPayload, RegnRecord,
    };
    use std::sync::Arc;

    fn empty_cell(grid: (i32, i32), regions: Vec<u32>) -> CellData {
        CellData {
            grid: Some(grid),
            regions,
            ..Default::default()
        }
    }

    /// One exterior worldspace, one tagged cell at `grid`, with a single
    /// `Sound`-kind REGN entry carrying `incidental`. `music` stays `None`
    /// throughout this test module: region music is the music controller's
    /// (`crate::music`), not this resolve path's.
    fn region_wctx(grid: (i32, i32), region_form: u32, incidental: u32) -> ExteriorWorldContext {
        let mut index = EsmIndex::default();
        index
            .cells
            .exterior_cells
            .entry("test".into())
            .or_default()
            .insert(grid, empty_cell(grid, vec![region_form]));
        index.regions.insert(
            region_form,
            RegnRecord {
                entries: vec![RegionDataEntry {
                    kind: RegionDataKind::Sound,
                    flags: 0,
                    priority: 50,
                    payload: RegionDataPayload::Sound {
                        music: None,
                        music_type: None,
                        incidental: Some(incidental),
                        sounds: Vec::new(),
                    },
                }],
                ..Default::default()
            },
        );
        ExteriorWorldContext {
            record_index: Arc::new(index),
            load_order: Arc::new(Default::default()),
            plugin_path: String::new(),
            plugin_paths: Vec::new(),
            worldspace_key: "test".into(),
            climate: None,
            default_weather: None,
            default_weather_source: Default::default(),
            default_water_height: None,
            default_water_type_form: None,
        }
    }

    /// First call resolves and caches against `player_grid`; the resolved
    /// directive lands on the `RegionAmbientRes` world resource.
    #[test]
    fn first_call_resolves_and_caches() {
        let mut world = World::new();
        let wctx = region_wctx((0, 0), 0x10, 0xBBBB);
        let mut cache = None;
        apply_cell_region_ambient(&mut world, &wctx, (0, 0), &mut cache);

        assert_eq!(
            world
                .try_resource::<crate::components::RegionAmbientRes>()
                .map(|r| r.incidental_form),
            Some(Some(0xBBBB))
        );
        assert_eq!(
            cache,
            Some((
                (0, 0),
                *world.resource::<crate::components::RegionAmbientRes>()
            ))
        );
    }

    /// A second call for the SAME grid cell, against a `wctx` whose region
    /// data resolves to a *different* answer, must still read the cached
    /// value — proving `resolve()` (and its `Vec` alloc + sort, #3679)
    /// didn't run again. If the cache were bypassed, the resource would
    /// flip to `0xCCCC`.
    #[test]
    fn same_grid_reuses_cached_directive_even_if_wctx_data_changed() {
        let mut world = World::new();
        let wctx_a = region_wctx((0, 0), 0x10, 0xBBBB);
        let mut cache = None;
        apply_cell_region_ambient(&mut world, &wctx_a, (0, 0), &mut cache);

        let wctx_b = region_wctx((0, 0), 0x20, 0xCCCC);
        apply_cell_region_ambient(&mut world, &wctx_b, (0, 0), &mut cache);

        assert_eq!(
            world
                .try_resource::<crate::components::RegionAmbientRes>()
                .map(|r| r.incidental_form),
            Some(Some(0xBBBB)),
            "cache hit must keep the first grid cell's directive, not re-resolve wctx_b's"
        );
    }

    /// Moving to a different grid cell invalidates the cache and resolves
    /// fresh — the cache must not stick forever.
    #[test]
    fn different_grid_invalidates_the_cache() {
        let mut world = World::new();
        let wctx = region_wctx((0, 0), 0x10, 0xBBBB);
        let mut cache = None;
        apply_cell_region_ambient(&mut world, &wctx, (0, 0), &mut cache);

        // Same wctx, but the player is now in an untagged cell — no REGN
        // entry there, so the fresh resolve must clear the directive.
        apply_cell_region_ambient(&mut world, &wctx, (1, 1), &mut cache);

        assert_eq!(
            world
                .try_resource::<crate::components::RegionAmbientRes>()
                .map(|r| r.incidental_form),
            Some(None),
            "leaving the tagged cell must re-resolve to no directive"
        );
        assert_eq!(cache.map(|(grid, _)| grid), Some((1, 1)));
    }

    /// #6028 — a script-forced weather replaces the climate's default for every
    /// install; a form the load order lacks, or none, leaves the default.
    #[test]
    fn a_forced_weather_replaces_the_default_in_every_install() {
        use byroredux_scripting::obscript_state::ForcedWeather;
        use byroredux_plugin::esm::records::WeatherRecord;
        const DEFAULT: u32 = 0x0000_0022;
        const FORCED: u32 = 0x0000_0033;
        let weathers = std::collections::HashMap::from([
            (DEFAULT, WeatherRecord { form_id: DEFAULT, ..Default::default() }),
            (FORCED, WeatherRecord { form_id: FORCED, ..Default::default() }),
        ]);
        let default = weathers.get(&DEFAULT);
        let mut world = World::new();
        let pick = |world: &World| forced_or(world, &weathers, default).map(|w| w.form_id);

        assert_eq!(pick(&world), Some(DEFAULT), "no resource: the default");
        world.insert_resource(ForcedWeather::default());
        assert_eq!(pick(&world), Some(DEFAULT), "nothing forced: the default");
        *world.resource_mut::<ForcedWeather>() = ForcedWeather { weather: Some(FORCED), locked: false };
        assert_eq!(pick(&world), Some(FORCED));
        *world.resource_mut::<ForcedWeather>() = ForcedWeather { weather: Some(0xDEAD), locked: true };
        assert_eq!(pick(&world), Some(DEFAULT), "a weather the load order lacks cannot be installed");
        assert_eq!(forced_or(&world, &weathers, None).map(|w| w.form_id), None);
    }

    /// VLM-REG-006 — a forced weather outranks the weather a region chose, locked or not, exactly
    /// as it outranks the climate's default: both reach the funnel as its `default_weather`.
    #[test]
    fn forced_weather_outranks_region_weather() {
        use byroredux_scripting::obscript_state::ForcedWeather;
        use byroredux_plugin::esm::records::WeatherRecord;
        const REGION_CHOICE: u32 = 0x0000_00A1;
        const FORCED: u32 = 0x0000_00F0;
        let weathers = std::collections::HashMap::from([
            (REGION_CHOICE, WeatherRecord { form_id: REGION_CHOICE, ..Default::default() }),
            (FORCED, WeatherRecord { form_id: FORCED, ..Default::default() }),
        ]);
        let region_choice = weathers.get(&REGION_CHOICE);
        let mut world = World::new();
        world.insert_resource(ForcedWeather::default());
        let pick = |world: &World| forced_or(world, &weathers, region_choice).map(|w| w.form_id);
        assert_eq!(pick(&world), Some(REGION_CHOICE), "nothing forced: the region's weather");
        for locked in [false, true] {
            *world.resource_mut::<ForcedWeather>() = ForcedWeather { weather: Some(FORCED), locked };
            assert_eq!(pick(&world), Some(FORCED), "forced (locked: {locked}) outranks the region");
        }
    }

    /// VLM-REG-014 — a forced weather without the override lock yields at the next cell crossing;
    /// the locked one holds until `ReleaseWeatherOverride` (VLM-REG-006).
    #[test]
    fn unlocked_forced_weather_yields_at_next_crossing() {
        use byroredux_scripting::obscript_state::ForcedWeather;
        let mut world = World::new();
        assert!(!release_unlocked_forced_weather(&mut world), "no resource: nothing to release");
        world.insert_resource(ForcedWeather::default());
        assert!(!release_unlocked_forced_weather(&mut world), "nothing forced");
        *world.resource_mut::<ForcedWeather>() = ForcedWeather { weather: Some(0x33), locked: true };
        assert!(!release_unlocked_forced_weather(&mut world), "a locked force survives the crossing");
        assert_eq!(world.resource::<ForcedWeather>().weather, Some(0x33));
        *world.resource_mut::<ForcedWeather>() = ForcedWeather { weather: Some(0x33), locked: false };
        assert!(release_unlocked_forced_weather(&mut world), "an unlocked force yields");
        assert_eq!(*world.resource::<ForcedWeather>(), ForcedWeather::default());
    }

    /// #6309 — the sky needs re-installing exactly when the forced weather differs from the one the
    /// installed environment was built against: a force, a different force, and a release all do.
    #[test]
    fn a_forced_weather_change_is_a_difference_from_what_was_installed() {
        use byroredux_scripting::obscript_state::ForcedWeather;
        let force = |world: &mut World, weather: Option<u32>| {
            world.insert_resource(ForcedWeather { weather, locked: false });
        };
        let installed = |world: &mut World, forced_weather: Option<u32>| {
            world.insert_resource(InstalledOutdoorEnvironment { forced_weather, ..Default::default() });
        };
        let mut world = World::new();
        assert!(!forced_weather_changed(&world), "nothing forced, nothing installed");
        force(&mut world, None);
        assert!(!forced_weather_changed(&world));
        force(&mut world, Some(0x33));
        assert!(forced_weather_changed(&world), "a force with no environment recorded yet");
        installed(&mut world, Some(0x33));
        assert!(!forced_weather_changed(&world), "the installed sky already was built against it");
        force(&mut world, Some(0x44));
        assert!(forced_weather_changed(&world), "a different force");
        force(&mut world, None);
        assert!(forced_weather_changed(&world), "the release of a force that was installed");
        installed(&mut world, None);
        assert!(!forced_weather_changed(&world));
    }

    /// #6309 — a pending forced weather is applied to a loaded interior only: not to an exterior, not
    /// mid-transition (no `CurrentCellContext`), not without a cell index.
    #[test]
    fn a_forced_weather_waits_for_a_fully_loaded_interior() {
        use byroredux_scripting::obscript_state::ForcedWeather;
        let lighting = |interior: bool| {
            CellLightingRes::bare([0.1; 3], [0.0; 3], [0.0, -1.0, 0.0], interior, [0.1; 3], 1.0, 2.0)
        };
        let mut world = World::new();
        world.insert_resource(ForcedWeather { weather: Some(0x33), locked: false });
        world.insert_resource(lighting(true));
        assert!(interior_forced_weather_pending(&world).is_none(), "no cell index yet");
        world.insert_resource(cell_loader::LoadedCellIndex(std::sync::Arc::new(Default::default())));
        assert!(interior_forced_weather_pending(&world).is_none(), "mid-transition: no cell context");
        world.insert_resource(cell_loader::CurrentCellContext {
            cell_editor_id: "GSDocMitchellHouse".into(),
            ..Default::default()
        });
        let (_, cell) = interior_forced_weather_pending(&world).expect("a loaded interior with a change waiting");
        assert_eq!(cell, "gsdocmitchellhouse", "the key the cell map is looked up by");
        world.insert_resource(lighting(false));
        assert!(interior_forced_weather_pending(&world).is_none(), "an exterior is the streaming step's");
        world.insert_resource(lighting(true));
        world.insert_resource(InstalledOutdoorEnvironment { forced_weather: Some(0x33), ..Default::default() });
        assert!(interior_forced_weather_pending(&world).is_none(), "already installed");
    }

    /// #6406 — the funnel overwrites the interior's lighting, sun gate and base image space with the
    /// exterior's; the mid-session forced-weather re-apply must hand the room's own back.
    #[test]
    fn a_forced_weather_reapply_leaves_the_rooms_own_lighting() {
        let mut room = crate::env_translate::procedural_fallback_cell_lighting([0.0, 1.0, 0.0]);
        room.is_interior = true;
        room.ambient = [0.01, 0.02, 0.03];
        let mut world = World::new();
        world.insert_resource(room);
        world.insert_resource(crate::components::InteriorSkyExposureRes(false));
        let grade = byroredux_scripting::ImageSpace { saturation: 0.25, ..Default::default() };
        world.insert_resource(byroredux_scripting::ImageSpaceBase(grade));

        let set_aside = InteriorOwnedState::take(&mut world);
        // What the install does on the way through.
        let mut outdoors = crate::env_translate::procedural_fallback_cell_lighting([0.0, 1.0, 0.0]);
        outdoors.is_interior = false;
        outdoors.ambient = [0.9, 0.9, 0.9];
        world.insert_resource(outdoors);
        world.insert_resource(crate::components::InteriorSkyExposureRes(true));
        world.insert_resource(byroredux_scripting::ImageSpaceBase(Default::default()));
        set_aside.restore(&mut world);

        let lit = world.resource::<CellLightingRes>();
        assert!(lit.is_interior, "the room is still an interior");
        assert_eq!(lit.ambient, [0.01, 0.02, 0.03], "the room keeps its XCLL ambient");
        drop(lit);
        assert!(!world.resource::<crate::components::InteriorSkyExposureRes>().0);
        assert_eq!(world.resource::<byroredux_scripting::ImageSpaceBase>().0, grade);
    }

    /// #6406 — the re-apply sets the room aside around BOTH install arms (Show-Sky and the inherited
    /// outdoor environment) and puts it back before anything else runs.
    #[test]
    fn the_interior_reapply_brackets_both_installs_with_the_rooms_state() {
        let production = byroredux_core::source_scan::production_text(include_str!("world_setup.rs"));
        let start = production
            .find("pub(crate) fn apply_forced_weather_in_interior(")
            .expect("the interior re-apply exists");
        let body = &production[start..start + production[start..].find("\n}\n").unwrap()];
        let take = body.find("InteriorOwnedState::take(").expect("sets the room aside");
        let show_sky = body.find("apply_show_sky_interior_climate(").expect("show-sky arm");
        let funnel = body.find("install_environment(").expect("outdoor arm");
        let restore = body.find("room.restore(").expect("puts the room back");
        assert!(take < show_sky && take < funnel, "taken before either install");
        assert!(restore > show_sky && restore > funnel, "restored after both installs");
    }

    /// #6309 — every environment install goes through [`install_environment`], which records what the
    /// install is built from. A second caller of the bare installer would leave that record stale, and
    /// the forced-weather steps would then re-install every frame or never.
    #[test]
    fn only_the_install_funnel_calls_the_bare_environment_installer() {
        let production = byroredux_core::source_scan::production_text(include_str!("world_setup.rs"));
        let calls: Vec<_> = production.match_indices("apply_environment_with_sources(").collect();
        // The definition, the funnel's call, and the doc/comment mentions are not calls: count
        // call-shaped uses outside the funnel.
        let funnel = production
            .find("\nfn install_environment(")
            .expect("the install funnel exists");
        let funnel_end = funnel + production[funnel..].find("\n}\n").unwrap();
        let outside: Vec<_> = calls
            .iter()
            .map(|(at, _)| *at)
            .filter(|at| !(funnel..funnel_end).contains(at))
            .filter(|&at| !production[..at].ends_with("fn "))
            .collect();
        assert!(outside.is_empty(), "apply_environment_with_sources is called outside install_environment");
    }

    /// #7572 — the funnel records the record chain's own source and an interior's re-apply passes it
    /// back in, so a `Forced` stored there would outlive the release of the force (`env.health`
    /// printing `weather.source=forced weather=none`). `Forced` is told at print time instead.
    #[test]
    fn the_install_funnel_never_records_the_forced_class() {
        let production = byroredux_core::source_scan::production_text(include_str!("world_setup.rs"));
        assert!(
            !production.contains("WeatherSourceClass::Forced"),
            "a Forced source in the installed record survives its release"
        );
    }

    #[test]
    fn show_sky_interior_climate_resolves_its_xccm_default_weather() {
        use byroredux_plugin::esm::records::climate::ClimateWeather;

        const CLIMATE: u32 = 0x0000_0011;
        const WEATHER: u32 = 0x0000_0022;
        let climates = std::collections::HashMap::from([(
            CLIMATE,
            byroredux_plugin::esm::records::ClimateRecord {
                form_id: CLIMATE,
                weathers: vec![ClimateWeather {
                    weather_form_id: WEATHER,
                    chance: 100,
                }],
                ..Default::default()
            },
        )]);
        let weathers = std::collections::HashMap::from([(
            WEATHER,
            byroredux_plugin::esm::records::WeatherRecord {
                form_id: WEATHER,
                editor_id: "OblivionRealmWeather".into(),
                ..Default::default()
            },
        )]);

        let (climate, weather) =
            show_sky_interior_climate(true, Some(CLIMATE), &climates, &weathers)
                .expect("Show-Sky XCCM resolves its climate default");
        assert_eq!(climate.form_id, CLIMATE);
        assert_eq!(weather.form_id, WEATHER);
        assert!(show_sky_interior_climate(false, Some(CLIMATE), &climates, &weathers).is_none());
        assert!(show_sky_interior_climate(true, None, &climates, &weathers).is_none());
    }
}

#[cfg(test)]
mod cloud_seed_tests {
    use super::*;

    #[test]
    fn seed_selects_a_repeatable_field_and_initialization_preserves_it() {
        let a = cloud_sim_from_seed(42);
        let b = cloud_sim_from_seed(43);
        assert_eq!(a.deck_drift_m, cloud_sim_from_seed(42).deck_drift_m);
        assert_ne!(a.deck_drift_m, b.deck_drift_m);
        assert!(a.deck_drift_m.iter().all(|&v| (0.0..crate::systems::weather::CLOUD_DECK_DRIFT_WRAP_M).contains(&v)));
        let mut world = World::new();
        let expected = a.deck_drift_m;
        world.insert_resource(a);
        init_cloud_sim(&mut world);
        assert_eq!(world.try_resource::<CloudSimState>().unwrap().deck_drift_m, expected);
    }
}
