//! New Vegas's authored recipe screen (`menus\recipe_menu.xml`, `RecipeMenu` 1077), fed by the open crafting
//! session. It shows the same snapshot as the native crafting page and sends the same actions, so a craft is
//! previewed, then confirmed, whichever surface is up (crafting-support PRD CRFT-UI-001, -003, -005). The native
//! page stays the fallback.
//!
//! Not served: the sub-category filter arrows (the snapshot carries no sub-category), the item icon and the item
//! statistics panel. A game whose menu archives hold no `recipe_menu.xml` (Fallout 3) takes the native page.

use byroredux_core::ecs::resources::menu_registry::MenuGame;
use byroredux_core::ecs::World;
use byroredux_menuxml::MenuRenderer;
use byroredux_native_ui::{CraftingAction, CraftingRecipeView, CraftingSnapshot};
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseWheelDelta, UiNamedKey};

use crate::menuxml_document::MenuDocument;
use crate::menuxml_inventory::{button, flag};

pub(crate) const RECIPE_CODE: u32 = 1077;
const ACCEPT: &str = "RM_ButtonX";
const EXIT: &str = "RM_ButtonB";
const ROW_TEMPLATE: &str = "RM_list_template";
const LIST: &str = "RM_Items_InventoryList";
const RECIPE_ROW: &str = "RecipeRow";
const RECIPE_ROWS: usize = 6;
const DETAIL_ROW: &str = "RecipeDetailRow";
const DETAIL_ROWS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Input {
    Accept,
    /// Leaves the preview, or the menu when there is none.
    Back,
}

/// What the driver is to do with an input, given what the menu shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    Craft(CraftingAction),
    Close,
}

#[derive(Default)]
pub(crate) struct RecipeInput {
    view: CraftingSnapshot,
    selected: usize,
    offset: usize,
    /// The first right-hand line shown, for a recipe with more lines than rows.
    detail_offset: usize,
    pending: Option<Input>,
    dirty: bool,
}

impl RecipeInput {
    fn recipe(&self) -> Option<&CraftingRecipeView> {
        self.view.recipes.get(self.selected)
    }

    fn select(&mut self, index: usize) {
        let index = index.min(self.view.recipes.len().saturating_sub(1));
        if index != self.selected {
            self.selected = index;
            self.detail_offset = 0;
        }
    }

    fn step_selection(&mut self, amount: isize) {
        // A preview is of one recipe: the list holds still until it is confirmed or left.
        if self.view.preview.is_none() {
            self.select(self.selected.saturating_add_signed(amount));
        }
    }

    fn scroll_detail(&mut self, amount: isize) {
        let last = detail_lines(&self.view, self.recipe()).len().saturating_sub(DETAIL_ROWS);
        self.detail_offset = self.detail_offset.saturating_add_signed(amount).min(last);
    }

    /// The pending input as the step it means now.
    fn take_step(&mut self) -> Option<Step> {
        let input = self.pending.take()?;
        match (input, self.view.preview.as_ref()) {
            (Input::Accept, Some(preview)) => Some(Step::Craft(CraftingAction::Confirm { token: preview.token })),
            (Input::Accept, None) => self
                .recipe()
                .filter(|recipe| recipe.craftable)
                .map(|recipe| Step::Craft(CraftingAction::Preview { recipe: recipe.form_id })),
            (Input::Back, Some(_)) => Some(Step::Craft(CraftingAction::Cancel)),
            (Input::Back, None) => Some(Step::Close),
        }
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        match event {
            UiInputEvent::FocusLost => renderer.cancel_pointer(),
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::Escape | UiNamedKey::Tab) | UiLogicalKey::Character('x' | 'X') => {
                    self.pending = Some(Input::Back)
                }
                UiLogicalKey::Named(UiNamedKey::Enter) | UiLogicalKey::Character('a' | 'A' | ' ') => {
                    self.pending = Some(Input::Accept)
                }
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => self.step_selection(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowDown) => self.step_selection(1),
                UiLogicalKey::Named(UiNamedKey::ArrowLeft) => self.scroll_detail(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowRight) => self.scroll_detail(1),
                _ => return false,
            },
            UiInputEvent::MouseWheel { delta } => {
                let (UiMouseWheelDelta::Lines(y) | UiMouseWheelDelta::Pixels(y)) = *delta;
                if y != 0.0 {
                    self.step_selection(if y > 0.0 { -1 } else { 1 });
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
                        EXIT => self.pending = Some(Input::Back),
                        ACCEPT => self.pending = Some(Input::Accept),
                        _ => {
                            if let Some(slot) = name
                                .strip_prefix(RECIPE_ROW)
                                .and_then(|slot| slot.parse::<usize>().ok())
                                .filter(|&slot| slot < RECIPE_ROWS && self.view.preview.is_none())
                            {
                                self.select(self.offset + slot);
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

/// `Iron Ingot  2/5`: held against needed.
fn material_line((name, need, have): &(String, u32, u32)) -> String {
    format!("{name}  {have}/{need}")
}

/// The right-hand lines: the preview waiting for confirmation, or the selected recipe's blocking reason, materials
/// and result (CRFT-UI-001).
fn detail_lines(view: &CraftingSnapshot, recipe: Option<&CraftingRecipeView>) -> Vec<String> {
    if let Some(preview) = &view.preview {
        let mut lines = vec![format!("Craft {}? Accept to confirm.", preview.name)];
        lines.extend(preview.consume.iter().map(material_line));
        lines.extend(preview.receive.iter().map(|line| format!("-> {line}")));
        return lines;
    }
    let Some(recipe) = recipe else {
        return vec!["No recipes.".to_owned()];
    };
    let mut lines: Vec<String> = recipe.blocked.iter().cloned().collect();
    lines.extend(recipe.ingredients.iter().map(material_line));
    if recipe.results.is_empty() {
        lines.push(format!("-> {}", titled(recipe)));
    } else {
        lines.extend(recipe.results.iter().map(|line| format!("-> {line}")));
    }
    lines
}

fn titled(recipe: &CraftingRecipeView) -> String {
    if recipe.count > 1 {
        format!("{} ({})", recipe.name, recipe.count)
    } else {
        recipe.name.clone()
    }
}

/// A block of list rows the driver instantiates from the document's row template.
struct Rows {
    parent: &'static str,
    prefix: &'static str,
    count: usize,
    origin: (f32, f32),
    size: (f32, f32),
    clickable: bool,
}

const RECIPES: Rows = Rows { parent: LIST, prefix: RECIPE_ROW, count: RECIPE_ROWS, origin: (0.0, 0.0), size: (420.0, 60.0), clickable: true };
/// The document names both its "Ingredients" heading and the list under it `RM_Items_IngredientList`, and a name
/// finds the first, so these rows sit in the side's rect at the list's authored place.
const DETAILS: Rows = Rows { parent: "RM_ContainerRect", prefix: DETAIL_ROW, count: DETAIL_ROWS, origin: (40.0, 270.0), size: (440.0, 38.0), clickable: false };

fn add_rows(renderer: &mut MenuRenderer, rows: &Rows) -> Result<(), String> {
    for slot in 0..rows.count {
        let name = format!("{}{slot}", rows.prefix);
        renderer.instantiate_template(ROW_TEMPLATE, rows.parent, &name).map_err(|error| error.to_string())?;
        for (trait_name, value) in [
            ("x", rows.origin.0),
            ("y", rows.origin.1 + slot as f32 * rows.size.1),
            ("width", rows.size.0),
            ("height", rows.size.1),
            ("locus", 2.0),
            ("target", flag(rows.clickable)),
        ] {
            renderer.set_override(&name, trait_name, value);
        }
    }
    Ok(())
}

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for tile in [ACCEPT, EXIT, LIST, DETAILS.parent, "RM_ItemsTitle", "RM_MadeAtVariable", "RM_SkillRequirement"] {
        if renderer.tile(tile).is_none() {
            return Err(format!("{} is missing {tile}", document.document));
        }
    }
    renderer.set_override(LIST, "target", 0.0);
    renderer.set_override(LIST, "_scrollbar_vis", 0.0);
    for rows in [&RECIPES, &DETAILS] {
        add_rows(renderer, rows).map_err(|error| format!("{}: {error}", document.document))?;
    }
    for tile in ["RM_Items_LeftFilterArrow", "RM_Items_RightFilterArrow", "RM_ItemIcon", "RM_ItemData", "lb_highlight_box"] {
        renderer.set_override(tile, "visible", 0.0);
    }
    renderer.set_override("RM_ItemsTitle", "target", 0.0);
    // The headings are `&-s…;` game settings the packed executable holds, so the engine supplies the words.
    for (tile, text) in [
        ("RM_ItemsTitle", "Recipes"),
        ("RM_ContainerTitle", "Made At"),
        ("RM_SkillRequirementHeader", "Skill Requirement"),
        ("RM_Items_IngredientList", "Ingredients"),
    ] {
        renderer.set_override_str(tile, "string", text);
    }
    renderer.set_override_str(ACCEPT, "_PCButtonText", "");
    renderer.set_override_str(EXIT, "_PCButtonText", "");
    button(renderer, EXIT, "Exit", 45.0, true);
    document.fallout_recipe = Some(RecipeInput { dirty: true, ..Default::default() });
    Ok(())
}

/// Show `view` when it, the selection or the scroll changed. `requirement` words the selected recipe's skill gate.
fn feed(document: &mut MenuDocument, view: CraftingSnapshot, requirement: impl Fn(u32) -> Option<String>) {
    let Some(state) = document.fallout_recipe.as_mut() else {
        return;
    };
    if !state.dirty && state.view == view {
        return;
    }
    // The selection follows its recipe when the list changes under it.
    let held = state.recipe().map(|recipe| recipe.form_id);
    state.view = view;
    state.dirty = false;
    let count = state.view.recipes.len();
    let at = held.and_then(|form| state.view.recipes.iter().position(|recipe| recipe.form_id == form));
    match at {
        Some(index) => state.selected = index,
        None => {
            state.selected = state.selected.min(count.saturating_sub(1));
            state.detail_offset = 0;
        }
    }
    state.offset = state
        .offset
        .min(state.selected)
        .min(count.saturating_sub(RECIPE_ROWS))
        .max(state.selected.saturating_sub(RECIPE_ROWS - 1));

    let renderer = &mut document.renderer;
    let row = |renderer: &mut MenuRenderer, name: &str, slot: usize, text: Option<String>| {
        renderer.set_override(name, "visible", flag(text.is_some()));
        renderer.set_override(name, "listindex", if text.is_some() { slot as f32 } else { -1.0 });
        if let Some(text) = text {
            renderer.set_override_str(name, "string", &text);
            renderer.set_override_str(name, "_Value", "");
        }
    };
    for slot in 0..RECIPE_ROWS {
        let index = state.offset + slot;
        let text = state.view.recipes.get(index).map(|recipe| {
            let selected = if index == state.selected { "> " } else { "  " };
            let blocked = if recipe.craftable { "" } else { " (blocked)" };
            format!("{selected}{}{blocked}", titled(recipe))
        });
        row(renderer, &format!("{RECIPE_ROW}{slot}"), slot, text);
    }
    let lines = detail_lines(&state.view, state.recipe());
    state.detail_offset = state.detail_offset.min(lines.len().saturating_sub(DETAIL_ROWS));
    let more = lines.len() > state.detail_offset + DETAIL_ROWS;
    for slot in 0..DETAIL_ROWS {
        let mut text = lines.get(state.detail_offset + slot).cloned();
        if more && slot == DETAIL_ROWS - 1 {
            text = Some("more: right arrow".to_owned());
        }
        row(renderer, &format!("{DETAIL_ROW}{slot}"), slot, text);
    }
    renderer.set_override_str("RM_MadeAtVariable", "string", &state.view.bench_name);
    let gate = state.recipe().and_then(|recipe| requirement(recipe.form_id));
    renderer.set_override_str("RM_SkillRequirement", "string", gate.as_deref().unwrap_or("None"));
    let ready = state.view.preview.is_some() || state.recipe().is_some_and(|recipe| recipe.craftable);
    renderer.set_override(ACCEPT, "target", flag(ready));
    renderer.set_override(ACCEPT, "_y", 0.0);
    renderer.set_override_str(ACCEPT, "string", "Accept");
    renderer.set_override_str(EXIT, "string", if state.view.preview.is_some() { "Cancel" } else { "Exit" });
    document.touch();
}

/// The session's snapshot and skill gates, shown on `document`; `false` when no session is open.
fn present(world: &World, document: &mut MenuDocument) -> bool {
    let Some(view) = crate::crafting::snapshot(world) else {
        return false;
    };
    feed(document, view, |recipe| crate::crafting::skill_requirement(world, recipe));
    true
}

impl crate::App {
    /// Open the crafting session on the game's recipe document; `false` when the game has none or it does not load.
    pub(crate) fn open_fallout_recipes(&mut self) -> bool {
        // A new station starts from the top of its own list.
        self.close_menu_document(RECIPE_CODE);
        if !self.open_menu_document(MenuGame::Fallout3NV, RECIPE_CODE, "crafting", prepare) {
            return false;
        }
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.release_world_input_for_ui();
        self.step_fallout_recipes();
        true
    }

    pub(crate) fn close_fallout_recipes(&mut self) {
        crate::crafting::end_crafting(&self.world);
        self.close_menu_document(RECIPE_CODE);
    }

    /// The document's frame: apply what its input asked, then show the session; a session that ended (a lost
    /// station, a loaded save) closes it.
    pub(crate) fn step_fallout_recipes(&mut self) {
        let Some(step) = self.menu_document_mut(RECIPE_CODE).and_then(|document| document.fallout_recipe.as_mut()).map(RecipeInput::take_step) else {
            return;
        };
        match step {
            Some(Step::Close) => return self.close_fallout_recipes(),
            // A refusal is player feedback, as on the native page.
            Some(Step::Craft(action)) => {
                if let Err(reason) = crate::crafting::apply_action(&self.world, action) {
                    crate::notifications::push(&self.world, reason);
                }
            }
            None => {}
        }
        let open = self
            .ui
            .menu_documents
            .iter_mut()
            .find(|document| document.code == RECIPE_CODE)
            .is_some_and(|document| present(&self.world, document));
        if !open {
            self.close_fallout_recipes();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_native_ui::CraftingPreviewView;

    fn recipe(form_id: u32, name: &str, craftable: bool) -> CraftingRecipeView {
        CraftingRecipeView {
            form_id,
            name: name.to_owned(),
            count: 1,
            ingredients: vec![("Brahmin Steak".to_owned(), 1, u32::from(craftable))],
            craftable,
            blocked: (!craftable).then(|| "not enough Brahmin Steak (0 of 1)".to_owned()),
            results: Vec::new(),
        }
    }

    fn view() -> CraftingSnapshot {
        CraftingSnapshot {
            bench_name: "Campfire".to_owned(),
            recipes: vec![recipe(1, "Cooked Steak", true), recipe(2, "Jerky", false)],
            preview: None,
        }
    }

    #[test]
    fn accept_previews_then_confirms_and_back_leaves_the_preview_first() {
        let mut state = RecipeInput { view: view(), ..Default::default() };
        let step = |state: &mut RecipeInput, input| {
            state.pending = Some(input);
            state.take_step()
        };
        assert_eq!(step(&mut state, Input::Accept), Some(Step::Craft(CraftingAction::Preview { recipe: 1 })));
        assert_eq!(step(&mut state, Input::Back), Some(Step::Close));
        state.step_selection(1);
        assert_eq!(step(&mut state, Input::Accept), None, "a blocked recipe is not previewed");
        state.view.preview = Some(CraftingPreviewView { token: 7, name: "Cooked Steak".to_owned(), ..Default::default() });
        assert_eq!(step(&mut state, Input::Accept), Some(Step::Craft(CraftingAction::Confirm { token: 7 })));
        assert_eq!(step(&mut state, Input::Back), Some(Step::Craft(CraftingAction::Cancel)));
        let held = state.selected;
        state.step_selection(-1);
        assert_eq!(state.selected, held, "the list holds still under a preview");
    }

    /// CRFT-UI-001: the blocking reason, materials against what is held, and the result.
    #[test]
    fn a_blocked_recipe_shows_its_reason_materials_and_result() {
        let view = view();
        assert_eq!(
            detail_lines(&view, view.recipes.get(1)),
            ["not enough Brahmin Steak (0 of 1)", "Brahmin Steak  0/1", "-> Jerky"]
        );
        assert_eq!(detail_lines(&CraftingSnapshot::default(), None), ["No recipes."]);
    }

    #[test]
    #[ignore = "needs Fallout New Vegas game data on disk"]
    fn installed_new_vegas_recipe_document_takes_a_craft() {
        use byroredux_ui::UiMouseButton;
        let data = byroredux_plugin::esm::test_paths::fnv_data_dir();
        let assets = crate::hud::HudAssets::open_in(crate::hud::HudGameProfile::fallout_nv(), &data).unwrap();
        let mut document = MenuDocument::headless(RECIPE_CODE, "Recipe", "menus\\recipe_menu.xml", assets, crate::menuxml_container::CANVAS);
        prepare(&mut document).unwrap();
        feed(&mut document, view(), |_| Some("Survival 25".to_owned()));
        let click = |document: &mut MenuDocument, name: &str| {
            let tile = document.renderer.tile(name).unwrap();
            let hit = document
                .renderer
                .hit_targets()
                .into_iter()
                .find(|hit| hit.tile == tile)
                .unwrap_or_else(|| panic!("{name} must be clickable"));
            let x = f64::from(hit.rect.x + hit.rect.w / 2.0);
            let y = f64::from(hit.rect.y + hit.rect.h / 2.0);
            for event in [
                UiInputEvent::MouseDown { x, y, button: UiMouseButton::Left },
                UiInputEvent::MouseUp { x, y, button: UiMouseButton::Left },
            ] {
                document.fallout_recipe.as_mut().unwrap().route(&mut document.renderer, &event);
            }
        };
        click(&mut document, "RecipeRow1");
        assert_eq!(document.fallout_recipe.as_ref().unwrap().selected, 1);
        click(&mut document, "RecipeRow0");
        feed(&mut document, view(), |_| None);
        click(&mut document, ACCEPT);
        assert_eq!(
            document.fallout_recipe.as_mut().unwrap().take_step(),
            Some(Step::Craft(CraftingAction::Preview { recipe: 1 }))
        );
        click(&mut document, EXIT);
        assert_eq!(document.fallout_recipe.as_mut().unwrap().take_step(), Some(Step::Close));
        assert!(document.render().as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        if let Some(out) = std::env::var_os("BYRO_RECIPE_MENU_DUMP") {
            std::fs::write(out, document.render()).unwrap();
        }
    }
}
