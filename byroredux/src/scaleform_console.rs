//! The Skyrim console movie uses the same command registry as the developer overlay.

use std::time::{Duration, Instant};

use byroredux_core::console::CommandRegistry;
use byroredux_core::ecs::resources::MenuRegistry;
use byroredux_core::ecs::resources::menu_registry::MenuGame;
use byroredux_ui::{
    PathOp, PathOutcome, ScaleformValue as Value, UiInputEvent, UiLayer, UiLogicalKey, UiManager,
    UiNamedKey, WhenAbsent,
};

pub(crate) const MENU: &str = "Console";
const HISTORY_CAP: usize = 16_384;
const HIDE_TIMEOUT: Duration = Duration::from_secs(1);
const COMMAND_ENTRY: &str = "_global.Console.ConsoleInstance.CommandEntry.text";

pub(crate) struct ConsoleMovie {
    pub(crate) layer: String,
    close_at: Option<Instant>,
    submission: Option<(String, Instant)>,
}

impl ConsoleMovie {
    /// Only the player's Enter press authorizes a command. Installed UI overrides
    /// can call the host too, so a callback alone does not authorize execution.
    pub(crate) fn observe_input(&mut self, layer: &mut UiLayer, event: &UiInputEvent) {
        if self.close_at.is_none()
            && matches!(event, UiInputEvent::KeyDown { key } if key.logical_key == UiLogicalKey::Named(UiNamedKey::Enter))
        {
            self.submission =
                match layer.path_op(PathOp::Get(COMMAND_ENTRY.into()), WhenAbsent::Refuse) {
                    PathOutcome::Found(Value::String(text)) if !text.trim().is_empty() => {
                        Some((text, Instant::now()))
                    }
                    _ => None,
                };
        }
    }

    fn take_submission(&mut self, command: &str) -> bool {
        if self.submission.as_ref().is_some_and(|(text, submitted)| {
            command == text && submitted.elapsed() < Duration::from_secs(1)
        }) {
            self.submission = None;
            true
        } else {
            false
        }
    }
}

fn call(layer: &mut UiLayer, method: &str, args: Vec<Value>) -> PathOutcome {
    layer.path_op(
        PathOp::Call(format!("_global.Console.{method}"), args),
        WhenAbsent::Refuse,
    )
}

fn prepare(layer: &mut UiLayer) {
    layer.set_stage_transparent();
    let bridge = layer.host_bridge();
    bridge.register_method("ExecuteCommand");
    bridge.register_method("HideComplete");
}

fn initialize(manager: &mut UiManager, name: &str) {
    for _ in 0..4 {
        manager.tick_layer(name, 1.0 / 30.0);
    }
}

fn show(layer: &mut UiLayer) -> bool {
    matches!(
        call(
            layer,
            "SetHistoryCharBufferSize",
            vec![Value::Number(HISTORY_CAP as f64)]
        ),
        PathOutcome::Found(_)
    ) && matches!(call(layer, "Show", vec![]), PathOutcome::Found(_))
}

fn append_history(layer: &mut UiLayer, text: &str) {
    if !text.is_empty() {
        let mut start = text.len().saturating_sub(HISTORY_CAP);
        while !text.is_char_boundary(start) {
            start += 1;
        }
        call(
            layer,
            "AddHistory",
            vec![Value::String(text[start..].to_owned())],
        );
    }
}

impl crate::App {
    pub(crate) fn toggle_skyrim_console(&mut self) -> bool {
        if std::mem::take(&mut self.ui.console_fallback)
            && let Some(ui) = self.debug_ui.as_mut().filter(|ui| ui.visible)
        {
            ui.set_visible(false);
            self.capture_world_input();
            return true;
        }
        if self.ui.console_movie.is_some() {
            self.hide_skyrim_console();
            return true;
        }
        let path = self
            .world
            .try_resource::<MenuRegistry>()
            .and_then(|registry| {
                (registry.game() == MenuGame::Skyrim)
                    .then(|| registry.table().by_name(MENU)?.document.clone())
                    .flatten()
            });
        let Some(path) = path else { return false };
        if let Err(error) = self.open_skyrim_console(&path) {
            log::warn!("{error}");
        }
        true
    }

    pub(crate) fn open_skyrim_console(&mut self, path: &str) -> Result<String, String> {
        if self.ui.console_movie.is_some() {
            return Ok(format!("ui.open: {MENU} is already open"));
        }
        if self.cover_holds_game()
            || self
                .debug_ui
                .as_ref()
                .is_some_and(|ui| ui.game_menu_visible() || ui.visible)
            || self
                .ui
                .manager
                .as_ref()
                .is_some_and(UiManager::has_input_focus)
        {
            return Err(format!(
                "ui.open: {MENU} cannot replace the current input owner"
            ));
        }
        let layer_name = UiManager::installed_menu_name(path);
        let movie = self
            .open_movie_menu(MENU, Some(path), MenuGame::Skyrim)
            .and_then(|line| {
                let manager = self.ui.manager.as_mut().expect("movie manager just opened");
                let layer = manager
                    .layer_mut(&layer_name)
                    .expect("console movie just opened");
                if layer.texture().is_none() {
                    return Err(format!("ui.open: {MENU} could not allocate its texture"));
                }
                prepare(layer);
                initialize(manager, &layer_name);
                let layer = manager
                    .layer_mut(&layer_name)
                    .expect("console movie just opened");
                if !show(layer) {
                    return Err(format!("ui.open: {MENU} could not initialize its movie"));
                }
                if let Some(ui) = self.debug_ui.as_ref() {
                    append_history(layer, &ui.panels.console_history.join("\n"));
                    append_history(layer, "\n");
                }
                Ok(line)
            });
        if movie.is_ok() {
            if let Some(manager) = self.ui.manager.as_mut() {
                manager.set_input_owner(Some(&layer_name));
            }
            self.ui.movie_calls.insert(layer_name.clone(), Vec::new());
            self.ui.console_movie = Some(ConsoleMovie {
                layer: layer_name,
                close_at: None,
                submission: None,
            });
        } else {
            self.drop_movie_layer(&layer_name);
            let Some(ui) = self.debug_ui.as_mut() else {
                return movie;
            };
            log::warn!("{}; opening the native console", movie.unwrap_err());
            ui.panels.active_tab = byroredux_debug_ui::PanelTab::Console;
            ui.set_visible(true);
            self.ui.console_fallback = true;
            self.release_world_input_for_ui();
            return Ok(format!("ui.open: {MENU} opened on the native console"));
        }
        self.release_world_input_for_ui();
        movie
    }

    fn hide_skyrim_console(&mut self) {
        let Some(movie) = self.ui.console_movie.as_mut() else {
            return;
        };
        if movie.close_at.is_none() {
            movie.close_at = Some(Instant::now() + HIDE_TIMEOUT);
            if let Some(layer) = self
                .ui
                .manager
                .as_mut()
                .and_then(|manager| manager.layer_mut(&movie.layer))
            {
                call(layer, "Hide", vec![]);
            }
        }
    }

    pub(crate) fn close_skyrim_console(&mut self) {
        if let Some(movie) = self.ui.console_movie.take() {
            self.ui.movie_calls.remove(&movie.layer);
            self.drop_movie_layer(&movie.layer);
            if self.ui.menu_documents.is_empty()
                && !self
                    .debug_ui
                    .as_ref()
                    .is_some_and(|ui| ui.game_menu_visible() || ui.visible)
                && self
                    .world
                    .try_resource::<MenuRegistry>()
                    .and_then(|registry| registry.input_owner().map(|owner| owner.name == MENU))
                    .unwrap_or(true)
            {
                self.capture_world_input();
            }
        }
    }

    pub(crate) fn step_skyrim_console(&mut self) {
        let Some(movie) = self.ui.console_movie.as_mut() else {
            return;
        };
        let calls = self
            .ui
            .movie_calls
            .get_mut(&movie.layer)
            .map(std::mem::take)
            .unwrap_or_default();
        let timed_out = movie
            .close_at
            .is_some_and(|deadline| Instant::now() >= deadline);
        for call in calls {
            if call.method == "HideComplete" && call.arguments.is_empty() {
                self.close_skyrim_console();
                return;
            }
            if let ("ExecuteCommand", [Value::String(command)]) =
                (call.method.as_str(), call.arguments.as_slice())
                && movie.take_submission(command)
                && let Some(registry) = self.world.try_resource::<CommandRegistry>()
            {
                let output = registry.execute(&self.world, command);
                if let Some(ui) = self.debug_ui.as_mut() {
                    ui.push_console_line(command.clone());
                    for line in &output.lines {
                        ui.push_console_line(line.clone());
                    }
                }
                if let Some(layer) = self
                    .ui
                    .manager
                    .as_mut()
                    .and_then(|manager| manager.layer_mut(&movie.layer))
                {
                    append_history(layer, &(output.lines.join("\n") + "\n"));
                }
            }
        }
        if timed_out {
            self.close_skyrim_console();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiPhysicalKey};

    #[test]
    fn a_console_callback_requires_a_matching_single_use_submission() {
        let mut movie = ConsoleMovie {
            layer: String::new(),
            close_at: None,
            submission: None,
        };
        assert!(!movie.take_submission("time.show"));
        movie.submission = Some(("time.show".into(), Instant::now()));
        assert!(!movie.take_submission("time.set 0"));
        assert!(movie.take_submission("time.show"));
        assert!(!movie.take_submission("time.show"));
    }

    #[test]
    #[ignore = "needs Skyrim SE's installed interface archive and a Vulkan device"]
    fn installed_skyrim_console_sends_commands_and_completes_hide() {
        let path = "interface\\console.swf";
        let data = byroredux_plugin::esm::test_paths::skyrim_se_data_dir();
        let archive = byroredux_bsa::BsaArchive::open(data.join("Skyrim - Interface.bsa")).unwrap();
        let mut manager = UiManager::new(640, 360);
        manager
            .load_swf_from_resource_provider(std::sync::Arc::new(archive), path, path, None)
            .unwrap();
        let name = UiManager::installed_menu_name(path);
        prepare(manager.layer_mut(&name).unwrap());
        initialize(&mut manager, &name);
        let layer = manager.layer_mut(&name).unwrap();
        assert!(show(layer), "console movie initialization");
        manager.set_input_owner(Some(&name));
        for _ in 0..24 {
            manager.tick(1.0 / 30.0);
        }
        for codepoint in "time.show".chars() {
            manager.handle_input(UiInputEvent::TextInput { codepoint });
        }
        let enter = UiInputEvent::KeyDown {
            key: UiKeyDescriptor {
                logical_key: UiLogicalKey::Named(UiNamedKey::Enter),
                physical_key: UiPhysicalKey::Unknown,
                key_location: UiKeyLocation::Standard,
            },
        };
        let mut movie = ConsoleMovie {
            layer: name.clone(),
            close_at: None,
            submission: None,
        };
        movie.observe_input(manager.layer_mut(&name).unwrap(), &enter);
        manager.handle_input(enter);
        let layer = manager.layer_mut(&name).unwrap();
        let calls = layer.drain_host_calls();
        assert!(
            calls.iter().any(|call| call.method == "ExecuteCommand"
                && call.arguments == [Value::String("time.show".into())]),
            "{calls:?}"
        );
        assert!(movie.take_submission("time.show"));
        append_history(layer, "A command result\n");
        let history = layer.path_op(
            PathOp::Get("_global.Console.ConsoleInstance.CommandHistory.text".into()),
            WhenAbsent::Refuse,
        );
        assert!(
            matches!(history, PathOutcome::Found(Value::String(text)) if text.contains("A command result"))
        );
        call(layer, "Hide", vec![]);
        for _ in 0..24 {
            manager.tick(1.0 / 30.0);
        }
        let calls = manager.layer_mut(&name).unwrap().drain_host_calls();
        assert!(
            calls
                .iter()
                .any(|call| call.method == "HideComplete" && call.arguments.is_empty()),
            "{calls:?}"
        );
    }
}
