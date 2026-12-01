//! Running from a threat (M47.3 ObScript `ForceFlee`).
//!
//! GECK *ForceFlee*: "the actor analyzes its surroundings for potential threats, and flees if one is
//! found". The command only raises a [`FleeRequest`]; [`flee_system`] looks for the threat — an actor
//! fighting this one, or one that would attack it by the ambient hostility rules — and, if there is one,
//! takes the actor out of the AI ([`AiSuspended`]) and walks it straight away from the threat at its own
//! stride until the threat is out of detection range, when the AI takes it back.
//!
//! The engine has no run speed (combat chases at the actor's walk stride too) and no path-aware retreat:
//! the flight is a straight line through the same collide-and-slide step every walker uses.

use byroredux_core::ecs::components::{Dead, GlobalTransform, Transform};
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::Component;
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::Vec3;
use byroredux_scripting::obscript_more::FleeRequest;
use byroredux_scripting::{AiCombatState, AiSuspended};

use super::locomotion::step_toward_detailed;
use crate::components::Headway;

/// How far ahead (world units) the point an actor runs toward is placed along the flight line.
const FLEE_LEG: f32 = 1024.0;
/// How long a flight may stay held up against a wall before the actor gives up: it is cornered, with
/// no path-aware retreat to find another way.
const CORNERED_SECS: f32 = 1.0;
/// The detection range where the game authors none (no `fSneakMaxDistance`): how far away a threat
/// stops being one. An engine choice, as the hostility system's range is absent without that setting.
const FALLBACK_RANGE: f32 = 2048.0;

/// An actor running from `threat`. `NOT_SAVED_BY_DESIGN`: a flight lasts seconds and a save keeps the
/// actor standing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FleeState {
    pub(crate) threat: EntityId,
    /// Seconds the flight has been held up without a break.
    pub(crate) blocked: f32,
    /// Whether the flight is getting anywhere.
    pub(crate) headway: Headway,
}

impl Component for FleeState {
    type Storage = SparseSetStorage<Self>;
}

/// Whether an ambient package (flee, find) may drive `actor` this tick: not
/// dead, not in combat, not suspended by a script, not already fleeing (#6364).
///
/// Each marker is its own scoped read lock, taken and dropped in turn, so a
/// caller holding no `Transform` guard adds no lock-order edge — the same
/// sequence the two package systems spelled inline.
pub(crate) fn ambient_package_may_run(world: &World, actor: EntityId) -> bool {
    !(world.has::<Dead>(actor)
        || world.has::<AiCombatState>(actor)
        || world.has::<AiSuspended>(actor)
        || world.has::<FleeState>(actor))
}

pub(crate) fn range(world: &World) -> f32 {
    crate::detection::detection_range(world).unwrap_or(FALLBACK_RANGE)
}

/// The nearest actor within `range` that fights `actor` or would attack it, and that `actor` is aware
/// of (M65, SNK-USE-009): the player at the fleeing actor's level Seen, anyone else by the sight test (Q7).
/// The player has no disposition to attack with, so they are a threat when `actor`'s own side holds them
/// one ([`player_threatens`](super::faction_hostility::player_threatens), #7692).
fn nearest_threat(world: &World, actor: EntityId, at: Vec3, range: f32) -> Option<EntityId> {
    let candidates: Vec<EntityId> = world.query::<byroredux_core::ecs::components::ActorVitals>()?.iter().map(|(entity, _)| entity).collect();
    let player = crate::systems::PlayerEntity::get(world);
    candidates
        .into_iter()
        .chain(player)
        .filter(|&other| other != actor && !world.has::<Dead>(other))
        .filter_map(|other| Some((other, world.get::<GlobalTransform>(other)?.translation.distance(at))))
        .filter(|&(other, distance)| {
            distance <= range
                && (world.get::<AiCombatState>(other).is_some_and(|state| state.target == actor)
                    || if Some(other) == player {
                        super::faction_hostility::player_threatens(world, actor, other)
                    } else {
                        crate::systems::actor_would_attack(world, other, actor)
                    })
                && crate::detection::detects(world, actor, other)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(other, _)| other)
}

pub(crate) fn flee_system(world: &World, dt: f32) {
    start_flights(world);
    run_flights(world, dt);
}

fn start_flights(world: &World) {
    let asked = super::take_requests::<FleeRequest>(world);
    if asked.is_empty() {
        return;
    }
    let reach = range(world);
    for (actor, _) in asked {
        let Some(at) = world.get::<GlobalTransform>(actor).map(|t| t.translation) else { continue };
        if world.has::<Dead>(actor) {
            continue;
        }
        let Some(threat) = nearest_threat(world, actor, at, reach) else {
            log::info!("ForceFlee: actor {actor} found no threat and stays");
            continue;
        };
        begin_flight(world, actor, threat);
    }
}

/// Take `actor` out of the AI and set it running from `threat`: its fight and its package end, and
/// [`run_flights`] walks it away until the threat is out of detection range, when the AI takes it
/// back. The one place a flight starts, whether a `ForceFlee` found the threat or a hit named it
/// (#7678, a Cowardly victim running from whoever struck it).
pub(crate) fn begin_flight(world: &World, actor: EntityId, threat: EntityId) {
    if let Some(mut combat) = world.query_mut::<AiCombatState>() {
        combat.remove(actor);
    }
    crate::npc_spawn::ai_package::clear_ambient_behavior(world, actor);
    if let Some(mut flights) = world.query_mut::<FleeState>() {
        flights.insert(actor, FleeState { threat, blocked: 0.0, headway: Headway::default() });
    }
    if let Some(mut held) = world.query_mut::<AiSuspended>() {
        held.insert(actor, AiSuspended);
    }
    log::info!("Flee: actor {actor} runs from {threat}");
}

/// The horizontal point `FLEE_LEG` away from `threat`, level with `at`.
pub(crate) fn flight_target(at: Vec3, threat: Vec3) -> Vec3 {
    let away = super::level_away(threat, at);
    Vec3::new(at.x + away.x * FLEE_LEG, at.y, at.z + away.z * FLEE_LEG)
}

fn run_flights(world: &World, dt: f32) {
    let flights: Vec<(EntityId, FleeState)> = match world.query::<FleeState>() {
        Some(flights) if !flights.is_empty() => flights.iter().map(|(actor, state)| (actor, *state)).collect(),
        _ => return,
    };
    let reach = range(world);
    let mut moves = Vec::new();
    let mut done = Vec::new();
    for (actor, state) in flights {
        let threat_at = world.get::<GlobalTransform>(state.threat).map(|t| t.translation);
        let me = world.get::<Transform>(actor).map(|t| (t.translation, t.rotation));
        match (me, threat_at) {
            (Some((at, rotation)), Some(threat_at)) if !world.has::<Dead>(actor) && !world.has::<Dead>(state.threat) && at.distance(threat_at) <= reach => {
                let speed = crate::components::WalkSpeed::or_default(world.query::<crate::components::WalkSpeed>().as_ref().and_then(|q| q.get(actor)))
                    * crate::limbs::locomotion_mult(world, actor); // VATS-LIMB-006
                moves.push((actor, state, at, rotation, flight_target(at, threat_at), speed));
            }
            // Out of range, or either of them gone: the flight is over.
            _ => done.push(actor),
        }
    }
    if !moves.is_empty() {
        let stepped: Vec<(EntityId, FleeState, Vec3, Option<byroredux_core::math::Quat>, bool)> = {
            let physics = world.try_resource::<byroredux_physics::PhysicsWorld>();
            moves
                .iter()
                .map(|&(actor, mut state, at, rotation, target, speed)| {
                    let (position, turned, blocked) = step_toward_detailed(at, rotation, target, dt, speed, physics.as_deref());
                    let blocked = state.headway.held(blocked, position, speed, dt);
                    (actor, state, position, turned, blocked)
                })
                .collect()
        };
        super::navmesh_path::apply_walk_step(
            world,
            stepped.iter().map(|&(actor, _, position, turned, _)| (actor, position, turned)),
        );
        if let Some(mut flights) = world.query_mut::<FleeState>() {
            for (actor, state, _, _, blocked) in stepped {
                let held = if blocked { state.blocked + dt } else { 0.0 };
                if held >= CORNERED_SECS {
                    done.push(actor);
                } else {
                    flights.insert(actor, FleeState { blocked: held, ..state });
                }
            }
        }
    }
    for actor in done {
        if let Some(mut flights) = world.query_mut::<FleeState>() {
            flights.remove(actor);
        }
        if let Some(mut held) = world.query_mut::<AiSuspended>() {
            held.remove(actor);
        }
        log::info!("ForceFlee: actor {actor} is clear and stops");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flight_line_runs_directly_away_from_the_threat_on_the_ground_plane() {
        let target = flight_target(Vec3::new(10.0, 5.0, 0.0), Vec3::new(0.0, 0.0, 0.0));
        assert!((target.x - (10.0 + FLEE_LEG)).abs() < 1e-3 && target.z.abs() < 1e-3);
        assert_eq!(target.y, 5.0, "level with the actor");
        // Standing on the threat still picks a direction.
        assert!(flight_target(Vec3::ZERO, Vec3::ZERO).length() > 0.0);
    }

    /// #7464 — a flight that gets nowhere is cornered even though no step of it is blocked, and a
    /// flight that is getting away is not.
    #[test]
    fn a_flight_that_gets_nowhere_is_cornered() {
        // When the flight ended, ticking at 0.1 s, if it did within five seconds.
        let flight_ends = |pushed_back: bool| {
            let mut world = World::new();
            world.register::<Transform>();
            world.register::<GlobalTransform>();
            world.register::<FleeState>();
            world.register::<AiSuspended>();
            let threat = world.spawn();
            world.insert(threat, GlobalTransform::new(Vec3::new(-100.0, 0.0, 0.0), byroredux_core::math::Quat::IDENTITY, 1.0));
            let actor = world.spawn();
            world.insert(actor, Transform::from_translation(Vec3::ZERO));
            world.insert(actor, FleeState { threat, blocked: 0.0, headway: Headway::default() });
            (1..=50).find_map(|n| {
                run_flights(&world, 0.1);
                if pushed_back {
                    world.query_mut::<Transform>().unwrap().get_mut(actor).unwrap().translation = Vec3::ZERO;
                }
                (!world.has::<FleeState>(actor)).then_some(n as f32 * 0.1)
            })
        };
        let ended = flight_ends(true).expect("a flight that gets nowhere must end");
        let expected = Headway::STALL_SECS + CORNERED_SECS;
        assert!((expected - 0.05..expected + 0.35).contains(&ended), "cornered at {ended}s, expected about {expected}s");
        assert_eq!(flight_ends(false), None, "a flight that is getting away goes on");
    }
}
