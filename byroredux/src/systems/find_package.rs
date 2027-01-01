//! Find procedure (M42, FO3/FNV procedure 0) - go to a target and act on it.
//!
//! GECK *Find Package*: the actor travels to the target and then, "if an
//! inventory object, pick it up; if an activator, activate it; if a creature,
//! attack it; if a non-hostile NPC, talk to it; if a hostile NPC, attack it".
//! A generic target ("any object" of a base or a type) is looked for inside
//! the package's search area and gets the same treatment.
//!
//! ## What a target is
//!
//! - **Reference** (`PTDT` type 0): that reference, wherever it is loaded
//!   (`0x14` is the player).
//! - **Base object** (type 1): the nearest loaded reference of that base
//!   inside the search area. An actor base is hunted, an item base picked up.
//! - **Object type** (type 2): the nearest matching object in the search area.
//!   Item searches cover ammo, alchemy, food (the `ALCH` Food Item flag), armor,
//!   books, ingredients, miscellaneous items, weapons, keys and apparatus.
//!   Flora, furniture and containers are classified from their placed record
//!   type. Actor searches can select NPCs, creatures or either class.
//!
//! ## What the actor does on reaching it
//!
//! - **An item** is picked up through the player's pickup path
//!   ([`crate::inventory::take_placed_item`]): inventory, hidden placement,
//!   tombstone, item events. The package is done at its object count.
//! - **Furniture found by object type** is used by seating the actor at one
//!   of that piece's markers.
//! - **A creature or an actor the ambient hostility rules would attack** is
//!   attacked: the actor is armed with an `AiCombatState`, which the combat
//!   AI then fights. Unlike ambient hostility's, this combat is not dropped
//!   when contact is lost.
//! - **The player, when friendly,** is talked to: the force-greet bridge the
//!   Dialogue procedure uses takes over (generic greeting).
//! - **Another friendly actor** is walked to and stood beside; a conversation
//!   between two NPCs does not exist here.
//! - **Flora, containers and other activatable objects** receive an
//!   `ActivateEvent` with the actor as activator. `PendingFragmentActivations`
//!   queues the event for Update consumers on the next frame (#6466).
//!
//! ## v0 scope
//!
//! - Candidates must be alive if actors, enabled, loaded and available.
//! - The search runs once a second, nearest first. An unreachable target is
//!   skipped for 30 seconds while the actor tries other candidates.
//! - Straight-line/navmesh walk at the actor's stride, no run speed.
//! - Not while fighting: combat suspends the package like any ambient one,
//!   and the hunt starts afresh when it ends.

use super::eat_sleep::resolve_anchor;
use super::faction_hostility::actor_would_attack;
use super::locomotion::{advance_stuck_repick, AI_PACKAGE_DEFAULT_RADIUS};
use super::navmesh_path::{apply_walk_step, cached_walk_step};
use byroredux_core::ecs::components::{
    ActorValues, CreatureActor, Dead, EatSleepLocation, FindItemKind, FindPackageBehavior, FindProgress,
    FindActorClass, FindTarget, GlobalTransform, Transform,
};
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::Vec3;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind};
use byroredux_scripting::condition::resolve_entity_by_global_form_id;
use byroredux_scripting::{AiCombatState, SceneAliasCandidate};
use rustc_hash::FxHashMap;
use std::sync::Arc;

/// Seconds between one actor's searches for a generic target.
const SEARCH_PERIOD_SECS: f32 = 1.0;
/// How close (ground plane) an actor must be to take an item or activate a
/// reference.
const REACH: f32 = 80.0;
/// How close it walks to a friendly actor before it stands beside them.
const BESIDE: f32 = 128.0;
/// How close it walks to a hostile target before the combat AI is handed the
/// fight.
const ENGAGE: f32 = 384.0;
/// Seconds a target the actor could not reach stays dropped before it is
/// tried again: geometry, or the target, may have moved. Engine policy; with
/// single-tile pathing a straight line across levels is blocked until then.
const UNREACHABLE_SECS: f32 = 30.0;

/// The object class a placed base is, for an object-type search: an item record's kind, or the placed
/// `FLOR` / `FURN` / `CONT` record type (none has an item record).
fn item_kind(index: &EsmIndex, base: u32) -> Option<FindItemKind> {
    if let Some(item) = index.items.get(&base) {
        return match &item.kind {
            ItemKind::Ammo { .. } => Some(FindItemKind::Ammo),
            ItemKind::Aid { food: true, .. } => Some(FindItemKind::Food),
            ItemKind::Aid { .. } => Some(FindItemKind::Alchemy),
            ItemKind::Armor { .. } => Some(FindItemKind::Armor),
            ItemKind::Book { .. } => Some(FindItemKind::Book),
            ItemKind::Ingredient { .. } => Some(FindItemKind::Ingredient),
            ItemKind::Misc => Some(FindItemKind::Misc),
            ItemKind::Weapon { .. } => Some(FindItemKind::Weapon),
            ItemKind::Key => Some(FindItemKind::Key),
            ItemKind::Apparatus { .. } => Some(FindItemKind::Apparatus),
            _ => None,
        };
    }
    match index.cells.statics.get(&base)?.record_type {
        byroredux_plugin::RecordType::FLOR => Some(FindItemKind::Flora),
        byroredux_plugin::RecordType::FURN => Some(FindItemKind::Furniture),
        byroredux_plugin::RecordType::CONT => Some(FindItemKind::Container),
        _ => None,
    }
}

fn ground_distance(a: Vec3, b: Vec3) -> f32 {
    Vec3::new(a.x - b.x, 0.0, a.z - b.z).length()
}

fn is_actor(world: &World, entity: EntityId) -> bool {
    world.has::<ActorValues>(entity) || crate::systems::PlayerEntity::get(world) == Some(entity)
}

/// Memo of [`item_kind`] per placed base, valid for one `LoadedCellIndex` (#6339). A kind search
/// classifies every `SceneAliasCandidate` row once a second; the classification is a SipHash lookup
/// into the big `ItemRecord` map, so each base is looked up once per index and answered from a small
/// Fx map after. Holding the `Arc` keeps the pointer comparison honest (a freed index's address can
/// be reused) and is released when no Find actor remains.
#[derive(Default)]
struct KindMemo {
    index: Option<Arc<EsmIndex>>,
    kinds: FxHashMap<u32, Option<FindItemKind>>,
}

impl KindMemo {
    /// Start answering for `index`, dropping the answers of any other.
    fn bind(&mut self, index: &Arc<EsmIndex>) {
        if !self.index.as_ref().is_some_and(|bound| Arc::ptr_eq(bound, index)) {
            self.kinds.clear();
            self.index = Some(Arc::clone(index));
        }
    }

    fn kind(&mut self, base: u32) -> Option<FindItemKind> {
        let index = self.index.as_deref()?;
        *self.kinds.entry(base).or_insert_with(|| item_kind(index, base))
    }
}

/// How an actor will act on the target it is walking to, and how near it must get.
#[derive(Clone, Copy)]
struct Classified {
    target: EntityId,
    stop_at: f32,
    arrival: Arrival,
    /// Seconds before it is worked out again: whether the target is hostile can change under a
    /// walking actor (a faction relation, a weapon drawn), so it is re-read about once a second
    /// rather than every frame (#6339).
    ttl: f32,
}

#[derive(Default)]
struct FindWalk {
    stuck: f32,
    /// Once the actor reaches a piece, keep walking to its free marker even
    /// outside the pivot's reach. The marker itself can be taken mid-walk.
    seat_piece: Option<EntityId>,
}

#[derive(Default)]
struct FindScratch {
    search_clock: FxHashMap<EntityId, f32>,
    walks: FxHashMap<EntityId, FindWalk>,
    /// `(actor, target)` pairs the actor could not reach, with the seconds
    /// left before it tries again.
    unreachable: FxHashMap<(EntityId, EntityId), f32>,
    /// Persistent buffer for the frame's behavior snapshot (no per-frame `Vec`, #6339; the
    /// sibling `flee_package` keeps its scratch the same way, #2033).
    behaviors: Vec<(EntityId, FindPackageBehavior)>,
    kinds: KindMemo,
    arrival: FxHashMap<EntityId, Classified>,
    /// The cell's seat markers, gathered at most once a pass for the furniture Finds (AIP-FIND-001).
    seats: super::eat_sleep::FrameSeats,
}

/// An actor's first search comes at a fixed offset inside the period instead of at once, so the
/// actors a cell installs in one frame do not all walk the whole candidate set on the same tick
/// (#6339). Spread over eight slots by entity id: deterministic, and at most 7/8 s late.
fn first_search_delay(actor: EntityId) -> f32 {
    (actor % 8) as f32 / 8.0 * SEARCH_PERIOD_SECS
}

/// Whether `target` is still worth going to. A disabled reference keeps a content-less placement root
/// with its identity and transform (#6539); finding it took a phantom item and tombstoned a quest
/// object before its quest enabled it (GAME-1). Checked on every path, so a reference disabled
/// mid-walk is dropped too.
fn still_valid(world: &World, actor: EntityId, target: EntityId, scratch: &FindScratch) -> bool {
    let reference = world.get::<SceneAliasCandidate>(target).map(|identity| identity.reference_form_id);
    world.get::<GlobalTransform>(target).is_some()
        && !world.has::<Dead>(target)
        && !world.has::<crate::inventory::PickedUp>(target)
        && !scratch.unreachable.contains_key(&(actor, target))
        && reference.is_none_or(|form| SceneAliasCandidate::placement_enabled(world, form))
}

/// The nearest loaded candidate for a generic target, inside the search area.
fn search(
    world: &World,
    kinds: &mut KindMemo,
    actor: EntityId,
    here: Vec3,
    behavior: &FindPackageBehavior,
    scratch: &FindScratch,
) -> Option<EntityId> {
    if let FindTarget::Reference(form_id) = behavior.target {
        return resolve_entity_by_global_form_id(world, form_id)
            .filter(|&target| target != actor && still_valid(world, actor, target, scratch));
    }
    let centre = resolve_anchor(world, actor, Some(here), behavior.area)?;
    let radius = match behavior.area {
        EatSleepLocation::InCell(_) => f32::INFINITY,
        _ if behavior.area_radius > 0.0 => behavior.area_radius,
        _ => AI_PACKAGE_DEFAULT_RADIUS,
    };
    // The identity guard is dropped before the per-entity checks: `is_pickup_target`
    // takes `InventoryCatalog`, which other systems hold while reading identities,
    // so reading it under this guard closes an ABBA cycle.
    let candidates: Vec<EntityId> = {
        let identities = world.query::<SceneAliasCandidate>()?;
        identities
            .iter()
            .filter(|&(entity, identity)| {
                entity != actor
                    && match behavior.target {
                        FindTarget::Base(base) => identity.base_form_id == base,
                        FindTarget::Kind(kind) => kinds.kind(identity.base_form_id) == Some(kind),
                        FindTarget::Actors(class) => actor_matches_class(world, entity, class),
                        FindTarget::Reference(_) => false,
                    }
            })
            .map(|(entity, _)| entity)
            .collect()
    };
    // CK *Find*: "It will skip any owned furniture that the actor does not own." Items and containers are the
    // other half of that sentence: they stay candidates, flagged as stolen when taken (`Acquire`'s own rule).
    let access = matches!(behavior.target, FindTarget::Kind(FindItemKind::Furniture))
        .then(|| super::sandbox::FurnitureAccess::of(world, actor, false));
    candidates
        .into_iter()
        .filter_map(|entity| {
            if !still_valid(world, actor, entity, scratch) {
                return None;
            }
            if access.as_ref().is_some_and(|access| !access.allows(world, entity)) {
                return None;
            }
            // An item search is for loose items; a base search takes whatever the base is, and a flora or
            // furniture search takes the placed object itself.
            if let FindTarget::Kind(kind) = behavior.target
                && !matches!(kind, FindItemKind::Flora | FindItemKind::Furniture | FindItemKind::Container)
                    && !crate::inventory::is_pickup_target(world, entity)
                {
                    return None;
                }
            let at = world.get::<GlobalTransform>(entity)?.translation;
            (at.distance(centre) <= radius).then(|| (entity, here.distance(at)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(entity, _)| entity)
}

/// Whether `entity` is an actor of `class` (AIP-FIND-003): creatures carry [`CreatureActor`], NPCs are the
/// other actors.
fn actor_matches_class(world: &World, entity: EntityId, class: FindActorClass) -> bool {
    if !is_actor(world, entity) {
        return false;
    }
    let creature = world.has::<CreatureActor>(entity);
    match class {
        FindActorClass::Npcs => !creature,
        FindActorClass::Creatures => creature,
        FindActorClass::Any => true,
    }
}

fn arm_combat(world: &World, actor: EntityId, target: EntityId) {
    if let Some(mut states) = world.query_mut::<AiCombatState>() {
        states.insert(actor, AiCombatState { target, attack_cooldown_remaining: 0.0 });
    }
}

fn find_package_system_inner(world: &World, dt: f32, scratch: &mut FindScratch) {
    let mut behaviors = std::mem::take(&mut scratch.behaviors);
    behaviors.clear();
    match world.query::<FindPackageBehavior>() {
        Some(q) if !q.is_empty() => {
            behaviors.extend(q.iter().map(|(actor, b)| (actor, *b)));
            // Entries for actors that streamed out or changed package would otherwise stay for the
            // session (`EatSleepScratch.live` prunes the same way, #5707). The length test keeps the
            // common frame, where every entry is live, at three integer compares.
            let live = behaviors.len();
            if scratch.search_clock.len() > live {
                scratch.search_clock.retain(|actor, _| q.contains(*actor));
            }
            if scratch.walks.len() > live {
                scratch.walks.retain(|actor, _| q.contains(*actor));
            }
            if scratch.arrival.len() > live {
                scratch.arrival.retain(|actor, _| q.contains(*actor));
            }
        }
        _ => {
            scratch.search_clock.clear();
            scratch.walks.clear();
            scratch.arrival.clear();
            scratch.kinds = KindMemo::default();
            scratch.behaviors = behaviors;
            return;
        }
    }
    drive_find_packages(world, dt, scratch, &behaviors);
    behaviors.clear();
    scratch.behaviors = behaviors;
}

fn drive_find_packages(
    world: &World,
    dt: f32,
    scratch: &mut FindScratch,
    behaviors: &[(EntityId, FindPackageBehavior)],
) {
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|i| i.0.clone()) else {
        return;
    };
    scratch.seats.begin_frame();
    // Taken out of the scratch for the pass: `search` reads the rest of it while it fills the memo.
    let mut kinds = std::mem::take(&mut scratch.kinds);
    kinds.bind(&index);
    scratch.unreachable.retain(|_, left| {
        *left -= dt;
        *left > 0.0
    });
    for &(actor, behavior) in behaviors {
        if !super::flee::ambient_package_may_run(world, actor) {
            continue;
        }
        let mut progress = world.get::<FindProgress>(actor).map(|p| *p).unwrap_or_default();
        let progress_on_entry = progress;
        if progress.done {
            continue;
        }
        let (Some(current), Some(rotation), Some(here)) = (
            world.get::<Transform>(actor).map(|t| t.translation),
            world.get::<Transform>(actor).map(|t| t.rotation),
            world.get::<GlobalTransform>(actor).map(|t| t.translation),
        ) else {
            continue;
        };

        // Keep the target while it is worth going to; otherwise look for one.
        if progress.target.is_some_and(|target| !still_valid(world, actor, target, scratch)) {
            progress.target = None;
        }
        if progress.target.is_none() {
            scratch.walks.remove(&actor);
            let clock = scratch.search_clock.entry(actor).or_insert_with(|| first_search_delay(actor));
            *clock -= dt;
            if *clock > 0.0 {
                continue;
            }
            *clock = SEARCH_PERIOD_SECS;
            progress.target = search(world, &mut kinds, actor, here, &behavior, scratch);
            store(world, actor, progress);
            if progress.target.is_none() {
                continue;
            }
        }
        let Some(target) = progress.target else { continue };
        let Some(target_at) = world.get::<GlobalTransform>(target).map(|t| t.translation) else {
            continue;
        };
        let distance = ground_distance(here, target_at);

        // The arrival class is worked out when the target changes and about once a second after,
        // not every frame of the walk (#6339): `actor_would_attack` clones the faction relations
        // and `is_pickup_target` makes four sparse lookups plus a catalog probe.
        let cached = scratch.arrival.get_mut(&actor).and_then(|class| {
            class.ttl -= dt;
            (class.target == target && class.ttl > 0.0).then_some(class)
        });
        let (stop_at, on_arrival) = match cached {
            Some(class) => (class.stop_at, class.arrival),
            None => {
                let (stop_at, arrival) = classify_arrival(world, actor, target, &behavior);
                scratch
                    .arrival
                    .insert(actor, Classified { target, stop_at, arrival, ttl: SEARCH_PERIOD_SECS });
                (stop_at, arrival)
            }
        };

        // #8201: the pivot and marker arrival radii can be disjoint. Recheck
        // the seat on this piece each tick without sending the actor back.
        let approaching_seat = matches!(on_arrival, Arrival::Seat)
            && scratch.walks.get(&actor).is_some_and(|walk| walk.seat_piece == Some(target));
        if distance > stop_at && !approaching_seat {
            let speed = crate::limbs::actor_walk_speed(world, actor);
            let step = cached_walk_step(world, actor, current, rotation, target_at, 0.0, dt, speed);
            apply_walk_step(world, [(actor, step.position, step.rotation)]);
            let walk = scratch.walks.entry(actor).or_default();
            if advance_stuck_repick(&mut walk.stuck, step.blocked, dt) {
                log::info!("Find package: actor {actor} cannot reach {target} and drops it");
                scratch.unreachable.insert((actor, target), UNREACHABLE_SECS);
                progress.target = None;
                store(world, actor, progress);
            }
            continue;
        }
        // The seat step may have a walk of its own, which keeps its stuck time.
        if !approaching_seat {
            scratch.walks.remove(&actor);
        }
        match on_arrival {
            Arrival::Take => {
                if crate::inventory::take_placed_item(world, actor, target, false) {
                    progress.taken += 1;
                    log::info!("Find package: actor {actor} took {target} ({}/{})", progress.taken, behavior.count.max(1));
                }
                progress.target = None;
                progress.done = progress.taken >= behavior.count.max(1);
                // A kind/base search may have more to take at once.
                scratch.search_clock.insert(actor, 0.0);
            }
            Arrival::Attack => {
                log::info!("Find package: actor {actor} attacks {target}");
                arm_combat(world, actor, target);
                progress.done = true;
            }
            Arrival::Greet => {
                log::info!("Find package: actor {actor} greets the player");
                if let Some(mut directives) = world.query_mut::<super::forcegreet::ForceGreetDirective>() {
                    directives.insert(
                        actor,
                        super::forcegreet::ForceGreetDirective { interrupts_package: false, topic: None, radius: super::forcegreet::FORCE_GREET_RADIUS, trigger: None },
                    );
                }
                progress.done = true;
            }
            Arrival::Activate => {
                log::info!("Find package: actor {actor} activates {target}");
                // This system runs in PostUpdate, after every Update `ActivateEvent` consumer
                // (door, container, two-state activator, the OnActivate dispatch), so a direct
                // insert would reach only the Late readers before cleanup drained it. Queue it
                // for delivery at the head of the next frame (#6466, as #2654 / #3936 / #4712).
                match world.try_resource_mut::<byroredux_scripting::PendingFragmentActivations>() {
                    Some(mut queue) => queue.push(target, actor),
                    None => log::warn!(
                        "Find package: no activation queue installed; {actor}'s activation of {target} is lost"
                    ),
                }
                progress.done = true;
            }
            // Furniture: the actor takes a sit marker of the piece it walked to, through the Eat / Sleep
            // seating path (reservations, root snap, sit-enter park). That piece only (INC7-2): with no
            // piece named, the nearest free chair within 512 units won, so an actor that walked to a
            // bench with no free marker sat on a neighbour's chair instead of trying the next piece.
            Arrival::Seat => match super::eat_sleep::seat_at_marker(
                world,
                actor,
                super::eat_sleep::EatOrSleep::Eat,
                None,
                Some(target),
                None,
                &mut scratch.seats,
            ) {
                super::eat_sleep::SeatAttempt::Seated => {
                    log::info!("Find package: actor {actor} sat down on {target}");
                    scratch.walks.remove(&actor);
                    progress.done = true;
                }
                // The marker is across the last few steps: walk to it; the next pass seats the actor.
                super::eat_sleep::SeatAttempt::Approach(marker) => {
                    let speed = crate::limbs::actor_walk_speed(world, actor);
                    let step = cached_walk_step(world, actor, current, rotation, marker, 0.0, dt, speed);
                    apply_walk_step(world, [(actor, step.position, step.rotation)]);
                    let walk = scratch.walks.entry(actor).or_default();
                    walk.seat_piece = Some(target);
                    if advance_stuck_repick(&mut walk.stuck, step.blocked, dt) {
                        log::info!("Find package: actor {actor} cannot reach a seat of {target} and drops it");
                        scratch.unreachable.insert((actor, target), UNREACHABLE_SECS);
                        progress.target = None;
                    }
                }
                // No usable seat here (taken, or no sit-enter clip, or a creature): try another piece.
                super::eat_sleep::SeatAttempt::Retry => {
                    scratch.unreachable.insert((actor, target), UNREACHABLE_SECS);
                    progress.target = None;
                }
            },
            // Stood beside a friendly actor: nothing more to do, and it keeps
            // the target so it follows if they walk off.
            Arrival::Stand => {}
        }
        // An actor standing beside a friendly NPC changes nothing frame after frame; do not rewrite
        // its progress through a `query_mut` every one of them (#6339).
        if progress != progress_on_entry {
            store(world, actor, progress);
        }
    }
    scratch.kinds = kinds;
}

/// How far `actor` goes toward `target`, and what it does there.
fn classify_arrival(world: &World, actor: EntityId, target: EntityId, behavior: &FindPackageBehavior) -> (f32, Arrival) {
    // A furniture search ends seated (AIP-FIND-001); every other class acts on what it finds.
    if matches!(behavior.target, FindTarget::Kind(FindItemKind::Furniture)) {
        return (REACH, Arrival::Seat);
    }
    if is_actor(world, target) {
        let hostile = world.has::<CreatureActor>(target) || actor_would_attack(world, actor, target);
        if hostile {
            (ENGAGE, Arrival::Attack)
        } else if crate::systems::PlayerEntity::get(world) == Some(target) {
            (BESIDE, Arrival::Greet)
        } else {
            (BESIDE, Arrival::Stand)
        }
    } else if crate::inventory::is_pickup_target(world, target) {
        (REACH, Arrival::Take)
    } else {
        (REACH, Arrival::Activate)
    }
}

#[derive(Clone, Copy)]
enum Arrival {
    /// Sit on a marker of the found furniture.
    Seat,
    Take,
    Attack,
    Greet,
    Stand,
    Activate,
}

fn store(world: &World, actor: EntityId, progress: FindProgress) {
    if let Some(mut all) = world.query_mut::<FindProgress>() {
        all.insert(actor, progress);
    }
}

pub(crate) fn make_find_package_system() -> impl FnMut(&World, f32) + Send + Sync {
    let mut scratch = FindScratch::default();
    move |world: &World, dt: f32| find_package_system_inner(world, dt, &mut scratch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{InventoryCatalog, PickedUp};
    use byroredux_core::ecs::components::{FormIdComponent, Inventory};
    use byroredux_core::ecs::resources::ItemInstancePool;
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_core::math::Quat;
    use byroredux_plugin::esm::records::{common::CommonItemFields, ItemRecord};
    use std::sync::Arc;

    const FOOD: u32 = 0x5001;
    const TONIC: u32 = 0x5002;
    const BULLETS: u32 = 0x5003;

    fn item(kind: ItemKind) -> ItemRecord {
        ItemRecord { form_id: 0, common: CommonItemFields::default(), kind }
    }

    fn aid(food: bool) -> ItemKind {
        ItemKind::Aid {
            magic_effects: Vec::new(),
            addiction_chance: 0.0,
            withdrawal_effect: None,
            immediate_effects: None,
            authored_effects: None,
            simple_consumption_header: false,
            medicine: false,
            food,
        }
    }

    fn index() -> EsmIndex {
        let mut index = EsmIndex::default();
        index.items.insert(FOOD, item(aid(true)));
        index.items.insert(TONIC, item(aid(false)));
        index.items.insert(
            BULLETS,
            item(ItemKind::Ammo {
                damage: 1.0,
                dt_mult: 1.0,
                spread: 0.0,
                projectile_form: 0,
                casing_form: 0,
                casing_chance: 0.0,
                health: 0,
                clip_rounds: 0,
                speed: 0.0,
                flags: 0,
            }),
        );
        index
    }

    #[test]
    fn an_object_type_is_told_from_the_item_records() {
        let index = index();
        assert_eq!(item_kind(&index, FOOD), Some(FindItemKind::Food), "the Food Item flag makes it Food (18)");
        assert_eq!(item_kind(&index, TONIC), Some(FindItemKind::Alchemy), "an unflagged ALCH is Alchemy (17)");
        assert_eq!(item_kind(&index, BULLETS), Some(FindItemKind::Ammo));
        assert_eq!(item_kind(&index, 0x9999), None, "an unknown base is nothing");
    }

    fn world() -> World {
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<Inventory>();
        world.register::<PickedUp>();
        world.register::<FormIdComponent>();
        world.register::<SceneAliasCandidate>();
        world.register::<FindPackageBehavior>();
        world.register::<FindProgress>();
        world.register::<AiCombatState>();
        world.register::<CreatureActor>();
        world.register::<ActorValues>();
        world.register::<Dead>();
        world.insert_resource(crate::components::LoadedCellIndex(Arc::new(index())));
        world.insert_resource(FormIdPool::new());
        world.insert_resource(ItemInstancePool::new());
        world.insert_resource(crate::cell_loader::reference_state::PersistentReferenceStates::default());
        world.insert_resource(InventoryCatalog::with_pickup_bases(&[FOOD, TONIC, BULLETS]));
        world
    }

    fn place(world: &mut World, base: u32, local: u32, at: Vec3) -> EntityId {
        let id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("FalloutNV.esm"),
            local: LocalFormId(local),
        });
        let entity = world.spawn();
        world.insert(entity, FormIdComponent(id));
        world.insert(entity, SceneAliasCandidate { reference_form_id: local, base_form_id: base, ..Default::default() });
        world.insert(entity, Transform::from_translation(at));
        world.insert(entity, GlobalTransform::new(at, Quat::IDENTITY, 1.0));
        entity
    }

    fn finder(world: &mut World, behavior: FindPackageBehavior) -> EntityId {
        let actor = world.spawn();
        world.insert(actor, Inventory::new());
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(actor, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(actor, behavior);
        actor
    }

    fn run(world: &World, steps: usize) {
        let mut scratch = FindScratch::default();
        let mut propagate = byroredux_core::ecs::systems::make_transform_propagation_system();
        for _ in 0..steps {
            find_package_system_inner(world, 0.5, &mut scratch);
            propagate(world, 0.5);
        }
    }

    /// Object type 18 (Food) searched in a 1000-unit area: the nearest *food* is
    /// walked to and taken - not the nearer non-food, not the food outside the
    /// area - and the package is done at its count of one.
    #[test]
    fn a_food_search_takes_the_nearest_food_in_its_area() {
        let mut world = world();
        let near_tonic = place(&mut world, TONIC, 0x101, Vec3::new(60.0, 0.0, 0.0));
        let food = place(&mut world, FOOD, 0x102, Vec3::new(0.0, 0.0, 500.0));
        let far_food = place(&mut world, FOOD, 0x103, Vec3::new(0.0, 0.0, 4000.0));
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Kind(FindItemKind::Food),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            },
        );
        run(&world, 200);
        let progress = world.get::<FindProgress>(actor).map(|p| *p).expect("progress");
        assert!(progress.done && progress.taken == 1, "took its one food: {progress:?}");
        assert!(world.has::<PickedUp>(food), "the food in the area was taken");
        assert!(!world.has::<PickedUp>(near_tonic), "the nearer non-food was left");
        assert!(!world.has::<PickedUp>(far_food), "the food outside the area was left");
        let held: Vec<u32> = world.get::<Inventory>(actor).unwrap().items.iter().map(|s| s.base_form_id).collect();
        assert_eq!(held, vec![FOOD]);
    }

    /// GAME-1 -- a disabled reference (here "Initially Disabled") keeps a placement root with its
    /// identity and transform, but it is not in the world: a Find passes it over for the next food
    /// instead of taking a phantom stack and tombstoning it before its quest enables it.
    #[test]
    fn a_find_passes_over_a_disabled_placement() {
        let mut world = world();
        let disabled = place(&mut world, FOOD, 0x102, Vec3::new(0.0, 0.0, 200.0));
        let enabled = place(&mut world, FOOD, 0x103, Vec3::new(0.0, 0.0, 600.0));
        let mut authored = byroredux_scripting::AuthoredDisabledReferences::default();
        authored.initially_disabled.insert(0x102);
        world.insert_resource(authored);
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Kind(FindItemKind::Food),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            },
        );
        run(&world, 300);
        assert!(!world.has::<PickedUp>(disabled), "the disabled food is not taken");
        assert!(world.has::<PickedUp>(enabled), "the enabled one is");
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| p.done));
    }

    /// GECK: "if a creature, attack it" - a creature target is not walked all the
    /// way to; once the actor is within engaging distance the combat AI has the fight.
    #[test]
    fn a_found_creature_is_attacked_from_engaging_distance() {
        let mut world = world();
        let creature = place(&mut world, 0x7001, 0x201, Vec3::new(0.0, 0.0, 900.0));
        world.insert(creature, CreatureActor);
        world.insert(creature, ActorValues::default());
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Base(0x7001),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 2000.0,
            },
        );
        run(&world, 120);
        assert_eq!(world.get::<AiCombatState>(actor).map(|s| s.target), Some(creature));
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| p.done));
    }

    /// #6466 — an activator target is activated through the next-frame queue, not a
    /// direct `ActivateEvent` insert (this system runs after the Update consumers,
    /// which would never see it): nothing on the target until the queue is flushed,
    /// then the event carrying the actor as activator.
    #[test]
    fn an_activator_target_is_activated_through_the_next_frame_queue() {
        let mut world = world();
        world.register::<byroredux_scripting::ActivateEvent>();
        world.insert_resource(byroredux_scripting::PendingFragmentActivations::default());
        let door = place(&mut world, 0x7002, 0x301, Vec3::new(0.0, 0.0, 100.0));
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Reference(0x301),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 0.0,
            },
        );
        run(&world, 120);
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| p.done), "arrived and finished");
        assert!(!world.has::<byroredux_scripting::ActivateEvent>(door), "not inserted past the Update consumers");
        assert_eq!(world.resource::<byroredux_scripting::PendingFragmentActivations>().len(), 1);

        byroredux_scripting::fragment_activation_flush_system(&world, 0.0);
        let event = world.get::<byroredux_scripting::ActivateEvent>(door).map(|e| e.activator);
        assert_eq!(event, Some(actor), "delivered at the head of the next frame");
    }

    /// A placed-base record of `record_type` (every other field empty).
    fn static_object(base: u32, record_type: byroredux_plugin::RecordType) -> byroredux_plugin::esm::cell::StaticObject {
        byroredux_plugin::esm::cell::StaticObject {
            form_id: base,
            editor_id: String::new(),
            model_path: String::new(),
            record_type,
            light_data: None,
            addon_data: None,
            has_script: false,
            script_instance: None,
            script_form_id: 0,
            visible_when_distant: false,
            destruction: None,
            door: None,
            alternate_textures: Vec::new(),
        }
    }

    /// A flora / furniture base is told from its record type, not an item record (AIP-FIND-001/-002).
    #[test]
    fn flora_and_furniture_are_told_from_the_placed_record_type() {
        use byroredux_plugin::RecordType;
        let mut index = index();
        for (base, record_type) in [
            (0x8001, RecordType::FLOR),
            (0x8002, RecordType::FURN),
            (0x8003, RecordType::STAT),
            (0x8004, RecordType::CONT),
        ] {
            index.cells.statics.insert(base, static_object(base, record_type));
        }
        assert_eq!(item_kind(&index, 0x8001), Some(FindItemKind::Flora));
        assert_eq!(item_kind(&index, 0x8002), Some(FindItemKind::Furniture));
        assert_eq!(item_kind(&index, 0x8004), Some(FindItemKind::Container), "AIP-FIND-007: Oblivion type 6");
        assert_eq!(item_kind(&index, 0x8003), None, "a static is neither");
        let mut with_more_items = index;
        with_more_items.items.insert(0x8010, item(ItemKind::Misc));
        with_more_items.items.insert(0x8011, item(ItemKind::Key));
        assert_eq!(item_kind(&with_more_items, 0x8010), Some(FindItemKind::Misc));
        assert_eq!(item_kind(&with_more_items, 0x8011), Some(FindItemKind::Key));
        with_more_items.items.insert(
            0x8012,
            item(ItemKind::Apparatus { apparatus_type: Some(0), quality: Some(1.0), quality_tier: None }),
        );
        assert_eq!(item_kind(&with_more_items, 0x8012), Some(FindItemKind::Apparatus));
    }

    /// AIP-FIND-007 -- an Oblivion container search walks to the nearest container and raises one
    /// `ActivateEvent` on it with the actor as activator ("Open it", CS Find Package), not a pickup.
    #[test]
    fn a_container_search_activates_the_nearest_container() {
        use byroredux_plugin::RecordType;
        let mut world = world_with_statics(&[(0x8004, RecordType::CONT), (0x8003, RecordType::STAT)]);
        world.register::<byroredux_scripting::ActivateEvent>();
        world.insert_resource(byroredux_scripting::PendingFragmentActivations::default());
        let wall = place(&mut world, 0x8003, 0x411, Vec3::new(40.0, 0.0, 0.0));
        let chest = place(&mut world, 0x8004, 0x412, Vec3::new(0.0, 0.0, 300.0));
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Kind(FindItemKind::Container),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            },
        );
        run(&world, 160);
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| p.done), "arrived and finished");
        byroredux_scripting::fragment_activation_flush_system(&world, 0.0);
        assert_eq!(world.get::<byroredux_scripting::ActivateEvent>(chest).map(|e| e.activator), Some(actor));
        assert!(!world.has::<byroredux_scripting::ActivateEvent>(wall));
    }

    fn world_with_statics(statics: &[(u32, byroredux_plugin::RecordType)]) -> World {
        let mut world = world();
        let mut idx = index();
        for &(base, record_type) in statics {
            idx.cells.statics.insert(base, static_object(base, record_type));
        }
        world.insert_resource(crate::components::LoadedCellIndex(Arc::new(idx)));
        world
    }

    /// AIP-FIND-002 -- a flora search walks to the nearest flora in the area and raises one `ActivateEvent` on
    /// it with the actor as activator (through the next-frame queue), leaving the nearer non-flora alone.
    #[test]
    fn a_flora_search_activates_the_nearest_flora() {
        use byroredux_plugin::RecordType;
        let mut world = world_with_statics(&[(0x8001, RecordType::FLOR), (0x8003, RecordType::STAT)]);
        world.register::<byroredux_scripting::ActivateEvent>();
        world.insert_resource(byroredux_scripting::PendingFragmentActivations::default());
        let wall = place(&mut world, 0x8003, 0x401, Vec3::new(40.0, 0.0, 0.0));
        let bush = place(&mut world, 0x8001, 0x402, Vec3::new(0.0, 0.0, 300.0));
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Kind(FindItemKind::Flora),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            },
        );
        run(&world, 160);
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| p.done), "arrived and finished");
        byroredux_scripting::fragment_activation_flush_system(&world, 0.0);
        assert_eq!(world.get::<byroredux_scripting::ActivateEvent>(bush).map(|e| e.activator), Some(actor));
        assert!(!world.has::<byroredux_scripting::ActivateEvent>(wall), "the static was not the target");
    }

    /// AIP-FIND-003 -- an NPC-class search picks the nearest live NPC (not a nearer creature) and a
    /// creature-class search the creature; each is then attacked from engaging distance (a creature is
    /// always hostile to the actor here).
    #[test]
    fn an_actor_class_search_picks_the_nearest_actor_of_that_class() {
        for (class, expect_creature) in [(FindActorClass::Creatures, true), (FindActorClass::Npcs, false)] {
            let mut world = world();
            let creature = place(&mut world, 0x7001, 0x501, Vec3::new(0.0, 0.0, 600.0));
            world.insert(creature, CreatureActor);
            world.insert(creature, ActorValues::default());
            let npc = place(&mut world, 0x7002, 0x502, Vec3::new(0.0, 0.0, 800.0));
            world.insert(npc, ActorValues::default());
            let dead = place(&mut world, 0x7003, 0x503, Vec3::new(0.0, 0.0, 100.0));
            world.insert(dead, ActorValues::default());
            world.insert(dead, Dead);
            let actor = finder(
                &mut world,
                FindPackageBehavior {
                    target: FindTarget::Actors(class),
                    count: 1,
                    area: EatSleepLocation::NearCurrentLocation,
                    area_radius: 2000.0,
                },
            );
            run(&world, 60);
            let picked = world.get::<FindProgress>(actor).and_then(|p| p.target);
            assert_eq!(picked, Some(if expect_creature { creature } else { npc }), "{class:?}");
            assert_ne!(picked, Some(dead), "a dead actor is not a target");
        }
        let mut world = world();
        let creature = place(&mut world, 0x7001, 0x501, Vec3::new(0.0, 0.0, 600.0));
        world.insert(creature, CreatureActor);
        world.insert(creature, ActorValues::default());
        let any = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Actors(FindActorClass::Any),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 2000.0,
            },
        );
        run(&world, 60);
        assert_eq!(world.get::<FindProgress>(any).and_then(|p| p.target), Some(creature), "Actors: Any takes either class");
    }

    /// AIP-FIND-001 -- a furniture search walks to the nearest furniture in the area and leaves the actor
    /// `Seated` on one of its sit markers through the Eat / Sleep seating path; a piece with no free marker
    /// is skipped for the next nearest.
    #[test]
    fn a_furniture_search_leaves_the_actor_seated_on_a_marker_of_the_nearest_piece() {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind, Seated};
        use byroredux_plugin::RecordType;

        let mut world = world_with_statics(&[(0x8002, RecordType::FURN)]);
        world.register::<Seated>();
        world.register::<Furniture>();
        world.register::<byroredux_core::animation::AnimationPlayer>();
        world.insert_resource(SeatReservations::default());
        world.insert_resource(SandboxSitClip(Some((3, 1.0))));
        let chair = place(&mut world, 0x8002, 0x601, Vec3::new(0.0, 0.0, 300.0));
        world.insert(
            chair,
            Furniture {
                markers: vec![FurnitureMarker {
                    local_offset: [0.0, 0.0, 0.0],
                    heading_z_radians: None,
                    animation_type: 1,
                    kind: FurnitureMarkerKind::Sit,
                }],
            },
        );
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Kind(FindItemKind::Furniture),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            },
        );
        run(&world, 200);
        assert!(world.has::<Seated>(actor), "the actor sat on the chair's marker");
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| p.done), "the Find is finished once seated");
    }

    /// INC7-2 -- the actor sits on the piece it walked to, not the nearest free chair around it. The
    /// nearer chair's only marker is taken; naming no piece, the old arrival walked the actor there and
    /// then seated it on the farther chair while its Find still named the first. Now the taken chair is
    /// skipped for the next piece, so the piece it found and the piece it sits on agree.
    #[test]
    fn a_furniture_search_sits_only_on_the_piece_it_walked_to() {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind, Seated};
        use byroredux_plugin::RecordType;

        let mut world = world_with_statics(&[(0x8002, RecordType::FURN)]);
        world.register::<Seated>();
        world.register::<Furniture>();
        world.register::<byroredux_core::animation::AnimationPlayer>();
        world.insert_resource(SandboxSitClip(Some((3, 1.0))));
        let sit = || Furniture {
            markers: vec![FurnitureMarker { local_offset: [0.0, 0.0, 0.0], heading_z_radians: None, animation_type: 1, kind: FurnitureMarkerKind::Sit }],
        };
        let taken = place(&mut world, 0x8002, 0x601, Vec3::new(0.0, 0.0, 300.0));
        world.insert(taken, sit());
        let free = place(&mut world, 0x8002, 0x602, Vec3::new(0.0, 0.0, 600.0));
        world.insert(free, sit());
        let sitter = world.spawn();
        let mut reservations = SeatReservations::default();
        reservations.0.insert((taken, 0), sitter);
        world.insert_resource(reservations);
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Kind(FindItemKind::Furniture),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            },
        );
        run(&world, 400);
        let seated_on = world.get::<Seated>(actor).map(|seated| seated.furniture);
        assert_eq!(seated_on, Some(free), "it sits on the free chair");
        assert_eq!(world.get::<FindProgress>(actor).and_then(|p| p.target), Some(free), "which is the piece it found");
    }

    /// CK *Find*: the procedure "will skip any owned furniture that the actor does not own". The nearer chair is
    /// another NPC's, so the search takes the farther free one; owned by the finder's own base it is the nearer.
    #[test]
    fn a_furniture_search_skips_a_piece_another_npc_owns() {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind, Owned, Seated};
        use byroredux_plugin::RecordType;
        const FINDER_BASE: u32 = 0x0100_0A01;
        for (label, owner, takes_near) in [("another NPC's", 0x0100_0A02, false), ("its own", FINDER_BASE, true)] {
            let mut world = world_with_statics(&[(0x8002, RecordType::FURN)]);
            let mut idx = index();
            idx.cells.statics.insert(0x8002, static_object(0x8002, RecordType::FURN));
            idx.character_rules = byroredux_core::character::CharacterRulesProfile::SKYRIM;
            world.insert_resource(crate::components::LoadedCellIndex(Arc::new(idx)));
            world.register::<Seated>();
            world.register::<Furniture>();
            world.register::<Owned>();
            world.register::<byroredux_core::animation::AnimationPlayer>();
            world.insert_resource(SeatReservations::default());
            world.insert_resource(SandboxSitClip(Some((3, 1.0))));
            let sit = || Furniture {
                markers: vec![FurnitureMarker { local_offset: [0.0, 0.0, 0.0], heading_z_radians: None, animation_type: 1, kind: FurnitureMarkerKind::Sit }],
            };
            let near = place(&mut world, 0x8002, 0x601, Vec3::new(0.0, 0.0, 300.0));
            world.insert(near, sit());
            world.insert(near, Owned { owner_form_id: owner, faction_rank: None, global_var_form_id: None });
            let far = place(&mut world, 0x8002, 0x602, Vec3::new(0.0, 0.0, 600.0));
            world.insert(far, sit());
            let actor = finder(
                &mut world,
                FindPackageBehavior {
                    target: FindTarget::Kind(FindItemKind::Furniture),
                    count: 1,
                    area: EatSleepLocation::NearCurrentLocation,
                    area_radius: 1000.0,
                },
            );
            world.insert(
                actor,
                byroredux_scripting::SceneAliasCandidate { reference_form_id: 0x5EED, base_form_id: FINDER_BASE, ..Default::default() },
            );
            run(&world, 400);
            let seated_on = world.get::<Seated>(actor).map(|seated| seated.furniture);
            assert_eq!(seated_on, Some(if takes_near { near } else { far }), "the nearer chair is {label}");
        }
    }

    fn furniture_find(start_x: f32, pivot_x: f32, offset_x: f32) -> (World, EntityId, EntityId) {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind, Seated};
        use byroredux_plugin::RecordType;

        let mut world = world_with_statics(&[(0x8002, RecordType::FURN)]);
        world.register::<Seated>();
        world.register::<Furniture>();
        world.register::<byroredux_core::animation::AnimationPlayer>();
        world.insert_resource(SeatReservations::default());
        world.insert_resource(SandboxSitClip(Some((3, 1.0))));
        let chair = place(&mut world, 0x8002, 0x601, Vec3::new(pivot_x, 0.0, 0.0));
        let marker = FurnitureMarker { local_offset: [offset_x, 0.0, 0.0], heading_z_radians: None, animation_type: 1, kind: FurnitureMarkerKind::Sit };
        world.insert(chair, Furniture { markers: vec![marker] });
        let actor = finder(
            &mut world,
            FindPackageBehavior {
                target: FindTarget::Kind(FindItemKind::Furniture),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            },
        );
        let start = Vec3::new(start_x, 0.0, 0.0);
        world.insert(actor, Transform::from_translation(start));
        world.insert(actor, GlobalTransform::new(start, Quat::IDENTITY, 1.0));
        (world, actor, chair)
    }

    #[test]
    fn a_furniture_find_finishes_the_walk_to_a_marker_beyond_pivot_reach() {
        use crate::components::SeatReservations;
        use byroredux_core::ecs::components::Seated;

        // #8201: at 50 units a step the actor used to alternate between x=50 and x=100.
        let (world, actor, chair) = furniture_find(0.0, 0.0, 200.0);
        let mut scratch = FindScratch::default();
        step(&world, &mut scratch, 3);
        assert!(world.get::<Transform>(actor).unwrap().translation.x > REACH);
        assert!(!world.has::<Seated>(actor));
        assert!(world.resource::<SeatReservations>().0.is_empty());

        step(&world, &mut scratch, 3);
        assert_eq!(world.get::<Seated>(actor).unwrap().furniture, chair);
        assert_eq!(world.resource::<SeatReservations>().0.get(&(chair, 0)), Some(&actor));
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| p.done && p.target == Some(chair)));
    }

    #[test]
    fn a_furniture_find_rechecks_a_seat_taken_during_the_marker_walk() {
        use crate::components::SeatReservations;
        use byroredux_core::ecs::components::Seated;

        let (mut world, actor, chair) = furniture_find(0.0, 0.0, 200.0);
        let sitter = world.spawn();
        let mut scratch = FindScratch::default();
        step(&world, &mut scratch, 3);
        world.resource_mut::<SeatReservations>().0.insert((chair, 0), sitter);
        step(&world, &mut scratch, 3);
        assert!(!world.has::<Seated>(actor));
        assert_eq!(world.resource::<SeatReservations>().0.get(&(chair, 0)), Some(&sitter));
        assert!(world.get::<FindProgress>(actor).is_some_and(|p| !p.done && p.target.is_none()));
    }

    /// #7851, #8201 -- the wall at x=0 blocks either the piece itself, a short
    /// marker approach, or an approach that has already left the pivot's reach.
    #[test]
    fn a_seat_marker_behind_a_wall_is_given_up() {
        use crate::components::SeatReservations;
        use byroredux_core::ecs::components::Seated;

        for (start, pivot, offset) in [(-200.0, 100.0, 0.0), (-60.0, -40.0, 140.0), (-200.0, -200.0, 300.0)] {
            let (mut world, actor, chair) = furniture_find(start, pivot, offset);
            world.insert_resource(crate::systems::navmesh_path::test_tiles::walled_physics());
            let mut scratch = FindScratch::default();
            step(&world, &mut scratch, 30);
            assert!(!world.has::<Seated>(actor));
            assert!(world.resource::<SeatReservations>().0.is_empty());
            assert!(scratch.unreachable.contains_key(&(actor, chair)), "blocked offset {offset}");
            assert!(world.get::<FindProgress>(actor).is_some_and(|p| !p.done && p.target.is_none()));
        }
    }

    /// A target the actor cannot reach is dropped, and tried again once the
    /// mark expires: the player behind a wall is not given up on for good.
    #[test]
    fn an_unreachable_target_is_retried_after_it_expires() {
        let mut scratch = FindScratch::default();
        scratch.unreachable.insert((1, 2), UNREACHABLE_SECS);
        let mut world = world();
        let target = place(&mut world, 0x7001, 0x201, Vec3::new(0.0, 0.0, 300.0));
        let actor = finder(&mut world, FindPackageBehavior {
            target: FindTarget::Reference(0x201),
            count: 1,
            area: EatSleepLocation::NearCurrentLocation,
            area_radius: 0.0,
        });
        scratch.unreachable.insert((actor, target), UNREACHABLE_SECS);
        assert!(!still_valid(&world, actor, target, &scratch), "dropped while marked");
        scratch.unreachable.retain(|_, left| {
            *left -= UNREACHABLE_SECS + 1.0;
            *left > 0.0
        });
        assert!(still_valid(&world, actor, target, &scratch), "valid again once it expires");
    }

    #[test]
    fn a_dead_target_is_not_hunted_and_a_busy_actor_does_not_search() {
        let mut world = world();
        let creature = place(&mut world, 0x7001, 0x201, Vec3::new(0.0, 0.0, 300.0));
        world.insert(creature, CreatureActor);
        world.insert(creature, Dead);
        let behavior = FindPackageBehavior {
            target: FindTarget::Base(0x7001),
            count: 1,
            area: EatSleepLocation::NearCurrentLocation,
            area_radius: 2000.0,
        };
        let actor = finder(&mut world, behavior);
        run(&world, 10);
        assert!(world.get::<AiCombatState>(actor).is_none(), "a corpse is not attacked");
        assert!(world.get::<FindProgress>(actor).is_none_or(|p| p.target.is_none()));
    }

    // ── #6339: scratch, memo and cadence ────────────────────────────────

    fn step(world: &World, scratch: &mut FindScratch, steps: usize) {
        let mut propagate = byroredux_core::ecs::systems::make_transform_propagation_system();
        for _ in 0..steps {
            find_package_system_inner(world, 0.5, scratch);
            propagate(world, 0.5);
        }
    }

    fn food_hunter() -> FindPackageBehavior {
        FindPackageBehavior {
            target: FindTarget::Kind(FindItemKind::Food),
            count: 1,
            area: EatSleepLocation::NearCurrentLocation,
            area_radius: 1000.0,
        }
    }

    /// Each base is classified once per index; a swapped index starts the memo afresh.
    #[test]
    fn the_item_kind_memo_classifies_each_base_once_per_index() {
        let first = Arc::new(index());
        let mut memo = KindMemo::default();
        assert_eq!(memo.kind(FOOD), None, "nothing is bound yet");
        memo.bind(&first);
        assert_eq!(memo.kind(FOOD), Some(FindItemKind::Food));
        assert_eq!(memo.kind(0x9999), None);
        assert_eq!(memo.kinds.len(), 2, "unknown bases are remembered too");
        memo.bind(&first);
        assert_eq!(memo.kinds.len(), 2, "re-binding the same index keeps the answers");
        let mut other = index();
        other.items.insert(FOOD, item(aid(false)));
        memo.bind(&Arc::new(other));
        assert!(memo.kinds.is_empty(), "a new index drops the old answers");
        assert_eq!(memo.kind(FOOD), Some(FindItemKind::Alchemy), "and is read afresh");
    }

    /// The first search is spread over the period by entity id, never later than the period itself.
    #[test]
    fn first_searches_are_staggered_across_the_period() {
        let delays: Vec<f32> = (0..8).map(first_search_delay).collect();
        assert!(delays.iter().all(|d| (0.0..SEARCH_PERIOD_SECS).contains(d)), "{delays:?}");
        assert!(delays.windows(2).all(|pair| pair[0] < pair[1]), "eight distinct slots: {delays:?}");
        assert_eq!(first_search_delay(8), first_search_delay(0));
    }

    /// Entries for actors that left (streamed out, changed package) do not accumulate, and the
    /// behavior buffer is kept between frames instead of being rebuilt.
    #[test]
    fn scratch_is_pruned_to_the_live_actors_and_the_buffer_is_kept() {
        let mut world = world();
        food_item_far(&mut world);
        let keep = finder(&mut world, food_hunter());
        let leave = finder(&mut world, food_hunter());
        let mut scratch = FindScratch::default();
        step(&world, &mut scratch, 4);
        assert!(scratch.search_clock.contains_key(&keep) && scratch.search_clock.contains_key(&leave));
        assert!(scratch.behaviors.capacity() >= 2 && scratch.behaviors.is_empty(), "buffer kept, emptied");
        scratch.walks.insert(leave, FindWalk { stuck: 1.0, seat_piece: Some(keep) });
        scratch.arrival.insert(
            leave,
            Classified { target: keep, stop_at: REACH, arrival: Arrival::Take, ttl: 1.0 },
        );

        world.query_mut::<FindPackageBehavior>().unwrap().remove(leave);
        step(&world, &mut scratch, 1);
        assert!(scratch.search_clock.contains_key(&keep));
        assert!(!scratch.search_clock.contains_key(&leave), "its search clock is pruned");
        assert!(!scratch.walks.contains_key(&leave), "its walk is pruned");
        assert!(!scratch.arrival.contains_key(&leave), "its arrival class is pruned");

        world.query_mut::<FindPackageBehavior>().unwrap().remove(keep);
        step(&world, &mut scratch, 1);
        assert!(scratch.search_clock.is_empty() && scratch.arrival.is_empty());
        assert!(scratch.kinds.index.is_none(), "the index is released with the last Find actor");
    }

    fn food_item_far(world: &mut World) {
        place(world, FOOD, 0x301, Vec3::new(0.0, 0.0, 700.0));
    }

    /// The arrival class is worked out once for a target and kept while the walk goes on.
    #[test]
    fn the_arrival_class_is_cached_for_the_walk() {
        let mut world = world();
        let food = place(&mut world, FOOD, 0x302, Vec3::new(0.0, 0.0, 700.0));
        let actor = finder(&mut world, food_hunter());
        let mut scratch = FindScratch::default();
        step(&world, &mut scratch, 6);
        let class = *scratch.arrival.get(&actor).expect("a walking actor has its class cached");
        assert_eq!((class.target, class.stop_at), (food, REACH));
        assert!(matches!(class.arrival, Arrival::Take));
        // Within the refresh window the cached class is used as is.
        scratch.arrival.get_mut(&actor).unwrap().ttl = 10.0;
        scratch.arrival.get_mut(&actor).unwrap().stop_at = 1.0;
        step(&world, &mut scratch, 1);
        assert_eq!(scratch.arrival[&actor].stop_at, 1.0, "not recomputed inside its window");
        // Once the window lapses, it is read from the world again.
        scratch.arrival.get_mut(&actor).unwrap().ttl = 0.1;
        step(&world, &mut scratch, 1);
        assert_eq!(scratch.arrival[&actor].stop_at, REACH, "recomputed after it lapses");
    }
}
