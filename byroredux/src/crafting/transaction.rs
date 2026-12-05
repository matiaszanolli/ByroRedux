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

use super::*;
use byroredux_core::ecs::components::{InventoryIndex, ItemInstanceId, ItemStack};
use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
use byroredux_scripting::obscript_state::PipBoyNotes;
use byroredux_scripting::{announce_removal, emit_item_transfers, note_acquisitions, remove_items_unannounced, ItemTransfer, Removal};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

/// What one craft would do, built without touching the world.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plan {
    pub(crate) recipe: u32,
    pub(crate) station: Station,
    pub(crate) player: EntityId,
    /// The materials spent: demand aggregated per item, ascending by form.
    pub(crate) spend: Vec<(u32, u32)>,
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
    /// The skill the station uses (CRFT-DATA-009).
    pub(crate) skill: Option<&'static str>,
    /// The misc stat a committed craft raises.
    pub(crate) stat: Option<&'static str>,
}

/// The ticket a preview hands out; [`confirm`] spends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ticket {
    generation: u64,
    nonce: u64,
}

/// What [`confirm`] did.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Confirmation {
    /// The previewed plan committed; the line to show the player.
    Done(String),
    /// The state moved since the preview: nothing was spent, and this is the plan to show instead.
    Changed(Plan, Ticket),
}

/// A crafting session's transaction state and counters. `NOT_SAVED_BY_DESIGN`: a menu session; the load
/// drain ends it through [`end_crafting`], which bumps the generation so no ticket survives.
#[derive(Debug, Default)]
pub(crate) struct CraftingSession {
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
    cache: Option<(Fingerprint, byroredux_native_ui::CraftingSnapshot)>,
}

impl Resource for CraftingSession {}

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
        session.cache = None;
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
    let station = station.into();
    if !crate::systems::player_can_act(world) {
        return Err("you cannot craft now".to_owned());
    }
    let player = PlayerEntity::get(world).ok_or("no player")?;
    let (recipe, selectors, workbench, enchanted, notes) = {
        let book = world.try_resource::<CraftingBook>().ok_or("no recipes are loaded")?;
        let recipe = book.recipe(recipe_form).cloned().ok_or_else(|| format!("no recipe {recipe_form:08X}"))?;
        let selectors = book.selectors(world, station);
        let workbench = book.workbench(world, station);
        let enchanted = book.enchanted_items.contains(&recipe.output);
        let notes: Vec<u32> = recipe.outputs().map(|(item, _)| item).filter(|item| book.notes.contains(item)).collect();
        (recipe, selectors, workbench, enchanted, notes)
    };
    let Workbench { improves: improving, skill } = workbench;
    if !selectors.contains(&recipe.station) {
        return Err("this bench does not make that".to_owned());
    }
    count_evaluations(world, 1);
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
    if let Some(reason) = recipe.unusable {
        return Err(reason.to_owned());
    }
    if !notes.is_empty() && world.try_resource::<PipBoyNotes>().is_none() {
        return Err("no note list".to_owned());
    }
    skill_met(world, player, recipe.gate)?;
    // Repeated rows of one item are one demand; a zero or an overflowing quantity is a malformed recipe.
    let mut demand: BTreeMap<u32, u32> = BTreeMap::new();
    for &(item, need) in &recipe.ingredients {
        if need == 0 {
            return Err(format!("the recipe asks for none of {}", item_name(world, item)));
        }
        let total = demand.entry(item).or_insert(0);
        *total = total.checked_add(need).ok_or("the recipe's quantities are too large")?;
    }
    let spend: Vec<(u32, u32)> = demand.into_iter().collect();
    if let Some(&(item, need)) = spend.iter().find(|&&(item, need)| held(world, player, item) < need) {
        return Err(format!("not enough {} ({} of {need})", item_name(world, item), held(world, player, item)));
    }
    let (improve, outputs) = if improving {
        if world.try_resource::<ItemInstancePool>().is_none() {
            return Err("no item instance pool".to_owned());
        }
        (Some(improve_plan(world, player, recipe.output, enchanted).ok_or("nothing to improve at your Smithing level")?), Vec::new())
    } else {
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
        (None, gain.into_iter().collect())
    };
    let label = recipe.name.clone().unwrap_or_else(|| item_name(world, recipe.output));
    Ok(Plan {
        recipe: recipe_form,
        station,
        player,
        spend,
        outputs,
        notes: if improving { Vec::new() } else { notes },
        runs_on_add: recipe.runs_on_add,
        item: recipe.output,
        label,
        improve,
        skill,
        stat: recipe.stat,
    })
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
    let current = plan(world, previewed.recipe, previewed.station)?;
    if current != previewed {
        let ticket = issue(world, &current)?;
        return Ok(Confirmation::Changed(current, ticket));
    }
    if let Some(change) = hooks.after_plan {
        change(world);
    }
    apply(world, &current, hooks).map(Confirmation::Done)
}

/// The diagnostic and page door: preview and confirm in one step. The plan cannot change between the two
/// calls, so a `Changed` here is the world moving under the call and reads as a refusal.
pub(crate) fn craft(world: &World, recipe_form: u32, station: impl Into<Station>) -> Result<String, String> {
    let (_, ticket) = preview(world, recipe_form, station)?;
    match confirm(world, ticket)? {
        Confirmation::Done(line) => Ok(line),
        Confirmation::Changed(..) => Err("the crafting changed; try again".to_owned()),
    }
}

/// What a failed apply must put back besides the inventory.
enum PoolUndo {
    None,
    /// An instance the apply allocated.
    Allocated(ItemInstanceId),
    /// An instance whose quality the apply raised.
    Quality(ItemInstanceId, u8),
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
        }
    }
}

/// Verify the stock still covers the plan's demand.
fn stock_covers(world: &World, plan: &Plan) -> Result<(), String> {
    match plan.spend.iter().find(|&&(item, need)| held(world, plan.player, item) < need) {
        Some(&(item, _)) => Err(format!("the {} changed while crafting", item_name(world, item))),
        None => Ok(()),
    }
}

/// Take the plan's materials; the stock was just verified, so a shortfall is a bug and is reported. The
/// removals come back unannounced: the caller publishes them once the craft has committed.
fn spend_materials(world: &World, plan: &Plan) -> Result<Vec<Removal>, String> {
    let mut removals = Vec::with_capacity(plan.spend.len());
    for &(item, need) in &plan.spend {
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
            plan.outputs.iter().map(|&(item_form_id, count)| ItemTransfer { item_form_id, count, added: true, stolen: false }),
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
            let id = pooled(&|pool| Some(pool.allocate(ItemInstance { quality: target.to, condition: None })))?;
            let mut inventories = world.query_mut::<Inventory>().ok_or("no inventory")?;
            inventories.get_mut(player).ok_or("no inventory")?.items[target.stack].instance = Some(id);
            Ok(Staged { pool: PoolUndo::Allocated(id), in_place, split_left: None })
        }
        // One copy out of a stack: split it off as its own improved row.
        (false, _) => {
            let id = pooled(&|pool| Some(pool.allocate(ItemInstance { quality: target.to, condition: None })))?;
            let mut inventories = world.query_mut::<Inventory>().ok_or("no inventory")?;
            let inventory = inventories.get_mut(player).ok_or("no inventory")?;
            inventory.items[target.stack].count -= 1;
            inventory.push(ItemStack { base_form_id: item, count: 1, instance: Some(id) });
            Ok(Staged { pool: PoolUndo::Allocated(id), in_place, split_left: Some(inventory.items[target.stack].count) })
        }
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

/// The apply: stage the fallible half, check the stock again, take the materials, then publish the
/// effects (the equipped weapon, the reward, the event, the line).
fn apply(world: &World, plan: &Plan, hooks: &Hooks) -> Result<String, String> {
    let player = plan.player;
    let snapshot = world.get::<Inventory>(player).ok_or("no inventory")?.clone();
    stock_covers(world, plan)?;
    // 1. The fallible half.
    let staged = match plan.improve {
        Some(target) => stage_improvement(world, plan, target, hooks.fail_output)?,
        None => {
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
    player: EntityId,
    /// A digest of the player's inventory, actor values, perks, quest state and globals.
    state: u64,
}

fn digest(world: &World, player: EntityId) -> u64 {
    fn one(parts: impl Hash) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        parts.hash(&mut hasher);
        hasher.finish()
    }
    let mut total = 0u64;
    if let Some(inventory) = world.get::<Inventory>(player) {
        total = total.wrapping_add(one(inventory.items.iter().map(|row| (row.base_form_id, row.count, row.instance.map(|id| id.0.get()))).collect::<Vec<_>>()));
    }
    if let Some(values) = world.get::<byroredux_core::ecs::components::ActorValues>(player) {
        // Order-independent: the map iterates in no fixed order.
        for (id, value) in values.iter() {
            total = total.wrapping_add(one((id, value.current().to_bits(), value.base_view().to_bits())));
        }
    }
    if let Some(perks) = world.get::<byroredux_core::character::components::Perks>(player) {
        total = total.wrapping_add(one(perks.entries.iter().map(|perk| (perk.perk_form_id, perk.rank)).collect::<Vec<_>>()));
    }
    if let Some(quests) = world.try_resource::<byroredux_scripting::quest_stages::QuestStageState>() {
        total = total.wrapping_add(one(quests.revision()));
    }
    if let Some(globals) = world.try_resource::<byroredux_scripting::Globals>() {
        for (id, value) in globals.0.iter() {
            total = total.wrapping_add(one((id, value.to_bits())));
        }
    }
    total
}

/// The page's snapshot for `bench`, rebuilt only when what its recipes read has changed.
pub(super) fn cached_snapshot(
    world: &World,
    station: Station,
    build: impl FnOnce() -> byroredux_native_ui::CraftingSnapshot,
) -> byroredux_native_ui::CraftingSnapshot {
    let Some(player) = PlayerEntity::get(world) else {
        return build();
    };
    let generation = world.try_resource::<CraftingSession>().map_or(0, |session| session.generation);
    let now = Fingerprint { generation, station, player, state: digest(world, player) };
    if let Some(session) = world.try_resource::<CraftingSession>()
        && let Some((fingerprint, snapshot)) = &session.cache
        && *fingerprint == now
    {
        return snapshot.clone();
    }
    let snapshot = build();
    with_session(world, |session| session.cache = Some((now, snapshot.clone())));
    snapshot
}
