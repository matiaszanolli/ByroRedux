//! Combat death: reconciliation queue, teardown, ragdoll activation.

use byroredux_core::animation::AnimationPlayer;
use byroredux_core::character::{CharacterLevel, CharacterRuleset, DerivedOutput, DerivedScope, MeleeDamageConfig};
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, CreatureAttack, Dead, EquippedWeapon,
};
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::{Resource, SparseSetStorage, World};
use byroredux_core::math::{Quat, Vec3};

use crate::components::AnimationTarget;
use crate::interaction::{camera_ray, ActionState, InputAction};
use crate::systems::{PlayerEntity, PlayerMode};

/// Death transitions produced inside parallel systems are queued here and
/// reconciled by one Late-stage exclusive sink. The persisted [`Dead`] marker
/// is the fact; this queue only defers the structural AI/animation/ragdoll
/// consequences until it is safe to mutate their component storages.
#[derive(Debug, Default)]
pub(crate) struct PendingDeathReconciliations {
    actors: Vec<EntityId>,
    /// Corpses a cell load is still assembling (#6133): authored Starts-Dead
    /// actors and parked-dead restores. Reconciling one builds its awake
    /// ragdoll from the current bone poses, and statics later in the cell's
    /// reference order have no collider yet, so the body would fall past
    /// them. They wait here until the cell's reference load completes
    /// ([`release_held_dead_actor_reconciliations`]) and then join `actors`.
    held: Vec<EntityId>,
}

impl Resource for PendingDeathReconciliations {}

#[cfg(test)]
impl PendingDeathReconciliations {
    /// The actors awaiting the Late-stage sink, in queue order.
    pub(crate) fn queued(&self) -> &[EntityId] {
        &self.actors
    }

    /// The corpses held back until their cell's reference load completes.
    pub(crate) fn held(&self) -> &[EntityId] {
        &self.held
    }
}

pub(crate) fn queue_dead_actor_reconciliation(world: &World, actor: EntityId) {
    let Some(mut pending) = world.try_resource_mut::<PendingDeathReconciliations>() else {
        log::error!("PendingDeathReconciliations missing; actor {actor} remains unreconciled");
        return;
    };
    if !pending.actors.contains(&actor) {
        pending.actors.push(actor);
    }
}

/// Queue a corpse's death teardown like [`queue_dead_actor_reconciliation`],
/// but hold it until the cell load that is spawning it completes (#6133): the
/// ragdoll is dynamic and awake from the first step, so building it before the
/// cell's later statics have colliders drops the body past them. Used only by
/// the load-time corpse stamps (`apply_starts_dead`, the parked-dead restore);
/// every runtime death queues immediately.
pub(crate) fn queue_dead_actor_reconciliation_after_cell_load(world: &World, actor: EntityId) {
    let Some(mut pending) = world.try_resource_mut::<PendingDeathReconciliations>() else {
        log::error!("PendingDeathReconciliations missing; actor {actor} remains unreconciled");
        return;
    };
    if !pending.actors.contains(&actor) && !pending.held.contains(&actor) {
        pending.held.push(actor);
    }
}

/// A cell's reference load completed (or a resident-restore sweep finished):
/// hand the corpses it held to the Late-stage sink. Statics spawned by the
/// load register their colliders at the next physics sync, which runs before
/// that sink in the same scheduler pass.
pub(crate) fn release_held_dead_actor_reconciliations(world: &World) {
    let Some(mut pending) = world.try_resource_mut::<PendingDeathReconciliations>() else {
        return;
    };
    let held = std::mem::take(&mut pending.held);
    for actor in held {
        if !pending.actors.contains(&actor) {
            pending.actors.push(actor);
        }
    }
}

/// #7809 — the death item (`INAM`) an actor still has coming. Stamped at spawn from its "Use Traits" record (CK
/// *Template Data* lists death items under it) and taken by the first death. Not saved: once granted the item is in
/// the saved inventory, and a restored or reloaded corpse drops this instead of granting again.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingDeathItem(pub(crate) u32);

impl Component for PendingDeathItem {
    type Storage = SparseSetStorage<Self>;
}

/// Remove and return `actor`'s [`PendingDeathItem`] list.
pub(crate) fn take_death_item(world: &World, actor: EntityId) -> Option<u32> {
    let mut pending = world.query_mut::<PendingDeathItem>()?;
    pending.remove(actor).map(|item| item.0)
}

/// Expand `lists` at the victim's level straight into its inventory, so no inventory-add script event runs (GECK
/// *Traits Tab*: a death item is added "without causing OnAdd blocks to run"). A form that is no list is itself.
pub(crate) fn add_to_corpse(world: &World, victim: EntityId, lists: &[u32], index: &byroredux_plugin::esm::records::EsmIndex) {
    let level = world
        .get::<byroredux_core::character::CharacterLevel>(victim)
        .map_or(1, |level| level.level.max(1));
    let mut items: Vec<(u32, u32)> = Vec::new();
    for &list in lists {
        byroredux_plugin::equip::expand_leveled_loot(list, 1, level, index, &|global| byroredux_scripting::globals::live_value(world, global), &mut items);
    }
    if items.is_empty() {
        return;
    }
    let Some(mut inventories) = world.query_mut::<byroredux_core::ecs::components::Inventory>() else {
        return;
    };
    if inventories.get_mut(victim).is_none() {
        inventories.insert(victim, byroredux_core::ecs::components::Inventory::new());
    }
    if let Some(inventory) = inventories.get_mut(victim) {
        for (base, count) in items {
            inventory.add(byroredux_core::ecs::components::ItemStack::new(base, count));
        }
    }
}

/// #7935 — the leveled lists the killer's *Add Leveled List On Death* perks add to the victim: expanded at
/// the victim's level into its inventory directly, so no inventory-add script event runs (GECK
/// *Traits Tab*: a death item is added "without causing OnAdd blocks to run"). A form that is no list is itself.
pub(crate) fn add_death_leveled_lists(world: &World, killer: EntityId, victim: EntityId) {
    let lists = byroredux_scripting::perk_entry_points::compose_death_leveled_lists(world, killer, victim);
    if lists.is_empty() {
        return;
    }
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    add_to_corpse(world, victim, &lists, &index);
}

/// [`reconcile_dead_actor`] for an actor that has just died (a combat kill, a scripted `Kill`),
/// as opposed to a corpse the save-load sweep re-reaches. A death ends the actor's magic effects
/// (`magic_effects`' module contract: an effect finishes when "the duration elapsed, or `Dispel` /
/// death"), so they are marked ending here and `ScriptEffectFinish` runs once at the next effect
/// pass. Left alone, effect scripts kept running against a corpse, and an indefinite effect never
/// finished (#6288). Not part of [`reconcile_dead_actor`] itself: that also runs over every saved
/// corpse on a load, which must not execute effect scripts.
pub(crate) fn reconcile_new_death(world: &World, actor: EntityId) -> String {
    byroredux_scripting::magic_effects::dispel(world, actor, None);
    // #7809 — taken before the reconcile, which strips it from every corpse it rebuilds, and added after, so the
    // empty-inventory rule there judges the corpse as it died.
    let death_item = take_death_item(world, actor);
    let outcome = reconcile_dead_actor(world, actor);
    if let Some(list) = death_item {
        match world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) {
            Some(index) => add_to_corpse(world, actor, &[list], &index),
            None => log::warn!("actor {actor}: death item {list:08X} lost, no record index is loaded"),
        }
    }
    outcome
}

/// Rebuild the runtime consequences of the persisted [`Dead`] fact.
///
/// Live-load deltas are intentionally additive, so absence of AI and
/// animation components is not serialized as a second, generic tombstone
/// format. Both the combat transition and save-load drain call this one
/// reconciler, keeping those derived removals consistent (#3022).
pub(crate) fn reconcile_dead_actor(world: &World, actor: EntityId) -> String {
    // #5432 — a corpse stops talking: cut any dialogue voice line (and other
    // entity-anchored sound) the actor was speaking. Death sounds are
    // detached one-shots, so they are not affected.
    crate::systems::dialogue_voice::stop_line_voice(world, actor);
    // M47.2 — a dead `Boss` can clear its location (idempotent, so the
    // save-load sweep re-reaching a corpse is harmless).
    byroredux_scripting::note_actor_death(world, actor);
    // #7809 — a corpse the save-load sweep rebuilds already has its death item
    // in the saved inventory.
    remove_component::<PendingDeathItem>(world, actor);
    // A freshly respawned corpse can regain its authored weapon before the
    // save's empty inventory is overlaid. Absence of EquippedWeapon is not a
    // saved tombstone, so reconstruct the take-all result from saved inventory.
    if world
        .get::<byroredux_core::ecs::components::Inventory>(actor)
        .is_some_and(|inventory| inventory.is_empty())
    {
        if let Some(mut equipment) =
            world.query_mut::<byroredux_core::ecs::components::EquipmentSlots>()
            && let Some(slots) = equipment.get_mut(actor) {
                *slots = byroredux_core::ecs::components::EquipmentSlots::new();
            }
        remove_component::<EquippedWeapon>(world, actor);
    }
    disable_actor_ai(world, actor);
    // #5870 — the package the actor was running ends with it: report
    // `-> None` so its Change fragment runs and `GetCurrentPackage` stops
    // answering with a corpse's last package. A second reconcile (save-load
    // sweep) finds nothing reported and is a no-op.
    if let Some(Some(package)) = byroredux_scripting::reported_package(world, actor) {
        byroredux_scripting::report_package_transition(world, actor, Some(package), None);
    }
    // #5861 — a corpse's behavior-graph runtime goes with its animation
    // players. Left in place, the graph step, `graph_locomotion_system` (which
    // sends `moveStop` for a parked corpse) and the lazy-clip restart in
    // `resolve_wanted` (every actor sharing the graph) all put a clip back on
    // it through `apply_playback_for`. While the graph lives its clips fight
    // the ragdoll writeback on every rig, so it goes at death.
    remove_component::<byroredux_scripting::ObjectAnimationGraph>(world, actor);
    remove_component::<crate::systems::GraphLocomotion>(world, actor);
    remove_component::<crate::systems::ConsoleWalk>(world, actor);
    // #3708 (ECS-P2-03) — `disable_actor_ai` -> `clear_ambient_behavior`
    // deliberately does NOT remove `AmbientPackageRuntime` (it's shared
    // with the live schedule-handover path, where that runtime state must
    // survive), so a corpse kept it forever: its
    // `last_evaluated_game_minute` marker froze at the actor's final live
    // evaluation, permanently satisfying `ambient_ai_package_system`'s
    // pass-2 "due" gate on every subsequent frame whose game-minute
    // differs, and pass 3 paid a real `package_candidates` clone (plus a
    // `Dead` lookup) for it every time before the pass-3 loop's `Dead`
    // skip ever ran. A corpse has no package to select — remove the
    // runtime here, in the death-only path, not in the shared handover
    // function. `EvaluatePackageRequest` is comparatively low-priority
    // (it's a one-shot marker `scripting::package::scene_package_system`
    // drains every tick regardless), removed alongside for the same
    // reason: a corpse needs neither.
    remove_component::<crate::components::AmbientPackageRuntime>(world, actor);
    remove_component::<byroredux_scripting::EvaluatePackageRequest>(world, actor);
    // #4693 (GAME-D4-2026-09-21-01) — `AiCombatState` was torn down only by
    // `npc_combat_ai_system`'s own dead-attacker branch, so it survived one
    // tick past death; that branch also wrote the corpse's `Transform` to
    // world origin as a side effect of the unconditional decision apply,
    // and `Transform` is a saved mutable delta — the corpse root landed at
    // (0,0,0) in any save taken after the kill. Death teardown owns the
    // removal now (same #3708 precedent as `AmbientPackageRuntime`), and
    // the combat system keeps its own branch as the one-tick fallback for
    // deaths its reconcile pass doesn't see.
    remove_component::<byroredux_scripting::AiCombatState>(world, actor);
    // #6289 — ObScript `Look`'s forced head-track: `head_look_system` turns the head bone by a delta
    // on whatever pose the clip left, and a corpse has no clip (nor a ragdoll writing last), so the
    // head drifted. Only `StopLook` or a vanished target removed it.
    remove_component::<byroredux_scripting::obscript_anim::HeadLook>(world, actor);
    // NPC playback can be owned by the placed actor, with root_entity
    // targeting the skeleton. Removing only the skeleton's player leaves
    // that controller sampling over the corpse every frame.
    remove_component::<AnimationPlayer>(world, actor);
    remove_component::<byroredux_core::animation::AnimationStack>(world, actor);
    let Some(skeleton_root) = world
        .get::<AnimationTarget>(actor)
        .map(|target| target.skeleton_root)
    else {
        return "; no ragdoll target".to_owned();
    };
    remove_component::<AnimationPlayer>(world, skeleton_root);
    remove_component::<byroredux_core::animation::AnimationStack>(world, skeleton_root);
    // #4814 — reconciliation can reach one corpse twice (an authored
    // "Starts Dead" actor queued at spawn, then swept again by a save
    // load's `reconcile_dead_actor_runtime_state`). `activate_ragdoll`
    // builds a fresh multibody every call, so the second pass must not.
    if world
        .get::<crate::ragdoll::RagdollActive>(skeleton_root)
        .is_some()
    {
        return "; ragdoll already active".to_owned();
    }
    // #5015 — an authored corpse is posed before its bodies are seeded, so it
    // lies where the plugin placed it instead of collapsing from the spawn
    // pose. One-shot: the pose is consumed whether or not it applies, and a
    // refused pose (an unfamiliar skeleton) falls back to the collapse.
    let posed = remove_component_taking::<crate::ragdoll_pose::AuthoredRagdollPose>(world, actor)
        .map(|pose| crate::ragdoll_pose::pose_skeleton(world, skeleton_root, &pose.0));
    let pose_note = match posed {
        Some(Ok(bones)) => format!("; posed {bones} bones from XRGD"),
        Some(Err(reason)) => {
            log::debug!("actor {actor}: XRGD pose not applied: {reason}");
            format!("; XRGD pose not applied ({reason})")
        }
        None => String::new(),
    };
    match crate::ragdoll::activate_ragdoll(world, skeleton_root) {
        Ok(body_count) => format!("{pose_note}; ragdoll activated ({body_count} bodies)"),
        Err(error) => format!("{pose_note}; ragdoll unavailable: {error}"),
    }
}

/// Remove `T` from `entity` and hand it back (`remove_component` discards it).
fn remove_component_taking<T: Component>(world: &World, entity: EntityId) -> Option<T> {
    world.query_mut::<T>()?.remove(entity)
}

fn remove_component<T: Component>(world: &World, entity: EntityId) {
    if let Some(mut query) = world.query_mut::<T>() {
        query.remove(entity);
    }
}

fn disable_actor_ai(world: &World, actor: EntityId) {
    crate::npc_spawn::ai_package::clear_ambient_behavior(world, actor);
}

/// M47.2 — script `Kill` requests (`PendingScriptKills`), through the same
/// death path as a lethal hit: an essential victim goes into bleedout
/// instead (the CK *Kill* console page: "Essential actors will be made
/// 'unconscious'"); otherwise `Dead`, the KILL story event with the script's
/// killer, and the queued teardown. `Kill` does not change Health.
pub(crate) fn scripted_kill_system(world: &World, _dt: f32) {
    let kills = world
        .try_resource_mut::<byroredux_scripting::story_manager::PendingScriptKills>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    for (victim, killer, silent) in kills {
        if world.get::<Dead>(victim).is_some()
            || byroredux_scripting::spare_from_death(world, victim, killer)
        {
            continue;
        }
        if let Some(mut dead) = world.query_mut::<Dead>() {
            dead.insert(victim, Dead);
        }
        queue_dead_actor_reconciliation(world, victim);
        if silent {
            // CK *KillSilent*: "without a kill event" — the Story Manager's
            // KILL is not raised; the victim's own `OnDeath` still is.
            crate::systems::story_events::raise_death_event(world, victim, killer);
        } else {
            crate::systems::story_events::raise_kill_story_event(world, victim, killer);
        }
    }
}

/// Drain parallel-safe death notifications after all producers have run.
pub(crate) fn reconcile_pending_dead_actors_system(world: &World, _dt: f32) {
    let actors = world
        .try_resource_mut::<PendingDeathReconciliations>()
        .map(|mut pending| std::mem::take(&mut pending.actors))
        .unwrap_or_default();
    for actor in actors {
        if world.get::<Dead>(actor).is_some() {
            // #6070 — the one record of a queued death's outcome (an authored
            // corpse's XRGD pose, its ragdoll); a combat kill traces its own.
            let outcome = reconcile_new_death(world, actor);
            log::debug!("actor {actor}: death reconciled{outcome}");
        }
    }
}

/// Reconcile every saved death marker after a freshly loaded cell has had its
/// mutable deltas applied. Returns the number of dead actors processed.
pub(crate) fn reconcile_dead_actor_runtime_state(world: &World) -> usize {
    let actors: Vec<EntityId> = world
        .query::<Dead>()
        .map(|dead| dead.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    if !actors.is_empty() {
        // Save deltas just changed local placements, and fresh NIF bones
        // may still carry model-space globals. Seed physics only after the
        // full hierarchy reflects those placements. Once built, a dynamic
        // ragdoll owns its pose; a later ordinary propagation cannot repair
        // a body accidentally created at the world origin.
        byroredux_core::ecs::make_transform_propagation_system()(world, 0.0);
    }
    for actor in actors.iter().copied() {
        reconcile_dead_actor(world, actor);
    }
    actors.len()
}