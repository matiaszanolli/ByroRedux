//! Starfield research (crafting design §9): a project (`RSPJ`) is a catalog entry at the research benches that
//! carry its keyword. Making it is a contribution: the loose materials the player holds that it still needs, spent
//! in the ordinary transaction, with completion when nothing is left. The bench query, perk gates, preview and
//! confirm are the ones every recipe uses.
//!
//! One confirm gives everything held that the project still needs. No retail trace of a contribution exists
//! (#7765), so this is the interim rule.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use byroredux_plugin::esm::records::misc::RspjRecord;
use byroredux_plugin::esm::records::EsmIndex;
use byroredux_scripting::research::ResearchState;

use super::*;

/// What a project needs besides its materials and perks.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) struct Project {
    /// `(project, name)` of each research that must be complete first.
    pub(crate) prerequisites: Vec<(u32, String)>,
}

/// `project`'s name: its `FULL`, else its editor id.
fn name_of(index: &EsmIndex, form: u32) -> String {
    index
        .research_projects
        .get(&form)
        .map(|project| if project.full_name.is_empty() { project.editor_id.clone() } else { project.full_name.clone() })
        .unwrap_or_else(|| format!("research {form:08X}"))
}

/// A research project as a catalog entry: it yields no item, and its ingredients are everything it needs.
pub(super) fn recipe(index: &EsmIndex, project: &RspjRecord) -> Recipe {
    Recipe {
        form_id: project.form_id,
        output: 0,
        output_count: 0,
        extra_outputs: Vec::new(),
        ingredients: project.required_items.clone(),
        station: project.workbench_keyword,
        conditions: project.conditions.clone(),
        gate: None,
        perks: perk_gates(index, &project.required_perks),
        batches: false,
        name: Some(name_of(index, project.form_id)),
        stat: None,
        experience: 0,
        unusable: None,
        runs_on_add: true,
        schematic: None,
        research: Some(Arc::new(Project {
            prerequisites: project.required_research.iter().map(|&form| (form, name_of(index, form))).collect(),
        })),
    }
}

/// The recipe as the player's state makes it: a project asks only for what it has not been given, and is gone
/// once complete; a schematic follows the held notes.
pub(super) fn current<'a>(world: &World, recipe: &'a Recipe) -> Option<Cow<'a, Recipe>> {
    if recipe.research.is_none() {
        return super::schematics::unlocked(world, recipe);
    }
    let state = world.try_resource::<ResearchState>()?;
    if state.is_complete(recipe.form_id) {
        return None;
    }
    let mut needed: BTreeMap<u32, u32> = BTreeMap::new();
    for &(item, count) in &recipe.ingredients {
        let total = needed.entry(item).or_insert(0);
        *total = total.saturating_add(count);
    }
    let mut remaining = recipe.clone();
    remaining.ingredients = needed
        .into_iter()
        .map(|(item, count)| (item, count.saturating_sub(state.given(recipe.form_id, item))))
        .filter(|&(_, count)| count > 0)
        .collect();
    Some(Cow::Owned(remaining))
}

/// What one contribution to `recipe` (as [`current`] made it) would give: for each material still needed, as much
/// as the player holds. `Err` is why nothing can be given.
pub(super) fn contribution(world: &World, player: EntityId, recipe: &Recipe, project: &Project) -> Result<Vec<(u32, u32)>, String> {
    let state = world.try_resource::<ResearchState>().ok_or("no research state")?;
    if let Some((_, name)) = project.prerequisites.iter().find(|(form, _)| !state.is_complete(*form)) {
        return Err(format!("requires {name} first"));
    }
    drop(state);
    let held = |item: u32| world.get::<Inventory>(player).map_or(0, |inventory| inventory.count_of(item));
    let give: Vec<(u32, u32)> =
        recipe.ingredients.iter().map(|&(item, need)| (item, need.min(held(item)))).filter(|&(_, count)| count > 0).collect();
    if give.is_empty() && !recipe.ingredients.is_empty() {
        return Err("you hold none of the materials it still needs".to_owned());
    }
    Ok(give)
}

/// Record a committed contribution of `given` to `project`, completing it when `complete`.
pub(super) fn record(world: &World, project: u32, given: &[(u32, u32)], complete: bool) {
    if let Some(mut state) = world.try_resource_mut::<ResearchState>() {
        for &(item, count) in given {
            state.contribute(project, item, count);
        }
        if complete {
            state.complete(project);
        }
    }
}
