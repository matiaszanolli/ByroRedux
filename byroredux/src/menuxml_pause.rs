//! Fallout's StartMenu renders the existing pause actions with its installed list template.

use byroredux_core::ecs::resources::menu_registry::MenuGame;
use byroredux_core::ui_labels::UiLabels;
use byroredux_native_ui::GameMenuPage;
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiNamedKey};

use crate::menuxml_document::MenuDocument;

pub(crate) const MENU: &str = "StartMenu";
pub(crate) const DOCUMENT_CODE: u32 = 1013;
pub(crate) const CANVAS: (u32, u32) = (1280, 720);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Resume,
    Save,
    Load,
    Settings,
    Inventory,
    Quit,
}

const ROWS: [(&str, &str, Action); 6] = [
    ("PauseContinue", "Continue", Action::Resume),
    ("PauseQuicksave", "Quicksave", Action::Save),
    ("PauseQuickload", "Quickload", Action::Load),
    ("PauseSettings", "Settings", Action::Settings),
    ("PauseInventory", "Inventory", Action::Inventory),
    ("PauseQuit", "Quit to desktop", Action::Quit),
];

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    renderer.set_default_font(7);
    renderer.set_override(MENU, "alpha", 255.0);
    renderer.set_override(MENU, "user0", 2.0);
    renderer.set_override(MENU, "user5", 0.0);
    renderer.set_override("main_container", "_alpha", 255.0);
    renderer.set_override("main_container", "_enabled", 2.0);
    renderer.set_override(
        "main_container",
        "_number_of_visible_items",
        ROWS.len() as f32,
    );
    let height = renderer
        .value(MENU, "_item_height")
        .map_or(0.0, |value| value.as_num());
    if height <= 0.0 || !height.is_finite() {
        return Err(format!("{} has no pause row height", document.document));
    }
    for (index, &(name, _, _)) in ROWS.iter().enumerate() {
        renderer
            .instantiate_template("lb_item_template", "main_container", name)
            .map_err(|error| format!("pause row: {error}"))?;
        renderer.set_override(name, "listindex", index as f32);
        renderer.set_override(name, "_y", index as f32 * height);
        renderer.set_override(name, "xdefault", if index == 0 { 2.0 } else { 0.0 });
    }
    renderer.focus_tile(ROWS[0].0);
    update_highlight(document);
    Ok(())
}

fn feed(document: &mut MenuDocument, labels: &UiLabels) {
    for (name, label, _) in ROWS {
        document
            .renderer
            .set_override_str(name, "string", labels.text(label));
    }
    document.touch();
}

fn update_highlight(document: &mut MenuDocument) {
    let renderer = &mut document.renderer;
    let Some(name) = renderer.focused().and_then(|hit| hit.name) else {
        return;
    };
    let height = renderer
        .value(&name, "height")
        .map_or(0.0, |value| value.as_num());
    let y = renderer
        .value(&name, "y")
        .map_or(0.0, |value| value.as_num());
    renderer.set_override("main_container", "_selected_height", height);
    renderer.set_override("main_container", "_highlight_y", y);
}

pub(crate) fn route(document: &mut MenuDocument, event: &UiInputEvent) -> bool {
    if matches!(event, UiInputEvent::FocusLost) {
        document.renderer.cancel_pointer();
        return true;
    }
    if matches!(event, UiInputEvent::KeyDown { key } if key.logical_key == UiLogicalKey::Named(UiNamedKey::Escape))
    {
        document.renderer.focus_tile(ROWS[0].0);
        document.renderer.key(byroredux_menuxml::MenuKey::Activate);
        return true;
    }
    if let UiInputEvent::MouseMove { x, y } = event
        && let Some(name) = document
            .renderer
            .hit_test(*x as f32, *y as f32)
            .and_then(|hit| hit.name)
        && ROWS.iter().any(|row| row.0 == name)
    {
        document.renderer.focus_tile(&name);
    }
    let routed = crate::menu_xml_input::route(&mut document.renderer, event);
    if routed {
        update_highlight(document);
    }
    routed
}

fn take_action(document: &mut MenuDocument) -> Option<Action> {
    document.renderer.take_activations().iter().find_map(|hit| {
        let name = hit.name.as_deref()?;
        ROWS.iter().find(|row| row.0 == name).map(|row| row.2)
    })
}

impl crate::App {
    pub(crate) fn open_fallout_pause(&mut self) -> bool {
        if self.cover_holds_game() {
            return false;
        }
        let labels = crate::ui_labels(&self.world);
        if !self.open_menu_document(
            MenuGame::Fallout3NV,
            DOCUMENT_CODE,
            "the pause menu",
            prepare,
        ) {
            return false;
        }
        if let Some(document) = self.menu_document_mut(DOCUMENT_CODE) {
            feed(document, &labels);
        }
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.release_world_input_for_ui();
        true
    }

    pub(crate) fn step_fallout_pause(&mut self) {
        if self.ui.return_to_fallout_pause {
            let page = self
                .debug_ui
                .as_ref()
                .and_then(byroredux_debug_ui::DebugUiState::open_game_menu_page);
            if page != Some(GameMenuPage::Settings) {
                self.ui.return_to_fallout_pause = false;
                if page == Some(GameMenuPage::Pause) {
                    self.open_fallout_pause();
                }
            }
        }
        let Some(action) = self.menu_document_mut(DOCUMENT_CODE).and_then(take_action) else {
            return;
        };
        match action {
            Action::Resume => {
                self.close_menu_document(DOCUMENT_CODE);
            }
            Action::Settings => {
                if let Some(ui) = self.debug_ui.as_mut() {
                    ui.open_settings_menu();
                    self.ui.return_to_fallout_pause = true;
                    self.close_menu_document(DOCUMENT_CODE);
                }
            }
            Action::Inventory => {
                self.open_inventory_menu();
                self.close_menu_document(DOCUMENT_CODE);
            }
            Action::Save | Action::Load => {
                let action = if action == Action::Save {
                    crate::save_io::PlayerSaveAction::Quicksave
                } else {
                    crate::save_io::PlayerSaveAction::Quickload
                };
                if let Err(error) = crate::save_io::queue_player_save_action(&self.world, action) {
                    crate::surface_save_load_output(
                        self.debug_ui.as_mut(),
                        &self.world,
                        action,
                        byroredux_core::console::CommandOutput::error(error),
                    );
                }
            }
            Action::Quit => {
                if let Some(mut request) = self
                    .world
                    .try_resource_mut::<crate::app_events::GracefulExitRequested>()
                {
                    request.0 = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{HudAssets, HudGameProfile};
    use byroredux_core::ecs::resources::menu_registry::{MenuRegistry, TargetSurface};
    use byroredux_plugin::esm::test_paths::{fnv_data_dir, fo3_data_dir};
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiMouseButton, UiPhysicalKey};

    #[test]
    #[ignore = "needs the installed Fallout 3 and New Vegas UI archives"]
    fn installed_fallout_pause_documents_render_and_route_the_pause_actions() {
        let registry = MenuRegistry::new(MenuGame::Fallout3NV);
        let def = registry.table().by_code(DOCUMENT_CODE).unwrap();
        assert_eq!(def.name, MENU);
        let path = def.document.as_deref().unwrap();
        assert_eq!(path, r"menus\options\start_menu.xml");
        assert_eq!(def.fallback, TargetSurface::Native("Pause".into()));

        for (profile, data) in [
            (HudGameProfile::fallout3(), fo3_data_dir()),
            (HudGameProfile::fallout_nv(), fnv_data_dir()),
        ] {
            let assets = HudAssets::open_in(profile, &data).expect("Fallout UI archives");
            let mut document = MenuDocument::headless(DOCUMENT_CODE, MENU, path, assets, CANVAS);
            prepare(&mut document).unwrap();
            feed(&mut document, &UiLabels::default());
            let key = |key| UiInputEvent::KeyDown {
                key: UiKeyDescriptor {
                    logical_key: UiLogicalKey::Named(key),
                    physical_key: UiPhysicalKey::Unknown,
                    key_location: UiKeyLocation::Standard,
                },
            };
            let initial_frame = document.render().to_vec();
            assert!(initial_frame.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
            assert!(route(&mut document, &key(UiNamedKey::ArrowDown)));
            let changed_pixels = initial_frame
                .as_chunks::<4>().0.iter()
                .zip(document.render().as_chunks::<4>().0.iter())
                .filter(|(before, after)| before != after)
                .count();
            assert!(
                changed_pixels > 300,
                "the focus outline moves with the selected row"
            );
            assert!(route(&mut document, &key(UiNamedKey::Enter)));
            assert_eq!(take_action(&mut document), Some(Action::Save));
            for (row, _, action) in ROWS {
                let id = document.renderer.tile(row).unwrap();
                let rect = document
                    .renderer
                    .hit_targets()
                    .into_iter()
                    .find(|hit| hit.tile == id)
                    .unwrap_or_else(|| panic!("{row} has a hit target"))
                    .rect;
                let x = f64::from(rect.x + rect.w * 0.5);
                let y = f64::from(rect.y + rect.h * 0.5);
                assert!(
                    (0.0..1280.0).contains(&x) && (0.0..720.0).contains(&y),
                    "{row} is on screen"
                );
                route(
                    &mut document,
                    &UiInputEvent::MouseDown {
                        x,
                        y,
                        button: UiMouseButton::Left,
                    },
                );
                route(
                    &mut document,
                    &UiInputEvent::MouseUp {
                        x,
                        y,
                        button: UiMouseButton::Left,
                    },
                );
                assert_eq!(take_action(&mut document), Some(action), "{row}");
            }
            assert!(route(&mut document, &key(UiNamedKey::Escape)));
            assert_eq!(take_action(&mut document), Some(Action::Resume));
        }
    }
}
