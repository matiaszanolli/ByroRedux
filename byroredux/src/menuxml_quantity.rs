//! Authored quantity dialogs opened over the container they edit.

use byroredux_core::ecs::resources::menu_registry::MenuGame;
use byroredux_menuxml::{MenuRenderer, TileHit};
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseButton, UiNamedKey};

use crate::menu_xml_input::wheel_step;
use crate::menuxml_container::PendingTransfer;
use crate::menuxml_document::{MenuDocument, MenuState};

pub(crate) const QUANTITY_CODE: u32 = 1016;
#[derive(Clone, Copy)]
struct Tiles {
    meter: &'static str,
    less: &'static str,
    more: &'static str,
    ok: &'static str,
    cancel: &'static str,
}

const FALLOUT: Tiles = Tiles {
    meter: "QM_AmountMeter",
    less: "QM_DecreaseArrow",
    more: "QM_IncreaseArrow",
    ok: "QM_OKButton",
    cancel: "QM_CancelButton",
};

const OBLIVION: Tiles = Tiles {
    meter: "quantity_scroll",
    less: "horizontal_scroll_left",
    more: "horizontal_scroll_right",
    ok: "quantity_button_okay",
    cancel: "quantity_button_cancel",
};

#[derive(Clone, Copy)]
enum Choice {
    Accept,
    Cancel,
}

pub(crate) struct QuantityInput {
    transfer: PendingTransfer,
    count: u32,
    choice: Option<Choice>,
    game: MenuGame,
}

impl QuantityInput {
    pub(crate) fn new(transfer: PendingTransfer, game: MenuGame) -> Self {
        Self {
            transfer,
            count: transfer.stack.count,
            choice: None,
            game,
        }
    }

    fn tiles(&self) -> Tiles {
        if self.game == MenuGame::Oblivion {
            OBLIVION
        } else {
            FALLOUT
        }
    }

    pub(crate) fn feed(&self, renderer: &mut MenuRenderer) {
        let max = self.transfer.stack.count;
        if self.game == MenuGame::Oblivion {
            renderer.set_override(OBLIVION.meter, "user4", max as f32);
            renderer.set_override(OBLIVION.meter, "user7", self.count as f32);
            renderer.set_override_str("quantity_count_text", "string", &self.count.to_string());
        } else {
            renderer.set_override(FALLOUT.meter, "_Value", self.count as f32 / max as f32);
            renderer.set_override_str("QM_AmountChosen", "string", &self.count.to_string());
        }
    }

    fn step(&mut self, delta: i64) {
        let max = i64::from(self.transfer.stack.count);
        self.count = (i64::from(self.count) + delta).clamp(1, max) as u32;
    }

    fn drag_to(&mut self, renderer: &MenuRenderer, x: f32) {
        let Some(tile) = renderer.tile(self.tiles().meter) else {
            return;
        };
        let Some(target) = renderer
            .hit_targets()
            .into_iter()
            .find(|hit| hit.tile == tile)
        else {
            return;
        };
        let fraction = f64::from((x - target.rect.x) / target.rect.w.max(1.0)).clamp(0.0, 1.0);
        let max = self.transfer.stack.count;
        self.count = ((fraction * f64::from(max)).round() as u32).clamp(1, max);
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        let tiles = self.tiles();
        let meter =
            |hit: Option<TileHit>| hit.is_some_and(|hit| hit.name.as_deref() == Some(tiles.meter));
        match event {
            UiInputEvent::FocusLost => renderer.cancel_pointer(),
            UiInputEvent::MouseDown {
                x,
                y,
                button: UiMouseButton::Left,
            } if meter(renderer.hit_test(*x as f32, *y as f32)) => {
                renderer.pointer_down(*x as f32, *y as f32);
                self.drag_to(renderer, *x as f32);
            }
            UiInputEvent::MouseMove { x, .. } if meter(renderer.pressed()) => {
                self.drag_to(renderer, *x as f32)
            }
            UiInputEvent::MouseUp {
                x,
                button: UiMouseButton::Left,
                ..
            } if meter(renderer.pressed()) => {
                self.drag_to(renderer, *x as f32);
                renderer.cancel_pointer();
            }
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Character('e' | 'E') if self.game == MenuGame::Oblivion => {
                    self.choice.get_or_insert(Choice::Accept);
                }
                UiLogicalKey::Named(UiNamedKey::Enter) | UiLogicalKey::Character('a' | 'A') => {
                    self.choice.get_or_insert(Choice::Accept);
                }
                UiLogicalKey::Named(UiNamedKey::Escape | UiNamedKey::Tab)
                | UiLogicalKey::Character('e' | 'E') => {
                    self.choice = Some(Choice::Cancel);
                }
                UiLogicalKey::Named(UiNamedKey::ArrowLeft | UiNamedKey::ArrowDown) => self.step(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowRight | UiNamedKey::ArrowUp) => self.step(1),
                UiLogicalKey::Named(UiNamedKey::Home) => self.count = 1,
                UiLogicalKey::Named(UiNamedKey::End) => self.count = self.transfer.stack.count,
                _ => return false,
            },
            UiInputEvent::MouseWheel { delta } => {
                // Wheel up raises the count, the reverse of a list step.
                if let Some(step) = wheel_step(*delta) {
                    self.step((-step).into());
                }
            }
            _ => {
                if !crate::menu_xml_input::route(renderer, event) {
                    return false;
                }
                for hit in renderer.take_activations() {
                    match hit.name.as_deref() {
                        Some(name) if name == tiles.ok => {
                            self.choice.get_or_insert(Choice::Accept);
                        }
                        Some(name) if name == tiles.cancel => self.choice = Some(Choice::Cancel),
                        Some(name) if name == tiles.less => self.step(-1),
                        Some(name) if name == tiles.more => self.step(1),
                        _ => {}
                    }
                }
            }
        }
        self.feed(renderer);
        true
    }
}

pub(crate) fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    let Tiles {
        meter,
        less,
        more,
        ok,
        cancel,
    } = FALLOUT;
    for tile in [
        meter,
        "QM_AmountChosen",
        less,
        more,
        ok,
        cancel,
        "QM_HowManyText",
        "QM_Background",
    ] {
        if renderer.tile(tile).is_none() {
            return Err(format!("{} is missing {tile}", document.document));
        }
    }
    for tile in [meter, less, more, ok, cancel] {
        renderer.set_override(tile, "target", 2.0);
    }
    for (tile, fallback) in [
        (ok, "OK"),
        (cancel, "Cancel"),
        ("QM_HowManyText", "How many?"),
    ] {
        let text = renderer.value(tile, "string");
        if !matches!(text, Some(byroredux_menuxml::Scalar::Str(text))
            if !text.trim().is_empty() && !text.trim_start().starts_with("-s"))
        {
            renderer.set_override_str(tile, "string", fallback);
        }
    }
    for tile in [ok, cancel] {
        renderer.set_override_str(tile, "_PCButtonText", "");
    }
    renderer.set_override("QM_Background", "alpha", 224.0);
    Ok(())
}

pub(crate) fn prepare_oblivion(document: &mut MenuDocument) -> Result<(), String> {
    document.renderer.set_default_font(1);
    let Tiles {
        meter,
        less,
        more,
        ok,
        cancel,
    } = OBLIVION;
    for tile in [meter, less, more, ok, cancel, "quantity_count_text"] {
        if document.renderer.tile(tile).is_none() {
            return Err(format!("{} is missing {tile}", document.document));
        }
        document.renderer.set_override(tile, "target", 2.0);
    }
    Ok(())
}

impl crate::App {
    pub(crate) fn open_item_quantity(&mut self, game: MenuGame, transfer: PendingTransfer) {
        let prepare = if game == MenuGame::Oblivion {
            prepare_oblivion
        } else {
            prepare
        };
        if !self.open_menu_document(game, QUANTITY_CODE, "quantity selection", prepare) {
            crate::notifications::open_engine_message_box(
                &self.world,
                "The quantity menu is unavailable.",
            );
            return;
        }
        if let Some(document) = self.menu_document_mut(QUANTITY_CODE) {
            let input = QuantityInput::new(transfer, game);
            input.feed(&mut document.renderer);
            document.state = MenuState::ItemQuantity(input);
            document.touch();
        }
    }

    /// Consume a completed choice once. Cancel closes the child and leaves its parent open.
    pub(crate) fn finish_item_quantity(&mut self) -> Option<(PendingTransfer, u32)> {
        let input = self
            .menu_document_mut(QUANTITY_CODE)?
            .state
            .item_quantity_mut()?;
        let result = match input.choice? {
            Choice::Accept => Some((input.transfer, input.count)),
            Choice::Cancel => None,
        };
        self.close_menu_document(QUANTITY_CODE);
        result
    }
}
