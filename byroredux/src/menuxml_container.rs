//! The Fallout 3 and New Vegas container documents, backed by the loot transfer path.

use byroredux_core::ecs::{
    EntityId, World,
    components::{Inventory, InventoryIndex, ItemStack, Locked},
};
use byroredux_menuxml::MenuRenderer;
use byroredux_native_ui::{InventoryItemView, InventorySnapshot};
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseWheelDelta, UiNamedKey};

use crate::inventory::{self, LootSelection};
use crate::menuxml_document::MenuDocument;
use crate::menuxml_inventory::{button, flag};

pub(crate) const CONTAINER_CODE: u32 = 1008;
pub(crate) const CANVAS: (u32, u32) = (1280, 900);
const TAKE_ALL: &str = "CM_TakeAllButton";
const CLOSE: &str = "CM_ExitButton";
const ROW_HEIGHT: f32 = 60.0;
const ROWS: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    Player,
    #[default]
    Source,
}

impl Side {
    const ALL: [Self; 2] = [Self::Player, Self::Source];

    fn list(self) -> &'static str {
        match self {
            Self::Player => "CM_Items_InventoryList",
            Self::Source => "CM_Container_InventoryList",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Player => "ContainerPlayerRow",
            Self::Source => "ContainerSourceRow",
        }
    }

    fn row(self, slot: usize) -> String {
        format!("{}{slot}", self.prefix())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Transfer {
        side: Side,
        index: u32,
        form_id: u32,
        displayed_count: u32,
    },
    TakeAll,
    Close,
}

#[derive(Clone, Copy)]
pub(crate) struct PendingTransfer {
    side: Side,
    index: InventoryIndex,
    pub(crate) stack: ItemStack,
}

impl PendingTransfer {
    pub(crate) fn new(from_player: bool, index: InventoryIndex, stack: ItemStack) -> Self {
        let side = if from_player {
            Side::Player
        } else {
            Side::Source
        };
        Self { side, index, stack }
    }
}

#[derive(Default)]
struct Pane {
    items: Vec<InventoryItemView>,
    selected: usize,
    offset: usize,
}

impl Pane {
    fn replace(&mut self, items: Vec<InventoryItemView>) {
        if let Some(item) = self.items.get(self.selected)
            && let Some(index) = items
                .iter()
                .position(|entry| entry.index == item.index && entry.form_id == item.form_id)
        {
            self.selected = index;
        }
        self.items = items;
        self.ensure_visible();
    }

    fn ensure_visible(&mut self) {
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        self.offset = self.offset.min(self.items.len().saturating_sub(ROWS));
        self.offset = self
            .offset
            .min(self.selected)
            .max(self.selected.saturating_sub(ROWS - 1));
    }

    fn feed(&self, renderer: &mut MenuRenderer, side: Side, active: bool) {
        for slot in 0..ROWS {
            let row = side.row(slot);
            let absolute = self.offset + slot;
            let item = self.items.get(absolute);
            renderer.set_override(&row, "visible", flag(item.is_some()));
            renderer.set_override(
                &row,
                "listindex",
                if item.is_some() { slot as f32 } else { -1.0 },
            );
            if let Some(item) = item {
                let selected = if active && absolute == self.selected {
                    "> "
                } else {
                    "  "
                };
                let equipped = if item.equipped { "* " } else { "" };
                let count = if item.count > 1 {
                    format!(" ({})", item.count)
                } else {
                    String::new()
                };
                renderer.set_override_str(
                    &row,
                    "string",
                    &format!("{selected}{equipped}{}{count}", item.name),
                );
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ContainerInput {
    entity: Option<EntityId>,
    title: String,
    active: Side,
    player: Pane,
    source: Pane,
    pending: Option<Action>,
    dirty: bool,
}

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for name in [
        Side::Player.list(),
        Side::Source.list(),
        "CM_ContainerTitle",
        TAKE_ALL,
        CLOSE,
    ] {
        if renderer.tile(name).is_none() {
            return Err(format!("{} is missing {name}", document.document));
        }
    }
    // The document leaves the template's text empty for native code to fill.
    // The binding follows each clone's own row string through the parent.
    if !renderer.copy_parent_trait("ListItemText", "string") {
        return Err(format!(
            "{} is missing its list item text",
            document.document
        ));
    }
    for side in Side::ALL {
        renderer.set_override(side.list(), "target", 0.0);
        renderer.set_override(side.list(), "_scrollbar_vis", 0.0);
        for slot in 0..ROWS {
            let row = side.row(slot);
            renderer
                .instantiate_template("CM_list_template", side.list(), &row)
                .map_err(|error| format!("{}: {error}", document.document))?;
            for (name, value) in [
                ("y", slot as f32 * ROW_HEIGHT),
                ("locus", 2.0),
                ("width", 420.0),
                ("height", ROW_HEIGHT),
                ("target", 2.0),
            ] {
                renderer.set_override(&row, name, value);
            }
        }
    }
    for name in [
        "CM_Subtitle",
        "CM_Items_CapsLabel",
        "CM_Items_LeftFilterArrow",
        "CM_Items_RightFilterArrow",
        "CM_Container_LeftFilterArrow",
        "CM_Container_RightFilterArrow",
        "lb_highlight_box",
        "CM_Items_TitleButton",
        "CM_Container_TitleButton",
    ] {
        renderer.set_override(name, "visible", 0.0);
    }
    renderer.set_override_str("CM_ItemsTitle", "string", "Items");
    renderer.set_override("CM_ItemsTitle", "target", 0.0);
    renderer.set_override("CM_ContainerTitle", "target", 0.0);
    renderer.set_override_str(TAKE_ALL, "_PCButtonText", "");
    renderer.set_override_str(CLOSE, "_PCButtonText", "");
    renderer.set_override_str("WeightInfo", "_Title", "WG");
    renderer.set_override_str("ValueInfo", "_Title", "VAL");
    button(renderer, CLOSE, "Exit", 45.0, true);
    document.fallout_container = Some(ContainerInput {
        dirty: true,
        ..Default::default()
    });
    Ok(())
}

fn feed(document: &mut MenuDocument, player: InventorySnapshot, source: InventorySnapshot) {
    let Some(state) = document.fallout_container.as_mut() else {
        return;
    };
    if !state.dirty && state.player.items == player.items && state.source.items == source.items {
        return;
    }
    state.player.replace(player.items);
    state.source.replace(source.items);
    state.dirty = false;
    let renderer = &mut document.renderer;
    let title = if state.source.items.is_empty() {
        format!("{} (Empty)", state.title)
    } else {
        state.title.clone()
    };
    renderer.set_override_str("CM_ContainerTitle", "string", &title);
    state
        .player
        .feed(renderer, Side::Player, state.active == Side::Player);
    state
        .source
        .feed(renderer, Side::Source, state.active == Side::Source);
    button(
        renderer,
        TAKE_ALL,
        "Take all",
        0.0,
        !state.source.items.is_empty(),
    );
    let pane = state.active_pane();
    let item = pane.items.get(pane.selected);
    renderer.set_override("CM_ItemData", "visible", flag(item.is_some()));
    if let Some(item) = item {
        for (tile, value) in [
            ("WeightInfo", format!("{:.1}", item.weight)),
            ("ValueInfo", item.value.to_string()),
        ] {
            renderer.set_override(tile, "visible", 2.0);
            renderer.set_override_str(tile, "_Value", &value);
        }
    }
    document.touch();
}

impl ContainerInput {
    fn active_pane(&mut self) -> &mut Pane {
        match self.active {
            Side::Player => &mut self.player,
            Side::Source => &mut self.source,
        }
    }

    fn step(&mut self, delta: isize) {
        let pane = self.active_pane();
        let before = pane.selected;
        // The visible row bindings remain stable until the next feed.
        pane.selected = pane
            .selected
            .saturating_add_signed(delta)
            .min(pane.items.len().saturating_sub(1));
        self.dirty |= pane.selected != before;
    }

    fn transfer_selected(&mut self) {
        let side = self.active;
        let pane = self.active_pane();
        let Some(item) = pane.items.get(pane.selected) else {
            return;
        };
        let action = Action::Transfer {
            side,
            index: item.index,
            form_id: item.form_id,
            displayed_count: item.count,
        };
        self.pending.get_or_insert(action);
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        match event {
            UiInputEvent::FocusLost => renderer.cancel_pointer(),
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::Escape | UiNamedKey::Tab)
                | UiLogicalKey::Character('e' | 'E') => self.pending = Some(Action::Close),
                UiLogicalKey::Character('a' | 'A') => {
                    self.pending.get_or_insert(Action::TakeAll);
                }
                UiLogicalKey::Named(UiNamedKey::Enter) => self.transfer_selected(),
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => self.step(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowDown) => self.step(1),
                UiLogicalKey::Named(UiNamedKey::ArrowLeft) => {
                    self.active = Side::Player;
                    self.dirty = true;
                }
                UiLogicalKey::Named(UiNamedKey::ArrowRight) => {
                    self.active = Side::Source;
                    self.dirty = true;
                }
                _ => return false,
            },
            UiInputEvent::MouseWheel { delta } => {
                let (UiMouseWheelDelta::Lines(y) | UiMouseWheelDelta::Pixels(y)) = *delta;
                if y != 0.0 {
                    self.step(if y > 0.0 { -1 } else { 1 });
                }
            }
            UiInputEvent::MouseMove { .. } => return false,
            _ => {
                if !crate::menu_xml_input::route(renderer, event) {
                    return false;
                }
                for hit in renderer.take_activations() {
                    let Some(name) = hit.name.as_deref() else {
                        continue;
                    };
                    match name {
                        CLOSE => self.pending = Some(Action::Close),
                        TAKE_ALL => {
                            self.pending.get_or_insert(Action::TakeAll);
                        }
                        _ => {
                            for side in Side::ALL {
                                if let Some(slot) = name
                                    .strip_prefix(side.prefix())
                                    .and_then(|n| n.parse::<usize>().ok())
                                    .filter(|slot| *slot < ROWS)
                                {
                                    self.active = side;
                                    let pane = self.active_pane();
                                    pane.selected = pane.offset + slot;
                                    self.dirty = true;
                                    self.transfer_selected();
                                }
                            }
                        }
                    }
                }
            }
        }
        true
    }
}

pub(crate) fn can_browse(world: &World, entity: EntityId) -> bool {
    crate::systems::player_can_act(world)
        && inventory::is_loot_source(world, entity)
        && world.get::<Inventory>(entity).is_some()
        && world.get::<Locked>(entity).is_none()
        && !byroredux_scripting::default_activation_blocked(world, entity)
}

pub(crate) fn source_title(world: &World, source: EntityId) -> String {
    crate::commands::shared::resolve_entity_name(world, source)
        .filter(|name| !name.is_empty())
        .or_else(|| {
            let base = world
                .get::<byroredux_scripting::SceneAliasCandidate>(source)?
                .base_form_id;
            let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
            let name = &index.0.containers.get(&base)?.full_name;
            (!name.is_empty()).then(|| name.clone())
        })
        .unwrap_or_else(|| "Container".into())
}

impl crate::App {
    pub(crate) fn open_fallout_container(&mut self, source: EntityId) {
        if !inventory::uses_container_browser(&self.world)
            || !can_browse(&self.world, source)
            || self.menu_document_mut(CONTAINER_CODE).is_some()
        {
            return;
        }
        if !self.open_menu_document(
            byroredux_core::ecs::resources::menu_registry::MenuGame::Fallout3NV,
            CONTAINER_CODE,
            "container",
            prepare,
        ) {
            if let Some(player) = crate::systems::PlayerEntity::get(&self.world) {
                inventory::transfer_loot(&self.world, player, source, LootSelection::All);
            }
            return;
        }
        let title = source_title(&self.world, source);
        if let Some(state) = self
            .menu_document_mut(CONTAINER_CODE)
            .and_then(|doc| doc.fallout_container.as_mut())
        {
            state.entity = Some(source);
            state.title = title;
        }
        self.leave_open_dialogue();
        crate::barter::end_barter(&mut self.world);
        crate::crafting::end_crafting(&self.world);
        self.close_menu_document(crate::menuxml_inventory::INVENTORY_CODE);
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.release_world_input_for_ui();
        self.step_fallout_container();
    }

    pub(crate) fn step_fallout_container(&mut self) {
        let Some(state) = self
            .menu_document_mut(CONTAINER_CODE)
            .and_then(|doc| doc.fallout_container.as_mut())
        else {
            return;
        };
        let action = state.pending.take();
        let Some(source) = state.entity else { return };
        let player = crate::systems::PlayerEntity::get(&self.world);
        if matches!(action, Some(Action::Close))
            || player.is_none()
            || !can_browse(&self.world, source)
        {
            self.close_container_document();
            return;
        }
        let player = player.expect("validated while container was open");
        if let Some((transfer, count)) = self.finish_item_quantity() {
            Self::transfer_container_stack(&self.world, player, source, transfer, count);
        } else {
            match action {
                Some(Action::TakeAll) => {
                    inventory::transfer_loot(&self.world, player, source, LootSelection::All);
                    self.close_container_document();
                    return;
                }
                Some(Action::Transfer {
                    side,
                    index,
                    form_id,
                    displayed_count,
                }) => {
                    let index = InventoryIndex(index);
                    let from = if side == Side::Player { player } else { source };
                    let stack = self
                        .world
                        .get::<Inventory>(from)
                        .and_then(|inventory| inventory.get(index).copied())
                        .filter(|stack| {
                            stack.base_form_id == form_id && stack.count == displayed_count
                        });
                    if let Some(stack) = stack {
                        let transfer = PendingTransfer { side, index, stack };
                        if side == Side::Player
                            && let Some(reason) = inventory::fallout_item_transfer_restriction(
                                &self.world,
                                stack.base_form_id,
                            )
                        {
                            crate::notifications::open_engine_message_box(&self.world, reason);
                        } else if stack.count > 1 && stack.instance.is_none() {
                            self.open_item_quantity(
                                byroredux_core::ecs::resources::menu_registry::MenuGame::Fallout3NV,
                                transfer,
                            );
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
        }
        let player = inventory::snapshot_for(&self.world, player).unwrap_or_default();
        let source = inventory::snapshot_for(&self.world, source).unwrap_or_default();
        if let Some(document) = self.menu_document_mut(CONTAINER_CODE) {
            feed(document, player, source);
        }
    }

    pub(crate) fn transfer_container_stack(
        world: &World,
        player: EntityId,
        source: EntityId,
        transfer: PendingTransfer,
        count: u32,
    ) {
        let PendingTransfer { side, index, stack } = transfer;
        let moved = match side {
            Side::Player => {
                inventory::deposit_stack(world, player, source, index, stack, count).is_some()
            }
            Side::Source => inventory::transfer_loot(
                world,
                player,
                source,
                LootSelection::Amount {
                    index,
                    expected: stack,
                    count,
                },
            )
            .is_some(),
        };
        if !moved {
            crate::notifications::open_engine_message_box(
                world,
                "That stack is no longer available.",
            );
        }
    }

    pub(crate) fn close_container_document(&mut self) {
        self.close_menu_document(crate::menuxml_quantity::QUANTITY_CODE);
        self.close_menu_document(CONTAINER_CODE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_ui::UiMouseButton;

    fn item(name: &str, id: u32) -> InventoryItemView {
        InventoryItemView {
            index: id,
            form_id: id,
            name: name.into(),
            category: "Misc",
            details: String::new(),
            count: 3,
            value: 12,
            weight: 1.0,
            equipped: false,
            equippable: false,
            consumable: false,
            readable: false,
            either_hand: false,
            in_left: false,
            in_right: false,
        }
    }

    fn archive_container(profile: crate::hud::HudGameProfile, path: std::path::PathBuf) {
        let assets =
            crate::hud::HudAssets::open_in(profile, &path).expect("installed container archives");
        let mut document = MenuDocument::headless(
            CONTAINER_CODE,
            "ContainerMenu",
            "menus\\container_menu.xml",
            assets,
            CANVAS,
        );
        prepare(&mut document).expect("both authored inventories exist");
        document.fallout_container.as_mut().unwrap().title = "Desk".into();
        feed(
            &mut document,
            InventorySnapshot {
                items: vec![item("Bobby pin", 20)],
                total_weight: 3.0,
            },
            InventorySnapshot {
                items: vec![item("Caps", 100), item("Sunset Sarsaparilla", 101)],
                total_weight: 6.0,
            },
        );
        let click = |document: &mut MenuDocument, name: &str| {
            let tile = document.renderer.tile(name).unwrap();
            let target = document
                .renderer
                .hit_targets()
                .into_iter()
                .find(|hit| hit.tile == tile)
                .unwrap_or_else(|| panic!("{name} takes input"));
            let x = f64::from(target.rect.x + target.rect.w * 0.5);
            let y = f64::from(target.rect.y + target.rect.h * 0.5);
            let state = document.fallout_container.as_mut().unwrap();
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
                state.route(&mut document.renderer, &event);
            }
            state.pending.take()
        };
        assert_eq!(
            click(&mut document, &Side::Player.row(0)),
            Some(Action::Transfer {
                side: Side::Player,
                index: 20,
                form_id: 20,
                displayed_count: 3,
            })
        );
        assert_eq!(
            click(&mut document, &Side::Source.row(1)),
            Some(Action::Transfer {
                side: Side::Source,
                index: 101,
                form_id: 101,
                displayed_count: 3,
            })
        );
        assert_eq!(click(&mut document, TAKE_ALL), Some(Action::TakeAll));
        assert_eq!(click(&mut document, CLOSE), Some(Action::Close));
        assert!(
            document
                .render()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[0] > 200 && pixel[3] > 0)
                .count()
                > 100
        );

        let assets = crate::hud::HudAssets::open_in(profile, &path).unwrap();
        let mut quantity = MenuDocument::headless(
            crate::menuxml_quantity::QUANTITY_CODE,
            "QuantityMenu",
            "menus\\quantity_menu.xml",
            assets,
            CANVAS,
        );
        crate::menuxml_quantity::prepare(&mut quantity).unwrap();
        let mut input = crate::menuxml_quantity::QuantityInput::new(
            PendingTransfer {
                side: Side::Source,
                index: InventoryIndex(0),
                stack: ItemStack::new(100, 3),
            },
            byroredux_core::ecs::resources::menu_registry::MenuGame::Fallout3NV,
        );
        input.feed(&mut quantity.renderer);
        input.route(
            &mut quantity.renderer,
            &UiInputEvent::MouseWheel {
                delta: UiMouseWheelDelta::Lines(-1.0),
            },
        );
        assert_eq!(
            quantity.renderer.value("QM_AmountChosen", "string"),
            Some(byroredux_menuxml::Scalar::Str("2".into()))
        );
        assert!(quantity.render().as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
    }

    #[test]
    #[ignore = "needs Fallout New Vegas game data on disk"]
    fn installed_fnv_container_document_routes_loot() {
        archive_container(
            crate::hud::HudGameProfile::fallout_nv(),
            byroredux_plugin::esm::test_paths::fnv_data_dir(),
        );
    }

    #[test]
    #[ignore = "needs Fallout 3 game data on disk"]
    fn installed_fo3_container_document_routes_loot() {
        archive_container(
            crate::hud::HudGameProfile::fallout3(),
            byroredux_plugin::esm::test_paths::fo3_data_dir(),
        );
    }
}
