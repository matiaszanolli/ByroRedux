//! The eframe application — drawing and event handling only.
//!
//! Every decision this file makes is delegated to [`crate::state`] or
//! [`crate::engine`], which are testable without a window. What is left here is
//! layout.

use std::path::PathBuf;

use byroredux_boot_request::Action;
use byroredux_game_detect::validate::Severity;

use crate::engine::{EngineProcess, EngineStatus};
use crate::settings_screen::{self, SettingsState};
use crate::state::LauncherState;

/// Which screen is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Screen {
    Library,
    /// Validation and folder management for the selected game.
    Details,
    /// The engine exited non-zero. This is the screen that justifies the
    /// launcher being a separate, resident process at all.
    Failure {
        code: Option<i32>,
        tail: Vec<String>,
    },
    /// Graphics, controls, and the GPU pre-flight.
    Settings,
}

pub struct LauncherApp {
    state: LauncherState,
    engine: Option<PathBuf>,
    running: Option<EngineProcess>,
    screen: Screen,
    status: String,
    /// The shared settings registry, the shipped presets, and what this
    /// machine's GPU can do. Built at startup rather than on first use: a GPU
    /// that cannot run the engine is something to say *before* Play is pressed,
    /// not after.
    settings: SettingsState,
}

impl LauncherApp {
    pub fn new(profiles_path: PathBuf) -> Self {
        let engine = crate::engine::locate_engine_beside_self();
        let state = LauncherState::load(profiles_path);
        let status = match &engine {
            Some(_) => format!("{} game(s) found.", state.entries.len()),
            None => format!(
                "The engine ({}) was not found next to the launcher.",
                crate::engine::ENGINE_EXE
            ),
        };
        Self {
            state,
            engine,
            running: None,
            screen: Screen::Library,
            status,
            settings: SettingsState::load(),
        }
    }

    /// Remember the path, write the request, start the engine.
    ///
    /// The `[roots]` write happens first and on purpose: it is what lets the
    /// engine's own profile expander resolve the archives, so the request
    /// itself stays a bare profile key.
    fn play(&mut self, index: usize, action: Action) {
        let Some(engine) = self.engine.clone() else {
            self.status = "No engine binary to launch.".to_owned();
            return;
        };
        self.state.revalidate(index);
        let Some(request) = self.state.boot_request(index, action) else {
            self.state.selected = Some(index);
            self.screen = Screen::Details;
            self.status = "Check the game files before launching.".to_owned();
            return;
        };
        if let Err(error) = self.state.remember(index) {
            self.status = error;
            return;
        }
        let path = self.boot_request_path();
        if let Err(error) = request.save(&path) {
            self.status = format!("Could not write {}: {error}", path.display());
            return;
        }
        match EngineProcess::spawn(&engine, &path, &self.state.profiles_path) {
            Ok(process) => {
                self.running = Some(process);
                self.screen = Screen::Library;
                self.status = "Starting…".to_owned();
            }
            Err(error) => self.status = format!("Could not start the engine: {error}"),
        }
    }

    fn boot_request_path(&self) -> PathBuf {
        self.state
            .profiles_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(byroredux_boot_request::DEFAULT_FILE_NAME)
    }

    /// Drain the running engine's status once per frame.
    fn poll_engine(&mut self) {
        let Some(process) = self.running.as_mut() else {
            return;
        };
        match process.poll() {
            EngineStatus::Running => return,
            EngineStatus::Finished => {
                self.running = None;
                self.status = "The game exited.".to_owned();
            }
            EngineStatus::Failed { code, tail } => {
                self.running = None;
                self.status = "The game exited unexpectedly.".to_owned();
                self.screen = Screen::Failure { code, tail };
            }
        }
        // #5162 — the engine may have saved settings changed in game.
        self.settings.reload();
    }

    fn browse(&mut self, frame: &eframe::Frame, relink: Option<usize>) {
        let mut dialog = rfd::FileDialog::new()
            // Parent the portal dialog to the launcher window so it stacks
            // above it instead of floating free (rfd's `wayland` feature is
            // what honours the parent on Wayland).
            .set_parent(frame);
        dialog = if let Some(index) = relink {
            dialog.set_title(format!("Locate {}", self.state.entries[index].title()))
        } else {
            dialog.set_title("Select a game folder or its Data folder")
        };
        let Some(folder) = dialog.pick_folder() else {
            return;
        };
        let result = match relink {
            Some(index) => self.state.relink(index, &folder),
            None => self.state.add_manual(&folder),
        };
        match result {
            Ok(index) => {
                let title = self.state.entries[index].title();
                self.status = if relink.is_some() {
                    format!("Updated the folder for {title}.")
                } else {
                    format!("Saved {title} to the library.")
                };
                self.screen = Screen::Details;
            }
            Err(error) => self.status = error,
        }
    }
}

impl eframe::App for LauncherApp {
    /// eframe calls this before every `ui` pass and also while the window is
    /// hidden — the engine-polling half belongs here, so a launcher behind a
    /// running engine still notices it exit.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_engine();
        if self.running.is_some() {
            // Keep polling while the engine owns the screen, but do not spin.
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        egui::Panel::top("navigation").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(self.screen == Screen::Library, "Library")
                    .clicked()
                {
                    self.screen = Screen::Library;
                }
                if ui
                    .selectable_label(self.screen == Screen::Settings, "Settings")
                    .clicked()
                {
                    // The engine may have saved settings changed in game.
                    self.settings.reload();
                    self.screen = Screen::Settings;
                }
                ui.separator();
                ui.add_enabled_ui(self.running.is_none(), |ui| {
                    if ui.button("Add game…").clicked() {
                        self.browse(frame, None);
                    }
                    if ui.button("Rescan").clicked() {
                        self.state.refresh();
                        self.status = format!("{} game(s) found.", self.state.entries.len());
                    }
                });
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.label(&self.status);
        });

        egui::CentralPanel::default().show(ui, |ui| match self.screen.clone() {
            Screen::Library => self.draw_library(ui),
            Screen::Details => self.draw_details(ui, frame),
            Screen::Failure { code, tail } => self.draw_failure(ui, code, &tail),
            Screen::Settings => {
                if settings_screen::draw(ui, &mut self.settings) {
                    self.screen = Screen::Library;
                }
            }
        });
    }
}

impl LauncherApp {
    fn draw_library(&mut self, ui: &mut egui::Ui) {
        ui.heading("Game library");
        ui.add_space(4.0);

        // Surfaced here, not only in Settings: someone whose card cannot run
        // the engine should learn that before pressing Play, and this window
        // renders on OpenGL precisely so it can tell them.
        if let Some(blocker) = self.blocker() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.colored_label(
                    egui::Color32::from_rgb(0xe0, 0x5c, 0x50),
                    "This computer may not be able to run the engine.",
                );
                ui.label(blocker);
            });
            ui.add_space(6.0);
        }

        if self.running.is_some() {
            ui.label("The game is running.");
            return;
        }
        if self.state.entries.is_empty() {
            ui.label("No games found.");
            ui.label("Use “Add game…” to select a game folder or its Data folder.");
            return;
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            for index in 0..self.state.entries.len() {
                self.draw_card(ui, index);
                ui.add_space(6.0);
            }
        });
    }

    /// Why the engine will not start here, if it will not.
    fn blocker(&self) -> Option<String> {
        match &self.settings.gpu {
            Ok(caps) => caps.verdict().err().map(|blocker| blocker.explain()),
            Err(blocker) => Some(blocker.explain()),
        }
    }

    fn draw_card(&mut self, ui: &mut egui::Ui, index: usize) {
        let id = egui::Id::new(&self.state.entries[index].candidate.profile);
        ui.push_id(id, |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                let entry = &self.state.entries[index];
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(entry.title());
                    ui.colored_label(severity_color(entry.report.verdict()), entry.verdict());
                });
                ui.small(entry.candidate.data_dir.display().to_string());
                ui.add_space(4.0);
                let details = if entry.is_launchable() {
                    "Manage"
                } else {
                    "Fix install"
                };
                ui.horizontal_wrapped(|ui| {
                    if ui.button(details).clicked() {
                        self.state.selected = Some(index);
                        self.screen = Screen::Details;
                    }
                    self.draw_launch(ui, index);
                });
            });
        });
    }

    fn draw_launch(&mut self, ui: &mut egui::Ui, index: usize) {
        let entry = &self.state.entries[index];
        if !entry.is_launchable() {
            return;
        }
        let options = entry.play_options();
        match options.as_slice() {
            [] => {
                ui.label("This profile has no start points configured.");
            }
            [(label, action)] => {
                if ui.button(label).clicked() {
                    self.play(index, action.clone());
                }
            }
            _ => {
                ui.menu_button("Launch…", |ui| {
                    for (label, action) in options {
                        if ui.button(label).clicked() {
                            ui.close();
                            self.play(index, action);
                            break;
                        }
                    }
                });
            }
        }
    }

    fn draw_details(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let Some(index) = self.state.selected else {
            self.screen = Screen::Library;
            return;
        };
        let entry = &self.state.entries[index];
        if ui.button("Back").clicked() {
            self.screen = Screen::Library;
        }
        ui.add_space(4.0);
        ui.heading(entry.title());
        ui.small(entry.candidate.data_dir.display().to_string());
        let can_relink = entry.profile.is_some();
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if can_relink && ui.button("Change folder…").clicked() {
                self.browse(frame, Some(index));
            }
            if can_relink && ui.button("Check files").clicked() {
                self.state.revalidate(index);
                self.status = "Game files checked.".to_owned();
            }
            self.draw_launch(ui, index);
        });
        ui.add_space(8.0);

        let entry = &self.state.entries[index];
        ui.colored_label(severity_color(entry.report.verdict()), entry.verdict());
        egui::ScrollArea::vertical().show(ui, |ui| {
            for check in &entry.report.checks {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        severity_color(check.severity),
                        severity_mark(check.severity),
                    );
                    ui.strong(format!("{}:", check.label));
                    ui.label(&check.detail);
                });
            }
        });
    }

    fn draw_failure(&mut self, ui: &mut egui::Ui, code: Option<i32>, tail: &[String]) {
        if ui.button("Back").clicked() {
            self.screen = Screen::Library;
        }
        ui.add_space(4.0);
        ui.heading("The game did not start");
        match code {
            Some(code) => ui.label(format!("The engine exited with code {code}.")),
            None => ui.label("The engine was terminated."),
        };
        ui.add_space(8.0);
        ui.label("Last output from the engine:");
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .show(ui, |ui| {
                for line in tail {
                    ui.small(line);
                }
                if tail.is_empty() {
                    ui.small("(the engine produced no output)");
                }
            });
    }
}

fn severity_color(severity: Severity) -> egui::Color32 {
    match severity {
        Severity::Ok => egui::Color32::from_rgb(0x4c, 0xaf, 0x50),
        Severity::Warn => egui::Color32::from_rgb(0xe0, 0xa0, 0x30),
        Severity::Fail => egui::Color32::from_rgb(0xe0, 0x5c, 0x50),
    }
}

fn severity_mark(severity: Severity) -> &'static str {
    match severity {
        Severity::Ok => "ok",
        Severity::Warn => "warn",
        Severity::Fail => "FAIL",
    }
}
