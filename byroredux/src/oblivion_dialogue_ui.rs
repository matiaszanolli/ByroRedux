//! Feed Oblivion's installed dialogue document from the active conversation.

use byroredux_menuxml::{MenuRenderer, TileHit};
use byroredux_native_ui::DialogueTopicSnapshot;
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseWheelDelta, UiNamedKey};

use crate::menuxml_document::MenuDocument;

const TOPIC_PANE: &str = "dialog_topics_scroll_pane";
const SCROLL_BAR: &str = "dialog_scroll_bar";
const FOCUS_BOX: &str = "dialog_focus_box";
const GOODBYE: &str = "dialog_goodbye";
const LINE: &str = "dialog_text_layout";
// The installed document reserves five lines and exposes its scroll offset as user7.
const ROW_COUNT: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Select(byroredux_core::ecs::EntityId, u32),
    Skip,
    Close,
    Scroll(isize),
}

#[derive(Default)]
pub(crate) struct DialogueInput {
    /// Each visible tile is bound to the FormID it displayed when input arrived.
    rows: [Option<u32>; ROW_COUNT],
    offset: usize,
    max_offset: usize,
    speaker: Option<byroredux_core::ecs::EntityId>,
    speaking: bool,
    pending: Option<Action>,
}

fn row_name(index: usize) -> String {
    format!("byro_topic_{index}")
}

fn row_index(hit: &TileHit) -> Option<usize> {
    hit.name
        .as_deref()?
        .strip_prefix("byro_topic_")?
        .parse()
        .ok()
}

pub(crate) fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for tile in [
        "DialogMenu",
        "dialog_name",
        "dialog_topics",
        LINE,
        "dialog_text",
        TOPIC_PANE,
        GOODBYE,
    ] {
        if renderer.tile(tile).is_none() {
            return Err(format!("{} is missing tile {tile}", document.document));
        }
    }
    for index in 0..ROW_COUNT {
        renderer
            .instantiate_template("topic_template", TOPIC_PANE, &row_name(index))
            .map_err(|error| format!("{}: topic row: {error}", document.document))?;
    }
    // The document anchors the name, subtitles and controls to screen().cropy.
    // Reserve room for the world HUD and the glyphs' descent at the bottom.
    let mut screen = renderer.screen();
    screen.cropy = screen.cropy.max(48.0);
    renderer.set_screen(screen);
    // The five slots are reused as the player scrolls, with a fixed pane origin.
    renderer.set_override(TOPIC_PANE, "y", 0.0);
    renderer.set_override("dialog_background", "target", 0.0);
    renderer.set_override("vertical_scroll_marker", "target", 0.0);
    // The conversation backend supplies topics. Service buttons need their own gameplay.
    renderer.set_override("dialog_persuade", "visible", 0.0);
    renderer.set_override(GOODBYE, "target", 2.0);
    if let Some(byroredux_menuxml::Scalar::Str(filename)) = renderer.value(GOODBYE, "_filename_1") {
        renderer.set_override_str(GOODBYE, "filename", &filename);
    }
    if renderer.reparent_tile(FOCUS_BOX, TOPIC_PANE) {
        renderer.set_override(FOCUS_BOX, "depth", -1.0);
    }
    document.oblivion_dialogue = Some(DialogueInput::default());
    Ok(())
}

pub(crate) fn feed(document: &mut MenuDocument, snapshot: &DialogueTopicSnapshot) {
    if !document.changed(crate::menuxml_dialogue::signature(snapshot)) {
        return;
    }
    let Some(state) = document.oblivion_dialogue.as_mut() else {
        return;
    };
    let new_speaker = state.speaker != Some(snapshot.npc);
    let reset_focus = new_speaker || state.speaking != snapshot.speaking;
    state.speaker = Some(snapshot.npc);
    state.speaking = snapshot.speaking;
    state.max_offset = snapshot.topics.len().saturating_sub(ROW_COUNT);
    state.offset = if new_speaker {
        0
    } else {
        state.offset.min(state.max_offset)
    };

    let renderer = &mut document.renderer;
    renderer.set_override_str("DialogMenu", "user4", &snapshot.speaker_name);
    renderer.set_override_str("dialog_text", "string", &snapshot.response_text);
    renderer.set_override("dialog_topics", "visible", flag(!snapshot.speaking));
    renderer.set_override(LINE, "visible", flag(snapshot.speaking));
    renderer.set_override(SCROLL_BAR, "visible", flag(state.max_offset > 0));
    renderer.set_override(SCROLL_BAR, "user2", state.max_offset as f32);
    renderer.set_override(
        "vertical_scroll_marker",
        "_value_scrolled_to",
        state.offset as f32,
    );
    for (index, binding) in state.rows.iter_mut().enumerate() {
        let entry = snapshot.topics.get(state.offset + index);
        *binding = entry.map(|entry| entry.topic_form_id);
        let row = row_name(index);
        renderer.set_override(&row, "visible", flag(entry.is_some()));
        renderer.set_override(&row, "listindex", index as f32);
        if let Some(entry) = entry {
            renderer.set_override_str(&row, "string", &entry.name);
            for (channel, unread) in [("red", 254.0), ("green", 244.0), ("blue", 183.0)] {
                renderer.set_override(&row, channel, if entry.said { 128.0 } else { unread });
            }
        }
    }
    if reset_focus {
        renderer.cancel_pointer();
        state.initial_focus(renderer);
    }
    state.show_focus(renderer);
}

fn flag(value: bool) -> f32 {
    if value { 2.0 } else { 0.0 }
}

impl DialogueInput {
    pub(crate) fn take_action(&mut self) -> Option<Action> {
        self.pending.take()
    }

    pub(crate) fn scroll(&mut self, renderer: &mut MenuRenderer, delta: isize) -> bool {
        let next = self
            .offset
            .saturating_add_signed(delta)
            .min(self.max_offset);
        if self.speaking || next == self.offset {
            return false;
        }
        renderer.cancel_pointer();
        self.offset = next;
        true
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        let handled = match event {
            UiInputEvent::FocusLost => {
                renderer.cancel_pointer();
                true
            }
            UiInputEvent::MouseWheel { delta } => {
                let (UiMouseWheelDelta::Lines(y) | UiMouseWheelDelta::Pixels(y)) = delta;
                if *y != 0.0 {
                    self.queue(Action::Scroll(if *y > 0.0 { -1 } else { 1 }));
                }
                true
            }
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::Escape) => {
                    self.pending = Some(Action::Close);
                    true
                }
                UiLogicalKey::Named(UiNamedKey::ArrowDown | UiNamedKey::Tab) => {
                    self.navigate(renderer, true);
                    true
                }
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => {
                    self.navigate(renderer, false);
                    true
                }
                _ => crate::menu_xml_input::route(renderer, event),
            },
            UiInputEvent::MouseMove { .. } => false,
            _ => crate::menu_xml_input::route(renderer, event),
        };
        if handled {
            for hit in renderer.take_activations() {
                if let Some(action) = self.action_of(&hit) {
                    self.queue(action);
                }
            }
            if matches!(
                event,
                UiInputEvent::KeyDown { .. } | UiInputEvent::MouseDown { .. }
            ) {
                self.show_focus(renderer);
            }
        }
        handled
    }

    fn action_of(&self, hit: &TileHit) -> Option<Action> {
        match hit.name.as_deref()? {
            LINE => Some(Action::Skip),
            GOODBYE => Some(Action::Close),
            "vertical_scroll_top" => Some(Action::Scroll(-1)),
            "vertical_scroll_bottom" => Some(Action::Scroll(1)),
            "vertical_scroll_topside" => Some(Action::Scroll(-(ROW_COUNT as isize - 1))),
            "vertical_scroll_bottomside" => Some(Action::Scroll(ROW_COUNT as isize - 1)),
            _ => Some(Action::Select(
                self.speaker?,
                (*self.rows.get(row_index(hit)?)?)?,
            )),
        }
    }

    fn queue(&mut self, action: Action) {
        if self.pending.is_none() {
            self.pending = Some(action);
        }
    }

    fn initial_focus(&self, renderer: &mut MenuRenderer) {
        if self.speaking {
            renderer.focus_tile(LINE);
        } else if !renderer.focus_tile(&row_name(0)) {
            renderer.focus_tile(GOODBYE);
        }
    }

    fn navigate(&mut self, renderer: &mut MenuRenderer, forward: bool) {
        if self.speaking {
            renderer.focus_tile(LINE);
            return;
        }
        let visible = self.rows.iter().flatten().count();
        if visible == 0 {
            renderer.focus_tile(GOODBYE);
            return;
        }
        let focus = renderer.focused().as_ref().and_then(row_index);
        let last = visible - 1;
        match (forward, focus) {
            (true, Some(row)) if row < last => {
                renderer.focus_tile(&row_name(row + 1));
            }
            (false, Some(row)) if row > 0 => {
                renderer.focus_tile(&row_name(row - 1));
            }
            (true, Some(_)) if self.offset < self.max_offset => self.queue(Action::Scroll(1)),
            (false, Some(_)) if self.offset > 0 => self.queue(Action::Scroll(-1)),
            (_, Some(_)) => {
                renderer.focus_tile(GOODBYE);
            }
            (true, None) => {
                renderer.focus_tile(&row_name(0));
            }
            (false, None) => {
                renderer.focus_tile(&row_name(last));
            }
        }
    }

    fn show_focus(&self, renderer: &mut MenuRenderer) {
        let focused = renderer.focused();
        let goodbye_focused = focused.as_ref().and_then(|hit| hit.name.as_deref()) == Some(GOODBYE);
        renderer.set_override(
            GOODBYE,
            "mouseover",
            if goodbye_focused { 1.0 } else { 0.0 },
        );
        let row = focused
            .as_ref()
            .filter(|_| !self.speaking)
            .and_then(row_index);
        renderer.set_override(FOCUS_BOX, "visible", flag(row.is_some()));
        if let Some(index) = row {
            let name = row_name(index);
            let number =
                |tile: &str, name: &str| renderer.value(tile, name).map_or(0.0, |v| v.as_num());
            let x = number(&name, "x") + number(FOCUS_BOX, "user1");
            let y = number(&name, "y") + number(FOCUS_BOX, "user2");
            let width = number(&name, "width") + 42.0;
            for (trait_name, value) in [("x", x), ("y", y), ("width", width)] {
                renderer.set_override(FOCUS_BOX, trait_name, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_native_ui::DialogueTopicEntryView;
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiMouseButton, UiPhysicalKey};

    fn route(document: &mut MenuDocument, event: UiInputEvent) -> Option<Action> {
        let state = document.oblivion_dialogue.as_mut().unwrap();
        assert!(state.route(&mut document.renderer, &event));
        state.take_action()
    }

    fn key(document: &mut MenuDocument, key: UiNamedKey) -> Option<Action> {
        route(
            document,
            UiInputEvent::KeyDown {
                key: UiKeyDescriptor {
                    physical_key: UiPhysicalKey::Unknown,
                    logical_key: UiLogicalKey::Named(key),
                    key_location: UiKeyLocation::Standard,
                },
            },
        )
    }

    fn click(document: &mut MenuDocument, name: &str) -> Option<Action> {
        let tile = document.renderer.tile(name).unwrap();
        let target = document
            .renderer
            .hit_targets()
            .into_iter()
            .find(|target| target.tile == tile)
            .unwrap_or_else(|| panic!("{name} should take input"));
        let x = f64::from(target.rect.x + target.rect.w * 0.5);
        let y = f64::from(target.rect.y + target.rect.h * 0.5);
        assert!(
            (0.0..1280.0).contains(&x) && (0.0..720.0).contains(&y),
            "{name} is outside the viewport"
        );
        assert_eq!(
            route(
                document,
                UiInputEvent::MouseDown {
                    x,
                    y,
                    button: UiMouseButton::Left
                }
            ),
            None
        );
        route(
            document,
            UiInputEvent::MouseUp {
                x,
                y,
                button: UiMouseButton::Left,
            },
        )
    }

    #[test]
    #[ignore = "needs Oblivion game data on disk"]
    fn installed_oblivion_dialogue_document_presents_and_routes_conversation() {
        use byroredux_menuxml::Scalar;
        use byroredux_plugin::esm::test_paths::oblivion_data_dir;

        let assets = crate::hud::HudAssets::open_in(
            crate::hud::HudGameProfile::oblivion(),
            &oblivion_data_dir(),
        )
        .expect("Oblivion menu archives");
        let mut document = MenuDocument::headless(
            crate::menuxml_dialogue::DIALOGUE_MENU_CODE,
            "DialogMenu",
            "menus\\dialog\\dialog_menu.xml",
            assets,
            (1280, 720),
        );
        prepare(&mut document).expect("the installed topic template can be instantiated");
        let mut snapshot = DialogueTopicSnapshot {
            npc: 1,
            speaker_name: "Wilbur".into(),
            topic_form_id: 10,
            topic_name: "Greeting".into(),
            info_form_id: 11,
            response_text: "Welcome to the Count's Arms.".into(),
            topics: (0..7)
                .map(|index| DialogueTopicEntryView {
                    topic_form_id: 20 + index,
                    name: format!("Offered topic {}", index + 1),
                    said: index == 1,
                })
                .collect(),
            speaking: true,
            voiced: false,
            choices: false,
        };
        feed(&mut document, &snapshot);
        assert_eq!(
            document.renderer.value("dialog_name", "string"),
            Some(Scalar::Str(snapshot.speaker_name.clone()))
        );
        let name_bottom: f32 = ["y", "height"]
            .into_iter()
            .map(|name| {
                document
                    .renderer
                    .value("dialog_name", name)
                    .unwrap()
                    .as_num()
            })
            .sum();
        assert!(name_bottom < 660.0, "speaker name fits above the HUD");
        assert_eq!(
            document.renderer.value("dialog_text", "string"),
            Some(Scalar::Str(snapshot.response_text.clone()))
        );
        assert_eq!(key(&mut document, UiNamedKey::Enter), Some(Action::Skip));
        assert_eq!(click(&mut document, LINE), Some(Action::Skip));

        snapshot.speaking = false;
        feed(&mut document, &snapshot);
        assert_eq!(
            click(&mut document, &row_name(1)),
            Some(Action::Select(1, 21))
        );
        assert_eq!(
            document.renderer.value(&row_name(1), "red"),
            Some(Scalar::Num(128.0))
        );
        assert_eq!(
            document.renderer.value(&row_name(4), "string"),
            Some(Scalar::Str("Offered topic 5".into()))
        );
        assert_eq!(
            click(&mut document, &row_name(4)),
            Some(Action::Select(1, 24))
        );
        assert_eq!(
            key(&mut document, UiNamedKey::ArrowDown),
            Some(Action::Scroll(1))
        );
        assert!(
            document
                .oblivion_dialogue
                .as_mut()
                .unwrap()
                .scroll(&mut document.renderer, 1)
        );
        document.signature = None;
        feed(&mut document, &snapshot);
        assert_eq!(
            key(&mut document, UiNamedKey::Enter),
            Some(Action::Select(1, 25))
        );
        assert_eq!(
            click(&mut document, "vertical_scroll_bottom"),
            Some(Action::Scroll(1))
        );
        assert_eq!(click(&mut document, GOODBYE), Some(Action::Close));
        assert_eq!(key(&mut document, UiNamedKey::Escape), Some(Action::Close));
        assert!(
            document
                .render()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] > 0)
                .count()
                > 100
        );
    }
}
