//! M48 GUI-XML-002 (#6665) — MenuXml input: the engine's `UiInputEvent`s onto a MenuXml menu's
//! targets (`byroredux_menuxml::MenuRenderer::hit_test` and its activations), the same event type
//! the Scaleform track routes, so one input-owner rule covers both tracks (GUI-REG-009).
//!
//! - `MouseMove` / `MouseDown` / `MouseUp` (left button) are pointer moves, presses and releases
//!   at UI pixels; a press and release on one target activates it once.
//! - `KeyDown`: Down / Tab focus the next target, Up the previous (the list items' `xdefault`
//!   one first), Enter / Space activate the focused one.
//!
//! The live caller is the window-input path while a MenuXml menu (the dialogue document,
//! GUI-PAGE-004) is the registry's input owner. The menu's own code then reads
//! [`MenuRenderer::take_activations`] — the activated tiles with
//! their `<id>`, the handle a native page's control is keyed by.

use byroredux_core::ecs::resources::MenuRegistry;
use byroredux_menuxml::{MenuKey, MenuRenderer};
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseButton, UiMouseWheelDelta, UiNamedKey};

/// Whether the MenuXml menu `menu` owns input: it is the registry's input owner (GUI-REG-009).
pub(crate) fn owns_input(registry: &MenuRegistry, menu: &str) -> bool {
    registry.input_owner().is_some_and(|owner| owner.name.eq_ignore_ascii_case(menu))
}

/// Route one input event to `renderer`; `true` when the event is one a MenuXml menu takes.
pub(crate) fn route(renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
    match event {
        UiInputEvent::MouseMove { .. } => true,
        UiInputEvent::MouseDown { x, y, button: UiMouseButton::Left } => {
            renderer.pointer_down(*x as f32, *y as f32);
            true
        }
        UiInputEvent::MouseUp { x, y, button: UiMouseButton::Left } => {
            renderer.pointer_up(*x as f32, *y as f32);
            true
        }
        UiInputEvent::KeyDown { key } => {
            let menu_key = match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::ArrowDown | UiNamedKey::Tab) => MenuKey::Next,
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => MenuKey::Previous,
                UiLogicalKey::Named(UiNamedKey::Enter) | UiLogicalKey::Character(' ') => MenuKey::Activate,
                _ => return false,
            };
            renderer.key(menu_key);
            true
        }
        _ => false,
    }
}

/// A wheel movement as one list step: -1 for wheel up, 1 for down, `None` for no movement.
pub(crate) fn wheel_step(delta: UiMouseWheelDelta) -> Option<i8> {
    let (UiMouseWheelDelta::Lines(y) | UiMouseWheelDelta::Pixels(y)) = delta;
    (y != 0.0).then_some(if y > 0.0 { -1 } else { 1 })
}

/// A paged list's highlighted row and the first row on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListCursor {
    pub(crate) selected: usize,
    pub(crate) offset: usize,
}

impl ListCursor {
    /// Highlight `index`, held inside a list of `count`; `true` when the highlight moved.
    pub(crate) fn select(&mut self, index: usize, count: usize) -> bool {
        let next = index.min(count.saturating_sub(1));
        std::mem::replace(&mut self.selected, next) != next
    }

    /// Move the highlight by `amount` rows; `true` when it moved.
    pub(crate) fn step(&mut self, amount: isize, count: usize) -> bool {
        self.select(self.selected.saturating_add_signed(amount), count)
    }

    /// After the list or the highlight changed: keep the highlight in the list and on one of the
    /// `rows` on screen, and scroll back rather than leave rows blank under the last item.
    pub(crate) fn clamp(&mut self, count: usize, rows: usize) {
        self.selected = self.selected.min(count.saturating_sub(1));
        self.offset = self
            .offset
            .min(count.saturating_sub(rows))
            .min(self.selected)
            .max(self.selected.saturating_sub(rows - 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #7920 — 20 items on a six-row list scrolled to the end: removing the highlighted last item
    /// scrolls back a row instead of leaving the sixth row blank, as the Oblivion item menu did.
    #[test]
    fn a_shrunken_list_scrolls_back_to_a_full_page() {
        let mut cursor = ListCursor { selected: 19, offset: 14 };
        cursor.clamp(19, 6);
        assert_eq!(cursor, ListCursor { selected: 18, offset: 13 });
        cursor.clamp(4, 6);
        assert_eq!(cursor, ListCursor { selected: 3, offset: 0 });
        cursor.clamp(0, 6);
        assert_eq!(cursor, ListCursor::default());
    }

    /// #7920 — the highlight stays in the list, and the page follows it only when it leaves.
    #[test]
    fn the_page_follows_the_highlight() {
        let mut cursor = ListCursor::default();
        assert!(!cursor.step(-1, 10), "already at the top");
        assert!(cursor.step(5, 10));
        cursor.clamp(10, 6);
        assert_eq!(cursor.offset, 0, "row 5 is still on screen");
        assert!(cursor.step(1, 10));
        cursor.clamp(10, 6);
        assert_eq!(cursor.offset, 1);
        assert!(cursor.step(100, 10));
        cursor.clamp(10, 6);
        assert_eq!(cursor, ListCursor { selected: 9, offset: 4 });
    }

    #[test]
    fn wheel_up_steps_back_and_no_movement_steps_nowhere() {
        assert_eq!(wheel_step(UiMouseWheelDelta::Lines(2.0)), Some(-1));
        assert_eq!(wheel_step(UiMouseWheelDelta::Pixels(-40.0)), Some(1));
        assert_eq!(wheel_step(UiMouseWheelDelta::Lines(0.0)), None);
    }
    use crate::hud::{HudAssets, HudGameProfile};
    use byroredux_menuxml::ScreenTraits;
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiPhysicalKey};

    fn down(x: f32, y: f32) -> UiInputEvent {
        UiInputEvent::MouseDown { x: x as f64, y: y as f64, button: UiMouseButton::Left }
    }

    fn up(x: f32, y: f32) -> UiInputEvent {
        UiInputEvent::MouseUp { x: x as f64, y: y as f64, button: UiMouseButton::Left }
    }

    fn key(named: UiNamedKey) -> UiInputEvent {
        UiInputEvent::KeyDown {
            key: UiKeyDescriptor {
                physical_key: UiPhysicalKey::Unknown,
                logical_key: UiLogicalKey::Named(named),
                key_location: UiKeyLocation::Standard,
            },
        }
    }

    /// The Phase 3 exit's corpus check (ui.md § *MenuXml input*): `menus\message_menu.xml`, a
    /// non-HUD document, loads through the game's `MenuProfile`; two buttons instantiated the way
    /// the engine builds them (`MM_ButtonTemplate` under `MM_ButtonList`, with the traits native
    /// code sets: the menu's io traits and the list's height, then per button `listindex`, `_y`,
    /// `string`, and the height it computes from the text) take
    /// pointer input through `UiInputEvent`: `hit_test` at a button's centre returns that tile, a
    /// down / up pair on it yields exactly one activation for it, and a pair outside every tile
    /// yields none.
    fn menu_document_takes_pointer_input(profile: HudGameProfile, data: std::path::PathBuf) {
        let assets = HudAssets::open_in(profile, &data).unwrap_or_else(|| panic!("the menu archives under {data:?}"));
        let mut menu = MenuRenderer::load_with_profile(&assets, "menus\\message_menu.xml", ScreenTraits::new(1280.0, 720.0), profile.menu)
            .expect("message_menu.xml loads through the game's MenuProfile");
        // What native code sets before it shows the menu: the menu's io traits the layout reads
        // (`io()`: its maximum width and buffers) and the list's size (`list_box.xml`: width
        // "REQUIRED OVERRIDE", height "recommended override"; the document's own width is only a
        // cap). Test values.
        menu.set_override("MessageMenu", "_MaxMenuWidth", 600.0);
        menu.set_override("MessageMenu", "_horbuf", 25.0);
        menu.set_override("MessageMenu", "_verbuf", 10.0);
        menu.set_override("MM_ButtonList", "width", 550.0);
        menu.set_override("MM_ButtonList", "height", 200.0);
        for (index, (name, label)) in [("MM_ButtonYes", "Yes"), ("MM_ButtonNo", "No")].into_iter().enumerate() {
            menu.instantiate_template("MM_ButtonTemplate", "MM_ButtonList", name).expect("a button instantiates");
            menu.set_override(name, "listindex", index as f32);
            menu.set_override(name, "_y", index as f32 * 60.0);
            menu.set_override(name, "height", 50.0);
            menu.set_override_str(name, "string", label);
        }
        let targets = menu.hit_targets();
        let centre = |name: &str| {
            let tile = menu.tile(name).expect("instantiated");
            let target = targets.iter().find(|target| target.tile == tile).unwrap_or_else(|| panic!("{name} is a hit target: {targets:?}"));
            (target.rect.x + target.rect.w / 2.0, target.rect.y + target.rect.h / 2.0)
        };
        let (yes, no) = (centre("MM_ButtonYes"), centre("MM_ButtonNo"));
        assert_eq!(menu.hit_test(yes.0, yes.1).and_then(|hit| hit.name).as_deref(), Some("MM_ButtonYes"));
        assert_eq!(menu.hit_test(no.0, no.1).and_then(|hit| hit.name).as_deref(), Some("MM_ButtonNo"));

        for event in [down(no.0, no.1), up(no.0, no.1)] {
            assert!(route(&mut menu, &event));
        }
        let activated: Vec<_> = menu.take_activations().into_iter().filter_map(|hit| hit.name).collect();
        assert_eq!(activated, ["MM_ButtonNo"], "exactly one activation, for the button pressed");

        for event in [down(2.0, 2.0), up(2.0, 2.0)] {
            route(&mut menu, &event);
        }
        assert!(menu.take_activations().is_empty(), "a press outside every tile activates nothing");
    }

    #[test]
    #[ignore = "needs FNV game data on disk"]
    fn fnv_menu_document_takes_pointer_input() {
        use byroredux_plugin::esm::test_paths::{data_dir, FNV_DEFAULT, FNV_ENV};
        menu_document_takes_pointer_input(HudGameProfile::fallout_nv(), data_dir(FNV_ENV, FNV_DEFAULT));
    }

    #[test]
    #[ignore = "needs FO3 game data on disk"]
    fn fo3_menu_document_takes_pointer_input() {
        use byroredux_plugin::esm::test_paths::{data_dir, FO3_DEFAULT, FO3_ENV};
        menu_document_takes_pointer_input(HudGameProfile::fallout3(), data_dir(FO3_ENV, FO3_DEFAULT));
    }

    /// GUI-XML-001 / -002 on Oblivion (#6668): every menu document its inventory lists loads through
    /// the game's `MenuProfile`, and each target a document shows as authored takes exactly one
    /// activation per press and release, and is reachable from the keyboard.
    ///
    /// The documents with no target as authored are listed: the HUD layers, loading screens and
    /// credits are display only; the three character-generation stubs ship as "NOT USED - SEE
    /// skills_menu.xml INSTEAD"; `levelup_menu.xml` enables its buttons once its driver feeds it,
    /// which `installed_oblivion_rest_documents_display_and_route_their_actions` clicks.
    #[test]
    #[ignore = "needs Oblivion game data on disk"]
    fn oblivion_menu_documents_load_and_take_pointer_input() {
        use byroredux_plugin::esm::test_paths::oblivion_data_dir;
        let assets = HudAssets::open_in(HudGameProfile::oblivion(), &oblivion_data_dir())
            .expect("the Oblivion menu archives");
        let inventory = include_str!("../../docs/data/game-ui/menu-inventory-oblivion.tsv");
        let documents = inventory
            .lines()
            .skip(1)
            .filter_map(|row| {
                let columns: Vec<&str> = row.split('\t').collect();
                matches!(columns[3], "top-level menu" | "hud").then_some(columns[2])
            })
            .flat_map(|paths| paths.split(';'))
            .filter(|path| *path != "none");

        let (mut loaded, mut without_targets) = (0, Vec::new());
        for path in documents {
            let screen = ScreenTraits::new(1280.0, 720.0);
            let mut menu = MenuRenderer::load_with_profile(&assets, path, screen, HudGameProfile::oblivion().menu)
                .unwrap_or_else(|error| panic!("{path} loads through the Oblivion profile: {error:?}"));
            loaded += 1;
            let mut pressed = 0;
            for target in menu.hit_targets() {
                let (x, y) = (target.rect.x + target.rect.w / 2.0, target.rect.y + target.rect.h / 2.0);
                // A target drawn under another leaves that point to the one on top.
                if menu.hit_test(x, y).map(|hit| hit.tile) != Some(target.tile) {
                    continue;
                }
                for event in [down(x, y), up(x, y)] {
                    assert!(route(&mut menu, &event), "{path}");
                }
                let activated: Vec<usize> = menu.take_activations().iter().map(|hit| hit.tile).collect();
                assert_eq!(activated, [target.tile], "{path}: one activation for the target pressed");
                pressed += 1;
            }
            if pressed == 0 {
                without_targets.push(path);
                continue;
            }
            for event in [key(UiNamedKey::ArrowDown), key(UiNamedKey::Enter)] {
                route(&mut menu, &event);
            }
            assert_eq!(menu.take_activations().len(), 1, "{path}: the keyboard reaches a target");
        }
        assert_eq!(loaded, 64, "inventoried Oblivion documents");
        assert_eq!(
            without_targets,
            [
                "menus\\main\\hud_info_menu.xml",
                "menus\\main\\hud_reticle.xml",
                "menus\\loading_menu.xml",
                "menus\\loading_bar_ingame_menu.xml",
                "menus\\loading_ingame_menu.xml",
                "menus\\main\\hud_subtitle_menu.xml",
                "menus\\levelup_menu.xml",
                "menus\\birthsign_menu.xml",
                "menus\\chargen\\attributes_menu.xml",
                "menus\\chargen\\specilization_menu.xml",
                "menus\\breath_meter_menu.xml",
                "menus\\options\\credits_menu.xml",
                "menus\\main\\safe_zone.xml",
            ]
        );
    }

    /// The keyboard half, and the input-owner rule, without game data.
    #[test]
    fn keys_map_to_menu_navigation_and_input_goes_to_the_owner() {
        struct Doc;
        impl byroredux_menuxml::MenuAssets for Doc {
            fn menu_xml(&self, _path: &str) -> Option<Vec<u8>> {
                Some(
                    br#"<menu name="M"><locus> &true; </locus>
                    <rect name="A"> <target> &true; </target> <width> 10 </width> <height> 10 </height> </rect>
                    <rect name="B"> <target> &true; </target> <y> 20 </y> <width> 10 </width> <height> 10 </height> </rect>
                    </menu>"#
                        .to_vec(),
                )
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
        let mut menu = MenuRenderer::load(&Doc, "menus\\m.xml", ScreenTraits::new(100.0, 100.0)).unwrap();
        for event in [key(UiNamedKey::ArrowDown), key(UiNamedKey::ArrowDown), key(UiNamedKey::Enter)] {
            assert!(route(&mut menu, &event));
        }
        assert_eq!(menu.take_activations().into_iter().filter_map(|hit| hit.name).collect::<Vec<_>>(), ["B"]);
        assert!(!route(&mut menu, &key(UiNamedKey::Escape)), "not a navigation key");

        use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuSurface};
        let mut registry = MenuRegistry::new(MenuGame::Fallout3NV);
        registry.open("MessageMenu", MenuSurface::MenuXml { path: "menus\\message_menu.xml".into() });
        assert!(owns_input(&registry, "messagemenu"));
        assert!(!owns_input(&registry, "HUDMainMenu"));
    }
}
