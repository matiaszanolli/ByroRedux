//! Fallout's authored barter screen. Rows stage a trade until Accept settles it.

use byroredux_core::ecs::resources::menu_registry::MenuGame;
use byroredux_menuxml::MenuRenderer;
use byroredux_native_ui::BarterSnapshot;
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseWheelDelta, UiNamedKey};

use crate::barter::{self, BarterCart, TradeSide};
use crate::menuxml_document::MenuDocument;
use crate::menuxml_inventory::{button, flag};

pub(crate) const BARTER_CODE: u32 = 1053;
const ACCEPT: &str = "BM_ButtonX";
const EXIT: &str = "BM_ButtonB";
const ROWS: usize = 6;
const ROW_HEIGHT: f32 = 60.0;
const PANES: [(TradeSide, &str, &str); 2] = [
    (TradeSide::Sell, "BM_Items_InventoryList", "BarterSellRow"),
    (TradeSide::Buy, "BM_Container_InventoryList", "BarterBuyRow"),
];

#[derive(Default)]
struct Pane {
    selected: usize,
    offset: usize,
}

impl Pane {
    fn scroll_to_selection(&mut self, count: usize) {
        self.selected = self.selected.min(count.saturating_sub(1));
        self.offset = self
            .offset
            .min(self.selected)
            .min(count.saturating_sub(ROWS))
            .max(self.selected.saturating_sub(ROWS - 1));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Accept(i128),
    Exit,
}

#[derive(Default)]
pub(crate) struct BarterInput {
    view: BarterSnapshot,
    side: TradeSide,
    buy: Pane,
    sell: Pane,
    cart: BarterCart,
    action: Option<Action>,
    dirty: bool,
}

impl BarterInput {
    fn pane(&self, side: TradeSide) -> &Pane {
        match side {
            TradeSide::Buy => &self.buy,
            TradeSide::Sell => &self.sell,
        }
    }

    fn active_pane_mut(&mut self) -> &mut Pane {
        match self.side {
            TradeSide::Buy => &mut self.buy,
            TradeSide::Sell => &mut self.sell,
        }
    }

    fn step(&mut self, amount: isize) {
        let len = self.side.items(&self.view).len();
        let pane = self.active_pane_mut();
        pane.selected = pane
            .selected
            .saturating_add_signed(amount)
            .min(len.saturating_sub(1));
    }

    fn change_selected(&mut self, add: bool) {
        let selected = self.pane(self.side).selected;
        if let Some(item) = self.side.items(&self.view).get(selected) {
            self.cart.change(self.side, item, add);
        }
    }

    fn accept(&mut self) {
        if !self.cart.is_empty()
            && let Some(balance) = self.cart.balance(&self.view)
        {
            self.action.get_or_insert(Action::Accept(balance));
        }
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        match event {
            UiInputEvent::FocusLost => renderer.cancel_pointer(),
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::Escape | UiNamedKey::Tab)
                | UiLogicalKey::Character('x' | 'X') => self.action = Some(Action::Exit),
                UiLogicalKey::Named(UiNamedKey::Enter) | UiLogicalKey::Character(' ') => {
                    self.change_selected(true)
                }
                UiLogicalKey::Named(UiNamedKey::Backspace) => self.change_selected(false),
                UiLogicalKey::Character('a' | 'A') => self.accept(),
                UiLogicalKey::Named(UiNamedKey::ArrowLeft) => self.side = TradeSide::Sell,
                UiLogicalKey::Named(UiNamedKey::ArrowRight) => self.side = TradeSide::Buy,
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => self.step(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowDown) => self.step(1),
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
                        EXIT => self.action = Some(Action::Exit),
                        ACCEPT => self.accept(),
                        _ => {
                            for (side, _, prefix) in PANES {
                                if let Some(slot) = name
                                    .strip_prefix(prefix)
                                    .and_then(|slot| slot.parse::<usize>().ok())
                                    .filter(|&slot| slot < ROWS)
                                {
                                    self.side = side;
                                    let pane = self.active_pane_mut();
                                    pane.selected = pane.offset + slot;
                                    if let Some(item) =
                                        side.items(&self.view).get(self.pane(side).selected)
                                    {
                                        self.cart.change(
                                            side,
                                            item,
                                            self.cart.count(side, item) == 0,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.dirty = true;
        true
    }
}

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for tile in [
        ACCEPT,
        EXIT,
        "BM_ItemsTitle",
        "BM_ContainerTitle",
        "BM_TransactionAmount",
    ] {
        if renderer.tile(tile).is_none() {
            return Err(format!("{} is missing {tile}", document.document));
        }
    }
    for (_, list, prefix) in PANES {
        renderer.set_override(list, "target", 0.0);
        renderer.set_override(list, "_scrollbar_vis", 0.0);
        for slot in 0..ROWS {
            let name = format!("{prefix}{slot}");
            renderer
                .instantiate_template("BM_list_template", list, &name)
                .map_err(|error| format!("{}: {error}", document.document))?;
            for (trait_name, value) in [
                ("y", slot as f32 * ROW_HEIGHT),
                ("width", 420.0),
                ("height", ROW_HEIGHT),
                ("locus", 2.0),
                ("target", 2.0),
            ] {
                renderer.set_override(&name, trait_name, value);
            }
        }
    }
    for tile in [
        "BM_Items_FocusRect",
        "BM_Container_FocusRect",
        "BM_ItemData",
        "BM_Items_LeftFilterArrow",
        "BM_Items_RightFilterArrow",
        "BM_Container_LeftFilterArrow",
        "BM_Container_RightFilterArrow",
        "lb_highlight_box",
    ] {
        renderer.set_override(tile, "visible", 0.0);
    }
    for tile in ["BM_ItemsTitle", "BM_ContainerTitle"] {
        renderer.set_override(tile, "target", 0.0);
    }
    renderer.set_override_str(ACCEPT, "_PCButtonText", "");
    renderer.set_override_str(EXIT, "_PCButtonText", "");
    renderer.set_override_str("BM_ItemsTitle", "string", "Items");
    renderer.set_override_str("BM_CapsLabel", "string", "Caps");
    button(renderer, EXIT, "Exit", 45.0, true);
    document.fallout_barter = Some(BarterInput {
        dirty: true,
        ..Default::default()
    });
    Ok(())
}

fn feed(document: &mut MenuDocument, view: BarterSnapshot) {
    let Some(state) = document.fallout_barter.as_mut() else {
        return;
    };
    if !state.dirty && state.view == view {
        return;
    }
    state.view = view;
    state.dirty = false;
    state.buy.scroll_to_selection(state.view.buy.len());
    state.sell.scroll_to_selection(state.view.sell.len());
    let renderer = &mut document.renderer;
    for (side, _, prefix) in PANES {
        let pane = state.pane(side);
        let items = side.items(&state.view);
        for slot in 0..ROWS {
            let name = format!("{prefix}{slot}");
            let index = pane.offset + slot;
            let item = items.get(index);
            renderer.set_override(&name, "visible", flag(item.is_some()));
            renderer.set_override(
                &name,
                "listindex",
                if item.is_some() { slot as f32 } else { -1.0 },
            );
            if let Some(item) = item {
                let selected = if index == pane.selected && state.side == side {
                    "> "
                } else {
                    "  "
                };
                let units = state.cart.count(side, item);
                let amount = match (units, item.count) {
                    (0, 1) => String::new(),
                    (0, count) => format!(" ({count})"),
                    (staged, count) => format!(" [{staged}/{count}]"),
                };
                renderer.set_override_str(
                    &name,
                    "string",
                    &format!("{selected}{}{amount}", item.name),
                );
                renderer.set_override_str(&name, "_Value", &item.price.to_string());
                renderer.set_override(&name, "_IsBarterSelected", flag(units > 0));
            }
        }
    }
    renderer.set_override_str("BM_ContainerTitle", "string", &state.view.vendor_name);
    renderer.set_override_str(
        "BM_Items_CapsLabel",
        "string",
        &state.view.player_gold.to_string(),
    );
    renderer.set_override_str(
        "BM_Container_CapsLabel",
        "string",
        &state.view.vendor_gold.to_string(),
    );
    let subtotal = state.cart.balance(&state.view);
    let balance = subtotal.unwrap_or(0);
    renderer.set_override(
        "BarterMenu",
        "_ArrowDirection",
        if balance < 0 { 2.0 } else { 1.0 },
    );
    renderer.set_override("BM_CapsFlow", "visible", flag(!state.cart.is_empty()));
    renderer.set_override_str("BM_CapsFlow", "_Value", &balance.abs().to_string());
    renderer.set_override(
        ACCEPT,
        "target",
        flag(!state.cart.is_empty() && subtotal.is_some()),
    );
    renderer.set_override(ACCEPT, "_y", 0.0);
    renderer.set_override_str(ACCEPT, "string", "Accept");
    document.touch();
}

impl crate::App {
    pub(crate) fn open_fallout_barter(&mut self) -> bool {
        if !self.open_menu_document(MenuGame::Fallout3NV, BARTER_CODE, "barter", prepare) {
            return false;
        }
        self.close_container_document();
        self.close_menu_document(crate::menuxml_inventory::INVENTORY_CODE);
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.release_world_input_for_ui();
        self.step_fallout_barter();
        true
    }

    pub(crate) fn close_fallout_barter(&mut self) {
        barter::end_barter(&mut self.world);
        self.close_menu_document(BARTER_CODE);
    }

    pub(crate) fn step_fallout_barter(&mut self) {
        let Some(state) = self
            .menu_document_mut(BARTER_CODE)
            .and_then(|doc| doc.fallout_barter.as_mut())
        else {
            return;
        };
        let action = state.action.take();
        let cart =
            matches!(action, Some(Action::Accept(_))).then(|| std::mem::take(&mut state.cart));
        if matches!(action, Some(Action::Exit)) {
            self.close_fallout_barter();
            return;
        }
        if let (Some(Action::Accept(balance)), Some(cart)) = (action, cart)
            && let Err(reason) = barter::apply_cart(&self.world, &cart, balance)
        {
            if let Some(state) = self
                .menu_document_mut(BARTER_CODE)
                .and_then(|doc| doc.fallout_barter.as_mut())
            {
                state.cart = cart;
            }
            crate::notifications::open_engine_message_box(&self.world, reason.into_owned());
        }
        let Some(view) = barter::snapshot(&self.world) else {
            self.close_fallout_barter();
            return;
        };
        if let Some(document) = self.menu_document_mut(BARTER_CODE) {
            feed(document, view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_native_ui::BarterItemView;
    use byroredux_ui::UiMouseButton;

    #[test]
    #[ignore = "needs Fallout 3 and New Vegas game data on disk"]
    fn installed_fallout_barter_documents_stage_and_accept() {
        for (profile, data) in [
            (
                crate::hud::HudGameProfile::fallout3(),
                byroredux_plugin::esm::test_paths::fo3_data_dir(),
            ),
            (
                crate::hud::HudGameProfile::fallout_nv(),
                byroredux_plugin::esm::test_paths::fnv_data_dir(),
            ),
        ] {
            let assets = crate::hud::HudAssets::open_in(profile, &data).unwrap();
            let mut document = MenuDocument::headless(
                BARTER_CODE,
                "BarterMenu",
                "menus\\barter_menu.xml",
                assets,
                crate::menuxml_container::CANVAS,
            );
            prepare(&mut document).unwrap();
            let view = BarterSnapshot {
                vendor_name: "Merchant".into(),
                player_gold: 50,
                vendor_gold: 80,
                buy: vec![BarterItemView {
                    form_id: 1,
                    name: "Purified Water".into(),
                    count: 3,
                    price: 25,
                    stack: None,
                }],
                sell: vec![BarterItemView {
                    form_id: 2,
                    name: "Pencil".into(),
                    count: 1,
                    price: 1,
                    stack: None,
                }],
            };
            feed(&mut document, view.clone());
            let click = |document: &mut MenuDocument, name: &str| {
                let tile = document.renderer.tile(name).unwrap();
                let hit = document
                    .renderer
                    .hit_targets()
                    .into_iter()
                    .find(|hit| hit.tile == tile)
                    .unwrap_or_else(|| panic!("{name} must be clickable in {}", data.display()));
                let x = f64::from(hit.rect.x + hit.rect.w / 2.0);
                let y = f64::from(hit.rect.y + hit.rect.h / 2.0);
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
                        .fallout_barter
                        .as_mut()
                        .unwrap()
                        .route(&mut document.renderer, &event);
                }
            };
            click(&mut document, "BarterBuyRow0");
            click(&mut document, "BarterSellRow0");
            feed(&mut document, view);
            click(&mut document, ACCEPT);
            assert!(matches!(
                document.fallout_barter.as_ref().unwrap().action,
                Some(Action::Accept(24))
            ));
            assert!(document.render().as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        }
    }
}
