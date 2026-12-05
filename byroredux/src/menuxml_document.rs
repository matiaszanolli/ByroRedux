//! M48 — a legacy game's menu open on its own MenuXml document
//! (S2): the document loaded through the session's `MenuProfile`, rasterized when what it shows
//! changed, and composited over the HUD as a UI texture. Input reaches it through
//! `menu_xml_input` while the registry names it the input owner; its activations stay in the
//! renderer until its driver takes them.
//!
//! What a document shows is its driver's: each menu the engine runs on a document stands in for
//! the native code that fed it, setting the traits the document marks "set in code"
//! (`menuxml_dialogue` for the dialogue menu, `menuxml_message` for script message boxes).

use byroredux_menuxml::{Framebuffer, MenuRenderer, ScreenTraits};

use crate::hud::HudAssets;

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
    /// Input bindings for the five visible slots of Oblivion's dialogue menu.
    pub(crate) oblivion_dialogue: Option<crate::oblivion_dialogue_ui::DialogueInput>,
    pub(crate) oblivion_items: Option<crate::menuxml_oblivion_items::ItemsInput>,
    pub(crate) fallout_inventory: Option<crate::menuxml_inventory::InventoryInput>,
    pub(crate) fallout_container: Option<crate::menuxml_container::ContainerInput>,
    pub(crate) item_quantity: Option<crate::menuxml_quantity::QuantityInput>,
    pub(crate) fallout_barter: Option<crate::menuxml_barter::BarterInput>,
    pub(crate) fallout_recipe: Option<crate::menuxml_recipe::RecipeInput>,
    pub(crate) fallout_level_up: Option<crate::menuxml_level_up::LevelUpMenu>,
    pub(crate) fallout_vats: Option<crate::menuxml_vats::VatsMenu>,
    pub(crate) loading_spinner: Option<crate::menuxml_loading::Spinner>,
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
        let (w, h) = match code {
            crate::menuxml_pause::DOCUMENT_CODE if name == crate::menuxml_pause::MENU =>
                crate::menuxml_pause::CANVAS,
            crate::menuxml_level_up::CODE if assets.profile.menu.label != "Oblivion" =>
                crate::menuxml_level_up::CANVAS,
            crate::menuxml_rest::SLEEP_WAIT_CODE
                if matches!(assets.profile.menu.label, "Fallout 3" | "Fallout: New Vegas") =>
            {
                crate::menuxml_rest::FALLOUT_CANVAS
            }
            crate::menuxml_inventory::INVENTORY_CODE | crate::menuxml_container::CONTAINER_CODE
            | crate::menuxml_quantity::QUANTITY_CODE
                if assets.profile.menu.label == "Oblivion" => crate::menuxml_oblivion_items::CANVAS,
            crate::menuxml_inventory::INVENTORY_CODE => crate::menuxml_inventory::CANVAS,
            crate::menuxml_container::CONTAINER_CODE => crate::menuxml_container::CANVAS,
            crate::menuxml_quantity::QUANTITY_CODE => crate::menuxml_container::CANVAS,
            crate::menuxml_barter::BARTER_CODE | crate::menuxml_recipe::RECIPE_CODE => crate::menuxml_container::CANVAS,
            crate::menuxml_vats::CODE => crate::menuxml_vats::CANVAS,
            _ => ctx.swapchain_extent(),
        };
        let renderer = MenuRenderer::load_with_profile(&assets, &document, ScreenTraits::new(w as f32, h as f32), assets.profile.menu)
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
        Self { code, name, document, renderer, signature: None, oblivion_dialogue: None, oblivion_items: None, fallout_inventory: None, fallout_container: None, item_quantity: None, fallout_barter: None, fallout_recipe: None, fallout_level_up: None, fallout_vats: None, loading_spinner: None, assets, texture, width, height, upload_buffer: Framebuffer { width, height, pixels: Vec::new() }, dirty: true }
    }

    /// A document with no GPU texture, for the corpus tests.
    #[cfg(test)]
    pub(crate) fn headless(code: u32, name: &str, document: &str, assets: HudAssets, size: (u32, u32)) -> Self {
        let renderer = MenuRenderer::load_with_profile(&assets, document, ScreenTraits::new(size.0 as f32, size.1 as f32), assets.profile.menu)
            .unwrap_or_else(|error| panic!("{document} loads: {error}"));
        Self::with(code, name.to_owned(), document.to_owned(), renderer, assets, 0, size)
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
        let animate = self.loading_spinner.as_mut().is_some_and(crate::menuxml_loading::Spinner::tick);
        if self.dirty {
            self.renderer.render_frame(&self.assets);
        }
        if self.dirty || animate {
            self.upload_buffer.pixels.clear();
            self.upload_buffer.pixels.extend_from_slice(self.renderer.frame_pixels());
            if let Some(spinner) = self.loading_spinner.as_mut() {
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
