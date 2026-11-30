//! Runtime traits and input for Oblivion's installed InventoryMenu and ContainerMenu.

use byroredux_core::ecs::{
    EntityId, World,
    components::{Inventory, InventoryIndex},
    resources::menu_registry::MenuGame,
};
use byroredux_menuxml::MenuRenderer;
use byroredux_native_ui::{InventoryItemView, InventorySnapshot};
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseWheelDelta, UiNamedKey};

use crate::inventory::{self, LootSelection};
use crate::menuxml_container::{CONTAINER_CODE, PendingTransfer, can_browse, source_title};
use crate::menuxml_document::MenuDocument;
use crate::menuxml_inventory::{INVENTORY_CODE, flag, item_action};

pub(crate) const CANVAS: (u32, u32) = (1600, 900);
const ROWS: usize = 6;
const GOLD: u32 = 0xF;
const ROW_PREFIX: &str = "OblivionItemRow";

#[derive(Clone, Copy)]
enum Action {
    Close,
    TakeAll,
    Item {
        index: u32,
        form: u32,
        count: u32,
        drop: bool,
        from_player: bool,
    },
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Category {
    #[default]
    All,
    Weapons,
    Apparel,
    Alchemy,
    Misc,
}

impl Category {
    const TABS: [Self; 5] = [
        Self::All,
        Self::Weapons,
        Self::Apparel,
        Self::Alchemy,
        Self::Misc,
    ];

    fn includes(self, item: &InventoryItemView) -> bool {
        let category = match item.category {
            "Weapon" | "Ammo" => Self::Weapons,
            "Armor" => Self::Apparel,
            "Aid" | "Ingredient" | "Apparatus" => Self::Alchemy,
            _ => Self::Misc,
        };
        self == Self::All || self == category
    }
}

#[derive(Default, PartialEq)]
struct Header {
    weight: f32,
    capacity: f32,
    armor: f32,
    gold: u32,
}

#[derive(Default)]
pub(crate) struct ItemsInput {
    source: Option<EntityId>,
    title: String,
    show_player: bool,
    tab: usize,
    selected: usize,
    offset: usize,
    items: Vec<InventoryItemView>,
    header: Header,
    dirty: bool,
    pending: Option<Action>,
}

fn row(slot: usize) -> String {
    format!("{ROW_PREFIX}{slot}")
}

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let prefix = if document.code == INVENTORY_CODE {
        "inv"
    } else {
        "cont"
    };
    let renderer = &mut document.renderer;
    renderer.set_default_font(1);
    for slot in 0..ROWS {
        renderer
            .instantiate_template(
                &format!("{prefix}_item_template"),
                &format!("{prefix}_pane"),
                &row(slot),
            )
            .map_err(|error| format!("{}: {error}", document.document))?;
        renderer.set_override(&row(slot), "visible", 0.0);
    }
    // Page the fixed set of runtime rows locally. The viewport and row
    // positions still come from the document.
    renderer.set_override(&format!("{prefix}_scroll_bar"), "visible", 0.0);
    // The XML group headings are positioned by the native inventory builder.
    // Category tabs select a flat list here, with the authored column labels.
    for group in [
        "weapon",
        "apparel",
        "apparatus",
        "potions",
        "ingr",
        "book",
        "keys",
        "stones",
        "misc",
    ] {
        renderer.set_override(&format!("{prefix}_{group}_header"), "visible", 0.0);
    }
    if document.code == CONTAINER_CODE {
        renderer.set_override("ContainerMenu", "user9", 0.0);
        renderer.set_override("cont_tab_layout", "depth", 9.0);
    } else {
        renderer.set_override("inv_tabs", "depth", 8.0);
        renderer.set_override("inv_p123_header_text", "visible", 0.0);
        renderer.set_override("inv_p4p5_header_text", "visible", 0.0);
    }
    document.oblivion_items = Some(ItemsInput {
        dirty: true,
        ..ItemsInput::default()
    });
    Ok(())
}

impl ItemsInput {
    fn reset_selection(&mut self) {
        self.selected = 0;
        self.offset = 0;
        self.items.clear();
        self.dirty = true;
    }

    fn select(&mut self, index: usize) {
        let next = index.min(self.items.len().saturating_sub(1));
        self.dirty |= next != self.selected;
        self.selected = next;
    }

    fn switch_side(&mut self, player: bool) {
        if self.source.is_some() && self.show_player != player {
            self.show_player = player;
            self.reset_selection();
        }
    }

    fn switch_tab(&mut self, tab: usize) {
        if tab < Category::TABS.len() && tab != self.tab {
            self.tab = tab;
            self.reset_selection();
        }
    }

    fn queue_item(&mut self, drop: bool) {
        if let Some(item) = self.items.get(self.selected) {
            self.pending.get_or_insert(Action::Item {
                index: item.index,
                form: item.form_id,
                count: item.count,
                drop,
                from_player: self.show_player,
            });
        }
    }

    fn activate(&mut self, name: &str) {
        match name {
            "cont_button_exit" => self.pending = Some(Action::Close),
            "cont_button_take_all" if !self.show_player => self.pending = Some(Action::TakeAll),
            "cont_icon_inv_off" => self.switch_side(true),
            "cont_icon_cont_off" => self.switch_side(false),
            _ => {
                if let Some(slot) = name
                    .strip_prefix(ROW_PREFIX)
                    .and_then(|slot| slot.parse::<usize>().ok())
                    && slot < ROWS
                {
                    self.select(self.offset + slot);
                    self.queue_item(false);
                } else if let Some(tab) = name
                    .strip_prefix("inv_tabs_p")
                    .or_else(|| {
                        name.strip_prefix("cont_p")
                            .and_then(|name| name.strip_suffix("_tab"))
                    })
                    .and_then(|tab| tab.parse::<usize>().ok())
                {
                    self.switch_tab(tab.saturating_sub(1));
                }
            }
        }
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        use UiLogicalKey::{Character, Named};
        use UiNamedKey::*;
        match event {
            UiInputEvent::KeyDown { key } => match key.logical_key {
                Named(Escape | Tab) => self.pending = Some(Action::Close),
                Named(ArrowUp) => self.select(self.selected.saturating_sub(1)),
                Named(ArrowDown) => self.select(self.selected + 1),
                Named(PageUp) => self.select(self.selected.saturating_sub(ROWS)),
                Named(PageDown) => self.select(self.selected + ROWS),
                Named(ArrowLeft) => self.switch_tab(self.tab.saturating_sub(1)),
                Named(ArrowRight) => self.switch_tab(self.tab + 1),
                Named(Enter) | Character('e' | 'E' | ' ') => self.queue_item(false),
                Character('r' | 'R') if self.source.is_none() => self.queue_item(true),
                Character('r' | 'R') if !self.show_player => self.pending = Some(Action::TakeAll),
                Character('q' | 'Q') if self.source.is_some() => {
                    self.switch_side(!self.show_player)
                }
                _ => return false,
            },
            UiInputEvent::MouseWheel { delta } => {
                let (UiMouseWheelDelta::Lines(y) | UiMouseWheelDelta::Pixels(y)) = *delta;
                if y != 0.0 {
                    self.select(
                        self.selected
                            .saturating_add_signed(if y > 0.0 { -1 } else { 1 }),
                    );
                }
            }
            UiInputEvent::FocusLost => renderer.cancel_pointer(),
            _ => {
                if !crate::menu_xml_input::route(renderer, event) {
                    return false;
                }
                for hit in renderer.take_activations() {
                    if let Some(name) = hit.name {
                        self.activate(&name);
                    }
                }
            }
        }
        true
    }
}

fn feed(document: &mut MenuDocument, snapshot: InventorySnapshot, header: Header, world: &World) {
    let Some(state) = document.oblivion_items.as_mut() else {
        return;
    };
    let category = Category::TABS[state.tab];
    let items: Vec<_> = snapshot
        .items
        .into_iter()
        .filter(|item| category.includes(item) && (state.source.is_some() || item.form_id != GOLD))
        .collect();
    if !state.dirty && state.items == items && state.header == header {
        return;
    }
    if state.items != items {
        document.renderer.cancel_pointer();
        state.selected = state.selected.min(items.len().saturating_sub(1));
        state.items = items;
    }
    state.header = header;
    state.dirty = false;
    state.offset = state
        .offset
        .min(state.selected)
        .max(state.selected.saturating_sub(ROWS - 1));
    let renderer = &mut document.renderer;
    let tab = (state.tab + 1) as f32;
    let len = state.items.len() as f32;
    let Header {
        weight,
        capacity,
        armor,
        gold,
    } = state.header;
    if state.source.is_some() {
        for (name, value) in [
            ("user0", tab),
            ("user5", len),
            ("user6", gold as f32),
            ("user7", flag(!state.show_player)),
            ("user13", weight.round()),
            ("user14", capacity.round()),
        ] {
            renderer.set_override("ContainerMenu", name, value);
        }
        let title = if state.show_player {
            world
                .try_resource::<byroredux_core::ui_labels::UiLabels>()
                .map_or_else(
                    || "Inventory".to_owned(),
                    |labels| labels.text("Inventory").to_string(),
                )
        } else {
            state.title.clone()
        };
        for tile in ["cont_p123_header_text", "cont_p4p5_header_text"] {
            renderer.set_override_str(tile, "string", &title);
        }
    } else {
        for (name, value) in [
            ("user0", tab),
            ("user5", len),
            ("user6", weight.round()),
            ("user7", capacity.round()),
            ("user8", armor.round()),
            ("user9", gold as f32),
        ] {
            renderer.set_override("InventoryMenu", name, value);
        }
    }

    let records = world.try_resource::<crate::components::LoadedCellIndex>();
    for slot in 0..ROWS {
        let index = state.offset + slot;
        let row = row(slot);
        let item = state.items.get(index);
        renderer.set_override(&row, "visible", flag(item.is_some()));
        renderer.set_override(&row, "listindex", slot as f32);
        let Some(item) = item else { continue };
        let cursor = if index == state.selected { "> " } else { "" };
        renderer.set_override_str(&row, "user1", &format!("{cursor}{}", item.name));
        renderer.set_override_str(&row, "user2", &item.value.to_string());
        renderer.set_override_str(&row, "user3", &format!("{:.1}", item.weight));
        renderer.set_override_str(&row, "user4", "");
        renderer.set_override_str(&row, "user5", "");
        let mut icon = String::new();
        if let Some(record) = records
            .as_ref()
            .and_then(|records| records.0.items.get(&item.form_id))
        {
            use byroredux_plugin::esm::records::ItemKind;
            if !record.common.icon_path.is_empty() {
                icon = format!("Textures\\{}", record.common.icon_path);
            }
            match record.kind {
                ItemKind::Weapon { damage, .. } => {
                    renderer.set_override_str(&row, "user4", &damage.to_string());
                }
                ItemKind::Armor {
                    armor_rating_x100, ..
                } => {
                    renderer.set_override_str(
                        &row,
                        "user4",
                        &format!("{:.1}", armor_rating_x100 as f32 / 100.0),
                    );
                }
                _ => {}
            }
        }
        renderer.set_override_str(&row, "user6", &icon);
        let count = if item.count > 1 {
            item.count.to_string()
        } else {
            String::new()
        };
        renderer.set_override_str(&row, "user7", &count);
        renderer.set_override(&row, "user10", flag(item.equipped));
        renderer.set_override(
            &row,
            "user14",
            flag(state.source.is_some() && !state.show_player),
        );
    }
    document.touch();
}

impl crate::App {
    pub(crate) fn open_oblivion_inventory(&mut self) -> bool {
        if !self.open_menu_document(MenuGame::Oblivion, INVENTORY_CODE, "inventory", prepare) {
            return false;
        }
        self.step_oblivion_items(INVENTORY_CODE);
        true
    }

    pub(crate) fn open_oblivion_container(&mut self, source: EntityId) {
        if !can_browse(&self.world, source) || self.menu_document_mut(CONTAINER_CODE).is_some() {
            return;
        }
        if !self.open_menu_document(MenuGame::Oblivion, CONTAINER_CODE, "container", prepare) {
            if let Some(player) = crate::systems::PlayerEntity::get(&self.world) {
                inventory::transfer_loot(&self.world, player, source, LootSelection::All);
            }
            return;
        }
        let title = source_title(&self.world, source);
        if let Some(state) = self
            .menu_document_mut(CONTAINER_CODE)
            .and_then(|document| document.oblivion_items.as_mut())
        {
            state.source = Some(source);
            state.title = title;
        }
        self.leave_open_dialogue();
        crate::barter::end_barter(&mut self.world);
        crate::crafting::end_crafting(&self.world);
        self.close_menu_document(INVENTORY_CODE);
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.release_world_input_for_ui();
        self.step_oblivion_items(CONTAINER_CODE);
    }

    pub(crate) fn step_oblivion_items(&mut self, code: u32) {
        let Some(state) = self
            .menu_document_mut(code)
            .and_then(|document| document.oblivion_items.as_mut())
        else {
            return;
        };
        let (source, show_player, action) = (state.source, state.show_player, state.pending.take());
        let player = crate::systems::PlayerEntity::get(&self.world);
        if matches!(action, Some(Action::Close))
            || player.is_none()
            || source.is_some_and(|source| !can_browse(&self.world, source))
        {
            if code == CONTAINER_CODE {
                self.close_container_document();
            } else {
                self.close_menu_document(code);
            }
            return;
        }
        let player = player.unwrap();
        let owner = source.filter(|_| !show_player).unwrap_or(player);
        if let Some(source) = source {
            if let Some((transfer, count)) = self.finish_item_quantity() {
                Self::transfer_container_stack(&self.world, player, source, transfer, count);
            }
            match action {
                Some(Action::TakeAll) => {
                    inventory::transfer_loot(&self.world, player, source, LootSelection::All);
                    self.close_container_document();
                    return;
                }
                Some(Action::Item {
                    index,
                    form,
                    count,
                    from_player,
                    ..
                }) => {
                    let index = InventoryIndex(index);
                    let from = if from_player { player } else { source };
                    let stack = self
                        .world
                        .get::<Inventory>(from)
                        .and_then(|inv| inv.get(index).copied())
                        .filter(|stack| stack.base_form_id == form && stack.count == count);
                    if let Some(stack) = stack {
                        let transfer = PendingTransfer::new(from_player, index, stack);
                        if from_player
                            && let Some(reason) =
                                inventory::fallout_item_transfer_restriction(&self.world, form)
                        {
                            crate::notifications::open_engine_message_box(&self.world, reason);
                        } else if stack.count > 1 && stack.instance.is_none() {
                            self.open_item_quantity(MenuGame::Oblivion, transfer);
                        } else {
                            Self::transfer_container_stack(
                                &self.world,
                                player,
                                source,
                                transfer,
                                stack.count,
                            );
                        }
                    }
                }
                _ => {}
            }
        } else if let Some(Action::Item {
            index, form, drop, ..
        }) = action
            && let Some(action) = inventory::snapshot_for(&self.world, player)
                .and_then(|snapshot| {
                    snapshot
                        .items
                        .into_iter()
                        .find(|item| item.index == index && item.form_id == form)
                })
                .and_then(|item| item_action(&item, drop))
        {
            inventory::apply_action(&mut self.world, action);
        }
        let snapshot = inventory::snapshot_for(&self.world, owner).unwrap_or_default();
        let encumbrance = self
            .world
            .try_resource::<crate::encumbrance::PlayerEncumbrance>()
            .map(|value| *value);
        let header = Header {
            weight: if owner == player {
                snapshot.total_weight
            } else {
                encumbrance.map_or(0.0, |value| value.weight)
            },
            capacity: encumbrance.map_or(0.0, |value| value.capacity),
            armor: if source.is_none() {
                crate::armor::totals(&self.world, player).displayed_rating
            } else {
                0.0
            },
            gold: self
                .world
                .get::<Inventory>(player)
                .map_or(0, |inv| inv.count_of(GOLD)),
        };
        if let Some(document) = self
            .ui
            .menu_documents
            .iter_mut()
            .find(|document| document.code == code)
        {
            feed(document, snapshot, header, &self.world);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_menuxml::Scalar;
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiMouseButton, UiPhysicalKey};

    fn open_document(code: u32, name: &str, path: &str) -> MenuDocument {
        let assets = crate::hud::HudAssets::open_in(
            crate::hud::HudGameProfile::oblivion(),
            &byroredux_plugin::esm::test_paths::oblivion_data_dir(),
        )
        .expect("Oblivion menu archives");
        MenuDocument::headless(code, name, path, assets, CANVAS)
    }

    fn key(document: &mut MenuDocument, logical_key: UiLogicalKey) {
        assert!(document.oblivion_items.as_mut().unwrap().route(
            &mut document.renderer,
            &UiInputEvent::KeyDown {
                key: UiKeyDescriptor {
                    logical_key,
                    physical_key: UiPhysicalKey::Unknown,
                    key_location: UiKeyLocation::Standard,
                },
            },
        ));
    }

    fn click(document: &mut MenuDocument, name: &str) {
        let tile = document.renderer.tile(name).unwrap();
        let target = document
            .renderer
            .hit_targets()
            .into_iter()
            .find(|hit| hit.tile == tile)
            .unwrap_or_else(|| panic!("{name} is a hit target"));
        let x = f64::from(target.rect.x + target.rect.w * 0.5);
        let y = f64::from(target.rect.y + target.rect.h * 0.5);
        assert_eq!(
            document
                .renderer
                .hit_test(x as f32, y as f32)
                .unwrap()
                .name
                .as_deref(),
            Some(name)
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
            document
                .oblivion_items
                .as_mut()
                .unwrap()
                .route(&mut document.renderer, &event);
        }
    }

    fn snapshot() -> InventorySnapshot {
        InventorySnapshot {
            total_weight: 6.0,
            items: [("Iron Sword", "Weapon"), ("Potion", "Aid")]
                .into_iter()
                .enumerate()
                .map(|(index, (name, category))| InventoryItemView {
                    index: index as u32 + 4,
                    form_id: index as u32 + 100,
                    name: name.into(),
                    category,
                    count: 2,
                    value: 9,
                    weight: 1.5,
                    equipped: false,
                    equippable: category == "Weapon",
                    consumable: category == "Aid",
                    readable: false,
                    either_hand: false,
                    in_left: false,
                    in_right: false,
                    details: String::new(),
                })
                .collect(),
        }
    }

    #[test]
    #[ignore = "needs Oblivion game data on disk"]
    fn installed_oblivion_item_documents_draw_and_route_controls() {
        let mut inventory = open_document(
            INVENTORY_CODE,
            "Inventory",
            "menus\\main\\inventory_menu.xml",
        );
        prepare(&mut inventory).unwrap();
        let mut world = World::new();
        feed(&mut inventory, snapshot(), Header::default(), &world);
        assert_eq!(
            inventory.renderer.value(&row(0), "user1"),
            Some(Scalar::Str("> Iron Sword".into()))
        );
        assert!(
            inventory
                .render()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] > 0)
                .count()
                > 5_000
        );
        key(&mut inventory, UiLogicalKey::Named(UiNamedKey::ArrowRight));
        feed(&mut inventory, snapshot(), Header::default(), &world);
        assert_eq!(
            inventory.renderer.value(&row(1), "visible"),
            Some(Scalar::Num(0.0))
        );
        click(&mut inventory, &row(0));
        assert!(matches!(
            inventory.oblivion_items.unwrap().pending,
            Some(Action::Item {
                index: 4,
                form: 100,
                drop: false,
                ..
            })
        ));

        let mut container = open_document(
            CONTAINER_CODE,
            "Container, Barter",
            "menus\\container_menu.xml",
        );
        prepare(&mut container).unwrap();
        container.oblivion_items.as_mut().unwrap().source = Some(world.spawn());
        feed(&mut container, snapshot(), Header::default(), &world);
        click(&mut container, "cont_icon_inv_off");
        feed(&mut container, snapshot(), Header::default(), &world);
        click(&mut container, &row(1));
        assert!(matches!(
            container.oblivion_items.unwrap().pending,
            Some(Action::Item {
                index: 5,
                form: 101,
                count: 2,
                from_player: true,
                ..
            })
        ));
    }
}
