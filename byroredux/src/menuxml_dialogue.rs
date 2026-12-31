//! M48 Phase 4 GUI-PAGE-004 (#6666) — Fallout 3 / New Vegas conversations on the game's own
//! dialogue document (S2), `menus\dialog\dialog_menu.xml`.
//!
//! PRD Q1: a menu runs on the game's own document once what it needs is served, the dialogue menu
//! first; the native page stays the fallback (S3). The document's own traits say what native code
//! sets:
//!
//! - **The menu's io traits** (`io()`, authored on the root with their defaults): `_DialogVisible`
//!   (the whole menu), `_ShowingText` (the speaker's line is shown; off, the topic list is),
//!   `_ShowSubtitles`, `_MinListHeight`. The driver sets `_DialogVisible`, and `_ShowingText` from
//!   the line's speaking cue, so the list appears when the line has been presented.
//! - **The labels**: `DM_SpeakerNameLabel` (id 1) and `DM_SpeakerText` (id 2) take their `string`.
//! - **The topic list** (`DM_TopicList`, id 3, a `list_box.xml`): one `DM_TopicTemplate` row per
//!   topic, which the engine instantiates; per row `listindex`, `_y`, `height` (native computes it
//!   from the text; the driver measures font 6 text and adds `_VerticalSpacing`), `string`, and
//!   `_line_alpha` (the row text's alpha — a topic already said is drawn at [`SAID_ALPHA`], the
//!   said-marker the native page carries). A fixed pool of [`ROW_POOL`] rows is instantiated once;
//!   rows past the topic count are hidden (`listindex` −1).
//! - **The list** (`DM_TopicList`): `height` (at least `_MinListHeight`, otherwise the sum of the
//!   first few rows' heights), `_scroll_delta` (56, native's scroll step), `_number_of_items`,
//!   `_number_of_visible_items`, `_current_value` (the scroll position), `_highlight_y` (−1 at
//!   open), `_selected_height` (0 at open).
//!
//! Input reaches it through `menu_xml_input` while it owns input: a click on `DM_ClickRect` (the
//! whole screen while the line shows) or on the line skips it; a click on a row selects that
//! topic through `select_topic_by_form_id`, as the native page's click does. Escape leaves the
//! conversation (#7860), as it does on the native page and the Oblivion document: the document owns
//! input, so the frame loop's own Escape never sees it, and the generic routing does not take the
//! key. Up and Down navigate the topic list; the list scrolls by `_scroll_delta` units to keep the
//! highlighted row in sight.

use byroredux_native_ui::DialogueTopicSnapshot;
use byroredux_menuxml::TileHit;

use crate::menuxml_document::MenuDocument;

/// The game-facing name of the dialogue menu on Fallout 3 / New Vegas (`MenuMode` 1009).
pub(crate) const DIALOGUE_MENU_CODE: u32 = 1009;
/// Topic rows instantiated once; a conversation offering more shows the first this many.
pub(crate) const ROW_POOL: usize = 16;
/// Native scroll step for the topic list (`_scroll_delta` in `list_box.xml`; the vanilla capture
/// reads 56, not the prefab's default 26).
pub(crate) const SCROLL_DELTA: f32 = 56.0;
/// Extra height added to a row's text height (`_VerticalSpacing` in `list_box_template.xml`).
pub(crate) const VERTICAL_SPACING: f32 = 20.0;
/// Font slot for dialogue text and topic labels (`Glow_Monofonto_VL_dialogs`).
pub(crate) const FONT_DIALOGUE: u8 = 6;
/// The `_line_alpha` of a topic the NPC has already said (an unsaid one is 255).
pub(crate) const SAID_ALPHA: f32 = 128.0;

fn row_name(index: usize) -> String {
    format!("DM_Topic{index}")
}

/// What the document asked of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocumentAction {
    /// The player clicked the line: skip it.
    Skip,
    /// The player clicked topic row `index`.
    SelectTopic(usize),
    /// The player pressed Escape: leave the conversation (#7860).
    Leave,
}

/// The document's own input: Escape, which the generic MenuXml routing does not handle, asks to leave the
/// conversation; everything else is the generic routing (#7860).
pub(crate) struct FalloutDialogueInput {
    leave: bool,
    /// Which topic index is highlighted (−1/none when the line is showing).
    selected: Option<usize>,
    /// Which topic index is at the top of the visible list (the scroll position).
    scroll_offset: usize,
    /// Measured row heights, set by [`feed`], used to position the highlight box.
    row_heights: Vec<f32>,
}

impl Default for FalloutDialogueInput {
    fn default() -> Self {
        Self {
            leave: false,
            selected: None,
            scroll_offset: 0,
            row_heights: Vec::new(),
        }
    }
}

impl FalloutDialogueInput {
    pub(crate) fn route(&mut self, renderer: &mut byroredux_menuxml::MenuRenderer, event: &byroredux_ui::UiInputEvent) -> bool {
        use byroredux_ui::{UiInputEvent, UiLogicalKey, UiNamedKey};
        if let UiInputEvent::KeyDown { key } = event {
            match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::Escape) => {
                    self.leave = true;
                    return true;
                }
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => {
                    self.select_previous(renderer);
                    return true;
                }
                UiLogicalKey::Named(UiNamedKey::ArrowDown) => {
                    self.select_next(renderer);
                    return true;
                }
                _ => {}
            }
        }
        crate::menu_xml_input::route(renderer, event)
    }

    /// Move the highlight one row up, scrolling the list to keep it in sight.
    fn select_previous(&mut self, renderer: &mut byroredux_menuxml::MenuRenderer) {
        let topic_count = self.row_heights.len();
        if topic_count == 0 {
            return;
        }
        let next = match self.selected {
            None => topic_count.saturating_sub(1),
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.selected = Some(next);
        self.scroll_to_keep_visible(renderer, next);
        self.set_highlight(renderer, next);
    }

    /// Move the highlight one row down, scrolling the list to keep it in sight.
    fn select_next(&mut self, renderer: &mut byroredux_menuxml::MenuRenderer) {
        let topic_count = self.row_heights.len();
        if topic_count == 0 {
            return;
        }
        let next = match self.selected {
            None => 0,
            Some(i) => (i + 1).min(topic_count - 1),
        };
        self.selected = Some(next);
        self.scroll_to_keep_visible(renderer, next);
        self.set_highlight(renderer, next);
    }

    /// Scroll so that `selected` is within the visible window, measured in rows from the top.
    fn scroll_to_keep_visible(&mut self, renderer: &mut byroredux_menuxml::MenuRenderer, selected: usize) {
        let Some(visible) = renderer
            .value("DM_TopicList", "_number_of_visible_items")
            .map(|v| v.as_num() as usize)
            .filter(|&v| v > 0)
        else {
            return;
        };
        if selected < self.scroll_offset {
            self.scroll_offset = selected;
        } else if selected >= self.scroll_offset + visible {
            self.scroll_offset = selected.saturating_sub(visible - 1);
        }
        renderer.set_override("DM_TopicList", "_current_value", self.scroll_offset as f32);
    }

    /// Position the highlight box on `selected` and size it to that row.
    fn set_highlight(&self, renderer: &mut byroredux_menuxml::MenuRenderer, selected: usize) {
        let highlight_y: f32 = self.row_heights.iter().take(selected).sum();
        renderer.set_override("DM_TopicList", "_highlight_y", highlight_y);
        renderer.set_override("DM_TopicList", "_selected_height", self.row_heights[selected]);
    }

    /// The leave a routed Escape asked for since the last call.
    pub(crate) fn take_leave(&mut self) -> Option<DocumentAction> {
        std::mem::take(&mut self.leave).then_some(DocumentAction::Leave)
    }

    /// The currently highlighted topic index, if any.
    #[allow(dead_code)]
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The current scroll offset (topic index at the top of the list).
    #[allow(dead_code)]
    pub(crate) fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }
}

/// The action an activated tile asks for.
pub(crate) fn action_of(hit: &TileHit) -> Option<DocumentAction> {
    let name = hit.name.as_deref()?;
    if name.eq_ignore_ascii_case("DM_ClickRect") || name.eq_ignore_ascii_case("DM_SpeakerText") {
        return Some(DocumentAction::Skip);
    }
    name.strip_prefix("DM_Topic").and_then(|index| index.parse().ok()).map(DocumentAction::SelectTopic)
}

/// Make `document` ready for conversations: the topic rows instantiated once (hidden) and the
/// menu shown.
pub(crate) fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for index in 0..ROW_POOL {
        renderer
            .instantiate_template("DM_TopicTemplate", "DM_TopicList", &row_name(index))
            .map_err(|error| format!("{}: topic row: {error}", document.document))?;
        renderer.set_override(&row_name(index), "listindex", -1.0);
    }
    renderer.set_override("DialogMenu", "_DialogVisible", 2.0);
    renderer.set_override("DM_TopicList", "_scroll_delta", SCROLL_DELTA);
    renderer.set_override("DM_TopicList", "_highlight_y", -1.0);
    renderer.set_override("DM_TopicList", "_selected_height", 0.0);
    document.state = crate::menuxml_document::MenuState::FalloutDialogue(FalloutDialogueInput::default());
    Ok(())
}

/// Present `snapshot` on `document` when it changed.
pub(crate) fn feed(document: &mut MenuDocument, snapshot: &DialogueTopicSnapshot) {
    if !document.changed(signature(snapshot)) {
        return;
    }
    let MenuDocument { renderer, state, .. } = document;
    let input = state
        .fallout_dialogue_mut()
        .expect("dialogue document has FalloutDialogue state");

    renderer.set_override("DialogMenu", "_ShowingText", if snapshot.speaking { 2.0 } else { 0.0 });
    renderer.set_override_str("DM_SpeakerNameLabel", "string", &snapshot.speaker_name);
    renderer.set_override_str("DM_SpeakerText", "string", &snapshot.response_text);

    // The list width from the document (`DM_TextBackground` width − 70). Used to wrap topic text.
    let list_width = renderer
        .value("DM_TopicList", "width")
        .map_or(1010.0, |v| v.as_num());
    // Row width = list width − scrollbar width − item offset − 5 (list_box.xml lb_highlight_box).
    // The scrollbar is hidden until items exceed visible items, so its width is 0 here.
    let row_width = (list_width - 5.0).max(0.0);
    // The ListItemText wraps at row width − 40 (list_box_template.xml).
    let wrap_width = (row_width - 40.0).max(0.0);

    let min_list_height = renderer
        .value("DialogMenu", "_MinListHeight")
        .map_or(110.0, |v| v.as_num());

    let mut row_heights: Vec<f32> = Vec::with_capacity(snapshot.topics.len());
    let mut cumulative_y = 0.0;

    for index in 0..ROW_POOL {
        let row = row_name(index);
        match snapshot.topics.get(index) {
            Some(entry) => {
                renderer.set_override(&row, "listindex", index as f32);
                renderer.set_override_str(&row, "string", &entry.name);
                renderer.set_override(
                    &row,
                    "_line_alpha",
                    if entry.said { SAID_ALPHA } else { 255.0 },
                );

                // Native row height = text height + _VerticalSpacing (20). Text is font 6,
                // wrapped at row width − 40.
                let (_, text_height) = renderer
                    .measure_text(FONT_DIALOGUE, &entry.name, wrap_width)
                    .unwrap_or((0.0, FONT_DIALOGUE as f32 * 2.0));
                let row_height = text_height + VERTICAL_SPACING;
                row_heights.push(row_height);
                renderer.set_override(&row, "height", row_height);
                renderer.set_override(&row, "_y", cumulative_y);
                cumulative_y += row_height;
            }
            None => {
                renderer.set_override(&row, "listindex", -1.0);
            }
        }
    }
    input.row_heights = row_heights.clone();

    // List height: the greater of `_MinListHeight` and the sum of the first few rows'
    // heights (native shows as many whole rows as fit, at least the minimum).
    let visible_for_height = snapshot.topics.len().min(3);
    let rows_height: f32 = row_heights.iter().take(visible_for_height).sum();
    let list_height = min_list_height.max(rows_height);
    renderer.set_override("DM_TopicList", "height", list_height);

    // How many whole rows fit in the list height.
    let mut visible_items = 0usize;
    let mut acc = 0.0;
    for &h in &row_heights {
        if acc + h <= list_height {
            acc += h;
            visible_items += 1;
        } else {
            break;
        }
    }
    let visible_items = visible_items.max(1);
    renderer.set_override("DM_TopicList", "_number_of_items", snapshot.topics.len() as f32);
    renderer.set_override("DM_TopicList", "_number_of_visible_items", visible_items as f32);
    renderer.set_override("DM_TopicList", "_current_value", input.scroll_offset as f32);

    // Highlight box: position and height of the selected row, hidden (−1 / 0) when none.
    match input.selected {
        Some(selected) if selected < row_heights.len() => {
            let highlight_y: f32 = row_heights.iter().take(selected).sum();
            renderer.set_override("DM_TopicList", "_highlight_y", highlight_y);
            renderer.set_override("DM_TopicList", "_selected_height", row_heights[selected]);
        }
        _ => {
            renderer.set_override("DM_TopicList", "_highlight_y", -1.0);
            renderer.set_override("DM_TopicList", "_selected_height", 0.0);
        }
    }
}

pub(crate) fn signature(snapshot: &DialogueTopicSnapshot) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    snapshot.npc.hash(&mut hasher);
    snapshot.info_form_id.hash(&mut hasher);
    snapshot.speaker_name.hash(&mut hasher);
    snapshot.response_text.hash(&mut hasher);
    snapshot.speaking.hash(&mut hasher);
    for entry in &snapshot.topics {
        entry.topic_form_id.hash(&mut hasher);
        entry.name.hash(&mut hasher);
        entry.said.hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activations_map_to_skip_and_topic_rows() {
        let hit = |name: &str| TileHit { tile: 0, name: Some(name.to_owned()), id: None };
        assert_eq!(action_of(&hit("DM_ClickRect")), Some(DocumentAction::Skip));
        assert_eq!(action_of(&hit("DM_SpeakerText")), Some(DocumentAction::Skip));
        assert_eq!(action_of(&hit("DM_Topic3")), Some(DocumentAction::SelectTopic(3)));
        assert_eq!(action_of(&hit("scrollbar_vert_up")), None);
        assert_eq!(action_of(&TileHit { tile: 0, name: None, id: Some(4) }), None);
    }

    /// #7860 — Escape leaves the conversation: the document owns input, so the frame loop's own Escape
    /// never runs, and the generic MenuXml routing does not handle the key. Other keys still navigate.
    #[test]
    fn escape_on_the_document_asks_to_leave_the_conversation() {
        use byroredux_menuxml::{MenuRenderer, ScreenTraits};
        use byroredux_ui::{UiInputEvent, UiKeyDescriptor, UiKeyLocation, UiLogicalKey, UiNamedKey, UiPhysicalKey};
        struct Doc;
        impl byroredux_menuxml::MenuAssets for Doc {
            fn menu_xml(&self, _path: &str) -> Option<Vec<u8>> {
                Some(br#"<menu name="DialogMenu"><rect name="DM_Topic0"> <target> &true; </target> <width> 10 </width> <height> 10 </height> </rect></menu>"#.to_vec())
            }
            fn texture(&self, _path: &str) -> Option<Vec<u8>> {
                None
            }
            fn font(&self, _index: u8) -> Option<Vec<u8>> {
                None
            }
            fn font_texture(&self, _path: &str) -> Option<Vec<u8>> {
                None
            }
        }
        let key = |named| UiInputEvent::KeyDown {
            key: UiKeyDescriptor {
                physical_key: UiPhysicalKey::Unknown,
                logical_key: UiLogicalKey::Named(named),
                key_location: UiKeyLocation::Standard,
            },
        };
        let mut renderer = MenuRenderer::load(&Doc, "menus\\dialog\\dialog_menu.xml", ScreenTraits::new(100.0, 100.0)).unwrap();
        let mut input = FalloutDialogueInput::default();
        assert_eq!(input.take_leave(), None);
        assert!(input.route(&mut renderer, &key(UiNamedKey::Escape)), "the document takes Escape");
        assert_eq!(input.take_leave(), Some(DocumentAction::Leave));
        assert_eq!(input.take_leave(), None, "asked once");
        assert!(input.route(&mut renderer, &key(UiNamedKey::ArrowDown)), "navigation still routes");
        assert_eq!(input.take_leave(), None);
    }

    /// The Phase 0 design's corpus check, on the live document: the conversation's speaker, line
    /// and topics land on the tiles native code feeds, a said topic is dimmed, and a click on a
    /// row is that row's activation; with the line showing the list is hidden and a click skips.
    #[test]
    #[ignore = "needs FNV game data on disk"]
    fn fnv_dialogue_document_presents_a_conversation() {
        use byroredux_menuxml::ScreenTraits;
        use byroredux_native_ui::DialogueTopicEntryView;
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        let profile = crate::hud::HudGameProfile::fallout_nv();
        let assets = crate::hud::HudAssets::open_in(profile, &data_dir(FNV_ENV, FNV_DEFAULT)).expect("FNV menu archives");
        // Native interface units: height 960, width = aspect × 960 (1707 at 1280×720),
        // cropx/cropy = safe-zone 15.
        let mut doc = MenuDocument::headless(DIALOGUE_MENU_CODE, "DialogMenu", "menus\\dialog\\dialog_menu.xml", assets, (1707, 960));
        doc.renderer.set_screen(ScreenTraits::interface_units(1280.0, 720.0, 15.0, 15.0));
        prepare(&mut doc).expect("the topic rows instantiate");
        let mut snapshot = DialogueTopicSnapshot {
            npc: 1,
            speaker_name: "Doc Mitchell".into(),
            topic_form_id: 1,
            topic_name: "GREETING".into(),
            info_form_id: 2,
            response_text: "Well, you're up.".into(),
            topics: vec![
                DialogueTopicEntryView { topic_form_id: 3, name: "Who are you?".into(), said: true },
                DialogueTopicEntryView { topic_form_id: 4, name: "Goodbye.".into(), said: false },
            ],
            speaking: true,
            voiced: true,
            choices: false,
        };
        feed(&mut doc, &snapshot);
        let names = |doc: &MenuDocument| doc.renderer.hit_targets().iter().filter_map(|t| doc.renderer.hit_test(t.rect.x + 1.0, t.rect.y + 1.0)).filter_map(|h| h.name).collect::<Vec<_>>();
        assert!(names(&doc).iter().any(|n| n == "DM_ClickRect"), "the line shows: the click rect takes the pointer");
        doc.renderer.pointer_down(640.0, 100.0);
        doc.renderer.pointer_up(640.0, 100.0);
        assert_eq!(doc.renderer.take_activations().iter().filter_map(action_of).collect::<Vec<_>>(), [DocumentAction::Skip]);

        snapshot.speaking = false;
        feed(&mut doc, &snapshot);
        let targets = doc.renderer.hit_targets();
        let row = |index: usize| {
            let tile = doc.renderer.tile(&row_name(index)).unwrap();
            *targets.iter().find(|t| t.tile == tile).unwrap_or_else(|| panic!("row {index} is a target: {targets:?}"))
        };
        let second = row(1);
        let (x, y) = (second.rect.x + second.rect.w / 2.0, second.rect.y + second.rect.h / 2.0);
        assert_eq!(doc.renderer.hit_test(x, y).and_then(|h| h.name).as_deref(), Some("DM_Topic1"));
        doc.renderer.pointer_down(x, y);
        doc.renderer.pointer_up(x, y);
        assert_eq!(doc.renderer.take_activations().iter().filter_map(action_of).collect::<Vec<_>>(), [DocumentAction::SelectTopic(1)]);
        assert!(!targets.iter().any(|t| Some(t.tile) == doc.renderer.tile(&row_name(2))), "unused rows are hidden");
        let pixels = doc.render();
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "the document draws");
    }

    /// Row heights are text height + _VerticalSpacing (20), not the old hard-coded 34:
    /// font 6's tallest glyph is 38, so a one-line row is 58 high and a two-line row is 96.
    #[test]
    fn dialogue_row_height_matches_native_font_metrics() {
        use byroredux_menuxml::ScreenTraits;
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        let profile = crate::hud::HudGameProfile::fallout_nv();
        let assets = crate::hud::HudAssets::open_in(profile, &data_dir(FNV_ENV, FNV_DEFAULT)).expect("FNV menu archives");
        let mut doc = MenuDocument::headless(DIALOGUE_MENU_CODE, "DialogMenu", "menus\\dialog\\dialog_menu.xml", assets, (1707, 960));
        doc.renderer.set_screen(ScreenTraits::interface_units(1280.0, 720.0, 15.0, 15.0));
        prepare(&mut doc).expect("the topic rows instantiate");

        // One-line topic: font 6 tallest glyph = 38, + 20 spacing = 58.
        let (_, h) = doc.renderer.measure_text(FONT_DIALOGUE, "Who are you?", 965.0).expect("font 6 loads");
        assert!((h - 38.0).abs() < 1.0, "font 6 one-line text height is ~38, got {h}");
        assert!((h + VERTICAL_SPACING - 58.0).abs() < 1.0, "one-line row height is 58, got {}", h + VERTICAL_SPACING);

        // Two-line topic: 38 + 38 pitch = 76 text, + 20 = 96 row.
        let long = "This is a much longer topic that will wrap to two lines at the dialogue wrap width";
        let (_, h) = doc.renderer.measure_text(FONT_DIALOGUE, long, 965.0).expect("font 6 loads");
        assert!(h > 38.0, "two-line text height exceeds one-line: {h}");
        assert!((h + VERTICAL_SPACING - 96.0).abs() < 2.0, "two-line row height is ~96, got {}", h + VERTICAL_SPACING);
    }

    /// Row `_y` values form a cumulative running sum from 0 (no lift), and the list height is at
    /// least `_MinListHeight` (110).
    #[test]
    fn dialogue_row_positions_are_cumulative_and_list_has_min_height() {
        use byroredux_menuxml::ScreenTraits;
        use byroredux_native_ui::DialogueTopicEntryView;
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        let profile = crate::hud::HudGameProfile::fallout_nv();
        let assets = crate::hud::HudAssets::open_in(profile, &data_dir(FNV_ENV, FNV_DEFAULT)).expect("FNV menu archives");
        let mut doc = MenuDocument::headless(DIALOGUE_MENU_CODE, "DialogMenu", "menus\\dialog\\dialog_menu.xml", assets, (1707, 960));
        doc.renderer.set_screen(ScreenTraits::interface_units(1280.0, 720.0, 15.0, 15.0));
        prepare(&mut doc).expect("the topic rows instantiate");
        let snapshot = DialogueTopicSnapshot {
            npc: 1,
            speaker_name: "Doc Mitchell".into(),
            topic_form_id: 1,
            topic_name: "GREETING".into(),
            info_form_id: 2,
            response_text: "Well, you're up.".into(),
            topics: (0..5)
                .map(|i| DialogueTopicEntryView {
                    topic_form_id: i as u32,
                    name: format!("Topic {i}"),
                    said: false,
                })
                .collect(),
            speaking: false,
            voiced: true,
            choices: false,
        };
        feed(&mut doc, &snapshot);
        let renderer = &doc.renderer;
        let mut prev_y = 0.0;
        for index in 0..5 {
            let row = row_name(index);
            let y = renderer.value(&row, "_y").map_or(-1.0, |v| v.as_num());
            assert!(y >= prev_y, "row {index} _y={y} is not at or after previous {prev_y}");
            prev_y = y + renderer.value(&row, "height").map_or(0.0, |v| v.as_num());
        }
        // First row starts at 0.
        assert_eq!(
            renderer.value(&row_name(0), "_y").map_or(-1.0, |v| v.as_num()),
            0.0,
            "first row _y is 0"
        );
        // List height is at least _MinListHeight (110).
        let list_h = renderer.value("DM_TopicList", "height").map_or(0.0, |v| v.as_num());
        assert!(list_h >= 110.0, "list height {list_h} is at least _MinListHeight 110");
    }

    /// Scrollbar counts and `_scroll_delta` match the native capture (56, not the prefab's 26).
    #[test]
    fn dialogue_scrollbar_counts_match_native() {
        use byroredux_menuxml::ScreenTraits;
        use byroredux_native_ui::DialogueTopicEntryView;
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        let profile = crate::hud::HudGameProfile::fallout_nv();
        let assets = crate::hud::HudAssets::open_in(profile, &data_dir(FNV_ENV, FNV_DEFAULT)).expect("FNV menu archives");
        let mut doc = MenuDocument::headless(DIALOGUE_MENU_CODE, "DialogMenu", "menus\\dialog\\dialog_menu.xml", assets, (1707, 960));
        doc.renderer.set_screen(ScreenTraits::interface_units(1280.0, 720.0, 15.0, 15.0));
        prepare(&mut doc).expect("the topic rows instantiate");
        let snapshot = DialogueTopicSnapshot {
            npc: 1,
            speaker_name: "Doc Mitchell".into(),
            topic_form_id: 1,
            topic_name: "GREETING".into(),
            info_form_id: 2,
            response_text: "Well, you're up.".into(),
            topics: (0..12)
                .map(|i| DialogueTopicEntryView {
                    topic_form_id: i as u32,
                    name: format!("Topic {i}"),
                    said: false,
                })
                .collect(),
            speaking: false,
            voiced: true,
            choices: false,
        };
        feed(&mut doc, &snapshot);
        let renderer = &doc.renderer;
        assert_eq!(
            renderer.value("DM_TopicList", "_scroll_delta").map_or(-1.0, |v| v.as_num()),
            SCROLL_DELTA,
            "_scroll_delta is 56 (native capture)"
        );
        assert_eq!(
            renderer.value("DM_TopicList", "_number_of_items").map_or(-1.0, |v| v.as_num()),
            12.0,
            "_number_of_items is the topic count"
        );
        assert!(
            renderer.value("DM_TopicList", "_number_of_visible_items").map_or(0.0, |v| v.as_num()) >= 1.0,
            "_number_of_visible_items is at least 1"
        );
        assert_eq!(
            renderer.value("DM_TopicList", "_current_value").map_or(-1.0, |v| v.as_num()),
            0.0,
            "_current_value is 0 at open"
        );
        assert_eq!(
            renderer.value("DM_TopicList", "_highlight_y").map_or(-2.0, |v| v.as_num()),
            -1.0,
            "_highlight_y is -1 at open (no selection)"
        );
        assert_eq!(
            renderer.value("DM_TopicList", "_selected_height").map_or(-1.0, |v| v.as_num()),
            0.0,
            "_selected_height is 0 at open"
        );
    }

    /// Dialogue geometry at 1280×720 matches the native capture §6.6: screen 1706.67×960,
    /// list x=333.33 y=657 w=1010, line x=373.33 y=706 wrap 960, name x end 1626.67 y=200.
    #[test]
    fn dialogue_geometry_matches_native_capture_at_1280x720() {
        use byroredux_menuxml::ScreenTraits;
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        let profile = crate::hud::HudGameProfile::fallout_nv();
        let assets = crate::hud::HudAssets::open_in(profile, &data_dir(FNV_ENV, FNV_DEFAULT)).expect("FNV menu archives");
        let mut doc = MenuDocument::headless(DIALOGUE_MENU_CODE, "DialogMenu", "menus\\dialog\\dialog_menu.xml", assets, (1707, 960));
        doc.renderer.set_screen(ScreenTraits::interface_units(1280.0, 720.0, 15.0, 15.0));
        prepare(&mut doc).expect("the topic rows instantiate");

        // Screen traits: width = 960 × 1280 / 720 = 1706.67, height = 960.
        let screen = doc.renderer.screen();
        assert!((screen.width - 1706.67).abs() < 1.0, "screen width is ~1706.67, got {}", screen.width);
        assert!((screen.height - 960.0).abs() < 0.1, "screen height is 960");
        assert!((screen.cropx - 15.0).abs() < 0.1, "cropx is 15 (safe zone, not 4:3 inset)");
        assert!((screen.cropy - 15.0).abs() < 0.1, "cropy is 15 (safe zone, not 4:3 inset)");

        // DM_SpeakerNameLabel x = screen_width − cropx − cropx − 50 = 1706.67 − 30 − 50 = 1626.67.
        // Its y = cropy + cropy + 170 = 200.
        let name_x = doc.renderer.value("DM_SpeakerNameLabel", "x").map_or(-1.0, |v| v.as_num());
        let name_y = doc.renderer.value("DM_SpeakerNameLabel", "y").map_or(-1.0, |v| v.as_num());
        assert!((name_x - 1626.67).abs() < 2.0, "name x ends at ~1626.67, got {name_x}");
        assert!((name_y - 200.0).abs() < 2.0, "name y is ~200, got {name_y}");

        // DM_TopicList x = DM_TextBackground x + 20 = 313.33 + 20 = 333.33.
        let list_x = doc.renderer.value("DM_TopicList", "x").map_or(-1.0, |v| v.as_num());
        assert!((list_x - 333.33).abs() < 2.0, "list x is ~333.33, got {list_x}");

        // DM_SpeakerText x = DM_TextBackground x + 60 = 373.33, wrap = DM_TextBackground width − 120 = 960.
        let line_x = doc.renderer.value("DM_SpeakerText", "x").map_or(-1.0, |v| v.as_num());
        let line_wrap = doc.renderer.value("DM_SpeakerText", "wrapwidth").map_or(-1.0, |v| v.as_num());
        assert!((line_x - 373.33).abs() < 2.0, "line x is ~373.33, got {line_x}");
        assert!((line_wrap - 960.0).abs() < 2.0, "line wrapwidth is ~960, got {line_wrap}");
    }

    /// Up and Down move the highlight and scroll the list; the highlighted row's `_highlight_y`
    /// and `_selected_height` follow.
    #[test]
    fn dialogue_up_down_navigate_and_scroll() {
        use byroredux_menuxml::ScreenTraits;
        use byroredux_native_ui::DialogueTopicEntryView;
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        use byroredux_ui::{UiInputEvent, UiKeyDescriptor, UiKeyLocation, UiLogicalKey, UiNamedKey, UiPhysicalKey};
        let profile = crate::hud::HudGameProfile::fallout_nv();
        let assets = crate::hud::HudAssets::open_in(profile, &data_dir(FNV_ENV, FNV_DEFAULT)).expect("FNV menu archives");
        let mut doc = MenuDocument::headless(DIALOGUE_MENU_CODE, "DialogMenu", "menus\\dialog\\dialog_menu.xml", assets, (1707, 960));
        doc.renderer.set_screen(ScreenTraits::interface_units(1280.0, 720.0, 15.0, 15.0));
        prepare(&mut doc).expect("the topic rows instantiate");
        let snapshot = DialogueTopicSnapshot {
            npc: 1,
            speaker_name: "Doc Mitchell".into(),
            topic_form_id: 1,
            topic_name: "GREETING".into(),
            info_form_id: 2,
            response_text: "Well, you're up.".into(),
            topics: (0..12)
                .map(|i| DialogueTopicEntryView {
                    topic_form_id: i as u32,
                    name: format!("Topic {i}"),
                    said: false,
                })
                .collect(),
            speaking: false,
            voiced: true,
            choices: false,
        };
        feed(&mut doc, &snapshot);
        let renderer = &mut doc.renderer;

        let key_down = |named| UiInputEvent::KeyDown {
            key: UiKeyDescriptor {
                physical_key: UiPhysicalKey::Unknown,
                logical_key: UiLogicalKey::Named(named),
                key_location: UiKeyLocation::Standard,
            },
        };

        // No selection at open.
        assert_eq!(
            renderer.value("DM_TopicList", "_highlight_y").map_or(-2.0, |v| v.as_num()),
            -1.0
        );

        // Down once: select row 0, highlight_y = 0.
        doc.state.fallout_dialogue_mut().unwrap().route(renderer, &key_down(UiNamedKey::ArrowDown));
        assert_eq!(
            renderer.value("DM_TopicList", "_highlight_y").map_or(-1.0, |v| v.as_num()),
            0.0,
            "first row highlight_y is 0"
        );

        // Down again: select row 1.
        doc.state.fallout_dialogue_mut().unwrap().route(renderer, &key_down(UiNamedKey::ArrowDown));
        let highlight_y = renderer.value("DM_TopicList", "_highlight_y").map_or(-1.0, |v| v.as_num());
        assert!(highlight_y > 0.0, "second row highlight_y > 0, got {highlight_y}");
    }
}
