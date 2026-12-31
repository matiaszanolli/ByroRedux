//! Fallout 3 / New Vegas script message boxes on the game's own
//! document (S2), `menus\message_menu.xml` (`MessageMenu`, `MenuMode` 1001).
//!
//! The document marks what native code sets ("set in code"); this driver stands in for it:
//!
//! - `MM_Title` `string` (its header art copies the title's `visible`, so a box with no title
//!   hides it) and `MM_MessageText` `string`;
//! - the buttons: `MM_ButtonTemplate` rows under `MM_ButtonList` (a `list_box.xml`), each with
//!   `listindex`, `_y`, `height` and `string`, from a pool of [`BUTTON_POOL`] instantiated once;
//!   the list's `height` is the rows'. A box with no authored buttons gets the game's "Ok"
//!   (`sOk`, `UiLabels`), as on the native page;
//! - `MM_MainRect` `width`: the wider of the measured message and title texts plus the
//!   document's `_horbuf` on each side, within its `_MinMenuWidth` / `_MaxMenuWidth`; the button
//!   list (whose authored width is only a cap) gets the inner width.
//!
//! A click on button row *i* answers the box with button *i* (`answer_message_box`, the native
//! page's path).

use byroredux_core::ecs::resources::menu_registry::MenuGame;
use byroredux_menuxml::TileHit;
use byroredux_native_ui::MessageBoxView;

use crate::menuxml_document::MenuDocument;

/// `MessageMenu`'s `MenuMode` code (xEdit `wbMenuModeEnum`).
pub(crate) const MESSAGE_MENU_CODE: u32 = 1001;
/// Button rows instantiated once; a `MESG` authors at most ten (`ITXT`, the CS / GECK limit).
pub(crate) const BUTTON_POOL: usize = 10;
/// A button row's height: one line of the row's font 2 (`Monofonto_Large`, 31 pt) plus
/// `list_box_template.xml`'s `_VerticalSpacing` (20), the height native code gives a row whose
/// `height` is 0. Font 2's tallest glyph is 32 (not its 31 pt size), so 32 + 20 = 52.
pub(crate) const BUTTON_HEIGHT: f32 = 52.0;

fn button_name(index: usize) -> String {
    format!("MM_Button{index}")
}

/// The button an activated tile answers with.
pub(crate) fn choice_of(hit: &TileHit) -> Option<usize> {
    let name = hit.name.as_deref()?;
    if let Some(one_based) = name.strip_prefix("button_") {
        return one_based
            .parse::<usize>()
            .ok()?
            .checked_sub(1)
            .filter(|index| *index < BUTTON_POOL);
    }
    name.strip_prefix("MM_Button")?.parse().ok()
}

/// Make `document` ready for message boxes: the button rows instantiated once (hidden).
pub(crate) fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    for index in 0..BUTTON_POOL {
        let name = button_name(index);
        document
            .renderer
            .instantiate_template("MM_ButtonTemplate", "MM_ButtonList", &name)
            .map_err(|error| format!("{}: button row: {error}", document.document))?;
        document.renderer.set_override(&name, "listindex", -1.0);
    }
    Ok(())
}

/// Present `message` on `document` when it changed; `ok` is the label of the implicit button of
/// a box that authors none.
pub(crate) fn feed(document: &mut MenuDocument, game: MenuGame, message: &MessageBoxView, ok: &str) {
    if !document.changed(signature(message)) {
        return;
    }
    let buttons: Vec<&str> = if message.buttons.is_empty() { vec![ok] } else { message.buttons.iter().map(String::as_str).collect() };
    if game == MenuGame::Oblivion {
        feed_oblivion(document, message, &buttons);
        return;
    }
    let r = &mut document.renderer;
    r.set_override_str("MM_Title", "string", &message.title);
    r.set_override("MM_Title", "visible", if message.title.is_empty() { 0.0 } else { 2.0 });
    r.set_override_str("MM_MessageText", "string", &message.text);
    for index in 0..BUTTON_POOL {
        let row = button_name(index);
        match buttons.get(index) {
            Some(label) => {
                r.set_override(&row, "listindex", index as f32);
                r.set_override(&row, "_y", index as f32 * BUTTON_HEIGHT);
                r.set_override(&row, "height", BUTTON_HEIGHT);
                r.set_override_str(&row, "string", label);
            }
            None => r.set_override(&row, "listindex", -1.0),
        }
    }
    r.set_override("MM_ButtonList", "height", buttons.len().min(BUTTON_POOL) as f32 * BUTTON_HEIGHT);
    // The box fits its widest text: the measured message and title (the title sits 60 in from
    // the left), within the document's bounds.
    let value = |tile: &str, name: &str| r.value(tile, name).map_or(0.0, |v| v.as_num());
    let (horbuf, min, max) = (value("MessageMenu", "_horbuf"), value("MessageMenu", "_MinMenuWidth"), value("MessageMenu", "_MaxMenuWidth"));
    let text = value("MM_MessageText", "width").max(value("MM_Title", "width") + 60.0);
    let width = (text + 2.0 * horbuf).clamp(min, max.max(min));
    r.set_override("MM_MainRect", "width", width);
    // The list's authored width is only a cap (`list_box.xml`: "REQUIRED OVERRIDE"); native code
    // gives it the box's inner width.
    r.set_override("MM_ButtonList", "width", width - 2.0 * horbuf);
}

fn oblivion_button(index: usize) -> String {
    format!("button_{}", index + 1)
}

pub(crate) fn prepare_oblivion(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for tile in ["background", "message_text"]
        .into_iter()
        .map(str::to_owned)
        .chain((0..BUTTON_POOL).map(oblivion_button))
    {
        if renderer.tile(&tile).is_none() {
            return Err(format!("{} is missing tile {tile}", document.document));
        }
    }
    renderer.set_default_font(1);
    // The primary document leaves text colour unauthored. The alternate message
    // document supplies these ink colours explicitly for the same parchment panel.
    for tile in std::iter::once("message_text".to_owned())
        .chain((0..BUTTON_POOL).map(|index| format!("{}_text", oblivion_button(index))))
    {
        for (channel, value) in [("red", 120.0), ("green", 34.0), ("blue", 0.0)] {
            renderer.set_default_trait(&tile, channel, value);
        }
    }
    // Only choices participate in keyboard navigation.
    renderer.set_override("background", "target", 0.0);
    renderer.set_override("message_text", "target", 0.0);
    // Within the background, the focus artwork draws above the parchment and below the labels.
    if renderer.tile("message_focus_box").is_some() {
        if !renderer.reparent_tile("message_focus_box", "background") {
            return Err(format!("{} has an invalid message focus box", document.document));
        }
        renderer.set_override("message_focus_box", "depth", 4.0);
    }
    Ok(())
}

/// Oblivion authors the buttons and lays out the panel around the visible ones.
fn feed_oblivion(document: &mut MenuDocument, message: &MessageBoxView, buttons: &[&str]) {
    let renderer = &mut document.renderer;
    let text = if message.title.is_empty() {
        std::borrow::Cow::Borrowed(message.text.as_str())
    } else {
        std::borrow::Cow::Owned(format!("{}\n\n{}", message.title, message.text))
    };
    renderer.set_override_str("message_text", "string", &text);
    for index in 0..BUTTON_POOL {
        let tile = oblivion_button(index);
        let label = buttons.get(index);
        renderer.set_override(&tile, "visible", if label.is_some() { 2.0 } else { 0.0 });
        renderer.set_override_str(&tile, "string", label.copied().unwrap_or_default());
    }
    renderer.focus_default();
    show_oblivion_focus(document);
}

/// Position the document's focus artwork around the selected button.
pub(crate) fn show_oblivion_focus(document: &mut MenuDocument) {
    let renderer = &mut document.renderer;
    let focus_box = "message_focus_box";
    if renderer.tile(focus_box).is_none() {
        return;
    }
    let focus = renderer.focused().and_then(|hit| {
        choice_of(&hit)?;
        renderer.hit_targets().into_iter().find(|target| target.tile == hit.tile)
    });
    renderer.set_override(focus_box, "visible", if focus.is_some() { 2.0 } else { 0.0 });
    if let Some(target) = focus {
        let origin = |axis| {
            ["Messagemenu", "background"].into_iter()
                .filter_map(|tile| renderer.value(tile, axis))
                .map(|value| value.as_num())
                .sum::<f32>()
        };
        let x = target.rect.x - origin("x");
        let y = target.rect.y - origin("y");
        for (name, value) in [("x", x), ("y", y), ("width", target.rect.w), ("height", target.rect.h)] {
            renderer.set_override(focus_box, name, value);
        }
    }
}

fn signature(message: &MessageBoxView) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    message.title.hash(&mut hasher);
    message.text.hash(&mut hasher);
    message.buttons.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_row_answers_with_its_index() {
        let hit = |name: &str| TileHit { tile: 0, name: Some(name.to_owned()), id: None };
        assert_eq!(choice_of(&hit("MM_Button0")), Some(0));
        assert_eq!(choice_of(&hit("MM_Button7")), Some(7));
        assert_eq!(choice_of(&hit("MM_ButtonList")), None);
        assert_eq!(choice_of(&hit("scrollbar_vert_up")), None);
        assert_eq!(choice_of(&hit("button_1")), Some(0));
        assert_eq!(choice_of(&hit("button_10")), Some(9));
        assert_eq!(choice_of(&hit("button_0")), None);
        assert_eq!(choice_of(&hit("button_11")), None);
    }

    #[test]
    #[ignore = "needs Oblivion game data on disk"]
    fn oblivion_message_document_draws_and_answers() {
        use byroredux_menuxml::{MenuKey, Scalar};
        use byroredux_plugin::esm::test_paths::oblivion_data_dir;

        let assets = crate::hud::HudAssets::open_in(
            crate::hud::HudGameProfile::oblivion(),
            &oblivion_data_dir(),
        )
        .expect("Oblivion menu archives");
        let mut doc = MenuDocument::headless(
            MESSAGE_MENU_CODE,
            "MessageMenu",
            "menus\\message_menu.xml",
            assets,
            (1280, 720),
        );
        prepare_oblivion(&mut doc).expect("the installed message box has its authored buttons");
        assert_eq!(doc.renderer.value("message_text", "green"), Some(Scalar::Num(34.0)));
        assert_eq!(doc.renderer.value("button_1_text", "green"), Some(Scalar::Num(34.0)));
        let game = MenuGame::Oblivion;
        let message = MessageBoxView {
            title: String::new(),
            text: "Open the gate?".into(),
            buttons: vec!["Yes".into(), "No".into()],
        };
        feed(&mut doc, game, &message, "Continue");
        assert_eq!(doc.renderer.focused().as_ref().and_then(choice_of), Some(0));
        doc.renderer.key(MenuKey::Next);
        show_oblivion_focus(&mut doc);
        assert_eq!(doc.renderer.focused().as_ref().and_then(choice_of), Some(1));
        assert_eq!(doc.renderer.value("message_focus_box", "y"), doc.renderer.value("button_2", "y"));
        let targets = doc.renderer.hit_targets();
        assert_eq!(targets.len(), 2);
        let second = targets[1].rect;
        assert!(second.y >= targets[0].rect.y + targets[0].rect.h);
        assert!(second.x > 0.0 && second.y + second.h < 720.0);
        assert!(second.w > 0.0 && second.h > 0.0);
        let (x, y) = (second.x + second.w / 2.0, second.y + second.h / 2.0);
        doc.renderer.pointer_down(x, y);
        doc.renderer.pointer_up(x, y);
        assert_eq!(choice_of(&doc.renderer.take_activations()[0]), Some(1));
        assert!(
            doc.render().as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count() > 1000,
            "the installed panel and text draw"
        );

        let bare = MessageBoxView { title: String::new(), text: "The door is sealed.".into(), buttons: Vec::new() };
        feed(&mut doc, game, &bare, "Continue");
        assert_eq!(doc.renderer.hit_targets().len(), 1);
        assert_eq!(
            doc.renderer.value("button_1_text", "string"),
            Some(Scalar::Str("Continue".into()))
        );
        doc.renderer.key(MenuKey::Activate);
        assert_eq!(choice_of(&doc.renderer.take_activations()[0]), Some(0));
    }

    /// The corpus check: a script message box lands on the tiles native code feeds; its buttons
    /// are hit targets in order, a click on one is its answer, the rows past the box's buttons
    /// are hidden, the box is sized to its text, and a box with no buttons offers "Ok".
    #[test]
    #[ignore = "needs FNV game data on disk"]
    fn fnv_message_document_presents_a_message_box() {
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        let assets = crate::hud::HudAssets::open_in(crate::hud::HudGameProfile::fallout_nv(), &data_dir(FNV_ENV, FNV_DEFAULT)).expect("FNV menu archives");
        let mut doc = MenuDocument::headless(MESSAGE_MENU_CODE, "MessageMenu", "menus\\message_menu.xml", assets, (1280, 720));
        prepare(&mut doc).expect("the button rows instantiate");
        let message = MessageBoxView { title: "Vault 21".into(), text: "Rest here until morning?".into(), buttons: vec!["Yes".into(), "No".into()] };
        feed(&mut doc, MenuGame::Fallout3NV, &message, "Ok");
        let targets = doc.renderer.hit_targets();
        let centre = |index: usize| {
            let tile = doc.renderer.tile(&button_name(index)).unwrap();
            let target = targets.iter().find(|t| t.tile == tile).unwrap_or_else(|| panic!("button {index} is a target: {targets:?}"));
            (target.rect.x + target.rect.w / 2.0, target.rect.y + target.rect.h / 2.0)
        };
        let (no_x, no_y) = centre(1);
        assert!(centre(0).1 < no_y, "the buttons stack in order");
        assert!(!targets.iter().any(|t| Some(t.tile) == doc.renderer.tile(&button_name(2))), "unused rows are hidden");
        doc.renderer.pointer_down(no_x, no_y);
        doc.renderer.pointer_up(no_x, no_y);
        assert_eq!(doc.renderer.take_activations().iter().filter_map(choice_of).collect::<Vec<_>>(), [1]);
        let width = doc.renderer.value("MM_MainRect", "width").unwrap().as_num();
        assert!((200.0..=700.0).contains(&width), "sized within the document's bounds: {width}");
        assert!(doc.render().as_chunks::<4>().0.iter().any(|p| p[3] > 0), "the document draws");

        let bare = MessageBoxView { title: String::new(), text: "The door is sealed.".into(), buttons: Vec::new() };
        feed(&mut doc, MenuGame::Fallout3NV, &bare, "Ok");
        assert_eq!(doc.renderer.value("MM_Button0", "string"), Some(byroredux_menuxml::Scalar::Str("Ok".into())));
        assert_eq!(doc.renderer.value("MM_Title", "visible").map(|v| v.truthy()), Some(false));

        doc.renderer.set_override_str("MM_Button0", "string", "Existing button state");
        feed(&mut doc, MenuGame::Fallout3NV, &bare, "Ok");
        assert_eq!(doc.renderer.value("MM_Button0", "string"), Some(byroredux_menuxml::Scalar::Str("Existing button state".into())));
        doc.signature = None;
        feed(&mut doc, MenuGame::Fallout3NV, &bare, "Ok");
        assert_eq!(doc.renderer.value("MM_Button0", "string"), Some(byroredux_menuxml::Scalar::Str("Ok".into())));
    }
}
