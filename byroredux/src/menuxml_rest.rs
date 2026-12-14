//! Installed sleep/wait documents for Oblivion, Fallout 3 and New Vegas, and
//! Oblivion's level-up document (GUI-XML-004).

use std::hash::{Hash, Hasher};

use byroredux_core::ecs::resources::menu_registry::MenuGame;
use byroredux_core::ecs::World;
use byroredux_menuxml::{MenuRenderer, TileHit};
use byroredux_native_ui::{GameMenuPage, RestAction, RestView};
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseButton, UiNamedKey};

use crate::menu_xml_input::wheel_step;
use crate::components::GameTimeRes;
use crate::menuxml_document::{MenuDocument, MenuState};

pub(crate) const SLEEP_WAIT_CODE: u32 = 1012;
pub(crate) const LEVEL_UP_CODE: u32 = 1027;
pub(crate) const FALLOUT_CANVAS: (u32, u32) = (1280, 720);

const FALLOUT_SCROLLBAR: &str = "SWM_Scrollbar";
const FALLOUT_MARKER: &str = "scrollbar_horiz_marker";
const FALLOUT_CONFIRM: &str = "SWM_WaitButton";
const FALLOUT_CANCEL: &str = "SWM_CancelButton";

pub(crate) const fn is_rest_document(code: u32) -> bool {
    matches!(code, SLEEP_WAIT_CODE | LEVEL_UP_CODE)
}

pub(crate) const fn supports_document(game: MenuGame, code: u32) -> bool {
    match game {
        MenuGame::Oblivion => is_rest_document(code),
        MenuGame::Fallout3NV => code == SLEEP_WAIT_CODE,
        _ => false,
    }
}

fn row_name(code: usize) -> String {
    format!("LevelAttribute{code}")
}

fn require_tiles(document: &MenuDocument, tiles: &[&str]) -> Result<(), String> {
    for &tile in tiles {
        if document.renderer.tile(tile).is_none() {
            return Err(format!("{} is missing tile {tile}", document.document));
        }
    }
    Ok(())
}

fn prepare_duration(document: &mut MenuDocument) -> Result<(), String> {
    require_tiles(
        document,
        &[
            "SleepWaitMenu",
            "sleep_scroll",
            "rest_time_text",
            "sleep_button_sleep_wait",
            "sleep_button_cancel",
            "horizontal_scroll_left",
            "horizontal_scroll_right",
            "horizontal_scroll_marker",
        ],
    )?;
    let renderer = &mut document.renderer;
    renderer.set_default_font(1);
    // The prefab's thumb formula divides by `(max - min)` and its
    // generic percentage trait divides by `max`. Use zero-based ticks.
    renderer.set_override("sleep_scroll", "user1", 0.0);
    renderer.set_override("sleep_scroll", "user2", 23.0);
    Ok(())
}

fn prepare_fallout_duration(document: &mut MenuDocument) -> Result<(), String> {
    require_tiles(
        document,
        &[
            FALLOUT_SCROLLBAR,
            FALLOUT_MARKER,
            FALLOUT_CONFIRM,
            FALLOUT_CANCEL,
            "SWM_HowManyText",
            "SWM_HoursChosen",
            "SWM_CurrentTime",
            "scrollbar_horiz_page_left",
            "scrollbar_horiz_page_right",
        ],
    )?;
    let renderer = &mut document.renderer;
    renderer.set_default_font(1);
    // The prefab selects the host-fed index when _SetInCode is set.
    renderer.set_override(FALLOUT_SCROLLBAR, "_SetInCode", 1.0);
    for (button, key) in [(FALLOUT_CONFIRM, "W"), (FALLOUT_CANCEL, "E")] {
        renderer.set_override(button, "target", 2.0);
        renderer.set_override_str(button, "_PCButtonText", key);
    }
    Ok(())
}

fn prepare_level(document: &mut MenuDocument) -> Result<(), String> {
    require_tiles(
        document,
        &["LevelUpMenu", "levelup_pane", "levelup_exit_button"],
    )?;
    document.renderer.set_default_font(1);
    for code in 0..8 {
        let row = row_name(code);
        document
            .renderer
            .instantiate_template("levelup_template", "levelup_pane", &row)
            .map_err(|error| format!("level-up attribute row: {error}"))?;
        document
            .renderer
            .set_override(&row, "listindex", code as f32);
        document
            .renderer
            .set_override(&row, "xdefault", if code == 0 { 2.0 } else { 0.0 });
        document.renderer.set_override_str(&row, "user5", "");
    }
    Ok(())
}

fn feed(
    document: &mut MenuDocument,
    view: &RestView,
    labels: &byroredux_core::ui_labels::UiLabels,
) {
    let mut hasher = rustc_hash::FxHasher::default();
    view.hash(&mut hasher);
    if !document.changed(hasher.finish()) {
        return;
    }
    let renderer = &mut document.renderer;
    let flag = |value| if value { 2.0 } else { 0.0 };
    match view {
        RestView::Duration { sleeping, hours } => {
            // This is the document's _question_1 / _question_2 selector.
            renderer.set_override("SleepWaitMenu", "user0", if *sleeping { 2.0 } else { 1.0 });
            renderer.set_override("sleep_scroll", "user5", f32::from(hours - 1));
            renderer.set_override_str("rest_time_text", "string", &hours.to_string());
            renderer.set_override_str(
                "sleep_button_sleep_wait",
                "user0",
                labels.text(if *sleeping { "Sleep" } else { "Wait" }),
            );
        }
        RestView::LevelUp {
            level,
            attributes,
            ready,
            ..
        } => {
            renderer.set_override_str(
                "LevelUpMenu",
                "user3",
                &format!("{} {level}", labels.text("Level")),
            );
            renderer.set_override("LevelUpMenu", "user1", flag(*ready));
            for (code, attribute) in attributes.iter().enumerate() {
                let row = row_name(code);
                renderer.set_override(&row, "user0", flag(attribute.selected));
                renderer.set_override(&row, "user1", 2.0);
                renderer.set_override_str(&row, "user2", &format!("+{}", attribute.bonus));
                renderer.set_override_str(&row, "user3", &attribute.base);
                renderer.set_override_str(&row, "user4", labels.text(attribute.name));
                renderer.set_override(&row, "user6", flag(attribute.enabled));
            }
        }
    }
}

fn feed_fallout_duration(
    document: &mut MenuDocument,
    sleeping: bool,
    hours: u8,
    clock: Option<GameTimeRes>,
    labels: &byroredux_core::ui_labels::UiLabels,
) {
    let minute = clock.map(|clock| (clock.hour * 60.0).floor() as u32);
    let verb = labels.text(if sleeping { "Sleep" } else { "Wait" });
    let hours_label = labels.text("Hours");
    let cancel = labels.text("Cancel");
    let mut hasher = rustc_hash::FxHasher::default();
    (hours, minute, verb, hours_label, cancel).hash(&mut hasher);
    if !document.changed(hasher.finish()) {
        return;
    }
    let renderer = &mut document.renderer;
    renderer.set_override(FALLOUT_SCROLLBAR, "_current_value", f32::from(hours - 1));
    renderer.set_override_str(
        "SWM_HowManyText",
        "string",
        &format!("{verb} ({hours_label})"),
    );
    renderer.set_override_str("SWM_HoursChosen", "string", &hours.to_string());
    let time = minute.map_or_else(String::new, |minute| {
        format!("{:02}:{:02}", minute / 60, minute % 60)
    });
    renderer.set_override_str("SWM_CurrentTime", "string", &time);
    renderer.set_override_str(FALLOUT_CONFIRM, "string", verb);
    renderer.set_override_str(FALLOUT_CANCEL, "string", cancel);
}

fn action_of(hit: &TileHit) -> Option<RestAction> {
    match hit.name.as_deref()? {
        "sleep_button_sleep_wait" | "levelup_exit_button" | FALLOUT_CONFIRM => {
            Some(RestAction::Confirm)
        }
        "sleep_button_cancel" | FALLOUT_CANCEL => Some(RestAction::Cancel),
        "horizontal_scroll_left" => Some(RestAction::AdjustHours(-1)),
        "horizontal_scroll_right" => Some(RestAction::AdjustHours(1)),
        "scrollbar_horiz_page_left" => Some(RestAction::AdjustHours(-6)),
        "scrollbar_horiz_page_right" => Some(RestAction::AdjustHours(6)),
        row => row
            .strip_prefix("LevelAttribute")?
            .parse()
            .ok()
            .map(RestAction::ToggleAttribute),
    }
}

fn duration_at(renderer: &mut MenuRenderer, x: f32, world: &World) -> Option<RestAction> {
    let esm_index = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone());
    renderer.set_game_settings_resolver(Box::new(move |name: &str| {
        esm_index.as_ref().and_then(|index| index.game_setting_string(name).map(|s| s.to_string()))
    }));
    let targets = renderer.hit_targets();
    let bounds = |name| {
        let tile = renderer.tile(name)?;
        targets
            .iter()
            .find(|target| target.tile == tile)
            .map(|target| target.rect)
    };
    let (start, width) = if let Some(track) = bounds(FALLOUT_SCROLLBAR) {
        let marker = bounds(FALLOUT_MARKER)?;
        (track.x + marker.w / 2.0, track.w - marker.w)
    } else {
        let left = bounds("horizontal_scroll_left")?;
        let right = bounds("horizontal_scroll_right")?;
        let start = left.x + left.w;
        (start, right.x - start)
    };
    let fraction = ((x - start) / width.max(1.0)).clamp(0.0, 1.0);
    Some(RestAction::SetHours(1 + (fraction * 23.0).round() as u8))
}

fn slider(target: Option<TileHit>) -> bool {
    target.is_some_and(|hit| {
        matches!(
            hit.name.as_deref(),
            Some(
                "horizontal_scroll_marker"
                    | "horizontal_scroll_leftside"
                    | "horizontal_scroll_rightside"
                    | "sleep_scroll_marker"
                    | FALLOUT_MARKER
            )
        )
    })
}

/// Input the generic MenuXml navigator cannot interpret: Escape and the duration slider.
pub(crate) fn direct_input(
    document: &mut MenuDocument,
    event: &UiInputEvent,
    world: &World,
) -> Option<RestAction> {
    let duration = document.code == SLEEP_WAIT_CODE;
    let fallout = duration && document.renderer.tile(FALLOUT_SCROLLBAR).is_some();
    match event {
        UiInputEvent::FocusLost => {
            document.renderer.cancel_pointer();
            None
        }
        UiInputEvent::KeyDown { key } => match key.logical_key {
            UiLogicalKey::Named(UiNamedKey::Escape) => Some(RestAction::Cancel),
            UiLogicalKey::Character('w' | 'W') if fallout => Some(RestAction::Confirm),
            UiLogicalKey::Character('e' | 'E') if fallout => Some(RestAction::Cancel),
            UiLogicalKey::Named(UiNamedKey::ArrowLeft) if duration => {
                Some(RestAction::AdjustHours(-1))
            }
            UiLogicalKey::Named(UiNamedKey::ArrowRight) if duration => {
                Some(RestAction::AdjustHours(1))
            }
            _ => None,
        },
        UiInputEvent::MouseDown {
            x,
            y,
            button: UiMouseButton::Left,
        } if duration && !fallout && slider(document.renderer.hit_test(*x as f32, *y as f32)) => {
            duration_at(&mut document.renderer, *x as f32, world)
        }
        UiInputEvent::MouseWheel { delta } if fallout => {
            // Wheel up lengthens the rest, the reverse of a list step.
            wheel_step(*delta).map(|step| RestAction::AdjustHours(-step))
        }
        // Fallout's thumb is wider than one step. Releasing it without dragging
        // should leave the selected hour alone regardless of where it was grabbed.
        UiInputEvent::MouseMove { x, .. }
        | UiInputEvent::MouseUp {
            x,
            button: UiMouseButton::Left,
            ..
        } if duration
            && (!fallout || matches!(event, UiInputEvent::MouseMove { .. }))
            && slider(document.renderer.pressed()) =>
        {
            duration_at(&mut document.renderer, *x as f32, world)
        }
        _ => None,
    }
}

impl crate::App {
    pub(crate) fn close_rest_surface(&mut self) {
        self.close_skyrim_rest_movie();
        self.close_menu_document(SLEEP_WAIT_CODE);
        if self.menu_document_mut(LEVEL_UP_CODE).is_some_and(|doc| !matches!(doc.state, MenuState::FalloutLevelUp(_))) {
            self.close_menu_document(LEVEL_UP_CODE);
        }
        if let Some(ui) = self.debug_ui.as_mut()
            && ui.rest_menu_visible()
        {
            self.resume_from_game_menu();
        }
    }

    pub(crate) fn present_rest(&mut self) {
        use crate::interaction::{ActionState, InputAction};
        use crate::oblivion_rest::{apply, request_wait, snapshot};

        for code in [SLEEP_WAIT_CODE, LEVEL_UP_CODE] {
            let activations = self
                .menu_document_mut(code)
                .filter(|document| !matches!(document.state, MenuState::FalloutLevelUp(_)))
                .map(|document| document.renderer.take_activations())
                .unwrap_or_default();
            for action in activations.iter().filter_map(action_of) {
                apply(&self.world, action);
            }
        }
        if self.cover_holds_game() {
            return;
        }
        if self.ui.rest_movie.is_some() {
            self.step_skyrim_rest_movie();
            return;
        }
        let other_owns_input =
            self.ui
                .menu_documents
                .iter()
                .any(|document| matches!(document.state, MenuState::FalloutLevelUp(_)) || !is_rest_document(document.code))
                || self
                    .ui
                    .manager
                    .as_ref()
                    .is_some_and(byroredux_ui::UiManager::has_input_focus)
                || self.debug_ui.as_ref().is_some_and(|ui| {
                    ui.visible || ui.game_menu_visible() && !ui.rest_menu_visible()
                });
        let wait = crate::oblivion_rest::supports_rest(&self.world)
            && self
                .world
                .try_resource_mut::<ActionState>()
                .is_some_and(|mut actions| actions.take_pressed(InputAction::Wait));
        if wait && !other_owns_input {
            request_wait(&self.world);
        }
        let Some(view) = snapshot(&self.world) else {
            self.close_rest_surface();
            return;
        };
        if other_owns_input {
            return;
        }
        let (code, other_code, page) = match view {
            RestView::Duration { .. } => (SLEEP_WAIT_CODE, LEVEL_UP_CODE, GameMenuPage::SleepWait),
            RestView::LevelUp { .. } => (LEVEL_UP_CODE, SLEEP_WAIT_CODE, GameMenuPage::LevelUp),
        };
        self.close_menu_document(other_code);
        if self
            .debug_ui
            .as_ref()
            .and_then(byroredux_debug_ui::DebugUiState::open_game_menu_page)
            == Some(page)
        {
            return;
        }
        let game = self
            .world
            .try_resource::<byroredux_core::ecs::resources::MenuRegistry>()
            .map(|registry| registry.game());
        if game == Some(MenuGame::Skyrim)
            && matches!(view, RestView::Duration { .. })
            && self.open_skyrim_rest_movie()
        {
            return;
        }
        let opened = self.menu_document_mut(code).is_some();
        let open_document = |app: &mut Self, game| {
            if !supports_document(game, code) {
                return false;
            }
            let prepare = match (game, code) {
                (MenuGame::Fallout3NV, _) => prepare_fallout_duration,
                (_, SLEEP_WAIT_CODE) => prepare_duration,
                _ => prepare_level,
            };
            app.open_menu_document(game, code, "the rest menu", prepare)
        };
        if opened || game.is_some_and(|game| open_document(self, game)) {
            let labels = crate::ui_labels(&self.world);
            let clock = self.world.try_resource::<GameTimeRes>().map(|time| *time);
            if let Some(document) = self.menu_document_mut(code) {
                match view {
                    RestView::Duration { sleeping, hours }
                        if game == Some(MenuGame::Fallout3NV) =>
                    {
                        feed_fallout_duration(document, sleeping, hours, clock, &labels);
                    }
                    _ => feed(document, &view, &labels),
                }
            }
            if !opened {
                self.release_world_input_for_ui();
            }
        } else if let Some(ui) = self.debug_ui.as_mut() {
            ui.open_rest_menu(page);
            self.release_world_input_for_ui();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{HudAssets, HudGameProfile};
    use byroredux_core::ui_labels::UiLabels;
    use byroredux_native_ui::RestAttribute;

    fn click(document: &mut MenuDocument, name: &str) -> Option<RestAction> {
        let tile = document.renderer.tile(name).unwrap();
        let targets = document.renderer.hit_targets();
        let rect = targets.iter().find(|target| target.tile == tile)?.rect;
        let (x, y) = (
            f64::from(rect.x + rect.w / 2.0),
            f64::from(rect.y + rect.h / 2.0),
        );
        let (width, height) = document.extent();
        assert!(
            (0.0..f64::from(width)).contains(&x) && (0.0..f64::from(height)).contains(&y),
            "{name} is outside the screen at {x}, {y}"
        );
        for event in [
            UiInputEvent::MouseDown {
                x,
                y,
                button: UiMouseButton::Left,
            },
            UiInputEvent::MouseUp {
                x,
                y,
                button: UiMouseButton::Left,
            },
        ] {
            crate::menu_xml_input::route(&mut document.renderer, &event);
        }
        document
            .renderer
            .take_activations()
            .iter()
            .find_map(action_of)
    }

    #[test]
    #[ignore = "needs the installed Fallout 3 and New Vegas UI archives"]
    fn installed_fallout_rest_documents_display_and_route_their_actions() {
        use byroredux_menuxml::Scalar;
        use byroredux_plugin::esm::test_paths::{fnv_data_dir, fo3_data_dir};
        use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiPhysicalKey};

        for (profile, data) in [
            (HudGameProfile::fallout3(), fo3_data_dir()),
            (HudGameProfile::fallout_nv(), fnv_data_dir()),
        ] {
            let assets = HudAssets::open_in(profile, &data).expect("Fallout UI archives");
            let mut document = MenuDocument::headless(
                SLEEP_WAIT_CODE,
                "SleepWaitMenu",
                "menus\\sleep_wait_menu.xml",
                assets,
                FALLOUT_CANVAS,
            );
            prepare_fallout_duration(&mut document).unwrap();
            let labels = UiLabels::default();
            let clock = Some(GameTimeRes::frozen_at(23.5));
            feed_fallout_duration(&mut document, false, 1, clock, &labels);
            assert_eq!(
                document.renderer.value("SWM_CurrentTime", "string"),
                Some(Scalar::Str("23:30".into()))
            );
            assert_eq!(
                document.renderer.value(FALLOUT_CONFIRM, "string"),
                Some(Scalar::Str("Wait".into()))
            );
            assert_eq!(
                click(&mut document, "scrollbar_horiz_page_right"),
                Some(RestAction::AdjustHours(6))
            );
            assert_eq!(
                click(&mut document, FALLOUT_CONFIRM),
                Some(RestAction::Confirm)
            );
            assert_eq!(
                click(&mut document, FALLOUT_CANCEL),
                Some(RestAction::Cancel)
            );

            let marker = |document: &MenuDocument| {
                let tile = document.renderer.tile(FALLOUT_MARKER).unwrap();
                document
                    .renderer
                    .hit_targets()
                    .into_iter()
                    .find(|hit| hit.tile == tile)
                    .expect("visible slider marker")
                    .rect
            };
            let left = marker(&document);
            let (x, y) = (left.x + left.w / 2.0, left.y + left.h / 2.0);
            let edge = left.x + left.w - 1.0;
            document.renderer.pointer_down(edge, y);
            assert_eq!(
                document.renderer.pressed().unwrap().name.as_deref(),
                Some(FALLOUT_MARKER)
            );
            assert_eq!(
                direct_input(
                    &mut document,
                    &UiInputEvent::MouseUp {
                        x: f64::from(edge),
                        y: f64::from(y),
                        button: UiMouseButton::Left,
                    },
                    &World::new(),
                ),
                None
            );
            document.renderer.pointer_up(edge, y);
            document.renderer.pointer_down(x, y);
            assert_eq!(
                direct_input(
                    &mut document,
                    &UiInputEvent::MouseMove {
                        x: 980.0,
                        y: f64::from(y)
                    },
                    &World::new(),
                ),
                Some(RestAction::SetHours(24))
            );
            document.renderer.cancel_pointer();
            feed_fallout_duration(&mut document, true, 24, clock, &labels);
            assert!(marker(&document).x > left.x + 500.0);
            assert_eq!(
                document.renderer.value(FALLOUT_CONFIRM, "string"),
                Some(Scalar::Str("Sleep".into()))
            );
            assert_eq!(
                document
                    .renderer
                    .value("SWM_HoursChosen", "string")
                    .unwrap()
                    .as_num(),
                24.0
            );
            assert_eq!(
                click(&mut document, "scrollbar_horiz_page_left"),
                Some(RestAction::AdjustHours(-6))
            );
            let key = |logical_key| UiInputEvent::KeyDown {
                key: UiKeyDescriptor {
                    physical_key: UiPhysicalKey::Unknown,
                    logical_key,
                    key_location: UiKeyLocation::Standard,
                },
            };
            for (logical, action) in [
                (UiLogicalKey::Character('w'), RestAction::Confirm),
                (UiLogicalKey::Character('e'), RestAction::Cancel),
                (
                    UiLogicalKey::Named(UiNamedKey::ArrowLeft),
                    RestAction::AdjustHours(-1),
                ),
            ] {
                assert_eq!(direct_input(&mut document, &key(logical), &World::new()), Some(action));
            }
            assert!(document.render().as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
        }
    }

    #[test]
    #[ignore = "needs the installed Oblivion MenuXml documents and art"]
    fn installed_oblivion_rest_documents_display_and_route_their_actions() {
        let data = byroredux_plugin::esm::test_paths::oblivion_data_dir();
        let assets =
            || HudAssets::open_in(HudGameProfile::oblivion(), &data).expect("Oblivion UI archives");
        let labels = UiLabels::default();
        let mut sleep = MenuDocument::headless(
            SLEEP_WAIT_CODE,
            "SleepWaitMenu",
            "menus\\sleep_wait_menu.xml",
            assets(),
            (1280, 720),
        );
        prepare_duration(&mut sleep).unwrap();
        feed(
            &mut sleep,
            &RestView::Duration {
                sleeping: true,
                hours: 1,
            },
            &labels,
        );
        assert_eq!(
            click(&mut sleep, "horizontal_scroll_right"),
            Some(RestAction::AdjustHours(1))
        );
        assert_eq!(
            click(&mut sleep, "sleep_button_sleep_wait"),
            Some(RestAction::Confirm)
        );
        feed(
            &mut sleep,
            &RestView::Duration {
                sleeping: false,
                hours: 24,
            },
            &labels,
        );
        assert_eq!(
            sleep
                .renderer
                .value("rest_time_text", "string")
                .unwrap()
                .as_num(),
            24.0
        );
        assert_eq!(
            click(&mut sleep, "sleep_button_cancel"),
            Some(RestAction::Cancel)
        );
        assert!(sleep.render().as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));

        let mut level = MenuDocument::headless(
            LEVEL_UP_CODE,
            "LevelUpMenu",
            "menus\\levelup_menu.xml",
            assets(),
            (1280, 720),
        );
        prepare_level(&mut level).unwrap();
        let mut attributes: [RestAttribute; 8] = std::array::from_fn(|code| RestAttribute {
            name: byroredux_plugin::esm::records::oblivion_actor_values::OBLIVION_ACTOR_VALUES
                [code],
            base: "40".to_owned(),
            bonus: if code == 0 { 5 } else { 1 },
            selected: false,
            enabled: true,
        });
        feed(
            &mut level,
            &RestView::LevelUp {
                level: 2,
                attributes: Box::new(attributes.clone()),
                selected: 0,
                ready: false,
            },
            &labels,
        );
        for code in [0, 5, 7] {
            assert_eq!(
                click(&mut level, &row_name(code)),
                Some(RestAction::ToggleAttribute(code as u8))
            );
            attributes[code].selected = true;
        }
        assert_eq!(click(&mut level, "levelup_exit_button"), None);
        feed(
            &mut level,
            &RestView::LevelUp {
                level: 2,
                attributes: Box::new(attributes),
                selected: 3,
                ready: true,
            },
            &labels,
        );
        assert_eq!(
            click(&mut level, "levelup_exit_button"),
            Some(RestAction::Confirm)
        );
        assert!(level.render().as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    }
}
