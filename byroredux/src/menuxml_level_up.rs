//! Drive Fallout 3 and New Vegas's installed level-up pages.

use byroredux_core::character::{CharacterLevel, CharacterRuleset, LevelUpPoints};
use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuRegistry};
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::ui_labels::UiLabels;
use byroredux_menuxml::{MenuRenderer, TileHit};
use byroredux_scripting::perk_entry_points::plan_take_perk_with_skill_increases;
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiNamedKey};

use crate::menu_xml_input::wheel_step;
use crate::level_up::{confirm_fallout, skill_room, skill_value};
use crate::menuxml_document::{MenuDocument, MenuState};
use crate::menuxml_inventory::{button, flag};

pub(crate) const CODE: u32 = crate::menuxml_rest::LEVEL_UP_CODE;
pub(crate) const MENU: &str = "LevelUpMenu";
pub(crate) const CANVAS: (u32, u32) = (1280, 900);
const SKILLS: &str = "LUM_SkillList";
const PERKS: &str = "LUM_PerkList";
const CONTINUE: &str = "LUM_ContinueButton";
const RESET: &str = "LUM_ResetButton";
const BACK: &str = "LUM_BackButton";
const SKILL_SLOTS: usize = 15;
const PERK_SLOTS: usize = 12;
const ROW_HEIGHT: f32 = 45.0;

#[derive(Clone)]
struct Choice {
    form: u32,
    name: String,
    description: String,
}

struct Skill {
    choice: Choice,
    current: f32,
    added: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Skills,
    Perks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Continue,
    Cancel,
}

/// Lets a cancel, or a bank with nothing spendable, wait until rewards change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RewardKey {
    player: EntityId,
    level: u16,
    skills: u32,
    perks: u32,
}

impl RewardKey {
    fn read(world: &World) -> Option<Self> {
        let player = crate::systems::PlayerEntity::get(world)?;
        let rewards = *world.get::<LevelUpPoints>(player)?;
        let level = world.get::<CharacterLevel>(player)?.level;
        (rewards.skill_points > 0 || rewards.perk_points > 0).then_some(Self {
            player,
            level,
            skills: rewards.skill_points,
            perks: rewards.perk_points,
        })
    }
}

pub(crate) struct LevelUpMenu {
    key: RewardKey,
    skills: Vec<Skill>,
    skill_budget: u32,
    perk_options: Vec<Choice>,
    chosen_perk: Option<u32>,
    page: Page,
    skill_index: usize,
    perk_index: usize,
    perk_offset: usize,
    action: Option<Action>,
    labels: UiLabels,
}

fn named<'a>(name: &'a str, editor_id: &'a str) -> &'a str {
    if name.is_empty() { editor_id } else { name }
}

fn perk_choices(world: &World, player: EntityId, increases: &[(u32, f32)]) -> Vec<Choice> {
    let Some(index) = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return Vec::new();
    };
    let mut choices: Vec<_> = index
        .perks
        .values()
        .filter(|perk| perk.playable && !perk.hidden && !perk.is_trait)
        .filter_map(|perk| {
            let take =
                plan_take_perk_with_skill_increases(world, player, perk.form_id, increases).ok()?;
            let next = index.perks.get(&take.perk)?;
            Some(Choice {
                form: perk.form_id,
                name: named(&next.full_name, &next.editor_id).to_owned(),
                description: next.description.clone(),
            })
        })
        .collect();
    choices.sort_by(|a, b| a.name.cmp(&b.name).then(a.form.cmp(&b.form)));
    choices
}

impl LevelUpMenu {
    fn open(world: &World, key: RewardKey) -> Option<Self> {
        let index = world
            .try_resource::<crate::components::LoadedCellIndex>()?
            .0
            .clone();
        let roster = world.try_resource::<CharacterRuleset>()?.skills.skills();
        let skills = {
            let names = world.try_resource::<byroredux_scripting::ActorValueNames>()?;
            roster
                .iter()
                .filter_map(|skill| {
                    let form = names.resolve(skill.editor_id)?;
                    let info = index.actor_values.get(&form);
                    let name = info.map_or(skill.editor_id, |info| {
                        named(&info.full_name, skill.editor_id)
                    });
                    Some(Choice {
                        form,
                        name: name.to_owned(),
                        description: info.map_or_else(String::new, |info| info.description.clone()),
                    })
                })
                .collect::<Vec<_>>()
        };
        let mut skills: Vec<_> = skills
            .into_iter()
            .map(|choice| {
                let current = skill_value(world, key.player, choice.form);
                Skill {
                    choice,
                    current,
                    added: 0,
                }
            })
            .collect();
        skills.sort_by(|a, b| a.choice.name.cmp(&b.choice.name));
        let capacity = skills
            .iter()
            .map(|skill| skill_room(skill.current))
            .fold(0u32, u32::saturating_add);
        let skill_budget = key.skills.min(capacity);
        let mut menu = Self {
            key,
            skills,
            skill_budget,
            perk_options: Vec::new(),
            chosen_perk: None,
            page: Page::Skills,
            skill_index: 0,
            perk_index: 0,
            perk_offset: 0,
            action: None,
            labels: crate::ui_labels(world),
        };
        if skill_budget == 0 {
            menu.show_perks(world);
            if menu.perk_options.is_empty() {
                return None;
            }
        }
        Some(menu)
    }

    fn remaining_skills(&self) -> u32 {
        self.skill_budget - self.skills.iter().map(|skill| skill.added).sum::<u32>()
    }

    fn allocations(&self) -> Vec<(u32, u32)> {
        self.skills
            .iter()
            .filter(|skill| skill.added > 0)
            .map(|skill| (skill.choice.form, skill.added))
            .collect()
    }

    fn show_perks(&mut self, world: &World) {
        if self.key.perks == 0 {
            return;
        }
        let increases: Vec<_> = self
            .allocations()
            .into_iter()
            .map(|(form, count)| (form, count as f32))
            .collect();
        self.perk_options = perk_choices(world, self.key.player, &increases);
        self.page = Page::Perks;
        self.perk_index = 0;
        self.perk_offset = 0;
        self.chosen_perk = None;
    }

    fn ready(&self) -> bool {
        match self.page {
            Page::Skills => self.remaining_skills() == 0,
            Page::Perks => self.chosen_perk.is_some() || self.perk_options.is_empty(),
        }
    }

    fn select(&mut self, delta: isize) {
        match self.page {
            Page::Skills => {
                self.skill_index = self
                    .skill_index
                    .saturating_add_signed(delta)
                    .min(self.skills.len().saturating_sub(1));
            }
            Page::Perks => {
                self.perk_index = self
                    .perk_index
                    .saturating_add_signed(delta)
                    .min(self.perk_options.len().saturating_sub(1));
                self.perk_offset = self
                    .perk_offset
                    .min(self.perk_index)
                    .max(self.perk_index.saturating_sub(PERK_SLOTS - 1));
            }
        }
    }

    fn adjust(&mut self, add: bool) {
        let remaining = self.remaining_skills();
        match self.page {
            Page::Skills => {
                if let Some(skill) = self.skills.get_mut(self.skill_index) {
                    if add {
                        if remaining > 0 && skill.added < skill_room(skill.current) {
                            skill.added += 1;
                        }
                    } else {
                        skill.added = skill.added.saturating_sub(1);
                    }
                }
            }
            Page::Perks => {
                self.chosen_perk = self
                    .perk_options
                    .get(self.perk_index)
                    .filter(|perk| add && self.chosen_perk != Some(perk.form))
                    .map(|perk| perk.form);
            }
        }
    }

    fn back(&mut self) {
        if self.page == Page::Perks && self.skill_budget > 0 {
            self.page = Page::Skills;
            self.chosen_perk = None;
        } else {
            self.action = Some(Action::Cancel);
        }
    }

    fn reset(&mut self) {
        match self.page {
            Page::Skills => self.skills.iter_mut().for_each(|skill| skill.added = 0),
            Page::Perks => self.chosen_perk = None,
        }
    }

    fn request_continue(&mut self) {
        if self.ready() {
            self.action = Some(Action::Continue);
        }
    }

    fn activate(&mut self, renderer: &MenuRenderer, hit: TileHit) {
        let Some(name) = hit.name.as_deref() else {
            return;
        };
        match name {
            CONTINUE => self.request_continue(),
            RESET => self.reset(),
            BACK => self.back(),
            "LUM_Template_LeftArrow" | "LUM_Template_RightArrow" if self.page == Page::Skills => {
                let parent = renderer.parent_tile(hit.tile);
                if let Some(slot) = (0..self.skills.len())
                    .find(|slot| renderer.tile(&row(Page::Skills, *slot)) == parent)
                {
                    self.skill_index = slot;
                    self.adjust(name == "LUM_Template_RightArrow");
                }
            }
            _ => {
                if let Some(slot) = name
                    .strip_prefix("LevelSkill")
                    .and_then(|slot| slot.parse::<usize>().ok())
                {
                    self.skill_index = slot;
                } else if let Some(slot) = name
                    .strip_prefix("LevelPerk")
                    .and_then(|slot| slot.parse::<usize>().ok())
                {
                    self.perk_index = self.perk_offset + slot;
                    self.adjust(true);
                }
            }
        }
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        match event {
            UiInputEvent::FocusLost => renderer.cancel_pointer(),
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => self.select(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowDown) => self.select(1),
                UiLogicalKey::Named(UiNamedKey::PageUp) => self.select(-(PERK_SLOTS as isize)),
                UiLogicalKey::Named(UiNamedKey::PageDown) => self.select(PERK_SLOTS as isize),
                UiLogicalKey::Named(UiNamedKey::ArrowLeft) => self.adjust(false),
                UiLogicalKey::Named(UiNamedKey::ArrowRight) | UiLogicalKey::Character(' ') => {
                    self.adjust(true)
                }
                UiLogicalKey::Named(UiNamedKey::Enter) | UiLogicalKey::Character('a' | 'A') => {
                    self.request_continue()
                }
                UiLogicalKey::Named(UiNamedKey::Escape) | UiLogicalKey::Character('e' | 'E') => {
                    self.back()
                }
                UiLogicalKey::Character('r' | 'R') => self.reset(),
                _ => return false,
            },
            UiInputEvent::MouseWheel { delta } => {
                if let Some(step) = wheel_step(*delta) {
                    self.select(step.into());
                }
            }
            _ => {
                if !crate::menu_xml_input::route(renderer, event) {
                    return false;
                }
                for hit in renderer.take_activations() {
                    self.activate(renderer, hit);
                }
            }
        }
        self.feed(renderer);
        true
    }

    fn feed(&self, renderer: &mut MenuRenderer) {
        let skills = self.page == Page::Skills;
        let last = !skills || self.key.perks == 0;
        renderer.set_override(MENU, "_CurrentPage", f32::from(!skills));
        renderer.set_override(MENU, "_EndPage", f32::from(self.key.perks > 0));
        renderer.set_override(
            MENU,
            "_MaxPoints",
            if skills {
                self.skill_budget as f32
            } else {
                1.0
            },
        );
        renderer.set_override(
            MENU,
            "_CurrPoints",
            if skills {
                (self.skill_budget - self.remaining_skills()) as f32
            } else {
                f32::from(self.ready())
            },
        );
        renderer.set_override_str(
            "LUM_Headline_Title",
            "string",
            &format!("{} {}", self.labels.text("Level"), self.key.level),
        );
        button(renderer, RESET, self.labels.text("Reset"), 0.0, true);
        button(
            renderer,
            CONTINUE,
            self.labels.text(if last { "Done" } else { "Continue" }),
            47.0,
            true,
        );
        renderer.set_override(CONTINUE, "target", flag(self.ready()));
        button(
            renderer,
            BACK,
            self.labels.text("Back"),
            94.0,
            !skills && self.skill_budget > 0,
        );
        let (description, counter, selected, list) = if skills {
            for slot in 0..SKILL_SLOTS {
                let name = row(Page::Skills, slot);
                let skill = self.skills.get(slot);
                renderer.set_override(&name, "visible", flag(skill.is_some()));
                if let Some(skill) = skill {
                    renderer.set_override_str(&name, "string", &skill.choice.name);
                    renderer.set_override_str(
                        &name,
                        "_DisplayString",
                        &format!("{:.0}", skill.current + skill.added as f32),
                    );
                    renderer.set_override(&name, "_BaseValue", skill.current);
                    renderer.set_override(&name, "_AddedValue", skill.added as f32);
                }
            }
            (
                self.skills
                    .get(self.skill_index)
                    .map_or("", |skill| skill.choice.description.as_str()),
                format!("Skill points remaining: {}", self.remaining_skills()),
                self.skill_index,
                SKILLS,
            )
        } else {
            for slot in 0..PERK_SLOTS {
                let name = row(Page::Perks, slot);
                let perk = self.perk_options.get(self.perk_offset + slot);
                renderer.set_override(&name, "visible", flag(perk.is_some()));
                if let Some(perk) = perk {
                    renderer.set_override_str(&name, "string", &perk.name);
                    renderer.set_override(
                        &name,
                        "_selected",
                        flag(self.chosen_perk == Some(perk.form)),
                    );
                }
            }
            (
                self.perk_options
                    .get(self.perk_index)
                    .map_or("No perks available.", |perk| perk.description.as_str()),
                format!(
                    "Perks remaining: {}",
                    self.key.perks - u32::from(self.chosen_perk.is_some())
                ),
                self.perk_index - self.perk_offset,
                PERKS,
            )
        };
        renderer.set_override_str("LUM_SelectionText", "string", description);
        renderer.set_override_str("LUM_PointCounter", "string", &counter);
        renderer.set_override(list, "_highlight_y", selected as f32 * ROW_HEIGHT);
    }
}

fn row(page: Page, slot: usize) -> String {
    let prefix = if page == Page::Skills {
        "LevelSkill"
    } else {
        "LevelPerk"
    };
    format!("{prefix}{slot}")
}

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    for (page, list, template, count) in [
        (Page::Skills, SKILLS, "LUM_SkillTemplate", SKILL_SLOTS),
        (Page::Perks, PERKS, "LUM_PerkTemplate", PERK_SLOTS),
    ] {
        renderer.set_override(list, "height", count as f32 * ROW_HEIGHT);
        renderer.set_override(list, "_selected_height", ROW_HEIGHT);
        renderer.set_override(list, "_scrollbar_vis", flag(false));
        for slot in 0..count {
            let name = row(page, slot);
            renderer
                .instantiate_template(template, list, &name)
                .map_err(|error| error.to_string())?;
            renderer.set_override(&name, "listindex", slot as f32);
            renderer.set_override(&name, "_y", slot as f32 * ROW_HEIGHT);
            renderer.set_override(&name, "height", ROW_HEIGHT);
            renderer.set_override(&name, "width", 465.0);
        }
    }
    for name in [CONTINUE, RESET, BACK] {
        renderer.set_override_str(name, "_PCButtonText", "");
    }
    // The desktop font baseline sits below the authored tile origin.
    // Keep the caption and value within the selected row's hit rectangle.
    renderer.set_override("ListItemText", "y", 8.0);
    renderer.set_override("LUM_Template_ItemValue", "y", 8.0);
    renderer.set_override("LUM_Template_ItemMarker", "y", 10.0);
    Ok(())
}

/// Take the level-up session off its document; a document without one is left alone.
fn take_level_up(document: &mut MenuDocument) -> Option<LevelUpMenu> {
    match std::mem::take(&mut document.state) {
        MenuState::FalloutLevelUp(menu) => Some(menu),
        other => {
            document.state = other;
            None
        }
    }
}

impl crate::App {
    pub(crate) fn open_fallout_level_up(&mut self) -> Result<(), &'static str> {
        if self.menu_document_mut(CODE).is_some() {
            return Ok(());
        }
        let key = self
            .fallout_level_up_ready()
            .ok_or("no level-up rewards are ready")?;
        let Some(menu) = LevelUpMenu::open(&self.world, key) else {
            self.ui.deferred_level_up = Some(key);
            return Err("no level-up rewards can be spent");
        };
        if !self.open_menu_document(MenuGame::Fallout3NV, CODE, "level-up", prepare) {
            self.ui.deferred_level_up = Some(key);
            crate::notifications::push(
                &self.world,
                "Level-up menu unavailable. Rewards remain banked.",
            );
            return Err("the level-up document is unavailable");
        }
        self.ui.deferred_level_up = None;
        if let Some(document) = self.menu_document_mut(CODE) {
            menu.feed(&mut document.renderer);
            document.state = MenuState::FalloutLevelUp(menu);
            document.touch();
        }
        self.release_world_input_for_ui();
        Ok(())
    }

    fn fallout_level_up_ready(&self) -> Option<RewardKey> {
        if self.cover_holds_game()
            || self.interior_transition.is_some()
            || crate::systems::vats::vats_active(&self.world)
            || !self.ui.menu_documents.is_empty()
            || self
                .ui
                .manager
                .as_ref()
                .is_some_and(byroredux_ui::UiManager::has_input_focus)
            || self
                .debug_ui
                .as_ref()
                .is_some_and(|ui| ui.game_menu_visible() || ui.visible)
            || !self
                .world
                .try_resource::<MenuRegistry>()
                .is_some_and(|registry| registry.game() == MenuGame::Fallout3NV)
            || byroredux_scripting::obscript_more::in_chargen(&self.world)
        {
            return None;
        }
        let key = RewardKey::read(&self.world)?;
        (self
            .world
            .get::<byroredux_core::ecs::components::Dead>(key.player)
            .is_none()
            && !byroredux_scripting::is_in_combat(&self.world, key.player))
        .then_some(key)
    }

    pub(crate) fn step_fallout_level_up(&mut self) {
        if self.cover_holds_game() {
            self.ui.deferred_level_up = None;
            if self
                .menu_document_mut(CODE)
                .and_then(|doc| doc.state.fallout_level_up_mut())
                .is_some()
            {
                self.close_menu_document(CODE);
            }
            return;
        }
        if let Some(document) = self.menu_document_mut(CODE)
            && let Some(menu) = document.state.fallout_level_up_mut()
        {
            match menu.action.take() {
                Some(Action::Continue) => {
                    let _ = self.accept_fallout_level_up();
                }
                Some(Action::Cancel) => self.cancel_fallout_level_up(),
                None => {}
            }
        } else if let Some(key) = self.fallout_level_up_ready()
            && self.ui.deferred_level_up != Some(key)
        {
            let _ = self.open_fallout_level_up();
        }
    }

    pub(crate) fn cancel_fallout_level_up(&mut self) {
        self.ui.deferred_level_up = RewardKey::read(&self.world);
        self.close_menu_document(CODE);
    }

    pub(crate) fn accept_fallout_level_up(&mut self) -> Result<(), String> {
        let Some(mut menu) = self.menu_document_mut(CODE).and_then(take_level_up) else {
            return Err("no Fallout level-up session is open".into());
        };
        if !menu.ready() {
            if let Some(document) = self.menu_document_mut(CODE) {
                document.state = MenuState::FalloutLevelUp(menu);
            }
            return Err("finish the current page before continuing".into());
        }
        if RewardKey::read(&self.world) != Some(menu.key) {
            self.close_menu_document(CODE);
            return Err("the available level-up rewards changed".into());
        }
        if menu.page == Page::Skills && menu.key.perks > 0 {
            menu.show_perks(&self.world);
            if let Some(document) = self.menu_document_mut(CODE) {
                menu.feed(&mut document.renderer);
                document.state = MenuState::FalloutLevelUp(menu);
                document.touch();
            }
            return Ok(());
        }
        let result = confirm_fallout(
            &mut self.world,
            menu.key.player,
            &menu.allocations(),
            menu.chosen_perk,
        );
        self.close_menu_document(CODE);
        if let Err(reason) = &result {
            crate::notifications::push(&self.world, reason.clone());
        }
        if menu.page == Page::Perks && menu.perk_options.is_empty() {
            self.ui.deferred_level_up = RewardKey::read(&self.world);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{HudAssets, HudGameProfile};
    use byroredux_plugin::esm::test_paths::{fnv_data_dir, fo3_data_dir};
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiMouseButton, UiPhysicalKey};

    fn key(key: UiLogicalKey) -> UiInputEvent {
        UiInputEvent::KeyDown {
            key: UiKeyDescriptor {
                logical_key: key,
                physical_key: UiPhysicalKey::Unknown,
                key_location: UiKeyLocation::Standard,
            },
        }
    }

    #[test]
    #[ignore = "needs the installed Fallout 3 and New Vegas UI archives"]
    fn installed_fallout_level_up_documents_render_and_route_both_pages() {
        let registry = MenuRegistry::new(MenuGame::Fallout3NV);
        let def = registry.table().by_code(CODE).unwrap();
        assert_eq!(def.name, MENU);
        for (profile, data) in [
            (HudGameProfile::fallout3(), fo3_data_dir()),
            (HudGameProfile::fallout_nv(), fnv_data_dir()),
        ] {
            let assets = HudAssets::open_in(profile, &data).unwrap();
            let mut document = MenuDocument::headless(
                CODE,
                MENU,
                def.document.as_deref().unwrap(),
                assets,
                CANVAS,
            );
            prepare(&mut document).unwrap();
            let mut menu = LevelUpMenu {
                key: RewardKey {
                    player: 0,
                    level: 2,
                    skills: 2,
                    perks: 1,
                },
                skills: vec![Skill {
                    choice: Choice {
                        form: 1,
                        name: "Science".into(),
                        description: "Science description".into(),
                    },
                    current: 98.0,
                    added: 0,
                }],
                skill_budget: 2,
                perk_options: Vec::new(),
                chosen_perk: None,
                page: Page::Skills,
                skill_index: 0,
                perk_index: 0,
                perk_offset: 0,
                action: None,
                labels: UiLabels::default(),
            };
            menu.feed(&mut document.renderer);
            let initial = document.render().to_vec();
            assert!(initial.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
            let skills_row = document.renderer.tile(&row(Page::Skills, 0)).unwrap();
            let arrow = document
                .renderer
                .hit_targets()
                .into_iter()
                .find(|hit| document.renderer.parent_tile(hit.tile) == Some(skills_row))
                .expect("the increase arrow can be clicked")
                .rect;
            let x = f64::from(arrow.x + arrow.w / 2.0);
            let y = f64::from(arrow.y + arrow.h / 2.0);
            menu.route(
                &mut document.renderer,
                &UiInputEvent::MouseDown {
                    x,
                    y,
                    button: UiMouseButton::Left,
                },
            );
            menu.route(
                &mut document.renderer,
                &UiInputEvent::MouseUp {
                    x,
                    y,
                    button: UiMouseButton::Left,
                },
            );
            assert_eq!(menu.remaining_skills(), 1);
            menu.route(&mut document.renderer, &key(UiLogicalKey::Character('r')));
            assert_eq!(menu.remaining_skills(), 2);
            for _ in 0..2 {
                menu.route(
                    &mut document.renderer,
                    &key(UiLogicalKey::Named(UiNamedKey::ArrowRight)),
                );
            }
            menu.route(
                &mut document.renderer,
                &key(UiLogicalKey::Named(UiNamedKey::Enter)),
            );
            assert_eq!(menu.action.take(), Some(Action::Continue));

            menu.page = Page::Perks;
            menu.perk_options = vec![Choice {
                form: 2,
                name: "Perk Name".into(),
                description: "Perk description".into(),
            }];
            menu.feed(&mut document.renderer);
            assert_ne!(initial, document.render());
            menu.route(
                &mut document.renderer,
                &key(UiLogicalKey::Named(UiNamedKey::ArrowRight)),
            );
            assert_eq!(menu.chosen_perk, Some(2));
            menu.route(
                &mut document.renderer,
                &key(UiLogicalKey::Named(UiNamedKey::Escape)),
            );
            assert!(menu.page == Page::Skills);
            assert_eq!(menu.allocations(), [(1, 2)]);
        }
    }
}
