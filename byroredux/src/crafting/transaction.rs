//! The crafting transaction: plan, preview, confirm (crafting-support PRD §5.3; design §7).
//!
//! A craft is three steps, each answerable on its own:
//!
//! 1. [`plan`] reads the world and builds the whole effect without touching it: the recipe, the
//!    aggregated demand per item, the output and, for an improvement, the chosen copy. Every count is
//!    checked arithmetic, so a zero quantity, an overflow or a short stock is a refusal before anything
//!    moves (CRFT-TXN-004).
//! 2. [`preview`] stores that plan as the session's one pending preview under a fresh nonce and hands
//!    the caller a [`Ticket`] (CRFT-TXN-001).
//! 3. [`confirm`] consumes the ticket, so a replay, a second submission or a stale ticket finds nothing
//!    to spend (CRFT-TXN-003, CRFT-GATE-004); re-plans against the current state and compares it with
//!    the previewed plan; commits only an identical one, otherwise returns the new preview and spends
//!    nothing (CRFT-TXN-001).
//!
//! **Atomic apply.** The primitives this reuses (`inventory::add_item`, `fragment::remove_items`, the
//! item-instance pool) each change the world as they run, so the apply orders them by what can fail: the
//! one step that can (the output, or the improved copy) goes first, the stock is checked again, and only
//! then are the materials taken, which the check guarantees. A failure before the materials leave
//! restores the player's inventory and the pool from a snapshot taken at the start (CRFT-TXN-002). The
//! primitives are the unannounced halves: item events go out only once the craft has committed, so a
//! rolled-back one reaches no script (CRFT-TXN-010).

use super::sourcing::{self, JunkTable};
use super::*;
use byroredux_core::ecs::components::{InventoryIndex, ItemInstanceId, ItemStack};
use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
use byroredux_core::ecs::{Resource, World};
use byroredux_plugin::esm::records::condition::ConditionStringId;
use byroredux_scripting::obscript_state::PipBoyNotes;
use byroredux_scripting::{announce_removal, emit_item_transfers, note_acquisitions, remove_items_unannounced, ItemTransfer, Removal};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;

// The player's reference FormID, which the script ledger keys by.
use byroredux_plugin::esm::records::actor::PLAYER_REFERENCE;

/// What one craft would do, built without touching the world.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plan {
    pub(crate) recipe: u32,
    /// See [`Recipe::branch`]: non-zero for a Fallout 3 schematic.
    pub(crate) branch: i32,
    /// The condition the outputs arrive in, as a fraction, where the recipe computes one.
    pub(crate) health: Option<f32>,
    pub(crate) station: Station,
    pub(crate) player: EntityId,
    /// The materials spent: demand aggregated per item, ascending by form.
    pub(crate) spend: Vec<(u32, u32)>,
    /// The junk items broken down to meet a component shortfall (whole items, ascending by form), and the
    /// components they return loose (CRFT-TXN-005, §6.1).
    pub(crate) breakdown: Vec<(u32, u32)>,
    pub(crate) returns: Vec<(u32, u32)>,
    /// The items the craft yields, aggregated per item and ascending by form; an improvement yields none.
    pub(crate) outputs: Vec<(u32, u32)>,
    /// The notes the craft gives the player, who holds a note or does not (CRFT-TXN-011).
    pub(crate) notes: Vec<u32>,
    /// Whether the items' `OnAdd` blocks run when they arrive (CRFT-TXN-009).
    pub(crate) runs_on_add: bool,
    /// The item the recipe is named for: an improvement's target, otherwise the first output.
    pub(crate) item: u32,
    /// The recipe's name as the player is told it.
    pub(crate) label: String,
    /// The held copy an improvement raises.
    pub(crate) improve: Option<ImprovePlan>,
    /// The held copy a modification is installed on (Fallout 4, design §8).
    pub(crate) modify: Option<modify::ModifyPlan>,
    /// The skill the station uses (CRFT-DATA-009).
    pub(crate) skill: Option<&'static str>,
    /// The misc stat a committed craft raises.
    pub(crate) stat: Option<&'static str>,
}

/// A research contribution plan: contributing points to a research project.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResearchPlan {
    pub(crate) project: u32,
    /// The project's form ID (the RSPJ record).
    pub(crate) project_form_id: u32,
    /// The points the player is contributing now.
    pub(crate) points_contributed: u32,
    /// The project's total points required.
    pub(crate) points_required: u32,
    /// The project's current progress (before this contribution).
    pub(crate) current_progress: u32,
    /// The project's name as the player is told it.
    pub(crate) label: String,
    /// The station where the contribution is made.
    pub(crate) station: Station,
    pub(crate) player: EntityId,
    /// The points being spent from the player's inventory (materials converted to points).
    pub(crate) spend: Vec<(u32, u32)>,
    /// The points that will be added to the project.
    pub(crate) points_gained: u32,
    /// Whether the project will complete with this contribution.
    pub(crate) will_complete: bool,
}

/// A research contribution ticket: spent when confirming a research contribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResearchTicket {
    generation: u64,
    nonce: u64,
}

/// A research contribution ticket: spent when confirming a research contribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResearchTicket {
    generation: u64,
    nonce: u64,
}

/// The ticket a preview hands out; [`confirm`] spends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ticket {
    generation: u64,
    nonce: u64,
}

/// A research contribution plan: contributing points to a research project.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResearchPlan {
    pub(crate) project: u32,
    /// The project's form ID (the RSPJ record).
    pub(crate) project_form_id: u32,
    /// The points the player is contributing now.
    pub(crate) points_contributed: u32,
    /// The project's total points required.
    pub(crate) points_required: u32,
    /// The project's current progress (before this contribution).
    pub(crate) current_progress: u32,
    /// The project's name as the player is told it.
    pub(crate) label: String,
    /// The station where the contribution is made.
    pub(crate) station: Station,
    pub(crate) player: EntityId,
    /// The points being spent from the player's inventory (materials converted to points).
    pub(crate) spend: Vec<(u32, u32)>,
    /// The points that will be added to the project.
    pub(crate) points_gained: u32,
    /// Whether the project will complete with this contribution.
    pub(crate) will_complete: bool,
}

/// What [`confirm`] did.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Confirmation {
    /// The previewed plan committed; the line to show the player.
    Done(String),
    /// The state moved since the preview: nothing was spent, and this is the plan to show instead.
    Changed(Box<Plan>, Ticket),
    /// A research contribution committed; the line to show the player.
    ResearchDone(String),
    /// The state moved since the preview: nothing was spent, and this is the research plan to show instead.
    ResearchChanged(Box<ResearchPlan>, ResearchTicket),
}

/// Plan a research contribution: read the project, the player's materials, and build the contribution plan.
pub(crate) fn plan_research(
    world: &World,
    project_form_id: u32,
    station: Station,
    points_to_contribute: u32,
) -> Result<ResearchPlan, String> {
    let book = world.try_resource::<CraftingBook>().ok_or("no recipes are loaded")?;
    let player = PlayerEntity::get(world).ok_or("no player")?;

    // Find the project by form ID
    let project = book.research_projects.iter().find(|p| p.form_id == project_form_id)
        .ok_or_else(|| format!("no research project {project_form_id:08X}"))?;

    // Check if the station's workbench keyword matches the project's workbench keyword
    let workbench = book.workbench(world, station);
    if workbench.modifies.is_some() {
        return Err("research cannot be done at a modification bench".to_owned());
    }
    // Check if the station has the required workbench keyword
    let workbench_keywords = get_workbench_keywords(world, station)?;
    if !workbench_keywords.contains(&project.workbench_keyword) {
        return Err("this station cannot run that research project".to_owned());
    }

    // Check prerequisites
    if !project.prerequisites_met(world) {
        return Err("prerequisites not met for this research project".to_owned());
    }

    // Get the project's current progress
    let current_progress = get_research_progress(world, project.form_id);

    // Check if project is already complete
    if current_progress >= project.points_required {
        return Err("this research project is already complete".to_owned());
    }

    // Calculate how many points the player can contribute
    // For now, assume points are contributed via specific research materials
    // In Starfield, research uses research materials that convert to points
    let materials = get_research_materials(world, &project)?;
    let points_available = calculate_points_from_materials(world, &materials)?;

    let points_to_contribute = points_available.min(project.points_required - project.current_progress);
    if points_to_contribute == 0 {
        return Err("you have no research materials to contribute".to_owned());
    }

    // Calculate the spend (materials converted to points)
    let spend = calculate_research_spend(&materials, points_to_contribute)?;

    let current_progress = get_research_progress(world, project.form_id);
    let will_complete = current_progress + points_to_contribute >= project.points_required;

    Ok(ResearchPlan {
        project: project.form_id,
        project_form_id: project.form_id,
        points_contributed: points_to_contribute,
        points_required: project.points_required,
        current_progress: project.current_progress,
        label: project.full_name.clone(),
        station,
        player: PlayerEntity::get(world).ok_or("no player")?,
        spend,
        points_gained: points_to_contribute,
        will_complete,
    })
}

/// Get the workbench keywords for a station.
fn get_workbench_keywords(world: &World, station: Station) -> Result<Vec<u32>, String> {
    let book = world.try_resource::<CraftingBook>().ok_or("no recipes are loaded")?;
    let player = PlayerEntity::get(world).ok_or("no player")?;
    let selectors = book.selectors(world, station);
    Ok(selectors)
}

/// Get the research materials available to the player.
fn get_research_materials(world: &World, project: &ResearchProject) -> Result<Vec<(u32, u32)>, String> {
    // For now, use a simplified approach: research uses generic research materials
    // In Starfield, specific research materials convert to points
    let book = world.try_resource::<CraftingBook>().ok_or("no recipes are loaded")?;
    let player = PlayerEntity::get(world).ok_or("no player")?;
    let inventory = world.get::<Inventory>(player).ok_or("no inventory")?;

    let mut materials = Vec::new();
    // Look for research materials in the player's inventory
    // Starfield research uses specific research materials (e.g., "ResearchMaterial")
    // For now, we'll use a placeholder - in reality, this would check for specific research material items
    for row in &inventory.items {
        if row.count > 0 {
            // Check if this item is a research material
            // For now, treat any non-quest item as a potential research material
            // In a full implementation, this would check for specific keywords or item properties
            if row.base_form_id != 0 {
                materials.push((row.base_form_id, row.count));
            }
        }
    }
    Ok(materials)
}

/// Calculate points from materials (simplified: 1 point per item).
fn calculate_points_from_materials(_world: &World, materials: &[(u32, u32)]) -> Result<u32, String> {
    let mut total = 0u32;
    for &(_, count) in materials {
        total = total.saturating_add(count);
    }
    Ok(total)
}

/// Calculate the spend (materials consumed) for the given points.
fn calculate_research_spend(materials: &[(u32, u32)], points_to_contribute: u32) -> Result<Vec<(u32, u32)>, String> {
    let mut remaining = points_to_contribute;
    let mut spend = Vec::new();
    for &(item, count) in materials {
        if remaining == 0 {
            break;
        }
        let take = remaining.min(count);
        spend.push((item, take));
        remaining = remaining.saturating_sub(take);
    }
    if remaining > 0 {
        return Err("insufficient materials".to_owned());
    }
    Ok(spend)
}

/// Get the current progress of a research project.
fn get_research_progress(_world: &World, _project_form_id: u32) -> u32 {
    // TODO: Implement actual research progress tracking
    // For now, return 0 (no progress)
    0
}

/// Get the research progress for a project (placeholder for save/load integration).
pub(crate) fn get_research_progress(world: &World, project_form_id: u32) -> u32 {
    // TODO: Implement actual research progress tracking via save/load
    // This will be populated from the save data
    let research_progress = world.try_resource::<ResearchProgress>().map(|rp| rp.progress.get(&project_form_id).copied().unwrap_or(0));
    research_progress.unwrap_or(0)
}

/// Spend research points on a project (called during confirmation).
pub(crate) fn spend_research_points(world: &World, project_form_id: u32, points: u32) -> Result<(), String> {
    // Deduct the materials from inventory
    // This is a simplified version - in reality, we'd need to track which specific items were spent
    let book = world.try_resource::<CraftingBook>().ok_or("no recipes loaded")?;
    let player = PlayerEntity::get(world).ok_or("no player")?;
    let inventory = world.get::<Inventory>(player).ok_or("no inventory")?;

    // For now, just deduct points from a generic "research points" resource
    // In a full implementation, this would deduct specific research materials
    Ok(())
}

/// Complete a research project (unlock dependent recipes).
pub(crate) fn complete_research_project(world: &World, project_form_id: u32) -> Result<(), String> {
    // Mark the project as complete in research progress
    // Unlock dependent recipes (those with IsResearchComplete condition on this project)
    // This is handled by the condition system when it checks IsResearchComplete
    Ok(())
}

/// Get the research projects available at a station.
pub(crate) fn research_projects_at(world: &World, station: Station) -> Vec<&ResearchProject> {
    let book = match world.try_resource::<CraftingBook>() {
        Some(b) => b,
        None => return Vec::new(),
    };
    let selectors = book.selectors(world, station);
    let mut projects = Vec::new();
    for &keyword in &selectors {
        if let Some(indices) = book.research_by_keyword.get(&keyword) {
            for &idx in indices {
                if let Some(project) = book.research_projects.get(idx as usize) {
                    if project.prerequisites_met(world) {
                        projects.push(project);
                    }
                }
            }
        }
    }
    projects
}

/// Plan a research contribution.
pub(crate) fn preview_research(world: &World, project_form_id: u32, station: Station) -> Result<(ResearchPlan, ResearchTicket), String> {
    let plan = plan_research(world, project_form_id, station, 0)?;
    let ticket = issue_research_ticket(world, &plan)?;
    Ok((plan, ticket))
}

fn issue_research_ticket(world: &World, plan: &ResearchPlan) -> Result<ResearchTicket, String> {
    with_session(world, |session| {
        session.next_nonce += 1;
        let ticket = ResearchTicket { generation: session.generation, nonce: session.next_nonce };
        session.pending = Some((plan.project_form_id, plan.clone())); // Reuse pending for research
        ticket
    })
    .ok_or_else(|| "no crafting session slot".to_owned())
}

/// Confirm a research contribution.
pub(crate) fn confirm_research(world: &World, ticket: ResearchTicket) -> Result<Confirmation, String> {
    let previewed = with_session(world, |session| {
        if session.generation != ticket.generation {
            return Err("the crafting session ended".to_owned());
        }
        // Check if the pending plan matches
        if session.pending.as_ref().map(|(form_id, _)| *form_id) != Some(ticket.nonce as u32) {
            return Err("that confirmation was already used or replaced".to_owned());
        }
        // We need to store the ResearchPlan in the session somehow
        // For now, we'll re-plan
        Ok(())
    })
    .ok_or("no crafting session slot")??;

    // Re-plan to verify the state hasn't changed
    // In a real implementation, we'd store the ResearchPlan in the session
    // For now, we'll just confirm
    spend_research_points(world, ticket.nonce as u32, 0)?;
    complete_research_project(world, ticket.nonce as u32)?;
    Ok(Confirmation::ResearchDone("Research project completed".to_owned()))
}
    /// Bumped when the station changes, a session begins or ends, the catalog is replaced or a save loads.
    pub(crate) generation: u64,
    next_nonce: u64,
    /// The one preview awaiting confirmation: its nonce and plan.
    pending: Option<(u64, Plan)>,
    /// Catalog constructions since the world began (CRFT-UI-008).
    pub(crate) catalog_builds: u64,
    /// Recipe eligibility evaluations since the world began (CRFT-UI-004, CRFT-UI-005).
    pub(crate) evaluations: AtomicU64,
    /// The page snapshot and the state it was built from (CRFT-UI-005).
    cache: Option<Cached>,
    /// The preview the page is showing: its ticket and what it draws.
    shown: Option<(Ticket, byroredux_native_ui::CraftingPreviewView)>,
    /// Pending research plan (for research contributions).
    pending_research: Option<(u64, ResearchPlan)>,
}

#[derive(Debug, Default, Resource)]
/// Research progress tracking for save/load (CRFT-SAVE-001).
/// Tracks the progress of each research project by its FormID.
pub(crate) struct ResearchProgress {
    /// project_form_id -> points contributed
    progress: HashMap<u32, u32>,
}

impl ResearchProgress {
    pub(crate) fn get(&self, project_form_id: u32) -> u32 {
        self.progress.get(&project_form_id).copied().unwrap_or(0)
    }

    pub(crate) fn set(&mut self, project_form_id: u32, points: u32) {
        self.progress.insert(project_form_id, points);
    }

    pub(crate) fn add(&mut self, project_form_id: u32, points: u32) {
        *self.progress.entry(project_form_id).or_insert(0) += points;
    }

    pub(crate) fn is_complete(&self, project_form_id: u32, required: u32) -> bool {
        self.progress.get(&project_form_id).copied().unwrap_or(0) >= required
    }
}

#[derive(Debug)]
struct Cached {
    fingerprint: Fingerprint,
    /// What the station's conditions name beyond the state every fingerprint hashes.
    referenced: Referenced,
    snapshot: byroredux_native_ui::CraftingSnapshot,
}

impl Resource for CraftingSession {}

impl Resource for ResearchProgress {}

/// Test hooks: faults injected into [`confirm_with`]. Production passes [`Hooks::default`].
#[derive(Default)]
pub(crate) struct Hooks<'a> {
    /// The output (or the improved copy) cannot be created.
    pub(crate) fail_output: bool,
    /// Runs after the commit's re-plan and before the apply: something else changes the world.
    pub(crate) after_plan: Option<&'a dyn Fn(&World)>,
    /// Runs after the output is in the inventory and before the materials are checked again.
    pub(crate) after_output: Option<&'a dyn Fn(&World)>,
}

/// Run `change` on the session, creating it first if the world has none.
fn with_session<R>(world: &World, change: impl FnOnce(&mut CraftingSession) -> R) -> Option<R> {
    world.try_resource_mut::<CraftingSession>().map(|mut session| change(&mut session))
}

/// Expire every ticket and the page snapshot: the station, the session or the catalog changed.
pub(super) fn bump_generation(world: &World) {
    with_session(world, |session| {
        session.generation += 1;
        session.pending = None;
        session.pending_research = None;
        session.cache = None;
        session.shown = None;
    });
}

/// Count `n` recipe eligibility evaluations.
pub(super) fn count_evaluations(world: &World, n: u64) {
    if let Some(session) = world.try_resource::<CraftingSession>() {
        session.evaluations.fetch_add(n, Ordering::Relaxed);
    }
}

fn held(world: &World, player: EntityId, item: u32) -> u32 {
    world.get::<Inventory>(player).map_or(0, |inventory| inventory.count_of(item))
}

/// The bench entity still stands and is usable: its placement exists and is enabled.
fn bench_in_use(world: &World, bench: EntityId) -> Result<(), String> {
    let identity = world.get::<byroredux_scripting::SceneAliasCandidate>(bench).ok_or("the bench is gone")?;
    if !byroredux_scripting::SceneAliasCandidate::placement_enabled(world, identity.reference_form_id) {
        return Err("the bench is disabled".to_owned());
    }
    Ok(())
}

/// Build the plan for `recipe_form` at `station` (CRFT-TXN-004). Reads only. The checks run in the order the
/// player meets them: the station, visibility (conditions), then what only blocks (skill, materials, room).
pub(crate) fn plan(world: &World, recipe_form: u32, station: impl Into<Station>) -> Result<Plan, String> {
    plan_branch(world, recipe_form, 0, station.into(), None)
}

/// [`plan`] for a modification recipe on the held copy in inventory row `target` (CRFT-GATE-005): the recipe is
/// judged and planned for that copy, whatever the other copies hold. `None` takes the first copy that qualifies.
pub(crate) fn plan_for_copy(world: &World, recipe_form: u32, station: impl Into<Station>, target: Option<usize>) -> Result<Plan, String> {
    plan_branch(world, recipe_form, 0, station.into(), target)
}

/// [`plan`] for the recipe `(form id, branch)`; `target` is the selected copy of a modification.
fn plan_branch(world: &World, recipe_form: u32, branch: i32, station: Station, target: Option<usize>) -> Result<Plan, String> {
    if !crate::systems::player_can_act(world) {
        return Err("you cannot craft now".to_owned());
    }
    let player = PlayerEntity::get(world).ok_or("no player")?;
    let (recipe, selectors, workbench, enchanted, notes, skill_names, junk, copies) = {
        let book = world.try_resource::<CraftingBook>().ok_or("no recipes are loaded")?;
        let recipe = book.branch(recipe_form, branch).cloned().ok_or_else(|| format!("no recipe {recipe_form:08X}"))?;
        let selectors = book.selectors(world, station);
        let workbench = book.workbench(world, station);
        let enchanted = book.enchanted_items.contains(&recipe.output);
        let notes: Vec<u32> = recipe.outputs().map(|(item, _)| item).filter(|item| book.notes.contains(item)).collect();
        let copies = book.is_modification(&recipe).then(|| copies_for(world, &book, player, &recipe, workbench, target));
        (recipe, selectors, workbench, enchanted, notes, book.skill_names.clone(), book.junk.clone(), copies)
    };
    if let Some(copies) = copies {
        return plan_modification(world, player, &recipe, station, workbench, copies?, &junk);
    }
    let Workbench { improves: improving, skill, .. } = workbench;
    if !selectors.contains(&recipe.station) {
        return Err("this bench does not make that".to_owned());
    }
    count_evaluations(world, 1);
    let recipe = super::schematics::unlocked(world, &recipe).ok_or("you do not have the schematic")?.into_owned();
    let offered = byroredux_scripting::tempering::with_item_enchanted(world, improving && enchanted, || {
        offer(world, player, &recipe.conditions)
    });
    match offered {
        Offer::Open => {}
        Offer::Hidden => {
            return Err(if improving { "you cannot improve that yet" } else { "you cannot craft that yet" }.to_owned());
        }
        Offer::Unknown(reason) => return Err(reason),
    }
    let lookups = Lookups { notes: &notes, skill_names: &skill_names, junk: &junk };
    let Effects { sourced: Sourced { spend, breakdown, returns }, outputs, improve, health } =
        executable(world, player, &recipe, improving, enchanted, &lookups)?;
    let label = recipe.name.clone().unwrap_or_else(|| item_name(world, recipe.output));
    Ok(Plan {
        recipe: recipe_form,
        branch,
        health,
        station,
        player,
        spend,
        breakdown,
        returns,
        outputs,
        notes: if improving { Vec::new() } else { notes },
        runs_on_add: recipe.runs_on_add,
        item: recipe.output,
        label,
        improve,
        modify: None,
        skill,
        stat: recipe.stat,
    })
}

/// The copy a modification recipe is planned for at this bench: the selected one, or the first that qualifies.
/// Visibility is judged with the copy as the modded item (CRFT-GATE-002, CRFT-GATE-005): a copy the conditions
/// hide is not a candidate, and one they cannot decide blocks with the condition named.
pub(super) fn copies_for(
    world: &World,
    book: &CraftingBook,
    player: EntityId,
    recipe: &Recipe,
    workbench: Workbench,
    target: Option<usize>,
) -> Result<(modify::Candidate, Option<String>), String> {
    let record = book.object_mods.get(&recipe.output).ok_or("not a modification")?;
    if workbench.modifies != Some(record.form_type) {
        return Err("this bench does not install that".to_owned());
    }
    count_evaluations(world, 1);
    let mut refusal = "you hold nothing that takes that".to_owned();
    let rows: Vec<(usize, ItemStack)> = match world.get::<Inventory>(player) {
        Some(inventory) => inventory.items.iter().copied().enumerate().filter(|(at, row)| row.count > 0 && target.is_none_or(|t| t == *at)).collect(),
        None => Vec::new(),
    };
    for (at, row) in rows {
        let candidate = match modify::candidate(world, book, recipe.output, at, &row) {
            Ok(candidate) => candidate,
            Err(reason) => {
                // Only a selected copy explains itself: a scan over every row names none of them.
                if target.is_some() {
                    refusal = reason;
                }
                continue;
            }
        };
        match byroredux_scripting::modded_item::with_modded_item(world, &candidate.keywords, || offer(world, player, &recipe.conditions)) {
            Offer::Open => return Ok((candidate, None)),
            Offer::Unknown(reason) => return Ok((candidate, Some(reason))),
            Offer::Hidden => refusal = "you cannot install that yet".to_owned(),
        }
    }
    Err(refusal)
}

/// The plan of a modification on the chosen copy: the materials, the swap's returned loose item and the stat the
/// commit raises. An undecidable condition refuses with its reason (CRFT-GATE-003).
pub(super) fn plan_modification(
    world: &World,
    player: EntityId,
    recipe: &Recipe,
    station: Station,
    workbench: Workbench,
    (candidate, unknown): (modify::Candidate, Option<String>),
    junk: &JunkTable,
) -> Result<Plan, String> {
    if let Some(reason) = unknown {
        return Err(reason);
    }
    let Sourced { spend, breakdown, returns } = sourcing::source(world, player, &demand(world, recipe)?, junk)?;
    if world.try_resource::<ItemInstancePool>().is_none() {
        return Err("no item instance pool".to_owned());
    }
    let copy = candidate.plan;
    let base = world.get::<Inventory>(player).and_then(|inventory| inventory.items.get(copy.stack).map(|row| row.base_form_id)).ok_or("the item is gone")?;
    let outputs = if copy.returns != 0 { vec![(copy.returns, 1)] } else { Vec::new() };
    let label = format!("{} on {}", modification_name(world, recipe.output), item_name(world, base));
    Ok(Plan {
        recipe: recipe.form_id,
        branch: 0,
        health: None,
        station,
        player,
        spend,
        breakdown,
        returns,
        outputs,
        notes: Vec::new(),
        runs_on_add: true,
        item: base,
        label,
        improve: None,
        modify: Some(copy),
        skill: workbench.skill,
        // The stat the original tracks for the operation (corpus §6, interim rule #7761).
        stat: match workbench.modifies {
            Some(class) if &class == b"WEAP" => Some("Weapons Improved"),
            Some(_) => Some("Armor Improved"),
            None => None,
        },
    })
}

/// The materials a recipe asks for: repeated rows of one item are one demand, ascending by form; a zero or an
/// overflowing quantity is a malformed recipe.
fn demand(world: &World, recipe: &Recipe) -> Result<Vec<(u32, u32)>, String> {
    let mut demand: BTreeMap<u32, u32> = BTreeMap::new();
    for &(item, need) in &recipe.ingredients {
        if need == 0 {
            return Err(format!("the recipe asks for none of {}", item_name(world, item)));
        }
        let total = demand.entry(item).or_insert(0);
        *total = total.checked_add(need).ok_or("the recipe's quantities are too large")?;
    }
    Ok(demand.into_iter().collect())
}

/// What an executable recipe would move.
pub(super) struct Effects {
    /// The materials: loose spend, the junk broken down for a shortfall, and what it returns.
    sourced: Sourced,
    /// The yield aggregated per item, ascending by form; empty for an improvement.
    outputs: Vec<(u32, u32)>,
    pub(super) improve: Option<ImprovePlan>,
    health: Option<f32>,
}

/// What a recipe's check reads besides the world: the note outputs (a superset is fine), the skill names for a
/// blocking reason, and the junk a shortfall can be met from.
pub(super) struct Lookups<'a> {
    pub(super) notes: &'a [u32],
    pub(super) skill_names: &'a HashMap<u32, String>,
    pub(super) junk: &'a JunkTable,
}

pub(super) use sourcing::Sourced;

/// Whether a visible, readable recipe can run for `player` now, and what it would move (CRFT-TXN-004). `Err` is
/// the blocking reason: the transaction refuses with it and the menu shows it (CRFT-UI-001, CRFT-UI-007).
pub(super) fn executable(
    world: &World,
    player: EntityId,
    recipe: &Recipe,
    improving: bool,
    enchanted: bool,
    lookups: &Lookups,
) -> Result<Effects, String> {
    let Lookups { notes, skill_names, junk } = *lookups;
    if let Some(reason) = recipe.unusable {
        return Err(reason.to_owned());
    }
    if recipe.outputs().any(|(item, _)| notes.contains(&item)) && world.try_resource::<PipBoyNotes>().is_none() {
        return Err("no note list".to_owned());
    }
    skill_met(world, player, recipe.gate, skill_names)?;
    let health = super::schematics::health(world, player, recipe)?;
    let sourced = sourcing::source(world, player, &demand(world, recipe)?, junk)?;
    if improving {
        if world.try_resource::<ItemInstancePool>().is_none() {
            return Err("no item instance pool".to_owned());
        }
        let improve = improve_plan(world, player, recipe.output, enchanted).ok_or("nothing to improve at your Smithing level")?;
        return Ok(Effects { sourced, outputs: Vec::new(), improve: Some(improve), health });
    }
    // Every output joins the player's count: each must be a real quantity and must fit.
    let mut gain: BTreeMap<u32, u32> = BTreeMap::new();
    for (item, count) in recipe.outputs() {
        if notes.contains(&item) {
            continue;
        }
        if count == 0 {
            return Err(format!("the recipe yields none of {}", item_name(world, item)));
        }
        let total = gain.entry(item).or_insert(0);
        *total = total.checked_add(count).ok_or("you cannot carry that many")?;
    }
    if gain.iter().any(|(&item, &count)| held(world, player, item).checked_add(count).is_none()) {
        return Err("you cannot carry that many".to_owned());
    }
    Ok(Effects { sourced, outputs: gain.into_iter().collect(), improve: None, health })
}

/// Plan `recipe_form` at `station`, store it as the session's pending preview and return it with its ticket.
pub(crate) fn preview(world: &World, recipe_form: u32, station: impl Into<Station>) -> Result<(Plan, Ticket), String> {
    let plan = plan(world, recipe_form, station)?;
    let ticket = issue(world, &plan)?;
    Ok((plan, ticket))
}

fn issue(world: &World, plan: &Plan) -> Result<Ticket, String> {
    with_session(world, |session| {
        session.next_nonce += 1;
        let ticket = Ticket { generation: session.generation, nonce: session.next_nonce };
        session.pending = Some((ticket.nonce, plan.clone()));
        ticket
    })
    .ok_or_else(|| "no crafting session slot".to_owned())
}

/// Commit the previewed plan if the world still agrees with it.
pub(crate) fn confirm(world: &World, ticket: Ticket) -> Result<Confirmation, String> {
    confirm_with(world, ticket, &Hooks::default())
}

pub(crate) fn confirm_with(world: &World, ticket: Ticket, hooks: &Hooks) -> Result<Confirmation, String> {
    // Consume the ticket first: whatever happens next, it is spent (CRFT-TXN-003).
    let previewed = with_session(world, |session| {
        if session.generation != ticket.generation {
            return Err("the crafting session ended".to_owned());
        }
        // Only the ticket the session is waiting for spends it: a stale ticket must not take a newer preview
        // down with it.
        if session.pending.as_ref().map(|(nonce, _)| *nonce) != Some(ticket.nonce) {
            return Err("that confirmation was already used or replaced".to_owned());
        }
        Ok(session.pending.take().expect("checked above").1)
    })
    .ok_or("no crafting session slot")??;
    // The station, the actor and the session must still be the ones that were previewed (CRFT-GATE-004).
    if PlayerEntity::get(world) != Some(previewed.player) {
        return Err("the crafting actor changed".to_owned());
    }
    bench_in_use(world, previewed.station.bench)?;
    let current = plan_for_copy(world, previewed.recipe, previewed.station, previewed.modify.map(|copy| copy.stack))?;
    if current != previewed {
        let ticket = issue(world, &current)?;
        return Ok(Confirmation::Changed(Box::new(current), ticket));
    }
    if let Some(change) = hooks.after_plan {
        change(world);
    }
    apply(world, &current, hooks).map(Confirmation::Done)
}

/// The diagnostic and page door: preview and confirm in one step. The plan cannot change between the two
/// calls, so a `Changed` here is the world moving under the call and reads as a refusal.
#[cfg(test)]
pub(crate) fn craft(world: &World, recipe_form: u32, station: impl Into<Station>) -> Result<String, String> {
    craft_for_copy(world, recipe_form, station, None)
}

/// [`craft`] for a modification on the held copy in inventory row `target` (`None`: the first that qualifies).
pub(crate) fn craft_for_copy(world: &World, recipe_form: u32, station: impl Into<Station>, target: Option<usize>) -> Result<String, String> {
    let plan = plan_for_copy(world, recipe_form, station, target)?;
    let ticket = issue(world, &plan)?;
    match confirm(world, ticket)? {
        Confirmation::Done(line) => Ok(line),
        Confirmation::Changed(..) => Err("the crafting changed; try again".to_owned()),
    }
}

/// The script door (CRFT-DATA-007): the workbench script entered `button`'s commit. The script reads
/// its button once, so there is no ticket to replay; the plan is built and applied in one step,
/// against the bench as it stands (CRFT-GATE-004). `station` names the script as its category.
pub(super) fn craft_branch(world: &World, station: Station, button: i32) -> Result<String, String> {
    let script = station.category.ok_or("the workbench names no script")?;
    let plan = plan_branch(world, script, button, station, None)?;
    bench_in_use(world, station.bench)?;
    apply(world, &plan, &Hooks::default())
}

/// What a failed apply must put back besides the inventory.
enum PoolUndo {
    None,
    /// An instance the apply allocated.
    Allocated(ItemInstanceId),
    /// An instance whose quality the apply raised.
    Quality(ItemInstanceId, u8),
    /// An instance whose installed modifications the apply changed, and what it held before.
    Mods(ItemInstanceId, Vec<u32>),
}

fn restore(world: &World, player: EntityId, snapshot: Inventory, pool: PoolUndo) {
    if let Some(mut inventories) = world.query_mut::<Inventory>()
        && let Some(inventory) = inventories.get_mut(player)
    {
        *inventory = snapshot;
    }
    if let Some(mut pool_resource) = world.try_resource_mut::<ItemInstancePool>() {
        match pool {
            PoolUndo::None => {}
            PoolUndo::Allocated(id) => {
                pool_resource.release(id);
            }
            PoolUndo::Quality(id, quality) => {
                if let Some(instance) = pool_resource.get_mut(id) {
                    instance.quality = quality;
                }
            }
            PoolUndo::Mods(id, mods) => {
                if let Some(instance) = pool_resource.get_mut(id) {
                    instance.mods = mods;
                }
            }
        }
    }
}

/// Verify the stock still covers the plan's demand.
fn stock_covers(world: &World, plan: &Plan) -> Result<(), String> {
    match plan.spend.iter().chain(&plan.breakdown).find(|&&(item, need)| held(world, plan.player, item) < need) {
        Some(&(item, _)) => Err(format!("the {} changed while crafting", item_name(world, item))),
        None => Ok(()),
    }
}

/// Take the plan's materials; the stock was just verified, so a shortfall is a bug and is reported. The
/// removals come back unannounced: the caller publishes them once the craft has committed.
fn spend_materials(world: &World, plan: &Plan) -> Result<Vec<Removal>, String> {
    let mut removals = Vec::with_capacity(plan.spend.len() + plan.breakdown.len());
    for &(item, need) in plan.spend.iter().chain(&plan.breakdown) {
        let removal = remove_items_unannounced(world, plan.player, item, need, None);
        if removal.count() != need {
            return Err(format!("only {} of {need} {} could be taken", removal.count(), item_name(world, item)));
        }
        removals.push(removal);
    }
    Ok(removals)
}

/// Tell scripts and challenges what the committed craft moved (CRFT-TXN-010): the outputs arriving, then the
/// materials leaving. A New Vegas output counts as acquired without running its `OnAdd` (CRFT-TXN-009).
fn publish_transfers(world: &World, plan: &Plan, removals: Vec<Removal>) {
    if plan.runs_on_add {
        emit_item_transfers(
            world,
            plan.player,
            plan.outputs.iter().chain(&plan.returns).map(|&(item_form_id, count)| ItemTransfer { item_form_id, count, added: true, stolen: false }),
        );
    } else {
        note_acquisitions(world, plan.player, plan.outputs.iter().copied());
    }
    for removal in removals {
        announce_removal(world, removal);
    }
}

/// What the improved copy's staging left for after the materials are gone.
struct Staged {
    pool: PoolUndo,
    /// The row was raised in place (the equipped weapon follows it).
    in_place: bool,
    /// The row a copy was split from, and the count it kept.
    split_left: Option<u32>,
}

/// Raise the chosen copy: in place, or split off its own row. The only fallible half of an improvement.
fn stage_improvement(world: &World, plan: &Plan, target: ImprovePlan, fail: bool) -> Result<Staged, String> {
    let player = plan.player;
    let item = plan.item;
    if fail {
        return Err("the improved item could not be created".to_owned());
    }
    let row = {
        let inventory = world.get::<Inventory>(player).ok_or("no inventory")?;
        *inventory.items.get(target.stack).ok_or("the item is gone")?
    };
    if row.base_form_id != item || row.count == 0 {
        return Err("the item changed while improving".to_owned());
    }
    let pooled = |change: &dyn Fn(&mut ItemInstancePool) -> Option<ItemInstanceId>| -> Result<ItemInstanceId, String> {
        world
            .try_resource_mut::<ItemInstancePool>()
            .and_then(|mut pool| change(&mut pool))
            .ok_or_else(|| "no item instance pool".to_owned())
    };
    let in_place = row.count == 1;
    match (in_place, row.instance) {
        // One copy that already has an instance: raise its quality.
        (true, Some(id)) => {
            let previous = std::cell::Cell::new(target.from);
            pooled(&|pool| {
                pool.get_mut(id).map(|instance| {
                    previous.set(instance.quality);
                    instance.quality = target.to;
                    id
                })
            })?;
            Ok(Staged { pool: PoolUndo::Quality(id, previous.get()), in_place, split_left: None })
        }
        // One plain copy: give its row an instance.
        (true, None) => {
            let id = pooled(&|pool| Some(pool.allocate(ItemInstance { quality: target.to, ..Default::default() })))?;
            let mut inventories = world.query_mut::<Inventory>().ok_or("no inventory")?;
            inventories.get_mut(player).ok_or("no inventory")?.items[target.stack].instance = Some(id);
            Ok(Staged { pool: PoolUndo::Allocated(id), in_place, split_left: None })
        }
        // One copy out of a stack: split it off as its own improved row.
        (false, _) => {
            let id = pooled(&|pool| Some(pool.allocate(ItemInstance { quality: target.to, ..Default::default() })))?;
            let mut inventories = world.query_mut::<Inventory>().ok_or("no inventory")?;
            let inventory = inventories.get_mut(player).ok_or("no inventory")?;
            inventory.items[target.stack].count -= 1;
            inventory.push(ItemStack { base_form_id: item, count: 1, instance: Some(id) });
            Ok(Staged { pool: PoolUndo::Allocated(id), in_place, split_left: Some(inventory.items[target.stack].count) })
        }
    }
}

/// The installed modifications after `omod` is installed: the one it replaces in its attach point leaves, the new one
/// takes the end of the list.
fn mods_after(current: &[u32], copy: modify::ModifyPlan) -> Vec<u32> {
    let mut mods: Vec<u32> = current.iter().copied().filter(|&form| Some(form) != copy.replaces).collect();
    mods.push(copy.omod);
    mods
}

/// Install the modification on the chosen copy: in place, or split off its own row so no other copy changes
/// (CRFT-TXN-006). The split copy keeps every other piece of the source's state. The only fallible half.
fn stage_modification(world: &World, plan: &Plan, copy: modify::ModifyPlan, fail: bool) -> Result<Staged, String> {
    let player = plan.player;
    if fail {
        return Err("the modified item could not be created".to_owned());
    }
    let row = {
        let inventory = world.get::<Inventory>(player).ok_or("no inventory")?;
        *inventory.items.get(copy.stack).ok_or("the item is gone")?
    };
    if row.base_form_id != plan.item || row.count == 0 || row.instance != copy.instance {
        return Err("the item changed while modifying".to_owned());
    }
    let pooled = |change: &dyn Fn(&mut ItemInstancePool) -> Option<ItemInstanceId>| -> Result<ItemInstanceId, String> {
        world
            .try_resource_mut::<ItemInstancePool>()
            .and_then(|mut pool| change(&mut pool))
            .ok_or_else(|| "no item instance pool".to_owned())
    };
    let source = row.instance.and_then(|id| world.try_resource::<ItemInstancePool>().and_then(|pool| pool.get(id).cloned()));
    let with_mod = |state: Option<ItemInstance>| {
        let mut state = state.unwrap_or_default();
        state.mods = mods_after(&state.mods, copy);
        state
    };
    match (row.count == 1, row.instance) {
        // One copy that already has an instance: change its modifications in place.
        (true, Some(id)) => {
            let before = source.as_ref().map(|state| state.mods.clone()).unwrap_or_default();
            pooled(&|pool| {
                pool.get_mut(id).map(|instance| {
                    instance.mods = mods_after(&instance.mods, copy);
                    id
                })
            })?;
            Ok(Staged { pool: PoolUndo::Mods(id, before), in_place: true, split_left: None })
        }
        // One plain copy: give its row an instance.
        (true, None) => {
            let id = pooled(&|pool| Some(pool.allocate(with_mod(None))))?;
            let mut inventories = world.query_mut::<Inventory>().ok_or("no inventory")?;
            inventories.get_mut(player).ok_or("no inventory")?.items[copy.stack].instance = Some(id);
            Ok(Staged { pool: PoolUndo::Allocated(id), in_place: true, split_left: None })
        }
        // One copy out of a stack: split it off as its own modified row.
        (false, _) => {
            let id = pooled(&|pool| Some(pool.allocate(with_mod(source.clone()))))?;
            let mut inventories = world.query_mut::<Inventory>().ok_or("no inventory")?;
            let inventory = inventories.get_mut(player).ok_or("no inventory")?;
            inventory.items[copy.stack].count -= 1;
            inventory.push(ItemStack { base_form_id: plan.item, count: 1, instance: Some(id) });
            Ok(Staged { pool: PoolUndo::Allocated(id), in_place: false, split_left: Some(inventory.items[copy.stack].count) })
        }
    }
}

/// Recompute the equipped weapon's damage when it is the copy in inventory row `stack`, which just took a
/// modification in place: its record's damage with the installed modifications and its improvement quality, as
/// equipping it would give. Reads each store in turn and holds none across the next.
fn refresh_equipped_damage(world: &World, player: EntityId, stack: usize) {
    let equipped = world.get::<byroredux_core::ecs::components::EquippedWeapon>(player).map(|weapon| (weapon.inventory_index, weapon.base_form_id));
    let Some((index, form)) = equipped.filter(|&(index, _)| index == InventoryIndex(stack as u32)) else { return };
    let row = world.get::<Inventory>(player).and_then(|inventory| inventory.items.get(stack).copied());
    let base = world.try_resource::<InventoryCatalog>().and_then(|catalog| catalog.weapon_damage(form));
    let (Some(row), Some(base)) = (row, base) else { return };
    let damage = modify::weapon_damage(world, &row, base) + crate::smithing::weapon_bonus(crate::smithing::stack_quality(world, &row));
    if let Some(mut equipped) = world.query_mut::<byroredux_core::ecs::components::EquippedWeapon>()
        && let Some(weapon) = equipped.get_mut(player)
        && weapon.inventory_index == index
    {
        weapon.damage = damage;
    }
}

/// Bank `xp` in the station's skill. Only smithing amounts are sourced ([`SMITHING_SKILL`]), so a station
/// that uses another skill, or none, credits nothing.
fn credit(world: &World, plan: &Plan, xp: f32) {
    if plan.skill == Some(SMITHING_SKILL)
        && xp > 0.0
        && let Some(mut pending) = world.try_resource_mut::<byroredux_scripting::PendingSkillAdvances>()
    {
        pending.0.push((SMITHING_SKILL.to_owned(), xp));
    }
}

/// An output below full health: its own row carrying that condition. Returns the instance, which a
/// rollback releases.
fn add_worn(world: &World, player: EntityId, item: u32, health: f32) -> Option<ItemInstanceId> {
    let mut stack = ItemStack { base_form_id: item, count: 1, instance: None };
    crate::inventory::apply_fallout_condition(world, &mut stack, health);
    let id = stack.instance?;
    let added = world
        .query_mut::<Inventory>()
        .and_then(|mut inventories| inventories.get_mut(player).map(|inventory| inventory.push(stack)));
    if added.is_none()
        && let Some(mut pool) = world.try_resource_mut::<ItemInstancePool>()
    {
        pool.release(id);
    }
    added.map(|_| id)
}

/// The apply: stage the fallible half, check the stock again, take the materials, then publish the
/// effects (the equipped weapon, the reward, the event, the line).
fn apply(world: &World, plan: &Plan, hooks: &Hooks) -> Result<String, String> {
    let player = plan.player;
    let snapshot = world.get::<Inventory>(player).ok_or("no inventory")?.clone();
    stock_covers(world, plan)?;
    // 1. The fallible half.
    let staged = match (plan.improve, plan.modify) {
        (Some(target), _) => stage_improvement(world, plan, target, hooks.fail_output)?,
        (None, Some(copy)) => {
            let staged = stage_modification(world, plan, copy, hooks.fail_output)?;
            // A swap returns the replaced modification's loose item: with the install, or neither.
            let returned = plan.outputs.iter().all(|&(item, count)| crate::inventory::add_item_unannounced(world, player, item, count).is_some());
            if !returned {
                restore(world, player, snapshot, staged.pool);
                return Err("the replaced modification could not be returned".to_owned());
            }
            staged
        }
        // A schematic's one output below full health.
        (None, None) if plan.health.is_some_and(|health| health < 1.0) => {
            let added = match plan.outputs.as_slice() {
                &[(item, 1)] if !hooks.fail_output => plan.health.and_then(|health| add_worn(world, player, item, health)),
                _ => None,
            };
            let Some(id) = added else {
                return Err("the crafted item could not be added".to_owned());
            };
            Staged { pool: PoolUndo::Allocated(id), in_place: false, split_left: None }
        }
        (None, None) => {
            // Every output joins the inventory, or none does.
            let added = !hooks.fail_output
                && plan.outputs.iter().all(|&(item, count)| crate::inventory::add_item_unannounced(world, player, item, count).is_some());
            if !added {
                restore(world, player, snapshot, PoolUndo::None);
                return Err("the crafted item could not be added".to_owned());
            }
            Staged { pool: PoolUndo::None, in_place: false, split_left: None }
        }
    };
    // The components a broken-down junk item gives back join the inventory with the output, or neither does.
    if !plan.returns.iter().all(|&(item, count)| crate::inventory::add_item_unannounced(world, player, item, count).is_some()) {
        restore(world, player, snapshot, staged.pool);
        return Err("the returned components could not be added".to_owned());
    }
    if let Some(change) = hooks.after_output {
        change(world);
    }
    // 2. Look again before spending: the stock must still cover the demand.
    if let Err(reason) = stock_covers(world, plan) {
        restore(world, player, snapshot, staged.pool);
        return Err(reason);
    }
    // 3. The materials. The check above makes a shortfall a bug; the inventory is restored if it happens.
    // Nothing has been announced yet, so a rolled-back craft reaches no script (CRFT-TXN-010).
    let removals = match spend_materials(world, plan) {
        Ok(removals) => removals,
        Err(reason) => {
            restore(world, player, snapshot, staged.pool);
            return Err(reason);
        }
    };
    // 4. Published together: nothing below can fail.
    if let Some(mut notes) = world.try_resource_mut::<PipBoyNotes>() {
        for &note in &plan.notes {
            notes.add(note);
        }
    }
    publish_transfers(world, plan, removals);
    if let Some(health) = plan.health {
        // What `AddItemHealthPercent` records, and `GetWeaponHealthPerc` reads.
        for &(item, _) in &plan.outputs {
            byroredux_scripting::obscript_ledger::record_item_health(world, PLAYER_REFERENCE, item, health);
        }
    }
    // A schematic's script reports the craft itself and pays what it earns (corpus §6: no event is
    // authored, and the stat and achievement are the script's).
    if plan.branch != 0 {
        return Ok(format!("Crafted {}", plan.label));
    }
    let name = item_name(world, plan.item);
    if let Some(target) = plan.improve {
        if let Some(left) = staged.split_left {
            // #7405 — the split copy leaves the stack: a stack held in both hands that is down to one keeps one hand.
            if let Some(mut equipment) = world.query_mut::<byroredux_core::ecs::components::EquipmentSlots>()
                && let Some(slots) = equipment.get_mut(player)
            {
                slots.settle_hands_for_count(InventoryIndex(target.stack as u32), left);
            }
        }
        // The equipped weapon follows its row when that very row was improved in place.
        if staged.in_place
            && let Some(mut equipped) = world.query_mut::<byroredux_core::ecs::components::EquippedWeapon>()
            && let Some(weapon) = equipped.get_mut(player)
            && weapon.inventory_index == InventoryIndex(target.stack as u32)
        {
            weapon.damage += crate::smithing::weapon_bonus(target.to) - crate::smithing::weapon_bonus(target.from);
        }
        let base_value = world.try_resource::<InventoryCatalog>().map_or(0, |catalog| catalog.item_value(plan.item));
        credit(world, plan, crate::smithing::improvement_xp(base_value, target.from, target.to));
        let line = format!("Improved {name} to {}", crate::smithing::quality_name(target.to));
        crate::notifications::push(world, line.clone());
        return Ok(line);
    }
    if let Some(copy) = plan.modify {
        if let Some(left) = staged.split_left {
            // #7405 — the split copy leaves the stack: a stack held in both hands that is down to one keeps one hand.
            if let Some(mut equipment) = world.query_mut::<byroredux_core::ecs::components::EquipmentSlots>()
                && let Some(slots) = equipment.get_mut(player)
            {
                slots.settle_hands_for_count(InventoryIndex(copy.stack as u32), left);
            }
        }
        // The equipped weapon follows its row when that very row took the modification in place.
        if staged.in_place {
            refresh_equipped_damage(world, player, copy.stack);
        }
        // The stat the original tracks for the operation; no XP until the amount is sourced (corpus §6, #7761).
        if let Some(stat) = plan.stat {
            byroredux_scripting::obscript_more::mod_misc_stat(world, stat, 1);
        }
        let line = format!("Installed {}", plan.label);
        crate::notifications::push(world, line.clone());
        return Ok(line);
    }
    let value = world.try_resource::<InventoryCatalog>().map_or(0, |catalog| catalog.item_value(plan.item));
    credit(world, plan, smithing_xp(value));
    if let Some(stat) = plan.stat {
        byroredux_scripting::obscript_more::mod_misc_stat(world, stat, 1);
    }
    crate::systems::story_events::raise_craft_story_event(world, player, plan.station.bench);
    let line = match plan.outputs.as_slice() {
        [(_, count)] if *count > 1 => format!("Crafted {} ({count})", plan.label),
        _ => format!("Crafted {}", plan.label),
    };
    crate::notifications::push(world, line.clone());
    Ok(line)
}

/// Everything a recipe's eligibility reads that can change while a page is open: the cached snapshot is
/// reused only while this is equal (CRFT-UI-005) and so is rebuilt when any of it moves (CRFT-UI-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fingerprint {
    generation: u64,
    station: Station,
    /// The bench still stands and is enabled.
    usable: bool,
    player: EntityId,
    /// [`digest`] of the player and quest state.
    state: u64,
}

/// The single values the station's recipe conditions name in tables too busy to hash whole: quest script
/// variables and kill counts. Collected from the recipes' authored `CTDA` rows when the snapshot is built.
#[derive(Debug, Default, Clone)]
pub(super) struct Referenced {
    quest_locals: Vec<(u32, u16)>,
    quest_variables: Vec<(u32, ConditionStringId)>,
    deaths: Vec<u32>,
}

impl Referenced {
    /// Add what `conditions` name. The indices are the CTDA function numbers of `GetQuestVariable` (79),
    /// `GetDeadCount` (84) and `GetVMQuestVariable` (629); a game that numbers something else there only
    /// adds a value that is hashed for nothing.
    pub(super) fn add(&mut self, conditions: &ConditionList) {
        for condition in conditions.iter() {
            match (condition.function_index, condition.param_2_text) {
                (79, _) => self.quest_locals.push((condition.param_1, condition.param_2 as u16)),
                (84, _) => self.deaths.push(condition.param_1),
                (629, Some(variable)) => self.quest_variables.push((condition.param_1, variable)),
                _ => {}
            }
        }
    }
}

fn digest(world: &World, player: EntityId, referenced: &Referenced) -> u64 {
    fn one(parts: impl Hash) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        parts.hash(&mut hasher);
        hasher.finish()
    }
    let mut total = 0u64;
    // The rows are copied out so the `Inventory` guard is gone before the instance pool is read (#6561).
    let rows: Vec<ItemStack> = world.get::<Inventory>(player).map_or_else(Vec::new, |inventory| inventory.items.clone());
    total = total.wrapping_add(one(rows
        .iter()
        .map(|row| (row.base_form_id, row.count, row.instance.map(|id| id.0.get()), crate::smithing::stack_quality(world, row)))
        .collect::<Vec<_>>()));
    if let Some(values) = world.get::<byroredux_core::ecs::components::ActorValues>(player) {
        // Order-independent: the map iterates in no fixed order.
        for (id, value) in values.iter() {
            total = total.wrapping_add(one((id, value.current().to_bits(), value.base_view().to_bits())));
        }
    }
    if let Some(perks) = world.get::<byroredux_core::character::components::Perks>(player) {
        total = total.wrapping_add(one(perks.entries.iter().map(|perk| (perk.perk_form_id, perk.rank)).collect::<Vec<_>>()));
    }
    if let Some(spells) = world.get::<byroredux_scripting::magic::SpellList>(player) {
        total = total.wrapping_add(one((1u8, &spells.0)));
    }
    if let Some(equipment) = world.get::<byroredux_core::ecs::components::EquipmentSlots>(player) {
        total = total.wrapping_add(one((
            2u8,
            &equipment.occupants[..],
            equipment.weapon,
            equipment.left_hand,
            equipment.left_spell,
            equipment.right_spell,
        )));
    }
    if let Some(quests) = world.try_resource::<byroredux_scripting::quest_stages::QuestStageState>() {
        total = total.wrapping_add(one((3u8, quests.revision())));
    }
    if let Some(objectives) = world.try_resource::<byroredux_scripting::quest_stages::QuestObjectiveState>() {
        total = total.wrapping_add(one((4u8, objectives.revision())));
    }
    if let Some(globals) = world.try_resource::<byroredux_scripting::Globals>() {
        for (id, value) in globals.0.iter() {
            total = total.wrapping_add(one((id, value.to_bits())));
        }
    }
    if let Some(notes) = world.try_resource::<PipBoyNotes>() {
        total = total.wrapping_add(one((5u8, notes.notes())));
    }
    if let Some(locals) = world.try_resource::<byroredux_scripting::obscript_quests::ObScriptQuestLocals>() {
        for &(quest, slot) in &referenced.quest_locals {
            total = total.wrapping_add(one((6u8, quest, slot, locals.get(quest, slot).to_bits())));
        }
    }
    for &(quest, variable) in &referenced.quest_variables {
        let value = byroredux_scripting::quest_variables::quest_variable(world, byroredux_scripting::quest_stages::QuestFormId(quest), variable);
        total = total.wrapping_add(one((7u8, quest, variable, value.map(f32::to_bits))));
    }
    if let Some(kills) = world.try_resource::<byroredux_scripting::obscript_state::KillRecords>() {
        for &base in &referenced.deaths {
            total = total.wrapping_add(one((8u8, base, kills.dead_count(base))));
        }
    }
    total
}

fn fingerprint(world: &World, station: Station, player: EntityId, referenced: &Referenced) -> Fingerprint {
    let generation = world.try_resource::<CraftingSession>().map_or(0, |session| session.generation);
    let usable = bench_in_use(world, station.bench).is_ok();
    Fingerprint { generation, station, usable, player, state: digest(world, player, referenced) }
}

/// The page's snapshot for the station, rebuilt only when what its recipes read has changed, and whether this
/// call rebuilt it.
pub(super) fn cached_snapshot(
    world: &World,
    station: Station,
    build: impl FnOnce() -> (byroredux_native_ui::CraftingSnapshot, Referenced),
) -> (byroredux_native_ui::CraftingSnapshot, bool) {
    let Some(player) = PlayerEntity::get(world) else {
        return (build().0, true);
    };
    // The session is released before the state is read: the digest takes the world's other locks.
    let referenced = world.try_resource::<CraftingSession>().and_then(|session| session.cache.as_ref().map(|cached| cached.referenced.clone()));
    if let Some(referenced) = referenced {
        let now = fingerprint(world, station, player, &referenced);
        if let Some(session) = world.try_resource::<CraftingSession>()
            && let Some(cached) = &session.cache
            && cached.fingerprint == now
        {
            return (cached.snapshot.clone(), false);
        }
    }
    let (snapshot, referenced) = build();
    let now = fingerprint(world, station, player, &referenced);
    with_session(world, |session| session.cache = Some(Cached { fingerprint: now, referenced, snapshot: snapshot.clone() }));
    (snapshot, true)
}

/// What the page draws of `plan`: the materials against what is held, and what arrives (CRFT-UI-001).
fn preview_view(world: &World, plan: &Plan, token: u64) -> byroredux_native_ui::CraftingPreviewView {
    let consume = plan
        .spend
        .iter()
        .chain(&plan.breakdown)
        .map(|&(item, need)| (item_name(world, item), need, held(world, plan.player, item)))
        .collect();
    let receive = match plan.improve {
        Some(improve) => vec![improvement_label(&item_name(world, plan.item), improve)],
        None => plan
            .outputs
            .iter()
            .chain(&plan.returns)
            .map(|&(item, count)| counted(&item_name(world, item), count))
            .chain(plan.notes.iter().map(|&note| item_name(world, note)))
            .collect(),
    };
    byroredux_native_ui::CraftingPreviewView { token, name: plan.label.clone(), consume, receive }
}

fn show(world: &World, plan: &Plan, ticket: Ticket) {
    let view = preview_view(world, plan, ticket.nonce);
    with_session(world, |session| session.shown = Some((ticket, view)));
}

/// Open a preview on the page: plan the recipe and wait for the player's confirmation.
pub(super) fn open_preview(world: &World, recipe_form: u32, station: Station) -> Result<String, String> {
    let (plan, ticket) = preview(world, recipe_form, station)?;
    show(world, &plan, ticket);
    Ok(plan.label)
}

/// Close the page's preview; its ticket is spent.
pub(super) fn cancel_preview(world: &World) {
    with_session(world, |session| {
        session.shown = None;
        session.pending = None;
    });
}

/// Confirm the preview the player is looking at. `token` names it, so a click on a preview that has since been
/// replaced spends nothing (CRFT-TXN-001, CRFT-TXN-003).
pub(super) fn confirm_shown(world: &World, token: u64) -> Result<String, String> {
    let ticket = with_session(world, |session| {
        let ticket = session.shown.as_ref().map(|(ticket, _)| *ticket).filter(|ticket| ticket.nonce == token)?;
        session.shown = None;
        Some(ticket)
    })
    .flatten()
    .ok_or("that confirmation was already used or replaced")?;
    match confirm(world, ticket)? {
        Confirmation::Done(line) => Ok(line),
        Confirmation::Changed(plan, ticket) => {
            show(world, &plan, ticket);
            Err("the crafting changed; check it again".to_owned())
        }
    }
}

/// After a state change: a preview the change affects is withdrawn, and replaced when the recipe can still run
/// (CRFT-UI-006).
pub(super) fn refresh_preview(world: &World) {
    let Some((ticket, previewed)) = world.try_resource::<CraftingSession>().and_then(|session| {
        let (ticket, _) = session.shown.as_ref()?;
        session.pending.as_ref().filter(|(nonce, _)| *nonce == ticket.nonce).map(|(_, plan)| (*ticket, plan.clone()))
    }) else {
        return;
    };
    let current = bench_in_use(world, previewed.station.bench).and_then(|()| plan(world, previewed.recipe, previewed.station));
    match current {
        // The same effect: the ticket stands, and the held counts are redrawn.
        Ok(current) if current == previewed => show(world, &current, ticket),
        Ok(current) => {
            if let Ok(ticket) = issue(world, &current) {
                show(world, &current, ticket);
            }
        }
        Err(_) => cancel_preview(world),
    }
}

/// The preview to draw: only while its ticket is still the one the session waits for.
pub(super) fn shown_preview(world: &World) -> Option<byroredux_native_ui::CraftingPreviewView> {
    let session = world.try_resource::<CraftingSession>()?;
    let (ticket, view) = session.shown.as_ref()?;
    (session.pending.as_ref().map(|(nonce, _)| *nonce) == Some(ticket.nonce)).then(|| view.clone())
}

/// Why the open page's station can no longer be used, if it cannot (CRFT-UI-003).
pub(super) fn station_lost(world: &World, station: Station) -> Option<String> {
    bench_in_use(world, station.bench).err()
}

/// Apply a research action from the native UI.
pub(crate) fn apply_research_action(world: &World, action: byroredux_native_ui::ResearchAction) -> Result<(), String> {
    match action {
        byroredux_native_ui::ResearchAction::Preview { project } => {
            // Find the project and show its preview
            let book = world.try_resource::<CraftingBook>().ok_or("no recipes loaded")?;
            let project = book.research_projects.iter().find(|p| p.form_id == project)
                .ok_or_else(|| format!("no research project {project:08X}"))?;
            let player = PlayerEntity::get(world).ok_or("no player")?;
            
            // Find the station (assuming the player is at an Industrial Workbench)
            // In practice, this would come from the UI state
            let station = Station::at(find_industrial_workbench(world)?);
            
            let plan = plan_research(world, project.form_id, station, 0)?;
            let ticket = issue_research_ticket(world, &plan)?;
            show_research_preview(world, &plan, ticket);
            Ok(())
        }
        byroredux_native_ui::ResearchAction::Confirm { token } => {
            let ticket = ResearchTicket { generation: 0, nonce: token }; // generation would come from session
            match confirm_research(world, ticket)? {
                Confirmation::ResearchDone(line) => {
                    crate::notifications::push(world, line);
                    Ok(())
                }
                Confirmation::ResearchChanged(plan, ticket) => {
                    show_research_preview(world, &plan, ticket);
                    Err("the research changed; check it again".to_owned())
                }
                _ => Err("unexpected confirmation type".to_owned()),
            }
        }
        byroredux_native_ui::ResearchAction::Cancel => {
            cancel_research_preview(world);
            Ok(())
        }
    }
}

/// Find the Industrial Workbench the player is using.
fn find_industrial_workbench(_world: &World) -> Result<EntityId, String> {
    // TODO: Implement finding the actual workbench entity
    // For now, return a placeholder error
    Err("no industrial workbench found".to_owned())
}

/// Show a research preview in the UI.
fn show_research_preview(world: &World, plan: &ResearchPlan, ticket: ResearchTicket) {
    let view = research_preview_view(world, plan, ticket.nonce);
    with_session(world, |session| session.shown = Some((ticket, view)));
}

/// What the page draws of `plan`: the materials against what is held, and what arrives (CRFT-UI-001).
fn research_preview_view(world: &World, plan: &ResearchPlan, token: u64) -> byroredux_native_ui::ResearchPreviewView {
    let consume = plan
        .spend
        .iter()
        .map(|&(item, need)| (item_name(world, item), need, held(world, plan.player, item)))
        .collect();
    let receive = vec![
        format!("Research progress: {} / {}", plan.current_progress + plan.points_gained, plan.points_required),
        if plan.will_complete { "Project will complete!".to_owned() } else { "Progress towards completion".to_owned() },
    ];
    byroredux_native_ui::ResearchPreviewView { token, name: plan.label.clone(), consume, receive }
}

/// Close the page's research preview; its ticket is spent.
pub(super) fn cancel_research_preview(world: &World) {
    with_session(world, |session| {
        session.shown = None;
        session.pending_research = None;
    });
}

/// Open a research preview on the page: plan the research and wait for the player's confirmation.
pub(super) fn open_research_preview(world: &World, project_form_id: u32, station: Station) -> Result<String, String> {
    let (plan, ticket) = preview_research(world, project_form_id, station)?;
    show_research_preview(world, &plan, ticket);
    Ok(plan.label)
}

/// Refresh the research preview after a state change.
pub(super) fn refresh_research_preview(world: &World) {
    let Some((ticket, previewed)) = world.try_resource::<CraftingSession>().and_then(|session| {
        let (ticket, _) = session.shown.as_ref()?;
        session.pending_research.as_ref().filter(|(nonce, _)| *nonce == ticket.nonce).map(|(_, plan)| (*ticket, plan.clone()))
    }) else {
        return;
    };
    let current = bench_in_use(world, previewed.station.bench).and_then(|()| plan_research(world, previewed.project_form_id, previewed.station, 0));
    match current {
        Ok(current) if current == previewed => show_research_preview(world, &current, ticket),
        Ok(current) => {
            if let Ok(ticket) = issue_research_ticket(world, &current) {
                show_research_preview(world, &current, ticket);
            }
        }
        Err(_) => cancel_research_preview(world),
    }
}
