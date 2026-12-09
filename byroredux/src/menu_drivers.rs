//! M48 Phase 4 (#6666, PRD Q1) — the menus the engine runs on the game's own surfaces, and the
//! drivers that stand in for the native code feeding them:
//!
//! | Menu | Skyrim (S1, movie) | Fallout 3 / New Vegas (S2, document) |
//! |---|---|---|
//! | Dialogue | `scaleform_dialogue` (`main.rs`) | `menuxml_dialogue` |
//! | Script message box | `scaleform_messagebox` | `menuxml_message` |
//! | Recipes (New Vegas) | — | `menuxml_recipe` |
//!
//! Each opens only when the registry's game targets that surface for the menu and it loads; the
//! native page stays the fallback (S3). A MenuXml document is a [`MenuDocument`] in
//! `UiState::menu_documents`; a movie is a `UiManager` layer whose host calls the frame's drain
//! files under its layer in `UiState::movie_calls`.

use byroredux_core::ecs::resources::menu_registry::{MenuDef, MenuGame, TargetSurface};
use byroredux_core::ecs::resources::MenuRegistry;

use crate::menuxml_document::{MenuDocument, MenuState};
use crate::App;

impl App {
    /// The open document of the menu with `code`, if any.
    pub(crate) fn menu_document_mut(&mut self, code: u32) -> Option<&mut MenuDocument> {
        self.ui.menu_documents.iter_mut().find(|document| document.code == code)
    }

    /// Open a game's menu with `code` on its document (S2) and `prepare` it; `false` when the
    /// game targets no document for it, the session has no menu archives, or it does not load.
    /// An already open document stays.
    pub(crate) fn open_menu_document(&mut self, game: MenuGame, code: u32, purpose: &str, prepare: fn(&mut MenuDocument) -> Result<(), String>) -> bool {
        if self.menu_document_mut(code).is_some() {
            return true;
        }
        let def = self.world.try_resource::<MenuRegistry>().and_then(|registry| {
            (registry.game() == game)
                .then(|| registry.table().by_code(code).cloned())
                .flatten()
                .filter(|def| def.target == TargetSurface::MenuXml)
        });
        // The inventory lists the primary path first when it records multiple variants.
        let Some((name, document)) = def.and_then(|def| {
            let document = def.document?;
            let primary = document.split(';').next()?.trim().to_owned();
            Some((def.name, primary))
        }) else {
            return false;
        };
        let assets = match crate::hud::session_menu_assets(&crate::cli_args::effective_args()) {
            Ok(Some((assets, _, _))) => assets,
            Ok(None) => {
                log::warn!("{name}: the session has no menu archives beside its ESM; {purpose} opens on the native page");
                return false;
            }
            Err(error) => {
                log::warn!("{error}; {purpose} opens on the native page");
                return false;
            }
        };
        let Some(ctx) = self.renderer.as_mut() else {
            return false;
        };
        let opened = MenuDocument::open(ctx, assets, code, name.clone(), document.clone()).and_then(|mut opened| match prepare(&mut opened) {
            Ok(()) => Ok(opened),
            Err(error) => {
                opened.close(ctx);
                Err(error)
            }
        });
        match opened {
            Ok(opened) => {
                log::info!("ui.open: {name} opened as menuxml {document} — {purpose}");
                self.ui.menu_documents.push(opened);
                true
            }
            Err(error) => {
                log::warn!("{name}: {error}; {purpose} opens on the native page");
                false
            }
        }
    }

    /// Close the document of the menu with `code` and give the world its input back when it was
    /// the last surface up; `false` when none was open.
    pub(crate) fn close_menu_document(&mut self, code: u32) -> bool {
        let Some(position) = self.ui.menu_documents.iter().position(|document| document.code == code) else {
            return false;
        };
        let document = self.ui.menu_documents.remove(position);
        if let Some(ctx) = self.renderer.as_mut() {
            document.close(ctx);
        }
        let native_page_open = self.debug_ui.as_ref().is_some_and(|ui| ui.game_menu_visible());
        if code != crate::menuxml_loading::CODE && self.ui.menu_documents.is_empty()
            && self.ui.dialogue_movie.is_none() && self.ui.message_box_movie.is_none() && !native_page_open
        {
            self.capture_world_input();
        }
        true
    }

    /// Open the conversation on the game's dialogue document (S2).
    pub(crate) fn open_dialogue_document(&mut self) -> bool {
        let Some(game) = self.world.try_resource::<MenuRegistry>().map(|registry| registry.game()) else {
            return false;
        };
        let prepare = match game {
            MenuGame::Oblivion => crate::oblivion_dialogue_ui::prepare,
            MenuGame::Fallout3NV => crate::menuxml_dialogue::prepare,
            _ => return false,
        };
        self.open_menu_document(game, crate::menuxml_dialogue::DIALOGUE_MENU_CODE, "the conversation", prepare)
    }

    /// M48 GUI-PAGE-004 — the dialogue document's frame: apply what its input asked, then present
    /// the conversation's snapshot when it changed; a conversation that ended closes it.
    pub(crate) fn step_dialogue_document(&mut self) {
        let code = crate::menuxml_dialogue::DIALOGUE_MENU_CODE;
        let Some(document) = self.menu_document_mut(code) else {
            return;
        };
        if matches!(document.state, MenuState::OblivionDialogue(_)) {
            self.step_oblivion_dialogue_document();
            return;
        }
        let mut actions: Vec<_> = document.renderer.take_activations().iter().filter_map(crate::menuxml_dialogue::action_of).collect();
        if let MenuState::FalloutDialogue(input) = &mut document.state {
            actions.extend(input.take_leave());
        }
        let npc = self.world.try_resource::<crate::systems::npc_dialogue::DialogueSurfaceState>().and_then(|surface| surface.npc);
        let snapshot = crate::systems::npc_dialogue::dialogue_snapshot(&self.world);
        let mut left = false;
        for action in actions {
            let call = match action {
                crate::menuxml_dialogue::DocumentAction::Skip => crate::scaleform_dialogue::DialogueCall::Skip,
                crate::menuxml_dialogue::DocumentAction::SelectTopic(index) => crate::scaleform_dialogue::DialogueCall::SelectTopic(index),
                // #7860 — `end_open_conversation`, as the Oblivion document's Escape does.
                crate::menuxml_dialogue::DocumentAction::Leave => crate::scaleform_dialogue::DialogueCall::Close,
            };
            left |= call == crate::scaleform_dialogue::DialogueCall::Close;
            crate::scaleform_dialogue::apply(&self.world, npc, snapshot.as_ref(), call);
        }
        if npc.is_none() || left {
            self.close_menu_document(code);
            return;
        }
        let snapshot = crate::systems::npc_dialogue::dialogue_snapshot(&self.world);
        if let (Some(snapshot), Some(document)) = (snapshot.as_ref(), self.menu_document_mut(code)) {
            crate::menuxml_dialogue::feed(document, snapshot);
        }
    }

    fn step_oblivion_dialogue_document(&mut self) {
        use crate::oblivion_dialogue_ui::{Action, feed};
        use crate::systems::npc_dialogue::{dialogue_snapshot, end_open_conversation, select_topic_by_form_id};

        let code = crate::menuxml_dialogue::DIALOGUE_MENU_CODE;
        let Some(snapshot) = dialogue_snapshot(&self.world) else {
            self.close_menu_document(code);
            return;
        };
        let Some(document) = self.menu_document_mut(code) else { return };
        let Some(driver) = document.state.oblivion_dialogue_mut() else { return };
        let refresh = match driver.take_action() {
            Some(Action::Close) => {
                end_open_conversation(&self.world);
                self.close_menu_document(code);
                return;
            }
            Some(Action::Skip) => {
                crate::scaleform_dialogue::apply(&self.world, Some(snapshot.npc), Some(&snapshot), crate::scaleform_dialogue::DialogueCall::Skip);
                true
            }
            Some(Action::Select(npc, topic))
                if snapshot.npc == npc && !snapshot.speaking && snapshot.topics.iter().any(|entry| entry.topic_form_id == topic) =>
            {
                if let Err(error) = select_topic_by_form_id(&self.world, npc, topic) {
                    log::warn!("Oblivion dialogue: topic {topic:08X} was unavailable: {error}");
                }
                true
            }
            Some(Action::Scroll(delta)) if driver.scroll(&mut document.renderer, delta) => {
                document.signature = None;
                false
            }
            _ => false,
        };
        let snapshot = if refresh { dialogue_snapshot(&self.world) } else { Some(snapshot) };
        if let (Some(snapshot), Some(document)) = (snapshot.as_ref(), self.menu_document_mut(code)) {
            feed(document, snapshot);
        }
    }

    /// Q1 — open the front script message box on the game's own surface: Skyrim's
    /// `interface\messagebox.swf` (S1) or Fallout 3 / New Vegas's `menus\message_menu.xml` (S2);
    /// `false` when the game has neither or it does not load (the native page takes the box).
    pub(crate) fn open_message_box_surface(&mut self) -> bool {
        if self.ui.message_box_movie.is_some() || self.menu_document_mut(crate::menuxml_message::MESSAGE_MENU_CODE).is_some() {
            return true;
        }
        let Some(game) = self.world.try_resource::<MenuRegistry>().map(|registry| registry.game()) else {
            return false;
        };
        let prepare = match game {
            MenuGame::Oblivion => crate::menuxml_message::prepare_oblivion,
            MenuGame::Fallout3NV => crate::menuxml_message::prepare,
            _ => return self.open_message_box_movie(),
        };
        self.open_menu_document(game, crate::menuxml_message::MESSAGE_MENU_CODE, "the message box", prepare)
    }

    fn open_message_box_movie(&mut self) -> bool {
        let target = self.world.try_resource::<MenuRegistry>().and_then(|registry| {
            (registry.game() == MenuGame::Skyrim)
                .then(|| registry.table().by_name(crate::scaleform_messagebox::MENU).cloned())
                .flatten()
                .filter(|def| def.target == TargetSurface::Movie)
                // #7861 — a movie that never showed its clip this session stays on the native page.
                .filter(|def| !self.ui.unready_movies.contains(def.name.as_str()))
                .map(|def| (def, registry.game()))
        });
        let Some((def, game)) = target else {
            return false;
        };
        match self.open_movie_menu(&def.name, def.document.as_deref(), game) {
            Ok(line) => {
                log::info!("{line} — the message box's surface (Q1)");
                let layer = def.document.as_deref().map(byroredux_ui::UiManager::installed_menu_name).unwrap_or(def.name);
                if let Some(movie) = self.ui.manager.as_ref().and_then(|manager| manager.layer(&layer)) {
                    let bridge = movie.host_bridge();
                    for method in crate::scaleform_messagebox::SERVED_METHODS {
                        bridge.register_method(method);
                    }
                }
                self.ui.movie_calls.insert(layer.clone(), Vec::new());
                self.ui.message_box_movie = Some(crate::scaleform_messagebox::MessageBoxMovie::new(layer));
                true
            }
            Err(error) => {
                log::warn!("{error}; the message box opens on the native page");
                false
            }
        }
    }

    /// The message box surface's frame: answer the front box with the button the player chose,
    /// present the next one, and close the surface once none waits (answered here, by `ui.answer`
    /// or by a perk's activate choice).
    pub(crate) fn step_message_box(&mut self) {
        let code = crate::menuxml_message::MESSAGE_MENU_CODE;
        let choices: Vec<usize> = if let Some(movie) = self.ui.message_box_movie.as_ref() {
            let calls = self.ui.movie_calls.get_mut(&movie.layer).map(std::mem::take).unwrap_or_default();
            calls.iter().filter_map(crate::scaleform_messagebox::decode).collect()
        } else if let Some(document) = self.menu_document_mut(code) {
            document.renderer.take_activations().iter().filter_map(crate::menuxml_message::choice_of).collect()
        } else {
            return;
        };
        // One answer per box: a second click in the same frame landed on the box it answered.
        if let Some(choice) = choices.first() {
            crate::notifications::answer_message_box(&self.world, Some(*choice));
            if let Some(movie) = self.ui.message_box_movie.as_mut() {
                movie.answered();
            }
            if let Some(document) = self.menu_document_mut(code) {
                document.signature = None;
            }
        }
        let Some(message) = crate::notifications::front_message_box(&self.world) else {
            self.close_message_box_surface();
            return;
        };
        let labels = crate::ui_labels(&self.world);
        let ok = labels.text("Ok");
        if let Some(movie) = self.ui.message_box_movie.as_mut() {
            let readiness = self.ui.manager.as_mut().and_then(|manager| manager.layer_mut(&movie.layer)).map(|layer| movie.feed(layer, &message, ok));
            if readiness == Some(crate::movie_readiness::Readiness::TimedOut) {
                self.abandon_message_box_movie();
            }
        } else {
            let game = self.world.try_resource::<MenuRegistry>().map(|registry| registry.game());
            if let (Some(game), Some(document)) = (game, self.menu_document_mut(code)) {
                crate::menuxml_message::feed(document, game, &message, ok);
            }
        }
    }

    /// #7861 — the movie loaded but never exposed its message box clip: the box moves to the
    /// native page, and later boxes this session open there directly.
    fn abandon_message_box_movie(&mut self) {
        log::warn!("{}: the movie never exposed its message box clip; the box moves to the native page", crate::scaleform_messagebox::MENU);
        self.ui.unready_movies.insert(crate::scaleform_messagebox::MENU);
        self.close_message_box_surface();
        self.open_native_message_box();
    }

    /// Close whichever message box surface is up.
    pub(crate) fn close_message_box_surface(&mut self) {
        if let Some(movie) = self.ui.message_box_movie.take() {
            self.ui.movie_calls.remove(&movie.layer);
            self.drop_movie_layer(&movie.layer);
            if self.ui.menu_documents.is_empty() && self.ui.dialogue_movie.is_none() {
                self.capture_world_input();
            }
        }
        self.close_menu_document(crate::menuxml_message::MESSAGE_MENU_CODE);
    }
}

/// The movies the engine feeds (S1): the HUD driver's, and the drivers above.
const FED_MOVIES: [&str; 6] = ["HUD Menu", crate::scaleform_dialogue::MENU, crate::scaleform_messagebox::MENU, crate::scaleform_rest::MENU, crate::scaleform_loading::MENU, crate::scaleform_console::MENU];
/// Documents fed on both MenuXml tracks, by `MenuMode` code.
const FED_DOCUMENTS: [u32; 3] = [1004, crate::menuxml_message::MESSAGE_MENU_CODE, crate::menuxml_dialogue::DIALOGUE_MENU_CODE];
/// The native pages the engine opens from a game action or the player (S3); barter needs the
/// game's barter rules (`BarterRules`), which only some games carry.
const NATIVE_PAGES: [&str; 6] = ["Inventory", "Book", "Pause", "Dialogue", "MessageBox", "Crafting"];

/// PRD §8 *Menu surface coverage*: per surface class, how many of the game's menus (the
/// registry's table, built from the Phase 0 inventory) the engine can put up, and how.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SurfaceCoverage {
    /// S1: the movie loads when the menu opens (`ui.open`, a script request).
    pub(crate) movie: usize,
    /// …of which the engine feeds with live game state.
    pub(crate) movie_fed: usize,
    /// S2: a document the engine opens and feeds.
    pub(crate) document: usize,
    /// S3: a native page stands in.
    pub(crate) native: usize,
    /// S4: no surface (the menu is recorded).
    pub(crate) absent: usize,
}

impl SurfaceCoverage {
    /// The menus with a surface (S1–S3), and every menu.
    pub(crate) fn covered(&self) -> (usize, usize) {
        let covered = self.movie + self.document + self.native;
        (covered, covered + self.absent)
    }
}

/// The surface the engine gives one menu of `registry`'s table (PRD §8 *Menu surface coverage*); `barter` says
/// whether the game has barter rules (its barter page can open). The shared Fallout 4 table also backs Starfield and
/// Fallout 76, so the container movie counts only when `fallout4` (an actual Fallout 4 load).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuSurfaceKind {
    /// S1: the movie loads when the menu opens; `fed` when the engine feeds it live game state.
    Movie { fed: bool },
    /// S2: a document the engine opens and feeds.
    Document,
    /// S3: a native page stands in.
    Native,
    /// S4: no surface (the menu is recorded).
    Absent,
}

impl MenuSurfaceKind {
    /// Whether the engine reads the menu's own movie or document: a replacement of any other is never read (#7882).
    pub(crate) fn reads_document(self) -> bool {
        matches!(self, Self::Movie { .. } | Self::Document)
    }
}

/// [`MenuSurfaceKind`] of `def`, one menu of `registry`'s table.
pub(crate) fn menu_surface(registry: &MenuRegistry, def: &MenuDef, barter: bool, fallout4: bool) -> MenuSurfaceKind {
    let page_opens = |surface: &TargetSurface| match surface {
        TargetSurface::Native(page) => NATIVE_PAGES.contains(&page.as_str()) || (barter && page == "Barter"),
        _ => false,
    };
    let chargen = registry.game() == MenuGame::Fallout3NV;
    let code = def.code.unwrap_or(0);
    let skyrim_items = registry.game() == MenuGame::Skyrim
        && (matches!(def.name.as_str(), "InventoryMenu" | "ContainerMenu") || (barter && def.name == "BarterMenu"));
    let fallout4_container = fallout4 && registry.game() == MenuGame::Fallout4 && def.name == "ContainerMenu";
    if skyrim_items || fallout4_container {
        // These drivers open the movies from player or container state.
        return MenuSurfaceKind::Movie { fed: true };
    }
    match &def.target {
        TargetSurface::Movie if def.document.is_some() => MenuSurfaceKind::Movie { fed: FED_MOVIES.contains(&def.name.as_str()) },
        TargetSurface::MenuXml if FED_DOCUMENTS.contains(&code)
            || crate::menuxml_rest::supports_document(registry.game(), code)
            || (registry.game() == MenuGame::Fallout3NV && matches!(code,
                crate::menuxml_inventory::INVENTORY_CODE | crate::menuxml_container::CONTAINER_CODE
                | crate::menuxml_quantity::QUANTITY_CODE | crate::menuxml_barter::BARTER_CODE
                | crate::menuxml_loading::CODE | crate::menuxml_pause::DOCUMENT_CODE
                | crate::menuxml_level_up::CODE | crate::menuxml_vats::CODE | crate::menuxml_recipe::RECIPE_CODE))
            || (registry.game() == MenuGame::Oblivion && matches!(code,
                crate::menuxml_inventory::INVENTORY_CODE | crate::menuxml_container::CONTAINER_CODE
                | crate::menuxml_quantity::QUANTITY_CODE)) => MenuSurfaceKind::Document,
        target if page_opens(target) || page_opens(&def.fallback) => MenuSurfaceKind::Native,
        _ if chargen && crate::chargen::ChargenScreen::MENU_CODES.contains(&code) => MenuSurfaceKind::Native,
        _ => MenuSurfaceKind::Absent,
    }
}

/// Measure [`SurfaceCoverage`] over `registry`'s table ([`menu_surface`] per menu).
pub(crate) fn surface_coverage(registry: &MenuRegistry, barter: bool, fallout4: bool) -> SurfaceCoverage {
    let mut coverage = SurfaceCoverage::default();
    for def in registry.table().menus() {
        match menu_surface(registry, def, barter, fallout4) {
            MenuSurfaceKind::Movie { fed } => {
                coverage.movie += 1;
                coverage.movie_fed += usize::from(fed);
            }
            MenuSurfaceKind::Document => coverage.document += 1,
            MenuSurfaceKind::Native => coverage.native += 1,
            MenuSurfaceKind::Absent => coverage.absent += 1,
        }
    }
    coverage
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The coverage ROADMAP's compatibility matrix publishes for wave 1 (Skyrim SE, New Vegas).
    /// A menu gaining or losing a surface moves these numbers: re-measure and update the matrix.
    #[test]
    fn wave_one_menu_surface_coverage_is_the_published_one() {
        let skyrim = surface_coverage(&MenuRegistry::new(MenuGame::Skyrim), true, false);
        assert_eq!(skyrim, SurfaceCoverage { movie: 26, movie_fed: 9, document: 0, native: 2, absent: 18 });
        assert_eq!(skyrim.covered(), (28, 46));
        let new_vegas = surface_coverage(&MenuRegistry::new(MenuGame::Fallout3NV), true, false);
        assert_eq!(new_vegas, SurfaceCoverage { movie: 0, movie_fed: 0, document: 13, native: 5, absent: 31 });
        assert_eq!(new_vegas.covered(), (18, 49));
        // Oblivion also serves inventory, container and stack quantity on their documents.
        let oblivion = surface_coverage(&MenuRegistry::new(MenuGame::Oblivion), false, false);
        assert_eq!(oblivion, SurfaceCoverage { movie: 0, movie_fed: 0, document: 8, native: 1, absent: 45 });
        assert_eq!(oblivion.covered(), (9, 54));
    }
}
