//! Running from a threat (M47.3 ObScript `ForceFlee`).
//!
//! GECK *ForceFlee*: "the actor analyzes its surroundings for potential threats, and flees if one is
//! found". The command only raises a [`FleeRequest`]; [`flee_system`] looks for the threat — an actor
//! fighting this one, or one that would attack it by the ambient hostility rules — and, if there is one,
//! takes the actor out of the AI ([`AiSuspended`]) and walks it straight away from the threat at its own
//! stride until the threat is out of detection range, when the AI takes it back.
//!
//! `ForceFlee <cell>, <marker>` names where to run to: the actor flees "until it reaches that
//! reference", threat or none, and the request carries the marker ([`Flight::To`], #7704). That walk
//! routes through the navmesh like Travel's ([`cached_walk_step`]) and ends on arrival. A cell with no
//! resident marker would need a cross-cell route, so the command declines it.
//!
//! The engine has no run speed (combat chases at the actor's walk stride too) and no path-aware retreat
//! from a threat: that flight is a straight line through the same collide-and-slide step every walker
//! uses.

use byroredux_core::ecs::components::{Dead, GlobalTransform, Transform};
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::Component;
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::Vec3;
use byroredux_scripting::obscript_more::FleeRequest;
use byroredux_scripting::{AiCombatState, AiSuspended};

use super::knockdown::KnockedDown;
use super::locomotion::step_toward_detailed;
use super::navmesh_path::cached_walk_step;
use crate::components::Headway;

/// How far ahead (world units) the point an actor runs toward is placed along the flight line.
const FLEE_LEG: f32 = 1024.0;
/// How long a flight may stay held up against a wall before the actor gives up: it is cornered, with
/// no path-aware retreat to find another way.
const CORNERED_SECS: f32 = 1.0;
/// The detection range where the game authors none (no `fSneakMaxDistance`): how far away a threat
/// stops being one. An engine choice, as the hostility system's range is absent without that setting.
const FALLBACK_RANGE: f32 = 2048.0;

/// How close (world units, ground plane) to its marker a `ForceFlee <cell>, <marker>` flight counts as
/// arrived: the same engine choice as a Flee package's refuge.
const MARKER_ARRIVAL: f32 = 64.0;

/// Where a flight is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flight {
    /// Away from this actor, until it is out of detection range.
    From(EntityId),
    /// To this reference, until the actor stands at it.
    To(EntityId),
}

/// An actor on a flight. `NOT_SAVED_BY_DESIGN`: a flight lasts seconds and a save keeps the actor
/// standing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FleeState {
    pub(crate) flight: Flight,
    /// Seconds the flight has been held up without a break.
    pub(crate) blocked: f32,
    /// Whether the flight is getting anywhere.
    pub(crate) headway: Headway,
}

impl FleeState {
    /// The actor this flight runs from, `None` for a flight to a marker.
    #[cfg(test)]
    pub(crate) fn threat(&self) -> Option<EntityId> {
        match self.flight {
            Flight::From(threat) => Some(threat),
            Flight::To(_) => None,
        }
    }
}

impl Component for FleeState {
    type Storage = SparseSetStorage<Self>;
}

/// Whether `actor` is restrained (`SetRestrained`): it "will not move from their current position" (GECK),
/// though it still talks. Every walk outside the package pass asks (#7690, #7863).
pub(crate) fn is_restrained(world: &World, actor: EntityId) -> bool {
    world.get::<byroredux_scripting::ActorControlState>(actor).is_some_and(|state| state.restrained)
}

/// Whether something other than a flight holds `actor` out of the AI, off its feet or in place: unconscious or
/// bleeding out, restrained (#7863), switched off by `SetActorsAI 0` (`ai_disabled`), or knocked down by a
/// push (#7705). [`AiSuspended`] is no signal here, as a flight holds it too. Such an actor neither starts a flight
/// nor goes on with one: it would slide on `Transform` while down, and the flight's end would hand a
/// package back to an actor still lying under its ragdoll.
fn held_by_another(world: &World, actor: EntityId, ai_disabled: &[EntityId]) -> bool {
    world.has::<KnockedDown>(actor)
        || byroredux_scripting::is_unconscious(world, actor)
        || is_restrained(world, actor)
        || ai_disabled.contains(&actor)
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
    let ai_disabled = byroredux_scripting::obscript_more::ai_disabled_actors(world);
    for (actor, request) in asked {
        let Some(at) = world.get::<GlobalTransform>(actor).map(|t| t.translation) else { continue };
        if world.has::<Dead>(actor) {
            continue;
        }
        if held_by_another(world, actor, &ai_disabled) {
            log::info!("ForceFlee: actor {actor} is down, restrained or switched off and stays");
            continue;
        }
        // A named marker is the destination whether or not anything threatens the actor.
        if let Some(marker) = request.destination {
            begin_flight_as(world, actor, Flight::To(marker));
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
    begin_flight_as(world, actor, Flight::From(threat));
}

fn begin_flight_as(world: &World, actor: EntityId, flight: Flight) {
    if let Some(mut combat) = world.query_mut::<AiCombatState>() {
        combat.remove(actor);
    }
    // Forgets the running package too (#7864): a flight that ends before the ambient pass has seen it, as one
    // to a marker the actor already stands on does, would otherwise leave an unchanged winner installing nothing.
    crate::npc_spawn::ai_package::suspend_ambient_behavior_for_combat(world, actor);
    if let Some(mut flights) = world.query_mut::<FleeState>() {
        flights.insert(actor, FleeState { flight, blocked: 0.0, headway: Headway::default() });
    }
    if let Some(mut held) = world.query_mut::<AiSuspended>() {
        held.insert(actor, AiSuspended);
    }
    log::info!("Flee: actor {actor} runs {flight:?}");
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
    let ai_disabled = byroredux_scripting::obscript_more::ai_disabled_actors(world);
    let mut moves = Vec::new();
    let mut done = Vec::new();
    for (actor, state) in flights {
        let me = world.get::<Transform>(actor).map(|t| (t.translation, t.rotation));
        let Some((at, rotation)) = me.filter(|_| !world.has::<Dead>(actor) && !held_by_another(world, actor, &ai_disabled)) else {
            done.push(actor);
            continue;
        };
        let goal = match state.flight {
            Flight::From(threat) => world
                .get::<GlobalTransform>(threat)
                .map(|t| t.translation)
                .filter(|&threat_at| !world.has::<Dead>(threat) && at.distance(threat_at) <= reach)
                .map(|threat_at| flight_target(at, threat_at)),
            // On arrival the flight is over; the step below is only for an actor still on its way.
            Flight::To(marker) => world
                .get::<GlobalTransform>(marker)
                .map(|t| t.translation)
                .filter(|&marker_at| Vec3::new(marker_at.x - at.x, 0.0, marker_at.z - at.z).length() > MARKER_ARRIVAL),
        };
        // Out of range, arrived, or either end gone: the flight is over.
        match goal {
            Some(goal) => {
                let speed = crate::components::WalkSpeed::or_default(world.query::<crate::components::WalkSpeed>().as_ref().and_then(|q| q.get(actor)))
                    * crate::limbs::locomotion_mult(world, actor); // VATS-LIMB-006
                moves.push((actor, state, at, rotation, goal, speed));
            }
            None => done.push(actor),
        }
    }
    if !moves.is_empty() {
        let stepped: Vec<(EntityId, FleeState, Vec3, Option<byroredux_core::math::Quat>, bool)> = moves
            .iter()
            .map(|&(actor, mut state, at, rotation, target, speed)| match state.flight {
                Flight::From(_) => {
                    let physics = world.try_resource::<byroredux_physics::PhysicsWorld>();
                    let (position, turned, blocked) = step_toward_detailed(at, rotation, target, dt, speed, physics.as_deref());
                    let blocked = state.headway.held(blocked, position, speed, dt);
                    (actor, state, position, turned, blocked)
                }
                // The way to a marker is a walk like Travel's, round the architecture; its own stall
                // test says when it is held.
                Flight::To(_) => {
                    let step = cached_walk_step(world, actor, at, rotation, target, super::follow::FOLLOW_REPATH_THRESHOLD, dt, speed);
                    (actor, state, step.position, step.rotation, step.blocked)
                }
            })
            .collect();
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
        // A push that landed on the flight owns the suspension from here: its get-up gives it back.
        if !world.has::<KnockedDown>(actor)
            && let Some(mut held) = world.query_mut::<AiSuspended>()
        {
            held.remove(actor);
        }
        log::info!("ForceFlee: actor {actor} is clear and stops");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_scripting::obscript_more::FleeRequest;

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
            world.insert(actor, FleeState { flight: Flight::From(threat), blocked: 0.0, headway: Headway::default() });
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

    /// #7704 — `ForceFlee <cell>, <marker>` walks the actor to the marker with no threat anywhere, and
    /// the flight ends on arrival and frees the AI.
    #[test]
    fn a_flight_to_a_marker_walks_there_without_a_threat_and_ends_on_arrival() {
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FleeState>();
        world.register::<AiSuspended>();
        world.register::<byroredux_scripting::obscript_more::FleeRequest>();
        world.register::<byroredux_scripting::AiCombatState>();
        let marker = world.spawn();
        world.insert(marker, GlobalTransform::new(Vec3::new(400.0, 0.0, 0.0), byroredux_core::math::Quat::IDENTITY, 1.0));
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(actor, GlobalTransform::new(Vec3::ZERO, byroredux_core::math::Quat::IDENTITY, 1.0));
        world.insert(actor, FleeRequest { destination: Some(marker) });
        flee_system(&world, 0.1);
        assert_eq!(world.get::<FleeState>(actor).map(|s| s.flight), Some(Flight::To(marker)), "no threat is needed");
        assert!(world.has::<AiSuspended>(actor), "the flight holds the AI");
        let started = world.get::<Transform>(actor).unwrap().translation.x;
        assert!(started > 0.0, "the first step is toward the marker, not away from anything");
        // Standing on the marker ends it.
        world.query_mut::<Transform>().unwrap().get_mut(actor).unwrap().translation = Vec3::new(400.0, 0.0, 0.0);
        flee_system(&world, 0.1);
        assert!(!world.has::<FleeState>(actor) && !world.has::<AiSuspended>(actor), "arrived: the AI takes the actor back");
    }

    /// #7864 — a flight to a marker the actor already stands on ends in the frame it starts. The package it
    /// interrupted must be forgotten, so the next ambient pass installs it again.
    #[test]
    fn a_flight_that_ends_at_once_leaves_the_package_to_be_reinstalled() {
        use crate::components::AmbientPackageRuntime;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FleeState>();
        world.register::<AmbientPackageRuntime>();
        let marker = world.spawn();
        world.insert(marker, GlobalTransform::new(Vec3::new(MARKER_ARRIVAL * 0.5, 0.0, 0.0), byroredux_core::math::Quat::IDENTITY, 1.0));
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(actor, GlobalTransform::new(Vec3::ZERO, byroredux_core::math::Quat::IDENTITY, 1.0));
        world.insert(actor, AmbientPackageRuntime {
            actor_form_id: 0x1,
            package_candidates: vec![0x100],
            active_package_form_id: Some(0x100),
            last_evaluated_game_minute: Some(7),
            suspended_package: None,
        });
        world.insert(actor, FleeRequest { destination: Some(marker) });
        flee_system(&world, 0.1);
        assert!(!world.has::<FleeState>(actor) && !world.has::<AiSuspended>(actor), "over in one call");
        let runtime = world.get::<AmbientPackageRuntime>(actor).unwrap();
        assert_eq!((runtime.active_package_form_id, runtime.last_evaluated_game_minute), (None, None));
        assert_eq!(runtime.suspended_package, Some(0x100), "resumed past its own Once Per Day block (#7696)");
    }

    /// #7705 — a flight is not started on an actor that is unconscious, bleeding out, knocked down or
    /// switched off, and one in progress ends when the actor goes down, leaving a push's suspension
    /// for its get-up to remove. A restrained actor (#7863) does not run either.
    #[test]
    fn a_downed_actor_neither_starts_nor_keeps_a_flight() {
        use byroredux_scripting::ActorControlState;
        let build = || {
            let mut world = World::new();
            world.register::<Transform>();
            world.register::<GlobalTransform>();
            world.register::<FleeState>();
            world.register::<AiSuspended>();
            world.register::<KnockedDown>();
            world.register::<ActorControlState>();
            world.register::<FleeRequest>();
            world.register::<byroredux_scripting::AiCombatState>();
            let marker = world.spawn();
            world.insert(marker, GlobalTransform::new(Vec3::new(400.0, 0.0, 0.0), byroredux_core::math::Quat::IDENTITY, 1.0));
            let actor = world.spawn();
            world.insert(actor, Transform::from_translation(Vec3::ZERO));
            world.insert(actor, GlobalTransform::new(Vec3::ZERO, byroredux_core::math::Quat::IDENTITY, 1.0));
            (world, actor, marker)
        };
        let knocked = KnockedDown { rested: 0.0, fighting: None, ambient: false };
        let unconscious = ActorControlState { unconscious: true, ..Default::default() };

        // Refused at the start: no flight, and no suspension to leak.
        for (label, put_down) in [
            ("unconscious", (|w: &mut World, a| w.insert(a, ActorControlState { unconscious: true, ..Default::default() })) as fn(&mut World, EntityId)),
            ("knocked down", |w: &mut World, a| w.insert(a, KnockedDown { rested: 0.0, fighting: None, ambient: false })),
            ("restrained", |w: &mut World, a| w.insert(a, ActorControlState { restrained: true, ..Default::default() })),
        ] {
            let (mut world, actor, marker) = build();
            put_down(&mut world, actor);
            world.insert(actor, FleeRequest { destination: Some(marker) });
            flee_system(&world, 0.1);
            assert!(!world.has::<FleeState>(actor) && !world.has::<AiSuspended>(actor), "{label}: no flight");
        }

        // Ended on the way: the flight goes, and the suspension goes only when nothing else holds it.
        let (mut world, actor, marker) = build();
        world.insert(actor, FleeRequest { destination: Some(marker) });
        flee_system(&world, 0.1);
        assert!(world.has::<FleeState>(actor));
        world.insert(actor, unconscious);
        flee_system(&world, 0.1);
        assert!(!world.has::<FleeState>(actor) && !world.has::<AiSuspended>(actor), "unconscious: the flight ends clean");

        let (mut world, actor, marker) = build();
        world.insert(actor, FleeRequest { destination: Some(marker) });
        flee_system(&world, 0.1);
        world.insert(actor, ActorControlState { restrained: true, ..Default::default() });
        let held_at = world.get::<Transform>(actor).unwrap().translation;
        flee_system(&world, 0.1);
        assert!(!world.has::<FleeState>(actor) && !world.has::<AiSuspended>(actor), "restrained: the flight ends clean");
        assert_eq!(world.get::<Transform>(actor).unwrap().translation, held_at, "and it takes no further step");

        let (mut world, actor, marker) = build();
        world.insert(actor, FleeRequest { destination: Some(marker) });
        flee_system(&world, 0.1);
        world.insert(actor, knocked);
        flee_system(&world, 0.1);
        assert!(!world.has::<FleeState>(actor), "a push ends the flight");
        assert!(world.has::<AiSuspended>(actor), "the push owns the suspension until the actor gets up");
    }
}
