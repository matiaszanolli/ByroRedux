//! The frame's UI overlay: ticking the Scaleform or HUD-only layer, the
//! gameplay-HUD snapshot it is fed, and the host-call diagnostics it drains.
//! `render_one_frame` picks which overlay ticks.

use byroredux_core::ecs::DeltaTime;
use byroredux_ui::{HostClass, MAX_DISTINCT_HOST_METHOD_NAMES};

use crate::{build_interaction_prompt, setting_bool};

fn host_method_diagnostic_key(menu_name: &str, method: &str) -> (String, String) {
    (menu_name.to_owned(), method.to_owned())
}

/// M48 GUI-HOST-004 — what an H3 / H4 diagnostic says about the call's class: H3 with the
/// method's Phase 0 target (and the canonical API an H1 target acts through, or the H2 reason),
/// H4 as absent from the profile's catalog.
fn host_class_diagnostic(call: &byroredux_ui::ScaleformHostCall) -> String {
    let catalog = byroredux_ui::ScaleformHostCatalog::for_profile(call.profile);
    match (call.class, catalog.behaviour(&call.method)) {
        (HostClass::Unserved, Some(behaviour)) => {
            let why = match behaviour.target {
                HostClass::Placeholder => behaviour.reason,
                _ => behaviour.canonical_api,
            };
            format!("{} {} (Phase 0 target {}: {why})", call.class.code(), call.class.label(), behaviour.target.code())
        }
        (HostClass::Unknown, _) => format!("{} {}: not in the {:?} catalog", call.class.code(), call.class.label(), call.profile),
        (class, _) => format!("{} {}", class.code(), class.label()),
    }
}

/// M48 GUI-OPS-002 — mirror the open movies' host-call reports for `ui.host`.
fn mirror_host_reports(
    world: &byroredux_core::ecs::World,
    reports: &std::collections::HashMap<String, (String, byroredux_ui::HostCallReport)>,
) {
    if let Some(mut mirror) = world.try_resource_mut::<crate::menu_stack::ScaleformHostReports>() {
        mirror.0 = reports.iter().map(|(menu, (_, report))| (menu.clone(), report.clone())).collect();
    }
}

/// The Scaleform overlay's latches and diagnostic sets, as disjoint borrows
/// of `App`'s fields.
pub(super) struct UiOverlayState<'a> {
    pub(super) only_layer: Option<&'a str>,
    pub(super) hide_gameplay_hud: bool,
    pub(super) dropped_host_calls: &'a mut std::collections::HashMap<String, (u64, String)>,
    pub(super) host_reports: &'a mut std::collections::HashMap<String, (String, byroredux_ui::HostCallReport)>,
    /// Per movie layer a driver serves, its drained host calls (GUI-PAGE-004, Q1).
    pub(super) movie_calls: &'a mut std::collections::HashMap<String, Vec<byroredux_ui::ScaleformHostCall>>,
    pub(super) reported_host_methods: &'a mut std::collections::HashSet<(String, String)>,
    pub(super) reported_host_methods_capped: &'a mut bool,
}

/// The snapshot of a frame with the overlay and the game menu hidden: only the HUD's always-live
/// layers (the player's `game` half), built without the pages' or the operator panels' data.
pub(super) fn hud_only_snapshot(
    world: &byroredux_core::ecs::World,
    objective_cache: &mut crate::objectives::ObjectiveHudCache,
) -> byroredux_debug_ui::PanelSnapshot {
    byroredux_debug_ui::PanelSnapshot {
        game: byroredux_native_ui::PageSnapshot {
            interaction_prompt: build_interaction_prompt(world),
            target_health: crate::hud::target_health(world),
            show_crosshair: setting_bool(
                world,
                byroredux_debug_ui::SHOW_CROSSHAIR_SETTING_ID,
                true,
            ),
            show_prompts: setting_bool(
                world,
                byroredux_debug_ui::SHOW_PROMPTS_SETTING_ID,
                true,
            ),
            show_vitals: setting_bool(
                world,
                byroredux_debug_ui::SHOW_VITALS_SETTING_ID,
                true,
            ),
            vitals: crate::inventory::vitals_snapshot(world),
            show_objectives: setting_bool(
                world,
                byroredux_debug_ui::SHOW_OBJECTIVES_SETTING_ID,
                true,
            ),
            objectives: objective_cache.lend(world),
            stealth_indicator: crate::detection::indicator_view(world),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Strip the gameplay HUD layer (crosshair, vitals, detection indicator,
/// objectives) from a frame's snapshot — the bench capture window and the
/// loading screen — handing the objective lines back to their cache.
pub(super) fn strip_gameplay_hud(
    snapshot: &mut byroredux_debug_ui::PanelSnapshot,
    objective_cache: &mut crate::objectives::ObjectiveHudCache,
) {
    snapshot.game.show_crosshair = false;
    snapshot.game.target_health = None;
    snapshot.game.vitals = None;
    snapshot.game.stealth_indicator = None;
    objective_cache.give_back(snapshot.game.objectives.take());
}

/// Tick the MenuXml HUD (Oblivion M48.4 / FO3-FNV M48.5): push engine
/// state into the menu's trait overrides, rasterize, and upload through
/// the same overlay texture the Scaleform path uses. `None` (hidden)
/// stops the UI quad — the same contract as [`tick_ui_overlay`]'s
/// `UiFrame::Hidden` arm.
pub(super) fn tick_hud_overlay(
    hud: &mut crate::hud::MenuXmlHud,
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    cam_forward: [f32; 3],
    control: &crate::hud::HudControl,
) -> Option<u32> {
    if !control.visible {
        return None;
    }
    // #4608 — render + upload in one call: the raster crosses through the
    // HUD's persistent upload buffer instead of a fresh swapchain-sized
    // Vec per changed tick (the old `.to_vec()` here), and the staging
    // upload's pool-return is fixed at the overwrite site.
    let changed = hud.render_and_upload(ctx, world, cam_forward, control);
    match changed {
        // Unchanged — keep compositing the previously uploaded buffer of
        // the rotation; changed — the handle render_and_upload advanced to.
        None => Some(hud.current_texture()),
        Some(handle) => Some(handle),
    }
}

/// Tick the Ruffle overlay, drain what each open movie asked of the host, and
/// upload the frames they produced. Returns the texture handles `draw_frame`
/// should composite, one per visible layer, bottom to top (M48 GUI-REG-001);
/// empty when no movie is up — which is what stops the UI quad being emitted
/// at all (#2972).
///
/// `scaleform_hud` carries the M48.6 Skyrim `--hud` driver: when live it
/// rides this same branch (the player must keep ticking/draining either
/// way) and feeds `hudmenu.swf` engine state between the drain and the
/// render, so a push marks the surface dirty and lands in the same
/// frame's upload.
pub(super) fn tick_ui_overlay(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    ui_manager: &mut Option<byroredux_ui::UiManager>,
    cam_forward: [f32; 3],
    mut scaleform_hud: Option<&mut crate::scaleform_hud::ScaleformHudDriver>,
    ui_state: UiOverlayState<'_>,
) -> Vec<u32> {
    let mut ui_textures = Vec::new();
    let Some(manager) = ui_manager.as_mut() else {
        ui_state.dropped_host_calls.clear();
        if !ui_state.host_reports.is_empty() {
            ui_state.host_reports.clear();
            mirror_host_reports(world, ui_state.host_reports);
        }
        return ui_textures;
    };
    let dt = world
        .try_resource::<DeltaTime>()
        .map(|d| d.0 as f64)
        .unwrap_or(1.0 / 60.0);
    let (ui_w, ui_h) = (manager.width, manager.height);
    if let Some(menu) = ui_state.only_layer {
        manager.tick_layer(menu, dt);
    } else {
        manager.tick(dt);
    }
    // A closed movie's latch goes with it.
    ui_state
        .dropped_host_calls
        .retain(|menu, _| manager.layer(menu).is_some());
    let reports_before = ui_state.host_reports.len();
    ui_state.host_reports.retain(|menu, _| manager.layer(menu).is_some());
    let mut reports_changed = reports_before != ui_state.host_reports.len();

    for ui in manager.layers_mut().iter_mut().filter(|layer| {
        ui_state.only_layer.is_none_or(|name| layer.menu_name() == name)
    }) {
        // Consume what the menu asked of the host (#2714). The bridge
        // is drain-based by design and had no consumer outside its own
        // tests, so every ActionScript call was retained for the life
        // of the menu. Draining here is what keeps the queue at its
        // natural depth; `MAX_QUEUED_CALLS` is only the backstop for
        // when this does not run.
        //
        // Acting on the calls is M48 work — routing them into quest /
        // inventory / player state needs those systems' menu contracts
        // to exist first. What the engine can honestly do today is
        // consume them and say which ones it cannot answer, which
        // turns the bridge's `unknown_methods()` set from a test-only
        // observation into a live one.
        let host_calls = ui.drain_host_calls();
        // #2969 — `drain_calls`' own contract: a batch must be read
        // together with the eviction counter, because it may not be
        // contiguous. Latched per movie, so the warning tracks increases
        // rather than repeating every frame for the life of the menu.
        let dropped = ui.dropped_host_calls();
        // #3772 — `host_call_gap_for_menu` resets the latch EXPLICITLY
        // when the layer under this menu name is a different player
        // (`menu#id`) from the one it was latched against, rather than
        // relying on `host_call_gap`'s decrease guard to infer it.
        let menu_name = ui.menu_name().to_owned();
        let layer_key = format!("{menu_name}#{}", ui.id());
        let (latched, latched_key) = ui_state
            .dropped_host_calls
            .get(&menu_name)
            .map_or((0, None), |(count, key)| (*count, Some(key.as_str())));
        if let Some(lost) = crate::host_call_gap_for_menu(latched, latched_key, &layer_key, dropped) {
            log::warn!(
                "Scaleform menu '{}' lost {lost} host call(s) to the \
                 {}-entry bridge cap since the last drain ({dropped} \
                 total for this menu) — the {} call(s) drained this \
                 frame are not a contiguous record of what the menu \
                 asked for",
                menu_name,
                byroredux_ui::MAX_QUEUED_CALLS,
                host_calls.len(),
            );
        }
        ui_state.dropped_host_calls.insert(menu_name.clone(), (dropped, layer_key.clone()));

        // M48 GUI-OPS-002 — this movie's report; a different player under the name starts afresh.
        let report = ui_state.host_reports.entry(menu_name.clone()).or_insert_with(|| {
            reports_changed = true;
            (layer_key.clone(), byroredux_ui::HostCallReport::default())
        });
        if report.0 != layer_key {
            *report = (layer_key.clone(), byroredux_ui::HostCallReport::default());
            reports_changed = true;
        }
        reports_changed |= !host_calls.is_empty();
        if let Some(served) = ui_state.movie_calls.get_mut(&menu_name) {
            served.extend(host_calls.iter().cloned());
        }

        for call in host_calls {
            report.1.record(&call);
            log::debug!(
                "Scaleform host call #{} {} -> {} ({:?}, {} arg(s))",
                call.sequence,
                call.transport_method,
                call.method,
                call.dispatch,
                call.arguments.len(),
            );
            // #2964 — bounded the same way the bridge's own
            // movie-keyed diagnostic sets are: menu/method strings are
            // chosen by untrusted ActionScript content, so this set
            // needs the same cap `host.rs::MAX_DISTINCT_HOST_METHOD_NAMES`
            // gives `unknown_methods`/`unanswered_methods` upstream,
            // or a menu calling a distinct unimplemented name every
            // frame would grow this HashSet without limit.
            //
            // M48 GUI-HOST-004 — one diagnostic per (menu, method) for an H3 (cataloged, nothing
            // serves it) or H4 (uncataloged) call, naming the class; neither is ever answered with
            // a made-up value.
            let diagnostic_key = host_method_diagnostic_key(&menu_name, &call.method);
            if matches!(call.class, HostClass::Unserved | HostClass::Unknown)
                && !ui_state.reported_host_methods.contains(&diagnostic_key)
            {
                if ui_state.reported_host_methods.len() >= MAX_DISTINCT_HOST_METHOD_NAMES {
                    if !*ui_state.reported_host_methods_capped {
                        *ui_state.reported_host_methods_capped = true;
                        log::error!(
                            "Scaleform unimplemented-host-method diagnostic hit the \
                             {MAX_DISTINCT_HOST_METHOD_NAMES}-entry cap; further \
                             distinct methods are neither recorded nor logged"
                        );
                    }
                } else {
                    ui_state.reported_host_methods.insert(diagnostic_key);
                    log::warn!(
                        "Scaleform menu '{}' called host method '{}' ({:?}): {} — \
                         no engine handler is registered, so the menu received Null",
                        menu_name,
                        call.method,
                        call.dispatch,
                        host_class_diagnostic(&call),
                    );
                }
            }
        }
    }

    if reports_changed {
        mirror_host_reports(world, ui_state.host_reports);
    }

    // M48.6 — feed the Scaleform HUD (if live) after the drain: the
    // driver's pushes mark the surface dirty, so the render below
    // uploads them this frame, and any GameDelegate calls the movie
    // makes in response are drained next tick.
    if let Some(driver) = scaleform_hud.as_deref_mut() {
        let layer = manager.layer_mut(driver.menu());
        driver.tick(world, layer, cam_forward);
    }

    let hud_menu = scaleform_hud.as_ref().map(|driver| driver.menu());
    for ui in manager.layers_mut() {
        if ui_state.only_layer.is_some_and(|name| ui.menu_name() != name)
            || (ui_state.hide_gameplay_hud && hud_menu == Some(ui.menu_name()))
        {
            continue;
        }
        let texture = ui.texture();
        // #2972 — three-state, so "hidden" and "unchanged" no longer
        // share one `None`. A hidden layer contributes no texture, which
        // is what stops `draw_frame` compositing it; previously a hidden
        // overlay fell into the `Unchanged` arm and kept compositing its
        // last uploaded frame over the world indefinitely.
        match ui.render() {
            byroredux_ui::UiFrame::Fresh(pixels) => {
                if let Some(handle) = texture {
                    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
                    // GUI-REG-008 — the extent is the manager's current one,
                    // so the first frame after a resize replaces the image.
                    if let Err(e) = ctx
                        .texture_registry
                        .update_rgba(upload_ctx, handle, ui_w, ui_h, pixels)
                    {
                        log::error!("UI texture update failed: {e:#}");
                    }
                    ui_textures.push(handle);
                }
            }
            byroredux_ui::UiFrame::Unchanged => {
                ui_textures.extend(texture);
            }
            byroredux_ui::UiFrame::Hidden => {}
        }
    }
    ui_textures
}

#[cfg(test)]
mod host_method_diagnostic_tests {
    use super::host_method_diagnostic_key;

    #[test]
    fn same_unknown_method_is_reportable_once_per_menu() {
        let hud = host_method_diagnostic_key("HUDMenu", "ShowTutorial");
        let pipboy = host_method_diagnostic_key("PipboyMenu", "ShowTutorial");
        assert_ne!(hud, pipboy);
        assert_eq!(hud, host_method_diagnostic_key("HUDMenu", "ShowTutorial"));
    }
}
