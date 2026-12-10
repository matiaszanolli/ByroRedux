//! `impl ApplicationHandler for App` — the winit event-loop translation,
//! split out of `main.rs` under #2731 (TD1-2026-08-12-01) when that file
//! crossed the 2000-LOC threshold.
//!
//! Everything winit hands the process lands here: `resumed` (window +
//! renderer bring-up), `window_event` (input, resize, close, redraw),
//! `device_event` (raw mouse deltas for the fly camera), and
//! `about_to_wait` (the game tick — scheduler, streaming steppers, frame
//! request). The work each arm dispatches to lives in
//! [`crate::app_step`] and [`crate::app_frame`]; `App` itself and its
//! construction stay in `main.rs`.
//!
//! Moved verbatim: the split is a relocation, not a rewrite.

mod harness;
mod telemetry;

use byroredux_core::ecs::{ActiveCamera, Camera, DebugStats, DeltaTime, EngineConfig, TotalTime};
use byroredux_core::settings::SettingsRegistry;
use byroredux_platform::window::{self, WindowConfig};
use byroredux_renderer::VulkanContext;
use byroredux_ui::UiManager;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::WindowId;

use crate::cell_loader;
use crate::components::InputState;
use crate::helpers::world_resource_set;
use crate::systems::toggle_player_mode;
use crate::video;
use crate::App;
use telemetry::record_about_to_wait_timings;

/// A non-window frontend (the `engine.quit` console command) requesting the
/// shared orderly shutdown.
///
/// The window close button and the pause menu's Quit action call
/// [`App::shutdown`] directly from their own event arms. A console command
/// cannot: it executes inside `DebugDrainSystem` on the scheduler, which has
/// no `ActiveEventLoop`. It flips this pre-registered flag instead, and the
/// top of the *next* `about_to_wait` performs the same shutdown. Polling one
/// frame later is deliberate — the requesting frame still finishes, so player
/// save actions deferred alongside the quit (`input.press quicksave` +
/// `engine.quit` in one batch) execute in that frame's post-scheduler step
/// before the teardown begins.
///
/// #7353 — "executes in that frame" stopped being true when SAVE-4 let a quicksave wait up to
/// `MAX_SAVE_DEFERRALS` ticks for a queued actor move, so the next poll would tear the world down with the save still
/// queued, losing it with no message. The poll therefore holds the shutdown while a player save action is queued
/// ([`quit_waits_for_a_queued_save`]), at most [`QUIT_SAVE_WAIT_TICKS`] polls, counted in the second field.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GracefulExitRequested(pub bool, pub u32);

/// How many polls the shutdown holds for a queued player save: the drain defers a quicksave at most
/// `MAX_SAVE_DEFERRALS` ticks and runs it on the next, plus one for the tick the quit was requested in.
pub(crate) const QUIT_SAVE_WAIT_TICKS: u32 = crate::save_io::MAX_SAVE_DEFERRALS + 2;

/// Whether the orderly shutdown `engine.quit` requested is due this tick: it was requested, and no player save is still
/// waiting out SAVE-4's deferral ([`quit_waits_for_a_queued_save`], #7353), which drains in this frame's post-scheduler
/// step so the next poll shuts down.
pub(crate) fn graceful_exit_due(world: &byroredux_core::ecs::World) -> bool {
    world.try_resource::<GracefulExitRequested>().is_some_and(|request| request.0) && !quit_waits_for_a_queued_save(world)
}

/// Whether the shutdown `engine.quit` requested should wait one more tick because a player save action is still queued
/// (#7353). Counts the waits, so a queue that never empties cannot keep the process alive.
pub(crate) fn quit_waits_for_a_queued_save(world: &byroredux_core::ecs::World) -> bool {
    if !crate::save_io::player_save_actions_pending(world) {
        return false;
    }
    let Some(mut request) = world.try_resource_mut::<GracefulExitRequested>() else {
        return false;
    };
    if request.1 >= QUIT_SAVE_WAIT_TICKS {
        return false;
    }
    request.1 += 1;
    true
}

impl byroredux_core::ecs::Resource for GracefulExitRequested {}

impl App {
    fn frame_time_source(
        &mut self,
        wall_elapsed: Duration,
        held_frozen: bool,
    ) -> (f32, Option<Duration>) {
        if self.cover_holds_game() || held_frozen {
            return (0.0, None);
        }
        if let Some(replay) = self
            .fixed_simulation
            .as_mut()
            .and_then(|clock| clock.startup_replay.as_mut())
        {
            let elapsed = replay.next_frame_elapsed();
            return (elapsed.as_secs_f32(), Some(elapsed));
        }
        let wall_dt = wall_elapsed.as_secs_f32();
        // A finite benchmark owns its time source until the summary. Keep the
        // precise wall interval on the live path, including held inspection.
        if crate::bench::harness_active(self.bench.summary_printed) {
            use crate::bench::BenchMode;
            match self.bench.mode {
                Some(BenchMode::SystemLive) => {}
                Some(mode) => return (mode.delta_time(wall_dt), None),
                None => {
                    if let Some(dt) = std::env::var("BYROREDUX_FIXED_DT")
                        .ok()
                        .and_then(|value| value.parse::<f32>().ok())
                    {
                        return (dt, None);
                    }
                }
            }
        }
        (wall_dt, Some(wall_elapsed))
    }

    fn gameplay_frame_clock(
        &self,
        dt: f32,
        exact_elapsed: Option<Duration>,
        held_simulation_frozen: bool,
    ) -> (f32, bool, Option<Duration>) {
        // #6350 — VATS freezes the world while the overlay keeps advancing.
        let scale = self
            .world
            .try_resource::<crate::components::VatsState>()
            .map_or(1.0, |vats| vats.world_time_scale());
        let vats_dt = self
            .world
            .try_resource::<crate::components::VatsState>()
            .map_or(0.0, |vats| vats.clock_dt(dt));
        world_resource_set::<crate::components::VatsClock>(&self.world, |clock| clock.0 = vats_dt);
        let paused = held_simulation_frozen
            || crate::menu_stack::simulation_paused(&self.world, self.cover_holds_game());
        let dt = dt * scale;
        let dt = if paused || !dt.is_finite() || dt <= 0.0 {
            crate::input_actions::interrupt_simulated_input(&self.world);
            dt
        } else if self.fixed_simulation.is_none() {
            crate::commands::pose_probe::prepare_frame(&self.world).unwrap_or_else(|| {
                if crate::input_actions::simulated_input_active(&self.world) {
                    crate::input_actions::SIMULATED_INPUT_STEP_SECONDS
                } else {
                    dt
                }
            })
        } else {
            dt
        };
        (dt, paused, exact_elapsed.filter(|_| scale == 1.0))
    }

    /// Shared orderly shutdown for both the OS close button and the native
    /// pause menu's Quit action.
    pub(crate) fn shutdown(&mut self, event_loop: &ActiveEventLoop) {
        log::info!("Shutdown requested");
        if let Some(clock) = &self.fixed_simulation {
            log::info!("fixed simulation: completed_ticks={} total_dropped_ticks={}", clock.completed_ticks, clock.dropped_ticks);
        }
        crate::extensions::shutdown_extension_host(&self.world);
        self.cancel_interior_cell_apply();
        if let (Some(ref mut state), Some(ref mut ctx)) =
            (self.streaming.as_mut(), self.renderer.as_mut())
        {
            let cells: Vec<_> = state.loaded.drain().collect();
            log::info!(
                "Streaming shutdown: unloading {} streamed cells before ctx destroy",
                cells.len()
            );
            // #3386 — the same one-batch rule as `drain_streaming_state`:
            // `unload_cell`'s `finish_unload_batch` half is a whole-engine
            // pass (`shrink_storages` + the full `blas_entries` walk in
            // `shrink_blas_scratch_to_fit`), and this sweep hands it the
            // entire resident set rather than the eviction ring's three.
            let roots: Vec<_> = cells
                .into_iter()
                .map(|((_gx, _gy), slot)| slot.cell_root)
                .collect();
            // Shutdown path: not a streaming unload
            cell_loader::unload_cells(&mut self.world, ctx, &roots, false);
            ctx.flush_pending_destroys();
        }
        if let Some(mut state) = self.streaming.take() {
            state.shutdown(std::time::Duration::from_secs(1));
        }
        self.world
            .remove_resource::<byroredux_renderer::vulkan::allocator::AllocatorResource>();
        self.renderer.take();
        self.window.take();
        event_loop.exit();
    }

    /// The scheduler's replacement on a frame whose simulation is paused (an open menu, a
    /// movie, a held capture): the MenuMode blocks and the debug-server drain still run.
    /// Split out of `about_to_wait` to hold its size pin (#7065).
    #[cfg_attr(not(feature = "debug-server"), allow(unused_variables))]
    fn run_paused_frame(&mut self, dt: f32, wall_dt: f32, held_simulation_frozen: bool) {
        if let Some(replay) = self
            .fixed_simulation
            .as_mut()
            .and_then(|clock| clock.startup_replay.as_mut())
        {
            replay.interrupt(&self.world, "world time stopped");
        }
        // GUI-EVT-006 — an open menu pauses the world, but the original
        // runs `Begin MenuMode` blocks exactly then (and their stages'
        // result scripts with them).
        if !held_simulation_frozen {
            crate::menu_stack::run_menu_mode_frame(&self.world, wall_dt);
        }
        // #5141 — the native pause menu used to gate the whole
        // scheduler, taking the debug-server drain with it: commands
        // queued while a Pause/Settings/Inventory page was open sat in
        // the queue, answered "timeout waiting for engine response",
        // then every retried one fired in a burst the moment the menu
        // closed. Keep exactly the drain alive while the simulation is
        // frozen — inspecting (and mutating) the world through the
        // debugger is the most natural thing to do while paused. The
        // dialogue page already opted out of `simulation_paused` for
        // the same reason (766e1746e).
        //
        // #5292 — the name is `DRAIN_SYSTEM_NAME`, the same constant
        // `DebugDrainSystem::name()` returns, not a hand-typed copy: a
        // rename used to leave this literal behind, the call returned
        // `false`, and nothing reported it (the #5141 regression
        // returning unseen). A miss is legitimate only when the server
        // never started (feature off, or bind refused — the drain
        // system is registered solely on `debug_server::start`'s
        // success path), so the debug assert is gated on the handle.
        #[cfg(feature = "debug-server")]
        {
            let drained = self.scheduler.run_exclusive_named(
                &self.world,
                dt,
                byroredux_debug_server::DRAIN_SYSTEM_NAME,
            );
            debug_assert!(
                drained || self.debug_server.is_none(),
                "paused-frame drain did not find the debug-server system \
                 by its shared name"
            );
        }
        #[cfg(not(feature = "debug-server"))]
        {
            // No drain system exists without the debug-server feature;
            // there is nothing to keep alive while paused.
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let mut config = WindowConfig::default();
        match crate::cli_args::parse_window_size(&crate::cli_args::effective_args()) {
            Ok(Some((width, height))) => {
                config.width = width;
                config.height = height;
            }
            Ok(None) => {}
            Err(error) => {
                log::error!("Invalid --window-size: {error}");
                event_loop.exit();
                return;
            }
        }

        let win = match window::create_window(event_loop, &config) {
            Ok(w) => w,
            Err(e) => {
                log::error!("Failed to create window: {e:#}");
                event_loop.exit();
                return;
            }
        };

        let size = win.inner_size();
        let (display, window_handle) = match window::raw_handles(&win) {
            Ok(h) => h,
            Err(e) => {
                log::error!("Failed to get raw handles: {e:#}");
                event_loop.exit();
                return;
            }
        };

        match VulkanContext::new(
            display,
            window_handle,
            [size.width, size.height],
            self.renderer_config,
        ) {
            Ok(ctx) => {
                // #4975 — a failed FSR context promotes to TAA inside
                // `VulkanContext::new` (#2480); the setting must say so.
                crate::record_active_upscaler(&self.world, ctx.renderer_config.upscaler, false);
                // #3308 — depth-capture bridge for the `depth.stats`
                // console command. The renderer copies the depth attachment
                // into a staging buffer on request; `Camera::analyze_depth_
                // field` turns the samples into the resolution report.
                let depth_handle = ctx.depth_capture_handle();
                self.world
                    .insert_resource(byroredux_core::ecs::DepthCaptureBridge {
                        requested: depth_handle.requested,
                        // The SAME `Arc` the renderer publishes into — the
                        // capture type lives in `byroredux_core` precisely so
                        // no translation step sits between the two.
                        result: depth_handle.result,
                        // #4003 — the device's answer to "can this be
                        // captured at all", so `depth.stats` can say no
                        // instead of arming a request the renderer will
                        // refuse with only a `log::warn!` the console
                        // never sees.
                        unsupported_format: depth_handle.unsupported_format,
                    });

                // Create screenshot bridge for debug server access.
                let ss_handle = ctx.screenshot_handle();
                self.world
                    .insert_resource(byroredux_core::ecs::ScreenshotBridge {
                        requested: ss_handle.requested,
                        result: ss_handle.result,
                        // #1006 — owner-tagged claim so the CLI
                        // `--screenshot` deadline loop and the
                        // debug-server `DebugRequest::Screenshot`
                        // can't race on a single result slot.
                        // Starts idle (SCREENSHOT_OWNER_NONE).
                        owner: std::sync::Arc::new(std::sync::atomic::AtomicU8::new(
                            byroredux_core::ecs::resources::SCREENSHOT_OWNER_NONE,
                        )),
                        // #1603 — shared capture generation; the renderer
                        // gates each readback's publish on it so a
                        // cancelled-then-resumed straggler is discarded.
                        generation: ss_handle.generation,
                    });

                // Expose the GPU allocator to the ECS so the
                // `mem.frag` console command can compute a live
                // fragmentation report on demand. Newtype wrapper
                // dodges the orphan rule on `Resource`. See #503.
                if let Some(ref alloc) = ctx.allocator {
                    self.world.insert_resource(
                        byroredux_renderer::vulkan::allocator::AllocatorResource(alloc.clone()),
                    );
                }

                // Cache the VRAM budget once — heap sizes are immutable
                // after device pick. Read by `metrics_sample_system` to
                // compute the `used / budget` ratio without a per-frame
                // `vkGetPhysicalDeviceMemoryProperties` round trip.
                self.world.insert_resource(
                    byroredux_renderer::vulkan::allocator::GpuMemoryBudget::sample(
                        &ctx.instance,
                        ctx.physical_device,
                    ),
                );

                // Match NVML sampling to the Vulkan-selected NVIDIA adapter.
                // Driver monitoring is optional; missing NVML, unsupported
                // vendors, or ambiguous device matches leave its metrics n/a.
                let selected_gpu = unsafe {
                    // SAFETY: `ctx.instance` is live and `ctx.physical_device`
                    // was enumerated from it; the query writes only into the
                    // returned properties struct (the same call the device
                    // picker makes in `vulkan/device.rs`).
                    ctx.instance
                        .get_physical_device_properties(ctx.physical_device)
                };
                // `device_name_as_c_str` reads the spec-guaranteed
                // NUL-terminated `char[VK_MAX_PHYSICAL_DEVICE_NAME_SIZE]`
                // without a raw-pointer cast; the err arm is unreachable for
                // a conforming driver and degrades to an empty name.
                let selected_gpu_name = selected_gpu
                    .device_name_as_c_str()
                    .unwrap_or_default()
                    .to_string_lossy();
                self.world
                    .resource::<crate::systems::MetricsState>()
                    .configure_nvidia_monitor(selected_gpu.vendor_id, &selected_gpu_name);

                // Phase 4 of the debug-UI plan — initialise the
                // egui overlay before the first frame.
                let mut ctx = ctx;
                if let Err(e) =
                    ctx.init_egui(byroredux_renderer::vulkan::sync::MAX_FRAMES_IN_FLIGHT)
                {
                    log::warn!("debug-UI overlay init failed: {e:#}");
                }
                let mut debug_ui_state = byroredux_debug_ui::DebugUiState::new(event_loop, &win);
                debug_ui_state.sync_registered_settings(&self.world.resource::<SettingsRegistry>());
                let mut pending = self.pending_player_messages.drain(..);
                if let Some(first) = pending.next() {
                    debug_ui_state.push_player_message(first);
                }
                for line in pending {
                    debug_ui_state.push_console_line(line);
                }
                self.debug_ui = Some(debug_ui_state);

                // M39 — apply the texture streaming mode before
                // `setup_scene` loads the first cell; the per-frame push in
                // `render_one_frame` only starts with the first frame.
                ctx.texture_registry
                    .set_streaming(crate::app_frame::texture_streaming_mode(&self.world));
                self.renderer = Some(ctx);
                self.window = Some(win);
                self.last_frame = Instant::now();
                self.setup_scene();
                if self
                    .world
                    .try_resource::<crate::studio_host::StudioSession>()
                    .is_some()
                {
                    if let Some(ui) = self.debug_ui.as_mut() {
                        ui.open_studio();
                    }
                    self.release_world_input_for_ui();
                }
                crate::sync_camera_setting(&self.world);
                // Preserve the scene/CLI-authored camera before the startup
                // scheduler's character-follow system overwrites it. The
                // frame loop will derive and reapply the requested bench path
                // from this seed on every rendered frame.
                self.seed_bench_camera_origin();
                // M41.0 Phase 1b.x — Prime the scene's transform state
                // BEFORE the event loop starts.
                self.scheduler.run(&self.world, 0.0);
                if self.fixed_simulation.is_some() {
                    self.world.resource_mut::<InputState>().fixed_actions = Some(Default::default());
                    self.last_frame = Instant::now();
                    log::info!("fixed simulation: active at 60 Hz");
                }
                self.renderer.as_ref().unwrap().log_memory_usage();
                log::info!("Engine ready — entering game loop");
            }
            Err(e) => {
                log::error!("Vulkan init failed: {e:#}");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        // Focus loss must release gameplay state even if a native/Scaleform
        // menu consumes the event below. Key-up events may go to another
        // application after Alt-Tab; retaining those keys makes movement stick.
        if matches!(event, WindowEvent::Focused(false)) {
            self.loading_screen.focus_lost();
            self.release_world_input_for_ui();
        }
        // A full-screen cover (the loading screen or a movie) holds the game: no
        // gameplay input reaches the dispatch below (#7000 — a movie used to let
        // the inventory key, F, V and the save hotkeys through).
        if self.cover_holds_game()
            && matches!(&event, WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
                | WindowEvent::Touch(_) | WindowEvent::Ime(_))
        {
            // A movie owns Escape: it ends an interruptable one and does nothing for one
            // that is not (BIK-PRES-004); either way the pause menu does not open over it.
            if self.video.active() && pressed_key(&event) == Some(KeyCode::Escape) {
                video::VideoPlayer::request_skip(&self.world);
            }
            return;
        }
        // A finite named benchmark owns the measured world state. Matrix runs
        // repeatedly create focus-stealing windows; accepting a coincident E
        // press here can activate a door and turn an interior benchmark into
        // an exterior-streaming benchmark mid-run. Keep lifecycle/rendering
        // events live, but quarantine gameplay input until the summary. A
        // `--bench-hold` session releases this guard immediately afterward.
        if crate::bench::harness_owns_input(self.bench.mode, self.bench.summary_printed)
            && matches!(
                &event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
            )
        {
            return;
        }

        // Debug-UI event forwarding — egui sees every WindowEvent
        // before the camera input layer. When the overlay is
        // visible AND egui claims to have consumed the event (e.g.
        // a click inside an egui window, a keypress targeting a
        // text field), the rest of the dispatch is skipped so the
        // fly camera doesn't move with the cursor that's busy
        // dragging an egui slider. CloseRequested + Resized always
        // run their normal handlers — egui doesn't care about
        // those.
        let egui_consumed = if let (Some(ref mut state), Some(win)) =
            (self.debug_ui.as_mut(), self.window.as_ref())
        {
            state.on_window_event(win, &event).consumed
        } else {
            false
        };

        let pressed_key = pressed_key(&event);
        let game_menu_open = self
            .debug_ui
            .as_ref()
            .is_some_and(byroredux_debug_ui::DebugUiState::game_menu_visible);
        let inventory_pressed = pressed_key.is_some_and(|key| {
            self.world
                .try_resource::<crate::interaction::ActionBindings>()
                .and_then(|bindings| {
                    bindings.key_for_action(crate::interaction::InputAction::Inventory)
                })
                == Some(key)
        });
        if game_menu_open {
            if pressed_key == Some(KeyCode::Escape) {
                self.toggle_game_menu();
                return;
            }
            if inventory_pressed {
                if self
                    .debug_ui
                    .as_ref()
                    .is_some_and(byroredux_debug_ui::DebugUiState::inventory_menu_visible)
                {
                    self.toggle_game_menu();
                } else {
                    self.open_inventory_menu();
                }
                return;
            }
            if !matches!(event, WindowEvent::CloseRequested | WindowEvent::Resized(_)) {
                self.release_world_input_for_ui();
                return;
            }
        }

        // F3 is an engine-global developer binding. Treat the overlay as a
        // modal native surface so it gets a visible cursor and world movement
        // cannot continue behind a slider or text field.
        if pressed_key == Some(KeyCode::F3) {
            self.close_skyrim_console();
            self.ui.console_fallback = false;
            let visible = if let Some(ui) = self.debug_ui.as_mut() {
                ui.toggle();
                ui.visible
            } else {
                false
            };
            if visible {
                self.release_world_input_for_ui();
                if self
                    .world
                    .try_resource::<byroredux_core::ecs::SchedulerSystemTimings>()
                    .is_none()
                {
                    self.world
                        .insert_resource(byroredux_core::ecs::SchedulerSystemTimings::default());
                }
            } else {
                self.capture_world_input();
            }
            return;
        }
        let debug_overlay_open = self.debug_ui.as_ref().is_some_and(|ui| ui.visible);
        if pressed_key == Some(KeyCode::Backquote)
            && (!debug_overlay_open || self.ui.console_fallback)
            && self.toggle_skyrim_console()
        {
            return;
        }
        if debug_overlay_open
            && !matches!(event, WindowEvent::CloseRequested | WindowEvent::Resized(_))
        {
            self.release_world_input_for_ui();
            return;
        }
        if honour_egui_consumed(
            egui_consumed,
            self.debug_ui
                .as_ref()
                .is_some_and(byroredux_debug_ui::DebugUiState::captures_gameplay_input),
            matches!(event, WindowEvent::CloseRequested | WindowEvent::Resized(_)),
        ) {
            return;
        }
        if pressed_key.is_some_and(|key| self.cancel_vats_on_bound_key(key))
            || self.route_scaleform_window_event(&event)
        {
            return;
        }

        let save_action = pressed_key.and_then(|key| {
            self.world
                .try_resource::<crate::interaction::ActionBindings>()
                .and_then(|bindings| bindings.action_for_key(key))
        });
        let queued_save_action = match save_action {
            Some(crate::interaction::InputAction::Quicksave) => {
                Some(crate::save_io::PlayerSaveAction::Quicksave)
            }
            Some(crate::interaction::InputAction::Quickload) => {
                Some(crate::save_io::PlayerSaveAction::Quickload)
            }
            _ => None,
        };
        if let Some(action) = queued_save_action {
            if let Err(error) = crate::save_io::queue_player_save_action(&self.world, action) {
                crate::surface_save_load_output(
                    self.debug_ui.as_mut(),
                    &self.world,
                    action,
                    byroredux_core::console::CommandOutput::error(error),
                );
            }
            return;
        }

        match event {
            WindowEvent::CloseRequested => {
                self.shutdown(event_loop);
            }
            WindowEvent::Resized(size) => {
                if let Some(ref mut ctx) = self.renderer
                    && size.width > 0 && size.height > 0 {
                        if let Err(e) = ctx.recreate_swapchain([size.width, size.height]) {
                            log::error!("Swapchain recreate failed: {e:#}");
                            event_loop.exit();
                        }
                        // Update camera aspect ratio.
                        if let Some(active) = self.world.try_resource::<ActiveCamera>() {
                            let cam_entity = active.0;
                            drop(active);
                            if let Some(mut q) = self.world.query_mut::<Camera>()
                                && let Some(cam) = q.get_mut(cam_entity) {
                                    cam.aspect = size.width as f32 / size.height as f32;
                                }
                        }
                    }
            }
            WindowEvent::RedrawRequested => {
                // Phase 14 — render is now driven by `about_to_wait`,
                // not by the compositor's `RedrawRequested` event.
                // The OS still fires this on window expose / resize /
                // first paint, but we don't render here — the next
                // `about_to_wait` tick will do the work and present
                // the new frame. Keeping the arm empty (not removed)
                // so the match stays exhaustive against the existing
                // dummy match scope; the body is intentionally bare.
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let view_key_is_vats = code == KeyCode::KeyV && self.is_fallout_vats_binding(code);
                    // The player taking control ends the explicit-start pin
                    // (#5968). Only a press that reached this world-input arm
                    // counts: the loading / movie cover, the bench harness, egui,
                    // the native menus and a focused Scaleform menu all return
                    // above, and a modal opener is not control of the world.
                    if event.state == ElementState::Pressed
                        && press_takes_world_control(code, inventory_pressed)
                    {
                        crate::components::ExplicitStartPin::release(&self.world);
                    }
                    let mut input = self.world.resource_mut::<InputState>();
                    match event.state {
                        ElementState::Pressed => {
                            // Escape opens the native pause menu. Scaleform
                            // focus was routed above, so a compatibility menu
                            // still receives its own Escape first.
                            if code == KeyCode::Escape && !event.repeat {
                                drop(input);
                                self.toggle_game_menu();
                            } else if inventory_pressed && !event.repeat {
                                drop(input);
                                self.open_inventory_menu();
                            } else if code == KeyCode::KeyF && !event.repeat {
                                // M28.5 follow-up — Walk ↔ Fly mode toggle.
                                // Temporary debug binding until an in-engine
                                // console (byro-dbg embed) is available. Models
                                // Bethesda's `tcl` (toggle collision) command:
                                // - Fly → Character: snap the character body to
                                //   the camera's current world position (so the
                                //   player "lands" wherever the freeflight cam
                                //   was looking from). The character_controller
                                //   then takes over from there.
                                // - Character → Fly: no-op on positions —
                                //   `camera_follow_system` had been writing the
                                //   active camera at `body_pos + eye_height`
                                //   anyway, so the fly cam takes over from the
                                //   same place. The character body stays alive
                                //   but `character_controller_system` early-
                                //   returns on FlyCam mode, so it freezes in
                                //   place until the user toggles back.
                                drop(input);
                                toggle_player_mode(&mut self.world);
                            } else if code == KeyCode::KeyV
                                && (!view_key_is_vats || input.keys_held.contains(&KeyCode::ShiftLeft)
                                    || input.keys_held.contains(&KeyCode::ShiftRight))
                            {
                                // P3 player body — first/third-person view
                                // toggle (Shift+V when V is bound to Fallout VATS). Character
                                // mode only: FlyCam has no body to show. The
                                // `player.view` console command calls the same
                                // toggle for smoke gates and byro-dbg sessions.
                                if !event.repeat {
                                    drop(input);
                                    crate::player_body::toggle_third_person(&self.world);
                                }
                            } else {
                                input.keys_held.insert(code);
                                crate::input_actions::record_fixed_actions(&self.world, &mut input);
                            }
                        }
                        ElementState::Released => {
                            input.keys_held.remove(&code);
                            crate::input_actions::record_fixed_actions(&self.world, &mut input);
                        }
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if !self.world.resource::<InputState>().mouse_captured => {
                // Clicking the world to capture the cursor is taking control.
                crate::components::ExplicitStartPin::release(&self.world);
                self.capture_world_input();
            }
            WindowEvent::MouseInput { state, button, .. }
                if self.world.resource::<InputState>().mouse_captured =>
            {
                if state == ElementState::Pressed {
                    crate::components::ExplicitStartPin::release(&self.world);
                }
                let mut input = self.world.resource_mut::<InputState>();
                match state {
                    ElementState::Pressed => {
                        input.mouse_buttons_held.insert(button);
                    }
                    ElementState::Released => {
                        input.mouse_buttons_held.remove(&button);
                    }
                }
                crate::input_actions::record_fixed_actions(&self.world, &mut input);
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if crate::bench::harness_owns_input(self.bench.mode, self.bench.summary_printed) {
            return;
        }
        if let DeviceEvent::MouseMotion { delta } = event {
            let ui_focused = self
                .ui.manager
                .as_ref()
                .is_some_and(UiManager::has_input_focus);
            let native_ui_focused = self
                .debug_ui
                .as_ref()
                .is_some_and(byroredux_debug_ui::DebugUiState::captures_gameplay_input);
            if ui_focused || native_ui_focused || self.cover_holds_game() {
                self.release_world_input_for_ui();
                return;
            }
            let looking_enabled = self
                .world
                .try_resource::<byroredux_scripting::PlayerControlState>()
                .map(|controls| controls.looking_enabled)
                .unwrap_or(true);
            if !looking_enabled {
                return;
            }
            let mut input = self.world.resource_mut::<InputState>();
            crate::ui_input::apply_mouse_look(
                &mut input,
                delta,
                self.window.as_ref().is_some_and(|window| window.has_focus()),
            );
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // #4992 — every frame below assumes a booted world. When `resumed`
        // bails (Vulkan init failure, window / raw-handle failure, a bad
        // `--window-size`) it only *requests* the exit; winit still delivers
        // this callback, and running the scheduler against a world whose
        // scene setup never ran panics on the first scene resource a system
        // requires (`PapyrusPlayerEntity` in `rumble_on_activate_system`),
        // burying the real error under an unrelated ECS panic. The same holds
        // for the one tick after the close path has dropped the renderer.
        if self.renderer.is_none() {
            return;
        }
        // `engine.quit` (or any future non-window frontend) asked for the
        // orderly shutdown. Same arm as `CloseRequested` and the pause-menu
        // Quit; see `GracefulExitRequested` for the one-frame-later polling.
        if graceful_exit_due(&self.world) || self.startup_replay_finished() {
            self.shutdown(event_loop);
            return;
        }
        if self.loading_screen.take_restore_capture() {
            self.capture_world_input();
        }
        // Keep the engine-owned UI compatibility snapshot current before the
        // scheduler runs provider callbacks: `UI.IsMenuOpen` answers from the
        // menu registry the last frame published (M48 GUI-REG-002).
        crate::extensions::extension_ui_menu_sync(&self.world);

        // Menu focus can change through engine code without a corresponding
        // winit event. Enforce modal ownership before the scheduler reads
        // InputState so a held movement key cannot leak for one frame.
        let native_ui_focused = self
            .debug_ui
            .as_ref()
            .is_some_and(byroredux_debug_ui::DebugUiState::captures_gameplay_input);
        if self.cover_holds_game()
            || native_ui_focused
            || self
                .ui.manager
                .as_ref()
                .is_some_and(UiManager::has_input_focus)
        {
            self.release_world_input_for_ui();
        }

        let atw_pre_t0 = Instant::now();
        let now = atw_pre_t0;
        let wall_elapsed = now.duration_since(self.last_frame);
        let wall_dt = wall_elapsed.as_secs_f32();
        let held_simulation_frozen = crate::bench::held_simulation_frozen(
            self.bench.frames_target.is_some(),
            self.bench.hold,
            self.bench.summary_printed,
            crate::bench::freeze_held_simulation(),
        );
        let (dt, exact_elapsed) = self.frame_time_source(wall_elapsed, held_simulation_frozen);
        self.last_frame = now;

        let (dt, simulation_paused, exact_elapsed) =
            self.gameplay_frame_clock(dt, exact_elapsed, held_simulation_frozen);

        // Update time resources.
        world_resource_set::<DeltaTime>(&self.world, |r| r.0 = dt);
        // #5306 — the cover clock carries the frame's wall-clock advance to
        // the loading-model turntable. The loading branch above pins `dt` to
        // 0.0 for exactly the frames a `LoadingModelStage` exists, so the
        // scheduler's dt can never animate the cover; the clock hands the
        // turntable the real frame time instead and stays 0.0 while the
        // cover is down.
        let cover_dt = if self.loading_screen.active() { wall_dt } else { 0.0 };
        world_resource_set::<crate::components::LoadingCoverClock>(&self.world, |r| {
            r.0 = cover_dt
        });
        if !simulation_paused && self.fixed_simulation.is_none() {
            world_resource_set::<TotalTime>(&self.world, |r| r.0 += dt);
        }

        self.refresh_frame_telemetry(wall_dt, dt);

        // Select the deterministic bench-camera pose before the scheduler so
        // camera-dependent systems observe this frame's requested path.
        self.step_bench_camera();

        // End of pre-scheduler phase (Phase 10 bracket).
        let atw_pre_ns = atw_pre_t0.elapsed().as_nanos() as u64;

        // Run all systems.
        let systems_t0 = Instant::now();
        let systems_ticks = if !simulation_paused {
            self.run_gameplay_scheduler(dt, exact_elapsed)
        } else {
            self.run_paused_frame(dt, wall_dt, held_simulation_frozen);
            1
        };
        let atw_scheduler_ns = systems_t0.elapsed().as_nanos() as u64;
        if self.bench.frames_target.is_some() && self.renderer.is_some() {
            self.bench.systems_ns += atw_scheduler_ns;
            self.bench.systems_ticks += u64::from(systems_ticks);
        }

        // Post-scheduler phase starts here (Phase 10 bracket).
        let atw_post_t0 = Instant::now();

        // Character-mode camera sync runs inside the scheduler and otherwise
        // replaces an explicit --camera-pos / --bench-camera pose with the
        // player capsule's eye transform. Restore the selected bench pose
        // before both streaming and rendering. This is a no-op outside a
        // deterministic bench.
        self.restore_bench_camera_pose();

        // World cell streaming (M40 Phase 1a). Runs after the
        // scheduler so the scheduler-driven `fly_camera_system` has
        // already published the player's current Transform translation
        // for this frame. No-ops outside `--esm + --grid` exterior
        // mode and when the player hasn't crossed a boundary.
        self.step_streaming();
        // #6309 — the interior counterpart: a forced-weather change while
        // indoors, where `step_streaming` has no session to act on.
        self.step_interior_forced_weather();
        // RLT-IBL-012: bind the specular-mask pairs the worker has finished.
        self.step_legacy_mask();
        self.step_vats_playback();

        // #4180 — static-BLAS recovery, moved out of the render driver. Must
        // follow `step_streaming`: it shares that step's deadline, and a cell
        // load's own batched builds should land before recovery decides what
        // is still missing.
        self.step_static_blas_restore();

        // Debug-UI load queue (Phase 2 of the debug-UI plan). Drains
        // the `PendingDebugLoadSlot` populated by the debug-server's
        // `LoadNif` / `LoadInteriorCell` / `LoadExteriorCell`
        // handlers. Sequenced BEFORE `step_cell_transition` so a
        // debug load that arrives the same frame as a queued
        // `door.teleport` doesn't trample the transition's mid-load
        // state.
        self.step_debug_loads();
        self.step_studio();
        self.step_upscaler_switch(event_loop);

        // M45.1 refinement — snapshot the player/camera pose now that the
        // scheduler's camera systems have published this frame's Transform,
        // so a `save` triggered this frame records where the player stands.
        crate::save_io::capture_player_pose(&self.world);

        // #3113 — execute F5/F9 and pause-menu requests only after the
        // scheduler's parallel batch has joined. The drain itself drops its
        // queue guard before entering the save registry's wide lock surface.
        self.step_player_save_actions();

        // M45.1 — live save-load: reload the saved cell + overlay saved
        // form-id-keyed deltas. Runs alongside the other deferred drains,
        // no-op when no `load` is queued.
        self.step_save_loads();

        // Cell-transition dispatch (M40 Phase 2 Stage 3). Drains the
        // `PendingCellTransitionSlot` posted by `door.teleport`
        // (and future F-key activate) and dispatches the orchestrator.
        // No-op when the slot is `None` — the common per-frame case.
        self.step_cell_transition();

        // Loading-cover retirement: despawn + GPU-release a model stage
        // whose cover ended this frame (or earlier — the drain is
        // idempotent). Must run after `step_cell_transition` so a
        // dismissal decided inside it is collected the same frame.
        self.step_loading_stage_retirement();

        // Debug-queued inventory actions (inv.equip) go through the native
        // menu's canonical apply_action on the main thread.
        crate::inventory::drain_pending_inventory_actions(&mut self.world);
        // Follow the propagated hand pose even when a paused menu just changed equipment.
        crate::held_torch::held_torch_light_system(
            &mut self.world,
            if simulation_paused { 0.0 } else { dt },
        );

        // Not while a transition/loading screen is remaking the scene —
        // mid-life appearance imports would race the teardown. (A
        // persistent-cell apply in flight is no longer a reason to pause:
        // #5483 reseeded its stamp cursor per advance, so it can no
        // longer claim appearance entities belonging to another cell.)
        if self.interior_transition.is_none() && !self.loading_screen.active()
            && let Some(ctx) = self.renderer.as_mut() {
                self.loot_appearance_loader.step(&mut self.world, ctx, &mut self.appearance_providers);
                self.gear_import_loader.step(&mut self.world, ctx, &mut self.appearance_providers);
            }

        // Update window title with stats (throttled: every 16 frames ≈ 4×/sec at 60fps).
        let config_debug = self.world.resource::<EngineConfig>().debug_logging;
        if config_debug {
            let stats = self.world.resource::<DebugStats>();
            if stats.frame_index().is_multiple_of(16)
                && let Some(ref win) = self.window {
                    // #1258 — `{}/{}b/{}c draws` = input DrawCommands /
                    // post-merge batches / actual GPU calls.
                    win.set_title(&format!(
                        "ByroRedux | {:.0} FPS | {:.1}ms | {} entities | {} meshes | {} textures | {}/{}b/{}c draws",
                        stats.avg_fps(), stats.frame_time_ms,
                        stats.entity_count, stats.mesh_count, stats.texture_count,
                        stats.draw_command_count, stats.batch_count, stats.indirect_call_count,
                    ));
                }
        }

        // Phase 14 — drive rendering directly from `about_to_wait`
        // instead of `win.request_redraw()` → wait for
        // compositor frame callback → `WindowEvent::RedrawRequested`.
        // On Wayland + winit 0.30 the indirection costs ~54 ms per
        // frame at the compositor's pace. Drawing here uncaps the
        // loop; MAILBOX present mode still vsyncs the actual
        // presentation but `between_frames` drops to the
        // GPU+CPU-bound minimum.
        let capture_in_flight = self.advance_frame_sequence_capture();
        if self.window.is_some() && self.renderer.is_some() {
            self.render_one_frame(event_loop);
        }
        if self.bench.frames_target.is_some() {
            let samples = self.bench.cpu_frame_ms.len() as u32;
            if samples < self.bench.frames_count {
                self.bench.cpu_frame_ms
                    .push(atw_pre_t0.elapsed().as_secs_f64() * 1000.0);
            }
        }

        // --bench-frames: once we've rendered the target number of
        // frames, emit a single machine-readable summary line and exit.
        // The renderer must be up (bench counts start after the first
        // real frame); a `--bench-frames N` that never renders (window
        // creation fails, etc.) does nothing here.
        if let Some(target) = self.bench.frames_target
            && self.renderer.is_some() {
                // Guard: under `--bench-hold` we re-enter this branch on
                // every `about_to_wait` tick once the bench window has
                // closed; without the `bench.summary_printed` flag the
                // summary would dump per-tick and the screenshot path
                // would re-fire forever.
                // Both streaming paths run on the logical clock, so both must
                // ask the clock (not the rendered-frame count) whether they are
                // done — otherwise a soak would end mid-boundary and report the
                // in-flight cell as a leaked owner.
                let uses_streaming_clock = matches!(
                    self.bench.camera,
                    Some(crate::bench_camera::BenchCameraPath::GridCross)
                        | Some(crate::bench_camera::BenchCameraPath::GridSoak)
                );
                let path_complete = if uses_streaming_clock {
                    let boundary_in_progress = self
                        .streaming
                        .as_ref()
                        .is_some_and(|state| state.telemetry.boundary_in_progress());
                    crate::bench_camera::grid_cross_complete(
                        self.bench.camera_path_frame,
                        target,
                        boundary_in_progress,
                    )
                } else {
                    self.bench.frames_count >= target
                };
                if path_complete && !self.bench.summary_printed && !capture_in_flight {
                    self.emit_bench_summary();

                    if self.advance_screenshot_request() {
                        record_about_to_wait_timings(
                            &self.world,
                            atw_pre_ns,
                            atw_scheduler_ns,
                            atw_post_t0,
                        );
                        return; // keep running frames
                    }
                    // M-LIGHT RLT-REF-007 — the scene-linear EXR, after the PNG.
                    if self.advance_linear_capture() {
                        record_about_to_wait_timings(
                            &self.world,
                            atw_pre_ns,
                            atw_scheduler_ns,
                            atw_post_t0,
                        );
                        return; // keep running frames
                    }

                    // Latch the summary-once invariant for `--bench-hold`
                    // and only exit when the caller hasn't asked to hold
                    // the engine open. Under hold, the next about_to_wait
                    // ticks render normal frames + service the debug
                    // server (port 9876 by default) so `byro-dbg` can
                    // attach and run console commands against the loaded
                    // scene. See `--bench-hold` in main() and the FNV-D5
                    // audit's coverage gap.
                    self.bench.summary_printed = true;
                    self.report_frame_sequence_capture();
                    // MRS-TEL-005 — a `dhat-heap` build writes its profile
                    // here, so it shows the loaded scene rather than the load
                    // peak and the teardown.
                    if crate::memory_report::heap_profile::write_now() {
                        eprintln!("bench: dhat heap profile written");
                    }
                    if !self.bench.hold {
                        event_loop.exit();
                    } else if let Some(endpoint) = self.debug_server_endpoint() {
                        let mode = if crate::bench::freeze_held_simulation() {
                            "simulation-frozen diagnostic mode"
                        } else {
                            "live interactive mode"
                        };
                        eprintln!(
                            "bench-hold: engine held open in {mode} — \
                             attach via `cargo run -p byro-dbg` \
                             ({endpoint}). Ctrl+C / window close to exit.",
                        );
                    } else {
                        eprintln!(
                            "bench-hold-unavailable: engine is held open, but the debug \
                             server did not bind; byro-dbg cannot attach. Ctrl+C / \
                             window close to exit."
                        );
                    }
                }
            }

        // Phase 10 — write the about_to_wait phase timings into
        // `CpuFrameTimings` so the egui Metrics panel can show
        // where the 501 ms `between_frames` gap (Phase 9) is
        // actually spent inside this handler. Pre / scheduler /
        // post split lets the operator localize without
        // per-system instrumentation.
        //
        // #3674 — that 501 ms figure was measured before
        // `between_frames_ms`'s sample point was fixed to the true
        // frame-start anchor (it used to be re-read after `draw_frame`
        // returned, folding in this frame's own render-path cost). It's
        // kept here as the historical motivation for the pre/scheduler/
        // post split, not as a currently-accurate reference number — a
        // fresh measurement would read lower.
        record_about_to_wait_timings(
            &self.world,
            atw_pre_ns,
            atw_scheduler_ns,
            atw_post_t0,
        );
    }

    /// Last callback with the display connection still open. `run_app` takes
    /// the `EventLoop` by value, so the Wayland connection closes when it
    /// returns — but `App` lives on until `main` returns. Anything bound to
    /// that connection must be released here, on every exit path (pause-menu
    /// Quit, close button, and the error arms that skip `shutdown`).
    ///
    /// The debug UI's `egui_winit::State` is one such thing: when
    /// `egui-winit/clipboard` is unified in (a workspace-wide build pulls it
    /// through `byro-launcher`'s eframe), it owns a `smithay-clipboard` worker
    /// thread on the display. Dropped with `App`, that worker's teardown runs
    /// against the closed connection and the process segfaults after an
    /// otherwise clean shutdown.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.debug_ui.take();
    }
}

/// Whether the input router must skip the rest of its dispatch because
/// egui consumed the event.
///
/// egui-winit consumes the **Tab** key unconditionally ("When
/// pressing the Tab key, egui focuses the first focusable element, hence
/// Tab always consumes" — egui-winit 0.36 `lib.rs:416-419`), and the
/// `DebugUiState` exists for the whole session, so a router that trusts
/// `consumed` outright eats the Tab→Inventory binding on every frame the
/// engine ever runs. `consumed` is therefore honoured only while an
/// interactive egui surface is actually showing —
/// [`byroredux_debug_ui::DebugUiState::captures_gameplay_input`]: the F3
/// overlay (whose tabs include Studio and the embedded console) or any
/// player menu page (pause, settings, inventory, dialogue). A hidden
/// overlay, a closed menu, and the passive player toast all report
/// `false`, so gameplay keys flow. egui's own event forwarding stays
/// unconditional — only the *act* on `consumed` is gated, so
/// modifier/focus/viewport bookkeeping is never lost across a visibility
/// toggle (#2831's rule).
///
/// `lifecycle_event` (CloseRequested / Resized) always runs its normal
/// handlers regardless — egui doesn't care about those.
fn honour_egui_consumed(
    egui_consumed: bool,
    interactive_surface_showing: bool,
    lifecycle_event: bool,
) -> bool {
    egui_consumed && interactive_surface_showing && !lifecycle_event
}

/// The key a fresh (non-repeat) press names, if `event` is one.
fn pressed_key(event: &WindowEvent) -> Option<KeyCode> {
    match event {
        WindowEvent::KeyboardInput { event, .. }
            if event.state == ElementState::Pressed && !event.repeat =>
        {
            match event.physical_key {
                PhysicalKey::Code(code) => Some(code),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether a pressed key that reached the world-input arm is the player
/// taking control of the world (#5968), which ends the explicit-start pin.
/// Escape opens the native pause menu and the Inventory binding opens the
/// inventory page: both hand control to a modal rather than take it, so
/// neither releases the pin.
fn press_takes_world_control(code: KeyCode, inventory_pressed: bool) -> bool {
    code != KeyCode::Escape && !inventory_pressed
}

/// #7353 — the `engine.quit` poll holds the shutdown for a queued player save (see [`GracefulExitRequested`]).
#[cfg(test)]
mod quit_save_wait_tests {
    use super::{graceful_exit_due, GracefulExitRequested};

    #[test]
    fn the_quit_is_due_only_when_requested_and_no_save_is_queued() {
        use crate::save_io::{queue_player_save_action, PendingPlayerSaveActions, PlayerSaveAction};
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(PendingPlayerSaveActions::default());
        assert!(!graceful_exit_due(&world), "no quit resource, no shutdown");
        world.insert_resource(GracefulExitRequested::default());
        assert!(!graceful_exit_due(&world), "nobody asked to quit");
        world.insert_resource(GracefulExitRequested(true, 0));
        assert!(graceful_exit_due(&world), "asked, with nothing queued");

        queue_player_save_action(&world, PlayerSaveAction::Quicksave).unwrap();
        world.insert_resource(GracefulExitRequested(false, 0));
        assert!(!graceful_exit_due(&world));
        assert_eq!(world.resource::<GracefulExitRequested>().1, 0, "a queued save costs no wait before a quit");
        world.insert_resource(GracefulExitRequested(true, 0));
        assert!(!graceful_exit_due(&world), "the queued save holds the shutdown");
    }

    /// The frame loop shuts down on exactly that decision. The poll lives in the winit event handler,
    /// which needs an `ActiveEventLoop`, so the call is pinned in source.
    #[test]
    fn the_quit_poll_shuts_down_on_that_decision() {
        let src = byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let poll = src.find("if graceful_exit_due(&self.world)").expect("the poll must use the decision");
        let window = &src[poll..(poll + 120).min(src.len())];
        assert!(window.contains("self.shutdown("), "the decision gates the shutdown: {window}");
    }
}

// Moved here with the `resumed` arm it pins (#2731); see the note in
// `app_frame.rs` for why the `include_str!` target has to follow the code.
/// A deterministic bench must remember the scene/CLI camera before the
/// startup scheduler runs `camera_follow_system`. The per-frame reapply is too
/// late to recover the authored origin if this ordering regresses.
#[cfg(test)]
mod bench_camera_startup_order_tests {
    #[test]
    fn authored_bench_origin_is_seeded_before_startup_scheduler() {
        let src = include_str!("app_events.rs");
        let setup = src
            .find("self.setup_scene();")
            .expect("renderer startup must set up the scene");
        let startup = &src[setup..];
        let seed = startup
            .find("self.seed_bench_camera_origin();")
            .expect("startup must preserve the authored bench camera");
        let scheduler = startup
            .find("self.scheduler.run(&self.world, 0.0);")
            .expect("startup must prime the scheduler");
        assert!(
            seed < scheduler,
            "bench origin must be captured before character camera sync can overwrite it"
        );
    }
}

/// #5968 — the explicit-start pin ends when the player takes control of the
/// world, "the first key or mouse press". `window_event` quarantines input
/// before the world-input arms: the loading / movie cover discards it, a finite bench
/// owns the world, egui and the native menus consume it, a focused Scaleform
/// menu routes it. A press the router swallows is not the player taking
/// control, so releasing the pin ahead of those returns let a stray press on a
/// focus-stealing bench window, or a key that only dismissed a modal, unpin the
/// MQ101 start-up `MoveTo` the pin exists to block.
#[cfg(test)]
mod explicit_start_pin_release_tests {
    use super::*;

    /// Truth table of the predicate: ordinary keys take control; the two
    /// modal openers do not.
    #[test]
    fn only_a_non_modal_key_press_takes_world_control() {
        assert!(press_takes_world_control(KeyCode::KeyW, false));
        assert!(press_takes_world_control(KeyCode::Space, false));
        assert!(!press_takes_world_control(KeyCode::Escape, false));
        // The inventory binding is configurable; whatever key it is bound to
        // opens a modal page, so it is not control of the world.
        assert!(!press_takes_world_control(KeyCode::Tab, true));
    }

    /// Source-order pin: every release in `window_event` sits after each
    /// input quarantine, and the old up-front release is gone.
    #[test]
    fn the_pin_is_released_after_every_input_quarantine() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let start = production
            .find("fn window_event(")
            .expect("window_event must exist");
        let body = &production[start..];
        let release = "ExplicitStartPin::release(";
        let first_release = body
            .find(release)
            .expect("window_event must still release the explicit-start pin");
        for (needle, what) in [
            ("self.cover_holds_game()", "the loading / movie cover input discard"),
            ("harness_owns_input(", "the bench-harness quarantine"),
            ("honour_egui_consumed(", "the egui-consumed gate"),
            ("self.route_scaleform_window_event(&event)", "the Scaleform menu route"),
        ] {
            let at = body
                .find(needle)
                .unwrap_or_else(|| panic!("window_event lost {what} ({needle})"));
            assert!(
                at < first_release,
                "the explicit-start pin is released before {what}: a press that \
                 branch swallows would unpin the start (#5968)"
            );
        }
        // #7000 — the movie cover discards input, so its Escape-to-skip must sit
        // inside that discard, ahead of the bench quarantine; after it, Escape
        // could never reach `request_skip`.
        let cover = body.find("self.cover_holds_game()").unwrap();
        let skip = body
            .find("VideoPlayer::request_skip(")
            .expect("window_event must still let Escape skip a movie");
        let bench = body.find("harness_owns_input(").unwrap();
        assert!(
            cover < skip && skip < bench,
            "a movie's Escape-to-skip must be handled inside the cover discard"
        );
    }
}

/// #4610 — `about_to_wait` publishes a `ScratchTelemetry` row for every
/// persistent scratch on `App`, so a buffer that grows with the scene is
/// visible in `ctx.scratch`. The maintenance rule used to be "remember to add
/// one", which is how the ground-cover collectors, the ground-cover model tier
/// and the handle-dedup sets shipped with none.
///
/// This derives the set to cover from `main.rs` instead: every container field
/// of `App` must be a row below, or be named in [`NOT_SCRATCH`] with the reason
/// it is not a scratch. A new container field therefore forces a decision.
#[cfg(test)]
mod app_scratch_telemetry_coverage_tests {
    /// Container fields of `App` that are deliberately not per-frame scratch.
    const NOT_SCRATCH: [(&str, &str); 8] = [
        (
            "ui.reported_host_methods",
            "a dedup set capped by MAX_DISTINCT_HOST_METHOD_NAMES (#2964), not a per-frame buffer",
        ),
        (
            "ui.dropped_host_calls",
            "one latch per open Scaleform movie, pruned to the open layers every frame (#2969 / M48)",
        ),
        (
            "ui.movie_calls",
            "one entry per driven movie layer (the dialogue and message box movies), its drained host calls taken whole by the driver's next step, the entry removed when the movie closes (M48 GUI-PAGE-004, Q1)",
        ),
        (
            "ui.menu_documents",
            "the menus open on their MenuXml documents (at most the dialogue document and a message box), each closed with its menu (M48 GUI-PAGE-004, Q1)",
        ),
        (
            "ui.unready_movies",
            "the registry names of the fed movies that never became ready this session (at most the dialogue and message box movies), a session latch (#7861)",
        ),
        (
            "ui.host_reports",
            "one host-call report per open Scaleform movie, pruned to the open layers every frame; its name sets are capped by MAX_DISTINCT_HOST_METHOD_NAMES (M48 GUI-OPS-002)",
        ),
        (
            "bench.cpu_frame_ms",
            "one sample per rendered frame of the finite --bench window, dropped at exit",
        ),
        (
            "pending_player_messages",
            "drained by the resume path (`.drain(..)`), so it holds nothing across frames",
        ),
    ];

    /// Structs an `App` field can hold whose own container fields are scratch,
    /// with the source that declares them. A row is named
    /// `<App field>.<struct field>`. A container inside a group is covered the
    /// same way a top-level one is: a row, or a `NOT_SCRATCH` entry under the
    /// dotted name (`bench.cpu_frame_ms`).
    const SCRATCH_GROUPS: [(&str, &str); 4] = [
        (
            "GroundCoverCollectScratch",
            include_str!("render/groundcover.rs"),
        ),
        ("BenchState", include_str!("bench_state.rs")),
        ("GroundCoverState", include_str!("groundcover_state.rs")),
        ("UiState", include_str!("ui_state.rs")),
    ];

    const CONTAINERS: [&str; 6] = [
        "Vec",
        "VecDeque",
        "FxHashMap",
        "FxHashSet",
        "HashMap",
        "HashSet",
    ];

    /// The text between the braces of `struct <name> {`.
    fn struct_body<'a>(src: &'a str, header: &str) -> &'a str {
        let start = src
            .find(header)
            .unwrap_or_else(|| panic!("`{header}` not found"))
            + header.len();
        let mut depth = 1;
        for (offset, c) in src[start..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return &src[start..start + offset];
            }
        }
        panic!("`{header}` is never closed");
    }

    /// `(name, type)` of each field, splitting on commas outside any bracket so
    /// `HashMap<K, V>` and multi-line types stay whole. Comment lines are
    /// dropped first.
    fn fields(body: &str) -> Vec<(String, String)> {
        let code: String = body
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let (mut out, mut current, mut depth, mut prev) = (Vec::new(), String::new(), 0i32, ' ');
        let mut flush = |current: &mut String| {
            if let Some((name, ty)) = current.split_once(':') {
                let ty = ty.split_whitespace().collect::<Vec<_>>().join(" ");
                out.push((
                    name.trim().trim_start_matches("pub(crate) ").to_string(),
                    ty,
                ));
            }
            current.clear();
        };
        for c in code.chars() {
            match c {
                '<' | '(' | '[' | '{' => depth += 1,
                // `->` inside a `Fn() -> T` type is not a closing bracket.
                '>' if prev == '-' => {}
                '>' | ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            if c == ',' && depth == 0 {
                flush(&mut current);
            } else {
                current.push(c);
            }
            prev = c;
        }
        flush(&mut current);
        out
    }

    /// The last path segment of a type, before any generics.
    fn head(ty: &str) -> &str {
        let base = ty.split('<').next().unwrap_or(ty);
        base.rsplit("::").next().unwrap_or(base).trim()
    }

    fn is_container(ty: &str) -> bool {
        CONTAINERS.contains(&head(ty))
    }

    /// Every container field of the group struct `ty` held at the dotted path
    /// `path` must be a `"<path>.<field>"` row or a `NOT_SCRATCH` entry of the
    /// same name. A field that is itself a group is walked the same way, so
    /// `groundcover.collect_scratch.candidates` is checked as a path of three.
    fn check_group(
        path: &str,
        ty: &str,
        rows: &str,
        seen: &mut Vec<String>,
        problems: &mut Vec<String>,
    ) {
        let (group, group_src) = SCRATCH_GROUPS
            .iter()
            .find(|(g, _)| *g == head(ty))
            .expect("check_group is only called for a listed group");
        let inner = fields(struct_body(group_src, &format!("struct {group} {{")));
        seen.extend(inner.iter().map(|(f, _)| format!("{path}.{f}")));
        for (field, field_ty) in &inner {
            let dotted = format!("{path}.{field}");
            if is_container(field_ty) {
                let excused = NOT_SCRATCH.iter().any(|(f, _)| *f == dotted);
                let has_row = rows.contains(&format!("\"{dotted}\""));
                if excused && has_row {
                    problems.push(format!("`{dotted}` is both a row and in NOT_SCRATCH"));
                } else if !excused && !has_row {
                    problems.push(format!(
                        "`{group}::{field}: {field_ty}` (App::{path}) has no \
                         `\"{dotted}\"` row and is not in NOT_SCRATCH"
                    ));
                }
            } else if SCRATCH_GROUPS.iter().any(|(g, _)| *g == head(field_ty)) {
                check_group(&dotted, field_ty, rows, seen, problems);
            }
        }
    }

    /// `App` state groups (#6680): the `App` field that holds each one, the type
    /// it holds, and which field names belong inside it rather than on `App`.
    /// A field matching the predicate on `App` itself would quietly rebuild the
    /// sprawl the group replaced.
    /// (group, owning type path, predicate naming the group's former `App` fields).
    type StateGroup = (&'static str, &'static str, fn(&str) -> bool);
    const APP_STATE_GROUPS: [StateGroup; 4] = [
        ("bench", "crate::bench_state::BenchState", |n| {
            n.starts_with("bench_") || n == "pending_soak_cycle"
        }),
        ("groundcover", "crate::groundcover_state::GroundCoverState", |n| {
            n.starts_with("groundcover_") || n == "cover_template_draws"
        }),
        ("capture", "crate::capture_state::CaptureState", |n| {
            n.starts_with("screenshot_")
                || n.starts_with("export_mitsuba_")
                || n.ends_with("_override")
                || matches!(n, "linear_capture" | "material_dump_path")
        }),
        ("ui", "crate::ui_state::UiState", |n| {
            n.starts_with("ui_")
                || matches!(n, "hud" | "scaleform_hud" | "objective_hud_cache")
        }),
    ];

    #[test]
    fn app_state_groups_own_their_fields() {
        let app_fields = fields(struct_body(include_str!("main.rs"), "\nstruct App {"));
        let mut problems = Vec::new();
        for (group, path, belongs_in_group) in APP_STATE_GROUPS {
            match app_fields.iter().find(|(n, _)| n == group) {
                Some((_, ty)) if ty == path => {}
                Some((_, ty)) => problems.push(format!("`App::{group}` is `{ty}`, not `{path}`")),
                None => problems.push(format!("`App::{group}: {path}` is missing")),
            }
            for (name, _) in app_fields.iter().filter(|(n, _)| belongs_in_group(n)) {
                problems.push(format!("`App::{name}` belongs on `{path}` (App::{group})"));
            }
        }
        assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    }

    #[test]
    fn every_container_field_of_app_is_a_scratch_row_or_named_not_scratch() {
        let main_src = include_str!("main.rs");
        let app_fields = fields(struct_body(main_src, "\nstruct App {"));

        // The rows this file publishes, and nothing else it says: the test
        // module below spells every name it looks for.
        let production =
            byroredux_core::source_scan::production_text_or_whole(include_str!("app_events/telemetry.rs"));
        let rows_start = production
            .find("tlm.rows.extend([")
            .expect("about_to_wait must publish the App scratch rows");
        let rows = &production[rows_start..];
        let rows = &rows[..rows.find("]);").expect("the row list is closed")];
        // The ground-cover collect scratch's rows live in a helper so
        // `about_to_wait` stays inside its size pin (#5096); they are rows
        // all the same.
        let helper_start = production
            .find("fn groundcover_collect_scratch_rows(")
            .expect("the ground-cover collect scratch rows helper");
        let helper = &production[helper_start..];
        let helper = &helper[..helper.find("\n}\n").expect("the helper is closed")];
        let rows = format!("{rows}\n{helper}");

        // Liveness: a parser that stopped matching would pass vacuously.
        let names: Vec<&str> = app_fields.iter().map(|(n, _)| n.as_str()).collect();
        for sentinel in [
            "draw_commands",
            "skin_offsets",
            "groundcover",
            "bench",
            "ui",
        ] {
            assert!(
                names.contains(&sentinel),
                "the App field scan no longer finds `{sentinel}`; fix the scan first"
            );
        }

        let mut problems = Vec::new();
        let mut group_fields_seen: Vec<String> = Vec::new();
        for (name, ty) in &app_fields {
            if is_container(ty) {
                let excused = NOT_SCRATCH.iter().any(|(field, _)| field == name);
                let has_row = rows.contains(&format!("\"{name}\", &self.{name})"));
                if excused && has_row {
                    problems.push(format!("`{name}` is both a row and in NOT_SCRATCH"));
                } else if !excused && !has_row {
                    problems.push(format!(
                        "`App::{name}: {ty}` has no ScratchTelemetry row and is not in NOT_SCRATCH"
                    ));
                }
            } else if SCRATCH_GROUPS.iter().any(|(g, _)| *g == head(ty)) {
                check_group(
                    name,
                    ty,
                    &rows,
                    &mut group_fields_seen,
                    &mut problems,
                );
            } else if head(ty).ends_with("Scratch") {
                problems.push(format!(
                    "`App::{name}: {ty}` looks like a scratch group; add it to SCRATCH_GROUPS \
                     so its containers are covered"
                ));
            }
        }

        // An entry naming a field that is gone would silently excuse a future
        // field of the same name.
        for (field, _) in NOT_SCRATCH {
            if !names.contains(&field) && !group_fields_seen.iter().any(|f| f == field) {
                problems.push(format!(
                    "NOT_SCRATCH names `{field}`, which is no longer an App field"
                ));
            }
        }

        assert!(
            problems.is_empty(),
            "\n{}\n(add a row in `about_to_wait`, or a NOT_SCRATCH entry saying why it is not a scratch — #4610)",
            problems.join("\n")
        );
    }
}

#[cfg(test)]
mod screenshot_timing_tests {
    use super::*;

    #[test]
    fn event_translation_stays_within_its_size_budget() {
        use byroredux_core::source_scan::production_text;

        let lines = production_text(include_str!("app_events.rs")).lines().count();
        assert!(lines <= 1500, "app_events.rs has {lines} production lines (limit 1500, #7488)");
    }

    #[test]
    fn screenshot_waits_publish_all_cpu_phases_before_returning() {
        let source = include_str!("app_events.rs");
        // The wait itself lives in `advance_screenshot_request`, which reports
        // "still pending" as `true` instead of returning from `about_to_wait`
        // (#6143). Both pending exits must stay that, and the one call site
        // must publish every CPU phase before it returns for them.
        let screenshot = include_str!("app_events/harness.rs")
            .split("fn advance_screenshot_request(&mut self) -> bool {")
            .nth(1)
            .unwrap()
            .split("screenshot: timed out")
            .next()
            .unwrap();
        assert_eq!(screenshot.matches("return true; // keep").count(), 3);
        assert!(
            !screenshot.contains("return;"),
            "a bare return would leave about_to_wait without publishing its timings"
        );
        let call_site = source
            .split("if self.advance_screenshot_request() {")
            .nth(1)
            .unwrap()
            .split("return; // keep running frames")
            .next()
            .unwrap();
        assert!(call_site.contains("record_about_to_wait_timings("));
        for phase in ["atw_pre_ns", "atw_scheduler_ns", "atw_post_t0"] {
            assert!(call_site.contains(phase));
        }
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(byroredux_core::ecs::CpuFrameTimings::default());
        let started = Instant::now() - std::time::Duration::from_millis(1);
        record_about_to_wait_timings(&world, 2_000_000, 3_000_000, started);
        let timing = world.resource::<byroredux_core::ecs::CpuFrameTimings>();
        assert_eq!(timing.atw_pre_ms, 2.0);
        assert_eq!(timing.atw_scheduler_ms, 3.0);
        assert!(timing.atw_post_ms >= 1.0);
    }
}

/// #4208: the `CpuFrameTimings` field docs and `cpu_breakdown` state that the
/// three `about_to_wait` brackets are sequential siblings and that `atw_post`
/// contains the whole `render_one_frame` call. Moving a bracket edge makes
/// both docs wrong again without any compile error, so pin the order.
#[cfg(test)]
mod atw_bracket_nesting_tests {
    #[test]
    fn atw_brackets_are_siblings_and_atw_post_contains_render_one_frame() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let body = &production[production
            .find("fn about_to_wait(")
            .expect("App must still implement about_to_wait")..];
        let body = &body[..body.find("\n    }\n").expect("about_to_wait's closing brace")];
        let pos = |needle: &str| {
            body.find(needle)
                .unwrap_or_else(|| panic!("about_to_wait no longer contains `{needle}`"))
        };

        let order = [
            pos("let atw_pre_t0 = Instant::now();"),
            pos("let atw_pre_ns = atw_pre_t0.elapsed()"),
            pos("let systems_t0 = Instant::now();"),
            pos("self.run_gameplay_scheduler(dt, exact_elapsed)"),
            pos("let atw_scheduler_ns = systems_t0.elapsed()"),
            pos("let atw_post_t0 = Instant::now();"),
            pos("self.render_one_frame(event_loop);"),
            body.rfind("record_about_to_wait_timings(")
                .expect("about_to_wait must publish its timings at the tail"),
        ];
        assert!(
            order.windows(2).all(|w| w[0] < w[1]),
            "about_to_wait's brackets moved: atw_pre must close before the scheduler \
             starts, atw_scheduler before atw_post starts, and render_one_frame must \
             run inside atw_post. Update the CpuFrameTimings and cpu_breakdown docs \
             to match (#4208)."
        );
    }

    /// #4992 — a failed `resumed` (Vulkan init, window, raw handles, bad
    /// `--window-size`) only requests the exit; winit still calls
    /// `about_to_wait`. The no-renderer early return must precede the
    /// scheduler run, or the unbooted world panics on its first missing scene
    /// resource and masks the real init error (it was what failed the
    /// vulkan-validation CI lane, #4987).
    #[test]
    fn about_to_wait_skips_the_scheduler_without_a_renderer() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let body = &production[production
            .find("fn about_to_wait(")
            .expect("App must still implement about_to_wait")..];
        let body = &body[..body.find("\n    }\n").expect("about_to_wait's closing brace")];
        let gate = body
            .find("if self.renderer.is_none() {\n            return;\n        }")
            .expect("about_to_wait lost its no-renderer early return (#4992)");
        let scheduler = body
            .find("self.run_gameplay_scheduler(dt, exact_elapsed)")
            .expect("about_to_wait no longer runs the scheduler");
        assert!(
            gate < scheduler,
            "the no-renderer early return must come before the scheduler run (#4992)"
        );
    }
}

/// #4896 (REN-D5-2026-09-26-18) — `VulkanContext::Drop` calls
/// `Arc::try_unwrap` on the GPU allocator, so the ECS clone
/// (`AllocatorResource`) must leave the `World` before the renderer is
/// taken. Both teardown paths do this today — `App::shutdown` (close button,
/// pause-menu Quit) and `Drop for App` (panic unwind, every other exit) —
/// but only an "INVARIANT" comment guarded it. Swapping the two lines in
/// either body re-arms the #665 leak-guard branch (device, surface and
/// instance leaked; a `debug_assert!` panic in debug builds) with no compile
/// error, so pin the order in both production bodies.
#[cfg(test)]
mod allocator_teardown_order_tests {
    /// Byte range of the body opening at `header`, up to the first line that
    /// closes a block at `indent`.
    fn body<'a>(src: &'a str, header: &str, indent: &str) -> &'a str {
        let start = src
            .find(header)
            .unwrap_or_else(|| panic!("`{header}` no longer exists"));
        let rest = &src[start..];
        let close = format!("\n{indent}}}\n");
        &rest[..rest
            .find(&close)
            .unwrap_or_else(|| panic!("`{header}` has no closing brace at `{indent}`"))]
    }

    fn assert_allocator_released_before_renderer(body: &str, site: &str) {
        // Composed at runtime so the needles never appear verbatim in this
        // module's own source.
        let removal = format!(
            "remove_resource::<{}::{}>()",
            "byroredux_renderer::vulkan::allocator", "AllocatorResource"
        );
        let take = format!("self.{}.take();", "renderer");
        let removal_at = body
            .find(&removal)
            .unwrap_or_else(|| panic!("{site} no longer removes the ECS allocator clone (#1477)"));
        let take_at = body
            .find(&take)
            .unwrap_or_else(|| panic!("{site} no longer takes the renderer"));
        assert!(
            removal_at < take_at,
            "{site} must remove AllocatorResource BEFORE dropping VulkanContext — \
             the reverse order leaves an extra Arc strong count when \
             VulkanContext::Drop calls Arc::try_unwrap (#1406, #1477, #4896)"
        );
    }

    #[test]
    fn shutdown_releases_allocator_resource_before_renderer() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let shutdown = body(
            production,
            "pub(crate) fn shutdown(&mut self, event_loop: &ActiveEventLoop)",
            "    ",
        );
        assert_allocator_released_before_renderer(shutdown, "App::shutdown");
    }

    #[test]
    fn drop_for_app_releases_allocator_resource_before_renderer() {
        let main = include_str!("main.rs");
        let drop_impl = body(main, &format!("impl {} for App {{", "Drop"), "");
        assert_allocator_released_before_renderer(drop_impl, "Drop for App");
    }
}

/// egui-winit consumes the Tab key unconditionally, and the
/// `DebugUiState` exists for the whole session, so the input router may
/// only honour `consumed` while an interactive egui surface is showing.
#[cfg(test)]
mod egui_consumed_gate_tests {
    use super::*;

    /// The routing predicate's truth table. The first row is the reported
    /// bug: egui claims Tab, nothing is on screen, and the press must
    /// reach the Tab→Inventory binding. The second row is the other half
    /// of the contract: with a surface up (overlay, or any player menu
    /// page) egui keeps the key even without a focused text field.
    #[test]
    fn consumed_is_only_honoured_while_an_interactive_surface_shows() {
        // egui claims the key, nothing on screen → gameplay gets it.
        assert!(!honour_egui_consumed(true, false, false));
        // Overlay open (debug panels / Studio / console tabs), or any
        // player menu page (pause, settings, inventory, dialogue) →
        // `captures_gameplay_input` is true and egui owns the event.
        assert!(honour_egui_consumed(true, true, false));
        // egui not claiming it → nothing to honour either way.
        assert!(!honour_egui_consumed(false, true, false));
        assert!(!honour_egui_consumed(false, false, false));
        // Lifecycle events always run their normal handlers.
        assert!(!honour_egui_consumed(true, true, true));
        assert!(!honour_egui_consumed(true, false, true));
    }

    /// Source pin (#2831 precedent): `window_event` must route the gate
    /// through [`super::honour_egui_consumed`] with
    /// `captures_gameplay_input` as the surface operand, and the old bare
    /// `if egui_consumed { return; }` must not come back.
    #[test]
    fn window_event_gates_consumed_through_the_predicate() {
        let source = include_str!("app_events.rs");
        let (router, predicate) = source
            .split_once("fn honour_egui_consumed(")
            .expect("the honour_egui_consumed predicate must exist");
        assert!(
            router.contains("honour_egui_consumed("),
            "window_event must call honour_egui_consumed"
        );
        assert!(
            router.contains("captures_gameplay_input"),
            "the surface operand must be DebugUiState::captures_gameplay_input"
        );
        assert!(
            !source.contains(&format!("if {} && !matches!(event", "egui_consumed")),
            "the bare egui_consumed gate regressed — Tab→Inventory dies again"
        );
        assert!(
            predicate.contains(&format!(
                "{} && {} && !{}",
                "egui_consumed", "interactive_surface_showing", "lifecycle_event"
            )),
            "the predicate's conjunction changed — re-check the truth-table test"
        );
    }
}
