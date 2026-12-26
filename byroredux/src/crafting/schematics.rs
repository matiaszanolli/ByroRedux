//! Fallout 3's schematic workbench in the catalog (crafting-support PRD Phase 2, CRFT-DATA-007;
//! `docs/engine/crafting.md` §6).
//!
//! `byroredux_scripting::obscript_schematics` reads each branch of the workbench script; each
//! becomes a [`Recipe`] at the station its script names. The script stays the player's menu. When
//! it enters a branch's commit, the VM asks [`make`] for the exchange and skips its own remove and
//! add statements, so the inventory changes once. The script still reports it, plays its sound and
//! raises its stat and achievement.

use super::*;
use byroredux_core::ecs::components::ActorValues;
use byroredux_scripting::obscript_schematics::takeover::ScriptCrafting;
use byroredux_scripting::obscript_schematics::{Branch, Schematic, SchematicResult, recognize};
use byroredux_scripting::obscript_state::PipBoyNotes;
use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

/// The Repair actor value's ObScript code.
const REPAIR: u32 = 39;

/// The load order's schematic workbenches.
#[derive(Debug, Default)]
pub(super) struct Workbenches {
    /// `(activator base, its script)`, ascending.
    pub(super) benches: Vec<(u32, u32)>,
    /// Each workbench script's branches, recognized or declined.
    pub(super) scripts: BTreeMap<u32, Vec<Branch>>,
}

impl Workbenches {
    /// The recognized branches, with their scripts.
    pub(super) fn recognized(&self) -> impl Iterator<Item = (u32, &Schematic)> {
        self.scripts.iter().flat_map(|(&script, branches)| {
            branches
                .iter()
                .filter_map(move |(_, branch)| Some((script, branch.as_ref().ok()?)))
        })
    }
}

/// The activators whose script is a schematic dispatcher. Fallout 3 authors no recipe record; New
/// Vegas shares its format, so a mod that ports the workbench is read there too.
pub(super) fn workbenches(index: &EsmIndex) -> Workbenches {
    let mut found = Workbenches::default();
    if index.game != GameKind::Fallout3NV {
        return found;
    }
    for activator in index
        .activators
        .values()
        .filter(|activator| activator.script_form_id != 0)
    {
        let script = activator.script_form_id;
        if let Entry::Vacant(slot) = found.scripts.entry(script) {
            let Some(branches) = index.scripts.get(&script).and_then(recognize) else {
                continue;
            };
            slot.insert(branches);
        }
        found.benches.push((activator.form_id, script));
    }
    found.benches.sort_unstable();
    found
}

/// A recognized branch as a canonical recipe. Its identity is the script and the button.
pub(super) fn recipe(script: u32, schematic: &Schematic) -> Recipe {
    let output_count = match &schematic.result {
        SchematicResult::CountByNote(counts) => counts.first().map_or(1, |&(_, count)| count),
        SchematicResult::Repaired { .. } => 1,
    };
    Recipe {
        form_id: script,
        output: schematic.output,
        output_count,
        extra_outputs: Vec::new(),
        ingredients: schematic.ingredients.clone(),
        station: script,
        conditions: ConditionList::default(),
        gate: None,
        perks: Vec::new(),
        batches: false,
        research: None,
        name: None,
        // The script raises its own stat.
        stat: None,
        experience: 0,
        unusable: None,
        runs_on_add: true,
        schematic: Some(Arc::new(schematic.clone())),
    }
}

/// The recipe as the player's notes make it: `None` when it is locked (none of its schematic notes
/// is held), and otherwise with the count the held tier makes. Any other recipe is returned as is.
pub(super) fn unlocked<'a>(world: &World, recipe: &'a Recipe) -> Option<Cow<'a, Recipe>> {
    let Some(schematic) = &recipe.schematic else {
        return Some(Cow::Borrowed(recipe));
    };
    let notes = world.try_resource::<PipBoyNotes>()?;
    if !schematic.notes.iter().any(|&note| notes.has(note)) {
        return None;
    }
    let SchematicResult::CountByNote(counts) = &schematic.result else {
        return Some(Cow::Borrowed(recipe));
    };
    let count = counts.iter().find(|&&(note, _)| notes.has(note))?.1;
    let mut recipe = recipe.clone();
    recipe.output_count = count;
    Some(Cow::Owned(recipe))
}

/// The condition a schematic's output arrives in, as a fraction: full for mines and grenades,
/// otherwise `Repair / 100` times the schematic's bonus global, clamped to full as retail stores it
/// (corpus §4). `None` for a recipe that computes no condition.
pub(super) fn health(
    world: &World,
    player: EntityId,
    recipe: &Recipe,
) -> Result<Option<f32>, String> {
    let Some(schematic) = &recipe.schematic else {
        return Ok(None);
    };
    let SchematicResult::Repaired { bonus } = schematic.result else {
        return Ok(Some(1.0));
    };
    let repair = byroredux_scripting::obscript_actor_values::actor_value_form(world, REPAIR as f32)
        .ok_or("your Repair skill cannot be read")?;
    let repair = world
        .get::<ActorValues>(player)
        .map_or(0.0, |values| values.current(repair));
    let bonus = world
        .try_resource::<byroredux_scripting::Globals>()
        .and_then(|globals| globals.get(bonus))
        .ok_or("the schematic's bonus cannot be read")?;
    Ok(Some((repair / 100.0 * bonus).clamp(0.0, 1.0)))
}

/// The VM's door: make the branch `button` selects at the workbench `bench`.
fn make(world: &World, bench: EntityId, script: u32, button: i32) -> Result<(), String> {
    let result = transaction::craft_branch(world, Station::in_category(bench, script), button);
    if let Err(reason) = &result {
        crate::notifications::push(world, reason.clone());
    }
    result.map(|_| ())
}

/// The statements the transaction takes over, for the catalog's schematics.
pub(super) fn takeover(book: &CraftingBook) -> ScriptCrafting {
    ScriptCrafting::new(
        Arc::new(make),
        book.recipes
            .iter()
            .filter_map(|recipe| Some((recipe.form_id, recipe.schematic.as_deref()?))),
    )
}
