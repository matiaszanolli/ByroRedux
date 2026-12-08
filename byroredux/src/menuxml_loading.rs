//! Installed Fallout 3 and New Vegas loading documents over the selected LSCR artwork.

use byroredux_core::ecs::resources::menu_registry::MenuGame;

use crate::menuxml_document::{MenuDocument, MenuState};

mod spinner;
pub(crate) use spinner::Spinner;

pub(crate) const CODE: u32 = 1007;

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    if document.renderer.tile("loading_info_text").is_none() {
        return Err(format!("{} is missing its loading tip", document.document));
    }
    document.renderer.set_default_font(7);
    // This cover presents the LSCR artwork and tip. Other XML modes depend on
    // a separate feed, such as the objective or level-progress readouts.
    for panel in [
        "loading_plateno_rect",
        "loading_currobj_rect",
        "loading_stat_rect",
        "loading_stat1_rect",
        "loading_stat2_rect",
        "loading_stat3_rect",
        "loading_levelprog_rect",
    ] {
        document.renderer.set_override(panel, "visible", 0.0);
    }
    Ok(())
}

fn feed_tip(document: &mut MenuDocument, description: &str) {
    let (width, height) = document.extent();
    let renderer = &mut document.renderer;
    let slide = renderer.tile("tip_text_01").is_some();
    let tile = if slide {
        "tip_text_01"
    } else {
        "loading_info_text"
    };
    renderer.set_override(tile, "visible", 2.0);
    renderer.set_override(tile, "alpha", 255.0);
    renderer.set_override(tile, "wrapwidth", width as f32 * 0.88);
    renderer.set_override_str(tile, "string", description);
    let height = height as f32;
    let margin = height * 0.045;
    let text_height = renderer
        .value(tile, "height")
        .map_or(0.0, |value| value.as_num());
    let y = (height - margin - text_height).max(margin);
    if slide {
        // New Vegas's slide mode leaves the tip and its matte positioned by the host.
        let matte = "tip_matte_01";
        renderer.set_override(tile, "x", width as f32 * 0.06);
        renderer.set_override(tile, "y", y);
        renderer.set_override(matte, "y", y - margin);
        renderer.set_override(matte, "height", height - y + margin);
        renderer.set_override(matte, "visible", 2.0);
        renderer.set_override(matte, "alpha", 255.0);
    } else {
        // Fallout 3 anchors the spinner to the info rect. Place the tip below
        // that anchor so long descriptions wrap clear of the timer and edges.
        renderer.set_override("loading_info_rect", "x", width as f32 * 0.06);
        renderer.set_override("loading_info_rect", "y", y - margin);
        renderer.set_override(tile, "y", margin);
    }
    document.touch();
}

impl crate::App {
    pub(crate) fn step_loading_document(&mut self) {
        if !self.loading_screen.active() {
            self.close_menu_document(CODE);
            return;
        }
        if !self.loading_screen.waiting_for_presentation() || self.menu_document_mut(CODE).is_some()
        {
            return;
        }
        let Some(tip) = self.loading_screen.tip().map(str::to_owned) else {
            return;
        };
        if self.open_menu_document(MenuGame::Fallout3NV, CODE, "the loading cover", prepare)
            && let Some(document) = self.menu_document_mut(CODE)
        {
            feed_tip(document, &tip);
            let assets =
                crate::asset_provider::build_texture_provider(&crate::cli_args::effective_args());
            let (_, height) = document.extent();
            if let Some(spinner) = Spinner::load(&mut document.renderer, height, &assets) {
                document.state = MenuState::Loading(Box::new(spinner));
                log::info!("loading.screen: playing the installed pinwheel animation");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{HudAssets, HudGameProfile};
    use byroredux_menuxml::Scalar;
    use byroredux_plugin::esm::test_paths::{fnv_data_dir, fo3_data_dir};

    #[test]
    #[ignore = "needs the installed Fallout 3 and New Vegas UI archives"]
    fn installed_fallout_loading_documents_display_the_transition_tip() {
        for (profile, data, tile) in [
            (
                HudGameProfile::fallout3(),
                fo3_data_dir(),
                "loading_info_text",
            ),
            (HudGameProfile::fallout_nv(), fnv_data_dir(), "tip_text_01"),
        ] {
            let assets = HudAssets::open_in(profile, &data).expect("Fallout UI archives");
            let mut document = MenuDocument::headless(
                CODE,
                "LoadingMenu",
                "menus\\loading_menu.xml",
                assets,
                (640, 360),
            );
            prepare(&mut document).unwrap();
            let before = document.render().to_vec();
            let tip = "The loading cover displays the current tip even when the text wraps across more than one line.";
            feed_tip(&mut document, tip);
            assert_eq!(
                document.renderer.value(tile, "string"),
                Some(Scalar::Str(tip.into()))
            );
            assert!(
                !document
                    .renderer
                    .value("loading_levelprog_rect", "visible")
                    .unwrap()
                    .truthy()
            );
            let value = |tile, name| document.renderer.value(tile, name).unwrap().as_num();
            let mut y = value(tile, "y");
            if tile == "loading_info_text" {
                y += value("loading_info_rect", "y");
            }
            let height = value(tile, "height");
            assert!(height > 0.0 && y + height < 360.0);
            assert_ne!(document.render(), before);
        }
    }
}
