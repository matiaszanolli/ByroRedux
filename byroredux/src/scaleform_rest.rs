//! Feed Skyrim's installed Sleep/Wait movie from the shared rest session.

use byroredux_core::ecs::World;
use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuRegistry, TargetSurface};
use byroredux_native_ui::{RestAction, RestView};
use byroredux_ui::{
    PathOp, PathOutcome, ScaleformHostCall, ScaleformValue as Value, UiInputEvent, UiLayer,
    UiLogicalKey, UiManager, UiNamedKey, WhenAbsent,
};

use crate::components::{GameTimeRes, LoadedCellIndex};
use crate::oblivion_rest::{apply, snapshot};

pub(crate) const MENU: &str = "Sleep/Wait Menu";
const ROOT: &str = "_root.SleepWaitMenu_mc";
const METHODS: &[&str] = &["OK", "Cancel", "PlaySound"];

pub(crate) struct RestMovie {
    pub(crate) layer: String,
    attempts: u8,
    initialized: bool,
    clock: Option<String>,
}

fn call(layer: &mut UiLayer, method: &str, args: Vec<Value>) -> PathOutcome {
    layer.path_op(
        PathOp::Call(format!("{ROOT}.{method}"), args),
        WhenAbsent::Refuse,
    )
}

fn ready(layer: &mut UiLayer, sleeping: bool, hours: u8) -> bool {
    matches!(
        call(layer, "SetSleeping", vec![Value::Bool(sleeping)]),
        PathOutcome::Found(_)
    ) && matches!(
        call(
            layer,
            "SetPlatform",
            vec![Value::Number(0.0), Value::Bool(false)]
        ),
        PathOutcome::Found(_)
    ) && matches!(
        call(
            layer,
            "HoursSlider.__set__value",
            vec![Value::Number(f64::from(hours))]
        ),
        PathOutcome::Found(_)
    ) && matches!(call(layer, "sliderChange", vec![]), PathOutcome::Found(_))
}

fn selected_hours(value: &Value) -> Option<u8> {
    let Value::Number(hours) = *value else {
        return None;
    };
    (hours.fract() == 0.0 && (1.0..=24.0).contains(&hours)).then_some(hours as u8)
}

fn play_menu_sound(world: &World, name: &str) {
    let Some(index) = world
        .try_resource::<LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return;
    };
    if let Some(record) = index
        .sounds
        .values()
        .find(|record| record.editor_id.eq_ignore_ascii_case(name))
    {
        crate::systems::scripted_sound::play_sound_record(
            world,
            record,
            byroredux_core::math::Vec3::ZERO,
            false,
            "menu sound",
        );
    }
}

fn apply_calls(world: &World, calls: &[ScaleformHostCall]) {
    for call in calls {
        match (call.method.as_str(), call.arguments.as_slice()) {
            ("OK", [value]) if let Some(hours) = selected_hours(value) => {
                apply(world, RestAction::SetHours(hours));
                apply(world, RestAction::Confirm);
                break;
            }
            ("Cancel", []) => {
                apply(world, RestAction::Cancel);
                break;
            }
            ("PlaySound", [Value::String(name)]) if name == "UIMenuPrevNext" => {
                play_menu_sound(world, name);
            }
            _ => {}
        }
    }
}

impl RestMovie {
    pub(crate) fn route(&self, layer: &mut UiLayer, event: &UiInputEvent) -> bool {
        let UiInputEvent::KeyDown { key } = event else {
            return false;
        };
        let UiLogicalKey::Named(key) = key.logical_key else {
            return false;
        };
        let (method, args) = match key {
            UiNamedKey::Tab | UiNamedKey::Escape => ("onCancelPress", vec![]),
            UiNamedKey::Enter => ("onOKPress", vec![]),
            UiNamedKey::ArrowLeft => ("modifySliderValue", vec![Value::Number(-1.0)]),
            UiNamedKey::ArrowRight => ("modifySliderValue", vec![Value::Number(1.0)]),
            UiNamedKey::PageDown => ("modifySliderValue", vec![Value::Number(-4.0)]),
            UiNamedKey::PageUp => ("modifySliderValue", vec![Value::Number(4.0)]),
            _ => return false,
        };
        if self.initialized {
            call(layer, method, args);
        }
        true
    }

    fn feed_clock(&mut self, layer: &mut UiLayer, clock: Option<GameTimeRes>) {
        let clock = clock.map(|clock| crate::commands::format_clock(clock.hour));
        if self.clock == clock {
            return;
        }
        let text = clock.as_deref().unwrap_or_default().to_owned();
        if matches!(
            call(layer, "SetCurrentTime", vec![Value::String(text)]),
            PathOutcome::Found(_)
        ) {
            self.clock = clock;
        }
    }
}

impl crate::App {
    pub(crate) fn open_skyrim_rest_movie(&mut self) -> bool {
        let path = self
            .world
            .try_resource::<MenuRegistry>()
            .and_then(|registry| {
                let def = registry.table().by_name(MENU)?;
                (registry.game() == MenuGame::Skyrim && def.target == TargetSurface::Movie)
                    .then(|| def.document.clone())
                    .flatten()
            });
        let Some(path) = path else { return false };
        let line = match self.open_movie_menu(MENU, Some(&path), MenuGame::Skyrim) {
            Ok(line) => line,
            Err(error) => {
                log::warn!("{error}; rest opens on the native page");
                return false;
            }
        };
        let name = UiManager::installed_menu_name(&path);
        let Some(layer) = self
            .ui
            .manager
            .as_mut()
            .and_then(|manager| manager.layer_mut(&name))
        else {
            return false;
        };
        let bridge = layer.host_bridge();
        for &method in METHODS {
            bridge.register_method(method);
        }
        if layer.texture().is_none() {
            self.drop_movie_layer(&name);
            return false;
        }
        layer.set_stage_transparent();
        log::info!("{line} — the rest menu");
        self.ui.movie_calls.insert(name.clone(), Vec::new());
        self.ui.rest_movie = Some(RestMovie {
            layer: name,
            attempts: 0,
            initialized: false,
            clock: None,
        });
        self.release_world_input_for_ui();
        true
    }

    pub(crate) fn step_skyrim_rest_movie(&mut self) {
        let Some(movie) = self.ui.rest_movie.as_mut() else {
            return;
        };
        if let Some(calls) = self.ui.movie_calls.get_mut(&movie.layer) {
            apply_calls(&self.world, &std::mem::take(calls));
        }
        let Some(RestView::Duration { sleeping, hours }) = snapshot(&self.world) else {
            self.close_skyrim_rest_movie();
            return;
        };
        let Some(layer) = self
            .ui
            .manager
            .as_mut()
            .and_then(|manager| manager.layer_mut(&movie.layer))
        else {
            self.close_skyrim_rest_movie();
            return;
        };
        if !movie.initialized {
            movie.initialized = ready(layer, sleeping, hours);
            if !movie.initialized {
                movie.attempts += 1;
                // Imported clips and frame scripts can take a few ticks to bind.
                if movie.attempts == 8 {
                    log::warn!(
                        "{MENU}: the movie could not be initialized; rest opens on the native page"
                    );
                    self.close_skyrim_rest_movie();
                    if let Some(ui) = self.debug_ui.as_mut() {
                        ui.open_rest_menu(byroredux_native_ui::GameMenuPage::SleepWait);
                        self.release_world_input_for_ui();
                    }
                }
                return;
            }
        }
        movie.feed_clock(
            layer,
            self.world.try_resource::<GameTimeRes>().map(|time| *time),
        );
    }

    /// Read the movie's draft when a debug or script close accepts the menu.
    pub(crate) fn sync_skyrim_rest_selection(&mut self) {
        let Some(movie) = self.ui.rest_movie.as_ref() else {
            return;
        };
        let Some(layer) = self
            .ui
            .manager
            .as_mut()
            .and_then(|manager| manager.layer_mut(&movie.layer))
        else {
            return;
        };
        if let PathOutcome::Found(value) = call(layer, "getSliderValue", vec![])
            && let Some(hours) = selected_hours(&value)
        {
            apply(&self.world, RestAction::SetHours(hours));
        }
    }

    pub(crate) fn close_skyrim_rest_movie(&mut self) {
        let Some(movie) = self.ui.rest_movie.take() else {
            return;
        };
        self.ui.movie_calls.remove(&movie.layer);
        self.drop_movie_layer(&movie.layer);
        if self.ui.menu_documents.is_empty()
            && self.ui.dialogue_movie.is_none()
            && self.ui.message_box_movie.is_none()
            && !self
                .debug_ui
                .as_ref()
                .is_some_and(byroredux_debug_ui::DebugUiState::game_menu_visible)
        {
            self.capture_world_input();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiPhysicalKey};

    #[test]
    #[ignore = "needs Skyrim SE's installed interface archive and a Vulkan device"]
    fn installed_skyrim_rest_movie_sends_the_selected_hours_and_cancel() {
        let path = "interface\\sleepwaitmenu.swf";
        let data = byroredux_plugin::esm::test_paths::skyrim_se_data_dir();
        let archive = byroredux_bsa::BsaArchive::open(data.join("Skyrim - Interface.bsa")).unwrap();
        let mut manager = UiManager::new(640, 360);
        manager
            .load_swf_from_resource_provider(std::sync::Arc::new(archive), path, path, None)
            .unwrap();
        let name = UiManager::installed_menu_name(path);
        for _ in 0..4 {
            manager.tick(1.0 / 30.0);
        }
        let layer = manager.layer_mut(&name).unwrap();
        let bridge = layer.host_bridge();
        for &method in METHODS {
            bridge.register_method(method);
        }
        assert!(ready(layer, false, 1));
        let mut movie = RestMovie {
            layer: name,
            initialized: true,
            attempts: 0,
            clock: None,
        };
        movie.feed_clock(layer, Some(GameTimeRes::frozen_at(23.5)));
        assert_eq!(movie.clock.as_deref(), Some("23:30"));
        let key = |key| UiInputEvent::KeyDown {
            key: UiKeyDescriptor {
                logical_key: UiLogicalKey::Named(key),
                physical_key: UiPhysicalKey::Unknown,
                key_location: UiKeyLocation::Standard,
            },
        };
        assert!(movie.route(layer, &key(UiNamedKey::Tab)));
        assert!(
            layer
                .drain_host_calls()
                .iter()
                .any(|call| call.method == "Cancel")
        );
        assert!(movie.route(layer, &key(UiNamedKey::ArrowRight)));
        assert_eq!(
            call(layer, "getSliderValue", vec![]),
            PathOutcome::Found(Value::Number(2.0))
        );
        assert!(movie.route(layer, &key(UiNamedKey::Enter)));
        let calls = layer.drain_host_calls();
        assert!(
            calls
                .iter()
                .any(|call| call.method == "OK" && call.arguments == [Value::Number(2.0)])
        );
        assert!(calls.iter().any(|call| call.method == "PlaySound"
            && call.arguments == [Value::String("UIMenuPrevNext".into())]));
    }
}
