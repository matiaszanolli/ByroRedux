//! M48 — a legacy game's menu open on its own MenuXml document
//! (S2): the document loaded through the session's `MenuProfile`, rasterized when what it shows
//! changed, and composited over the HUD as a UI texture. Input reaches it through
//! `menu_xml_input` while the registry names it the input owner; its activations stay in the
//! renderer until its driver takes them.
//!
//! What a document shows is its driver's: each menu the engine runs on a document stands in for
//! the native code that fed it, setting the traits the document marks "set in code"
//! (`menuxml_dialogue` for the dialogue menu, `menuxml_message` for script message boxes).

use byroredux_menuxml::{Framebuffer, MenuFamily, MenuRenderer, ScreenTraits};
use byroredux_ui::UiInputEvent;

use crate::hud::HudAssets;
use crate::menuxml_barter::BarterInput;
use crate::menuxml_container::ContainerInput;
use crate::menuxml_inventory::InventoryInput;
use crate::menuxml_level_up::LevelUpMenu;
use crate::menuxml_loading::Spinner;
use crate::menuxml_oblivion_items::ItemsInput;
use crate::menuxml_quantity::QuantityInput;
use crate::menuxml_recipe::RecipeInput;
use crate::menuxml_dialogue::FalloutDialogueInput;
use crate::menuxml_vats::VatsMenu;
use crate::oblivion_dialogue_ui::DialogueInput;

/// What a document's driver keeps with it. A document has one driver, so this is one enum: a new
/// menu is a new variant, and each `match` below has to say what it does (#7921).
#[derive(Default)]
pub(crate) enum MenuState {
    /// A menu whose driver keeps nothing here (message boxes, rest, pause).
    #[default]
    Stateless,
    /// Fallout's dialogue: the Escape that leaves the conversation (#7860).
    FalloutDialogue(crate::menuxml_dialogue::FalloutDialogueInput),
    /// Input bindings for the five visible slots of Oblivion's dialogue menu.
    OblivionDialogue(DialogueInput),
    OblivionItems(ItemsInput),
    FalloutInventory(InventoryInput),
    FalloutContainer(ContainerInput),
    ItemQuantity(QuantityInput),
    FalloutBarter(BarterInput),
    FalloutRecipe(RecipeInput),
    FalloutLevelUp(LevelUpMenu),
    FalloutVats(VatsMenu),
    /// The loading cover's pinwheel, drawn over the raster each frame. Boxed: it owns a whole
    /// `AnimationClip`, which would make every menu state that large.
    Loading(Box<Spinner>),
}

impl MenuState {
    /// Hand `event` to the menu's own input handling, or to the generic MenuXml routing.
    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        match self {
            Self::OblivionDialogue(menu) => menu.route(renderer, event),
            Self::FalloutDialogue(menu) => menu.route(renderer, event),
            Self::OblivionItems(menu) => menu.route(renderer, event),
            Self::FalloutInventory(menu) => menu.route(renderer, event),
            Self::FalloutContainer(menu) => menu.route(renderer, event),
            Self::ItemQuantity(menu) => menu.route(renderer, event),
            Self::FalloutBarter(menu) => menu.route(renderer, event),
            Self::FalloutRecipe(menu) => menu.route(renderer, event),
            Self::FalloutLevelUp(menu) => menu.route(renderer, event),
            Self::FalloutVats(menu) => menu.route(renderer, event),
            Self::Stateless | Self::Loading(_) => crate::menu_xml_input::route(renderer, event),
        }
    }

    /// An items menu, or VATS: the HUD's gameplay layer is hidden under it.
    pub(crate) fn is_items_menu(&self) -> bool {
        match self {
            Self::OblivionItems(_)
            | Self::FalloutInventory(_)
            | Self::FalloutContainer(_)
            | Self::FalloutBarter(_)
            | Self::FalloutRecipe(_)
            | Self::FalloutVats(_) => true,
            // The quantity box opens over an items menu, which already counts.
            Self::ItemQuantity(_)
            | Self::Stateless
            | Self::OblivionDialogue(_)
            | Self::FalloutDialogue(_)
            | Self::FalloutLevelUp(_)
            | Self::Loading(_) => false,
        }
    }

    /// Whether a script message box waits for this menu to close.
    fn holds_message_box(&self) -> bool {
        match self {
            Self::FalloutVats(_) => true,
            Self::Stateless
            | Self::OblivionDialogue(_)
            | Self::FalloutDialogue(_)
            | Self::OblivionItems(_)
            | Self::FalloutInventory(_)
            | Self::FalloutContainer(_)
            | Self::ItemQuantity(_)
            | Self::FalloutBarter(_)
            | Self::FalloutRecipe(_)
            | Self::FalloutLevelUp(_)
            | Self::Loading(_) => false,
        }
    }
}

/// `MenuState::<name>_mut`, for the driver that put the state there.
macro_rules! state_accessors {
    ($($name:ident => $variant:ident($state:ty),)*) => {
        impl MenuState {$(
            pub(crate) fn $name(&mut self) -> Option<&mut $state> {
                match self {
                    Self::$variant(state) => Some(state),
                    _ => None,
                }
            }
        )*}
    };
}

state_accessors! {
    oblivion_dialogue_mut => OblivionDialogue(DialogueInput),
    fallout_dialogue_mut => FalloutDialogue(FalloutDialogueInput),
    oblivion_items_mut => OblivionItems(ItemsInput),
    fallout_inventory_mut => FalloutInventory(InventoryInput),
    fallout_container_mut => FalloutContainer(ContainerInput),
    item_quantity_mut => ItemQuantity(QuantityInput),
    fallout_barter_mut => FalloutBarter(BarterInput),
    fallout_recipe_mut => FalloutRecipe(RecipeInput),
    fallout_level_up_mut => FalloutLevelUp(LevelUpMenu),
    fallout_vats_mut => FalloutVats(VatsMenu),
}

/// One menu open on its document.
pub(crate) struct MenuDocument {
    /// The menu's `MenuMode` code (1009 `DialogMenu`, 1001 `MessageMenu` …).
    pub(crate) code: u32,
    /// The registry's name for the menu.
    pub(crate) name: String,
    /// The document path (`menus\dialog\dialog_menu.xml`).
    pub(crate) document: String,
    pub(crate) renderer: MenuRenderer,
    /// The driver's fingerprint of what it last fed, so an unchanged state is not re-sent.
    pub(crate) signature: Option<u64>,
    /// What the menu's driver keeps with the document.
    pub(crate) state: MenuState,
    assets: HudAssets,
    texture: u32,
    width: u32,
    height: u32,
    upload_buffer: Framebuffer,
    dirty: bool,
}

impl MenuDocument {
    /// Load `document` through the session's `MenuProfile` and register its UI texture.
    pub(crate) fn open(
        ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
        assets: HudAssets,
        code: u32,
        name: String,
        document: String,
    ) -> Result<Self, String> {
        let (ww, wh) = ctx.swapchain_extent();
        let (w, h, screen) = match code {
            crate::menuxml_pause::DOCUMENT_CODE if name == crate::menuxml_pause::MENU =>
                (crate::menuxml_pause::CANVAS.0, crate::menuxml_pause::CANVAS.1, ScreenTraits::new(crate::menuxml_pause::CANVAS.0 as f32, crate::menuxml_pause::CANVAS.1 as f32)),
            crate::menuxml_level_up::CODE if assets.profile.menu.family == MenuFamily::Fallout =>
                (crate::menuxml_level_up::CANVAS.0, crate::menuxml_level_up::CANVAS.1, ScreenTraits::new(crate::menuxml_level_up::CANVAS.0 as f32, crate::menuxml_level_up::CANVAS.1 as f32)),
            crate::menuxml_rest::SLEEP_WAIT_CODE if assets.profile.menu.family == MenuFamily::Fallout => {
                (crate::menuxml_rest::FALLOUT_CANVAS.0, crate::menuxml_rest::FALLOUT_CANVAS.1, ScreenTraits::new(crate::menuxml_rest::FALLOUT_CANVAS.0 as f32, crate::menuxml_rest::FALLOUT_CANVAS.1 as f32))
            }
            crate::menuxml_inventory::INVENTORY_CODE | crate::menuxml_container::CONTAINER_CODE
            | crate::menuxml_quantity::QUANTITY_CODE
                if assets.profile.menu.family == MenuFamily::Oblivion => (
                crate::menuxml_oblivion_items::CANVAS.0,
                crate::menuxml_oblivion_items::CANVAS.1,
                ScreenTraits::new(crate::menuxml_oblivion_items::CANVAS.0 as f32, crate::menuxml_oblivion_items::CANVAS.1 as f32),
            ),
            crate::menuxml_inventory::INVENTORY_CODE => (
                crate::menuxml_inventory::CANVAS.0,
                crate::menuxml_inventory::CANVAS.1,
                ScreenTraits::new(crate::menuxml_inventory::CANVAS.0 as f32, crate::menuxml_inventory::CANVAS.1 as f32),
            ),
            crate::menuxml_container::CONTAINER_CODE => (
                crate::menuxml_container::CANVAS.0,
                crate::menuxml_container::CANVAS.1,
                ScreenTraits::new(crate::menuxml_container::CANVAS.0 as f32, crate::menuxml_container::CANVAS.1 as f32),
            ),
            crate::menuxml_quantity::QUANTITY_CODE => (
                crate::menuxml_container::CANVAS.0,
                crate::menuxml_container::CANVAS.1,
                ScreenTraits::new(crate::menuxml_container::CANVAS.0 as f32, crate::menuxml_container::CANVAS.1 as f32),
            ),
            crate::menuxml_barter::BARTER_CODE | crate::menuxml_recipe::RECIPE_CODE => (
                crate::menuxml_container::CANVAS.0,
                crate::menuxml_container::CANVAS.1,
                ScreenTraits::new(crate::menuxml_container::CANVAS.0 as f32, crate::menuxml_container::CANVAS.1 as f32),
            ),
            crate::menuxml_vats::CODE => (
                crate::menuxml_vats::CANVAS.0,
                crate::menuxml_vats::CANVAS.1,
                ScreenTraits::new(crate::menuxml_vats::CANVAS.0 as f32, crate::menuxml_vats::CANVAS.1 as f32),
            ),
            // FNV dialogue: native interface units — height 960, width = aspect × 960,
            // cropx/cropy = safe-zone 15 (not the 4:3 inset). The fullscreen overlay
            // quad stretches the texture to the swapchain, so canvas aspect = window
            // aspect keeps the document undistorted.
            crate::menuxml_dialogue::DIALOGUE_MENU_CODE if assets.profile.menu.family == MenuFamily::Fallout => {
                let w = (960.0 * ww as f32 / wh as f32).round() as u32;
                (w, 960, ScreenTraits::interface_units(ww as f32, wh as f32, 15.0, 15.0))
            }
            _ => (ww, wh, ScreenTraits::new(ww as f32, wh as f32)),
        };
        let renderer = MenuRenderer::load_with_profile(&assets, &document, screen, assets.profile.menu)
            .map_err(|error| format!("{document}: {error}"))?;
        let texture = {
            let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
            // Keyed by the document: its canvas takes the same slot each time the
            // menu reopens (the loading menu does on every load, #7724).
            ctx.texture_registry
                .register_rgba_keyed(upload_ctx, &document, w, h, &vec![0u8; (w * h * 4) as usize])
                .map_err(|error| format!("{document}: texture registration failed: {error:#}"))?
        };
        Ok(Self::with(code, name, document, renderer, assets, texture, (w, h)))
    }

    fn with(code: u32, name: String, document: String, renderer: MenuRenderer, assets: HudAssets, texture: u32, (width, height): (u32, u32)) -> Self {
        Self { code, name, document, renderer, signature: None, state: MenuState::Stateless, assets, texture, width, height, upload_buffer: Framebuffer { width, height, pixels: Vec::new() }, dirty: true }
    }

    /// A document with no GPU texture, for the corpus tests.
    #[cfg(test)]
    pub(crate) fn headless(code: u32, name: &str, document: &str, assets: HudAssets, size: (u32, u32)) -> Self {
        let renderer = MenuRenderer::load_with_profile(&assets, document, ScreenTraits::new(size.0 as f32, size.1 as f32), assets.profile.menu)
            .unwrap_or_else(|error| panic!("{document} loads: {error}"));
        Self::with(code, name.to_owned(), document.to_owned(), renderer, assets, 0, size)
    }

    /// Whether a script message box waits: under the pause menu, a rest menu or VATS.
    pub(crate) fn blocks_message_box(&self) -> bool {
        self.name == crate::menuxml_pause::MENU
            || crate::menuxml_rest::is_rest_document(self.code)
            || self.state.holds_message_box()
    }

    /// Mark the document for a fresh raster (its driver or its input changed what it shows).
    pub(crate) fn touch(&mut self) {
        self.dirty = true;
    }

    /// Record a new driver signature and schedule a raster when it changes.
    pub(crate) fn changed(&mut self, signature: u64) -> bool {
        if self.signature == Some(signature) {
            return false;
        }
        self.signature = Some(signature);
        self.touch();
        true
    }

    /// Rasterize the document as it stands (the session's menu assets), for the corpus tests.
    #[cfg(test)]
    pub(crate) fn render(&mut self) -> &[u8] {
        self.renderer.render_frame(&self.assets)
    }

    /// Rasterize and upload when something changed; the texture to composite either way.
    fn render_and_upload(&mut self, ctx: &mut byroredux_renderer::vulkan::context::VulkanContext) -> u32 {
        let animate = match &mut self.state {
            MenuState::Loading(spinner) => spinner.tick(),
            _ => false,
        };
        if self.dirty {
            self.renderer.render_frame(&self.assets);
        }
        if self.dirty || animate {
            self.upload_buffer.pixels.clear();
            self.upload_buffer.pixels.extend_from_slice(self.renderer.frame_pixels());
            if let MenuState::Loading(spinner) = &mut self.state {
                spinner.draw(&mut self.upload_buffer);
            }
            let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
            if let Err(error) = ctx.texture_registry.write_rgba_inplace(upload_ctx, self.texture, self.width, self.height, &self.upload_buffer.pixels) {
                log::error!("{}: texture upload failed: {error:#}", self.document);
            }
            self.dirty = false;
        }
        self.texture
    }

    /// Release the texture.
    pub(crate) fn close(self, ctx: &mut byroredux_renderer::vulkan::context::VulkanContext) {
        ctx.texture_registry.drop_texture(&ctx.device, self.texture);
    }

    /// The UI pixel extent input is mapped to.
    pub(crate) fn extent(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// Composite the visible documents in opening order over the UI overlay.
pub(crate) fn composite(
    documents: &mut [MenuDocument],
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    visible: impl Fn(&MenuDocument) -> bool,
    textures: &mut Vec<u32>,
) {
    for document in documents.iter_mut().filter(|document| visible(document)) {
        textures.push(document.render_and_upload(ctx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #7921 — what the frame loop reads off an open document: the menus that hide the gameplay
    /// HUD, and the one whose state holds a script message box back.
    #[test]
    fn menu_states_classify_for_the_frame_loop() {
        let cases = [
            (MenuState::Stateless, false, false),
            (MenuState::OblivionDialogue(Default::default()), false, false),
            (MenuState::FalloutDialogue(Default::default()), false, false),
            (MenuState::OblivionItems(Default::default()), true, false),
            (MenuState::FalloutInventory(Default::default()), true, false),
            (MenuState::FalloutContainer(Default::default()), true, false),
            (MenuState::FalloutBarter(Default::default()), true, false),
            (MenuState::FalloutRecipe(Default::default()), true, false),
            (MenuState::FalloutVats(Default::default()), true, true),
        ];
        for (index, (state, items_menu, holds_box)) in cases.iter().enumerate() {
            assert_eq!(state.is_items_menu(), *items_menu, "case {index}");
            assert_eq!(state.holds_message_box(), *holds_box, "case {index}");
        }
    }
}
