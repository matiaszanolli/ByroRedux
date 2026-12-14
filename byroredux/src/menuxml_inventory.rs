//! Feed the Fallout inventory document from the canonical player inventory.

use byroredux_menuxml::{MenuRenderer, TileHit};
use byroredux_native_ui::{InventoryAction, InventoryItemView, InventorySnapshot};
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiNamedKey};

use crate::menu_xml_input::{ListCursor, wheel_step};
use crate::menuxml_document::{MenuDocument, MenuState};

pub(crate) const INVENTORY_CODE: u32 = 1002;
/// Pip-Boy canvas from the installed menus/globals.xml.
pub(crate) const CANVAS: (u32, u32) = (1024, 768);
const LIST: &str = "IM_InventoryList";
const ROWS: usize = 8;
const TABLINE: &str = "IM_Tabline";
const CATEGORIES: [&str; 6] = ["All", "Weapons", "Apparel", "Aid", "Misc", "Ammo"];
const TAB_WIDTH: f32 = 115.0;
const ROW_HEIGHT: f32 = 57.0;
const USE: &str = "IM_EquipButton";
const DROP: &str = "IM_DropButton";
const CLOSE: &str = "IM_CancelButton";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Close,
    Item {
        index: u32,
        form_id: u32,
        drop: bool,
    },
}

#[derive(Default)]
pub(crate) struct InventoryInput {
    snapshot: InventorySnapshot,
    category: usize,
    pending_category: Option<usize>,
    cursor: ListCursor,
    dirty: bool,
    pending: Option<Action>,
}

fn row(slot: usize) -> String {
    format!("InventoryRow{slot}")
}

fn tab(index: usize) -> String {
    format!("InventoryTab{index}")
}

fn item_in_category(item: &InventoryItemView, category: usize) -> bool {
    let group = match item.category {
        "Weapon" => 1,
        "Armor" => 2,
        "Aid" => 3,
        "Ammo" => 5,
        _ => 4,
    };
    category == 0 || category == group
}

fn slot(hit: &TileHit) -> Option<usize> {
    hit.name
        .as_deref()?
        .strip_prefix("InventoryRow")?
        .parse()
        .ok()
}

pub(crate) fn flag(on: bool) -> f32 {
    if on { 2.0 } else { 0.0 }
}

pub(crate) fn button(renderer: &mut MenuRenderer, name: &str, label: &str, y: f32, visible: bool) {
    renderer.set_override_str(name, "string", label);
    renderer.set_override(name, "_y", y);
    renderer.set_override(name, "visible", flag(visible));
    renderer.set_override(name, "target", flag(visible));
}

pub(crate) fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for name in [
        LIST,
        "IM_Headline_Title",
        "IM_ItemInfoRect",
        USE,
        DROP,
        CLOSE,
    ] {
        if renderer.tile(name).is_none() {
            return Err(format!("{} is missing {name}", document.document));
        }
    }
    for index in 0..ROWS {
        renderer
            .instantiate_template("IM_InventoryListTemplate", LIST, &row(index))
            .map_err(|error| format!("{}: {error}", document.document))?;
    }
    for (index, label) in CATEGORIES.iter().enumerate() {
        let name = tab(index);
        renderer
            .instantiate_template("TabButtonTemplate", TABLINE, &name)
            .map_err(|error| format!("{}: {error}", document.document))?;
        renderer.set_override_str(&name, "string", label);
        renderer.set_override(&name, "listindex", index as f32);
        renderer.set_override(&name, "_fixedwidth", TAB_WIDTH);
        renderer.set_override(&name, "_x", 22.0 + index as f32 * 139.0);
        renderer.set_override(&name, "target", 2.0);
    }
    renderer.set_override(TABLINE, "_ButtonCount", CATEGORIES.len() as f32);
    renderer.set_override(TABLINE, "_LeftLineLength", 24.0);
    for tile in [
        "IM_HotKeyWheel",
        "IM_HotkeyButton",
        "IM_ModButton",
        "IM_RepairButton",
        "IM_EquipItemMarker",
        "IM_Headline_PlayerDRInfo",
        "IM_Headline_PlayerDTInfo",
        "IM_Headline_PlayerHPInfo",
        "IM_Headline_PlayerCapsInfo",
        "IM_StrReq",
    ] {
        renderer.set_override(tile, "visible", 0.0);
    }
    renderer.set_override(LIST, "target", 0.0);
    renderer.set_override(LIST, "_scroll_delta", ROW_HEIGHT);
    renderer.set_override(LIST, "_selected_height", ROW_HEIGHT);
    renderer.set_override(LIST, "_scrollbar_vis", 0.0);
    renderer.set_override_str("IM_Headline_Title", "string", "Items");
    renderer.set_override_str("IM_Headline_PlayerWGInfo", "_Title", "WG");
    renderer.set_override_str("WeightInfo", "_Title", "WG");
    renderer.set_override_str("ValueInfo", "_Title", "VAL");
    renderer.set_override_str("EffectsInfo", "_Title", "");
    renderer.set_override_str(CLOSE, "_PCButtonText", "");
    button(renderer, CLOSE, "Close", 0.0, true);
    document.state = MenuState::FalloutInventory(InventoryInput {
        dirty: true,
        ..Default::default()
    });
    Ok(())
}

pub(crate) fn feed(document: &mut MenuDocument, mut snapshot: InventorySnapshot) {
    let Some(state) = document.state.fallout_inventory_mut() else {
        return;
    };
    if let Some(category) = state.pending_category.take()
        && category != state.category
    {
        state.category = category;
        state.cursor = ListCursor::default();
        state.snapshot.items.clear();
        state.dirty = true;
        document.renderer.cancel_pointer();
    }
    snapshot
        .items
        .retain(|item| item_in_category(item, state.category));
    if !state.dirty && state.snapshot == snapshot {
        return;
    }
    let renderer = &mut document.renderer;
    renderer.set_override(TABLINE, "_CurrentTab", state.category as f32);
    // Re-find the selected stack after another system changes or sorts the inventory.
    if state.snapshot != snapshot {
        if let Some(selected) = state.snapshot.items.get(state.cursor.selected)
            && let Some(index) = snapshot
                .items
                .iter()
                .position(|item| item.index == selected.index && item.form_id == selected.form_id)
        {
            state.cursor.selected = index;
        }
        state.snapshot = snapshot;
        renderer.cancel_pointer();
    }
    state.dirty = false;
    state.cursor.clamp(state.snapshot.items.len(), ROWS);

    for index in 0..ROWS {
        let name = row(index);
        let item = state.snapshot.items.get(state.cursor.offset + index);
        renderer.set_override(&name, "visible", flag(item.is_some()));
        renderer.set_override(
            &name,
            "listindex",
            if item.is_some() { index as f32 } else { -1.0 },
        );
        renderer.set_override(&name, "y", index as f32 * ROW_HEIGHT);
        renderer.set_override(&name, "locus", 2.0);
        renderer.set_override(&name, "width", 360.0);
        renderer.set_override(&name, "height", ROW_HEIGHT);
        if let Some(item) = item {
            let cursor = if state.cursor.offset + index == state.cursor.selected {
                "> "
            } else {
                "  "
            };
            let marker = if item.equipped { "* " } else { "" };
            let suffix = if item.count > 1 {
                format!(" ({})", item.count)
            } else {
                String::new()
            };
            renderer.set_override_str(
                &name,
                "string",
                &format!("{cursor}{marker}{}{suffix}", item.name),
            );
        }
    }
    renderer.set_override(
        "lb_highlight_box",
        "visible",
        flag(!state.snapshot.items.is_empty()),
    );
    renderer.set_override(
        LIST,
        "_highlight_y",
        (state.cursor.selected - state.cursor.offset) as f32 * ROW_HEIGHT,
    );
    renderer.set_override_str(
        "IM_Headline_PlayerWGInfo",
        "_Value",
        &format!("{:.1}", state.snapshot.total_weight),
    );
    let selected = state.snapshot.items.get(state.cursor.selected);
    renderer.set_override("IM_ItemInfoRect", "visible", flag(selected.is_some()));
    if let Some(item) = selected {
        for (tile, value) in [
            ("WeightInfo", format!("{:.1}", item.weight)),
            ("ValueInfo", item.value.to_string()),
            ("EffectsInfo", item.details.clone()),
        ] {
            renderer.set_override(tile, "visible", flag(!value.is_empty()));
            renderer.set_override_str(tile, "_Value", &value);
        }
    }
    let use_label = selected.and_then(use_label);
    button(
        renderer,
        USE,
        use_label.unwrap_or(""),
        47.0,
        use_label.is_some(),
    );
    button(
        renderer,
        DROP,
        "Drop",
        94.0,
        selected.is_some_and(|item| !item.equipped),
    );
    document.touch();
}

fn use_label(item: &InventoryItemView) -> Option<&'static str> {
    if item.consumable {
        Some("Use")
    } else if item.equippable {
        Some(if item.equipped { "Unequip" } else { "Equip" })
    } else {
        None
    }
}

pub(crate) fn item_action(item: &InventoryItemView, drop: bool) -> Option<InventoryAction> {
    let InventoryItemView { index, form_id, .. } = *item;
    if drop {
        (!item.equipped).then_some(InventoryAction::Drop { index, form_id })
    } else if item.consumable {
        Some(InventoryAction::Consume { index, form_id })
    } else {
        item.equippable
            .then_some(InventoryAction::ToggleEquip { index })
    }
}

impl InventoryInput {
    fn select(&mut self, index: usize) {
        let count = self.snapshot.items.len();
        // A click on a row below the last item selects nothing.
        if index < count {
            self.dirty |= self.cursor.select(index, count);
        }
    }

    fn step(&mut self, delta: isize) {
        self.dirty |= self.cursor.step(delta, self.snapshot.items.len());
    }

    fn step_category(&mut self, delta: isize) {
        let current = self.pending_category.unwrap_or(self.category);
        self.pending_category = Some(
            current
                .saturating_add_signed(delta)
                .min(CATEGORIES.len() - 1),
        );
    }

    fn queue_item(&mut self, drop: bool) {
        if self
            .pending_category
            .is_none_or(|category| category == self.category)
            && let Some(item) = self.snapshot.items.get(self.cursor.selected)
            && item_action(item, drop).is_some()
            && self.pending.is_none()
        {
            self.pending = Some(Action::Item {
                index: item.index,
                form_id: item.form_id,
                drop,
            });
        }
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        match event {
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::Escape | UiNamedKey::Tab) => {
                    self.pending = Some(Action::Close)
                }
                UiLogicalKey::Named(UiNamedKey::ArrowLeft) => self.step_category(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowRight) => self.step_category(1),
                UiLogicalKey::Named(UiNamedKey::ArrowDown) => self.step(1),
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => self.step(-1),
                UiLogicalKey::Named(UiNamedKey::PageDown) => self.step(ROWS as isize),
                UiLogicalKey::Named(UiNamedKey::PageUp) => self.step(-(ROWS as isize)),
                UiLogicalKey::Named(UiNamedKey::Enter) | UiLogicalKey::Character(' ') => {
                    self.queue_item(false)
                }
                _ => return false,
            },
            UiInputEvent::MouseWheel { delta } => {
                if let Some(step) = wheel_step(*delta) {
                    self.step(step.into());
                }
            }
            UiInputEvent::FocusLost => renderer.cancel_pointer(),
            UiInputEvent::MouseMove { .. } => return false,
            _ => {
                if !crate::menu_xml_input::route(renderer, event) {
                    return false;
                }
                for hit in renderer.take_activations() {
                    match hit.name.as_deref() {
                        Some(CLOSE) => self.pending = Some(Action::Close),
                        Some(USE) => self.queue_item(false),
                        Some(DROP) => self.queue_item(true),
                        _ => {
                            if let Some(index) = slot(&hit).filter(|index| *index < ROWS) {
                                self.select(self.cursor.offset + index);
                            } else if let Some(category) = hit
                                .name
                                .as_deref()
                                .and_then(|name| name.strip_prefix("InventoryTab"))
                                .and_then(|index| index.parse::<usize>().ok())
                                .filter(|&index| index < CATEGORIES.len())
                            {
                                self.pending_category = Some(category);
                            }
                        }
                    }
                }
            }
        }
        true
    }
}

impl crate::App {
    pub(crate) fn open_fallout_inventory(&mut self) -> bool {
        self.open_menu_document(
            byroredux_core::ecs::resources::menu_registry::MenuGame::Fallout3NV,
            INVENTORY_CODE,
            "inventory",
            prepare,
        )
    }

    pub(crate) fn step_fallout_inventory(&mut self) {
        let Some(document) = self.menu_document_mut(INVENTORY_CODE) else {
            return;
        };
        let action = document
            .state
            .fallout_inventory_mut()
            .map(|state| state.pending.take());
        let Some(action) = action else { return };
        if matches!(action, Some(Action::Close)) {
            self.close_menu_document(INVENTORY_CODE);
            return;
        }
        let Some(mut snapshot) = crate::inventory::snapshot(&self.world) else {
            self.close_menu_document(INVENTORY_CODE);
            return;
        };
        if let Some(Action::Item {
            index,
            form_id,
            drop,
        }) = action
            && let Some(item) = snapshot
                .items
                .iter()
                .find(|item| item.index == index && item.form_id == form_id)
            && let Some(action) = item_action(item, drop)
        {
            crate::inventory::apply_action(&mut self.world, action);
            snapshot = crate::inventory::snapshot(&self.world).unwrap_or_default();
        }
        if let Some(document) = self.menu_document_mut(INVENTORY_CODE) {
            feed(document, snapshot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::World;
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiMouseButton, UiPhysicalKey};

    fn archive_inventory(profile: crate::hud::HudGameProfile, data: std::path::PathBuf) {
        let assets =
            crate::hud::HudAssets::open_in(profile, &data).expect("installed menu archives");
        let mut document = MenuDocument::headless(
            INVENTORY_CODE,
            "InventoryMenu",
            "menus\\main\\inventory_menu.xml",
            assets,
            CANVAS,
        );
        prepare(&mut document).expect("inventory list template");
        let snapshot = InventorySnapshot {
            total_weight: 2.5,
            items: vec![item("Pistol", 31, true), item("Stimpak", 38, false)],
        };
        feed(&mut document, snapshot.clone());
        assert_eq!(
            document.renderer.value(&row(0), "string"),
            Some(byroredux_menuxml::Scalar::Str("> Pistol".into())),
        );
        assert_eq!(
            document.renderer.value("ValueInfo", "_Value"),
            Some(byroredux_menuxml::Scalar::Str("100".into()))
        );
        let key = |document: &mut MenuDocument, logical_key| {
            let state = document.state.fallout_inventory_mut().unwrap();
            state.route(
                &mut document.renderer,
                &UiInputEvent::KeyDown {
                    key: UiKeyDescriptor {
                        logical_key: UiLogicalKey::Named(logical_key),
                        physical_key: UiPhysicalKey::Unknown,
                        key_location: UiKeyLocation::Standard,
                    },
                },
            );
            state.pending.take()
        };
        assert_eq!(
            key(&mut document, UiNamedKey::Enter),
            Some(Action::Item {
                index: 31,
                form_id: 31,
                drop: false
            })
        );
        let tile = document.renderer.tile(&row(1)).unwrap();
        document.renderer.set_game_settings_resolver(Box::new(|name: &str| {
            World::new()
                .try_resource::<crate::components::LoadedCellIndex>()
                .and_then(|index| index.game_setting_string(name).map(|s| s.to_string()))
        }));
        let hit = document
            .renderer
            .hit_targets()
            .into_iter()
            .find(|target| target.tile == tile)
            .unwrap();
        let x = f64::from(hit.rect.x + 50.0);
        let y = f64::from(hit.rect.y + 30.0);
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
            document
                .state
                .fallout_inventory_mut()
                .unwrap()
                .route(&mut document.renderer, &event);
        }
        feed(&mut document, snapshot.clone());
        assert_eq!(
            key(&mut document, UiNamedKey::Enter),
            Some(Action::Item {
                index: 38,
                form_id: 38,
                drop: false
            })
        );
        assert_eq!(key(&mut document, UiNamedKey::ArrowRight), None);
        feed(&mut document, snapshot);
        assert_eq!(
            document.renderer.value(TABLINE, "_CurrentTab"),
            Some(byroredux_menuxml::Scalar::Num(1.0))
        );
        assert_eq!(
            key(&mut document, UiNamedKey::Enter),
            Some(Action::Item {
                index: 31,
                form_id: 31,
                drop: false
            })
        );
        assert_eq!(key(&mut document, UiNamedKey::Escape), Some(Action::Close));
        assert!(
            document
                .render()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] > 0)
                .count()
                > 1000
        );
    }

    fn item(name: &str, id: u32, equippable: bool) -> InventoryItemView {
        InventoryItemView {
            index: id,
            form_id: id,
            name: name.into(),
            category: if equippable { "Weapon" } else { "Aid" },
            details: String::new(),
            count: 1,
            value: 100,
            weight: 1.25,
            equipped: false,
            equippable,
            consumable: !equippable,
            readable: false,
            either_hand: false,
            in_left: false,
            in_right: false,
        }
    }

    #[test]
    #[ignore = "needs Fallout New Vegas game data on disk"]
    fn installed_fnv_inventory_document_routes_items() {
        archive_inventory(
            crate::hud::HudGameProfile::fallout_nv(),
            byroredux_plugin::esm::test_paths::fnv_data_dir(),
        );
    }

    #[test]
    #[ignore = "needs Fallout 3 game data on disk"]
    fn installed_fo3_inventory_document_routes_items() {
        archive_inventory(
            crate::hud::HudGameProfile::fallout3(),
            byroredux_plugin::esm::test_paths::fo3_data_dir(),
        );
    }
}
