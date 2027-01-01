//! Knocking an actor down and getting it up again (M47.3 ObScript `PushActorAway`).
//!
//! GECK *PushActorAway*: "knocks down (ragdoll-izes) one actor and pushes it away from another with a
//! given force ... Fred will slide past Buddy ... an actor that has been pushed can have its inventory
//! accessed by the player until the actor gets up again." A negative force pulls the actor toward the
//! pusher. The command only raises a [`PushActorRequest`]; [`push_actor_system`] turns the actor into a
//! simulated ragdoll (the skeleton's animation and the actor's AI stop, as they do for a death) and gives
//! it the push, and [`get_up_system`] stands it up where it came to rest.
//!
//! What no source gives, and is therefore an engine choice rather than a quotation: the unit of the
//! force (the GECK says only "a havok force"; it is applied here as a velocity change of that many world
//! units per second, capped at the `fKnockbackForceMax` setting, 512 in the Fallout masters), and the
//! moment the actor gets up (one second after the ragdoll has come to rest).

use byroredux_core::ecs::components::{Dead, GlobalTransform, Transform};
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::Component;
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::Vec3;
use byroredux_physics::{PhysicsWorld, Ragdoll};
use byroredux_scripting::obscript_more::PushActorRequest;

use crate::components::AnimationTarget;

/// `fKnockbackForceMax` where the load order authors none.
const DEFAULT_FORCE_MAX: f32 = 512.0;
/// The ragdoll's speed (world units per second) below which it counts as at rest.
const REST_SPEED: f32 = 8.0;
/// How long the ragdoll must stay at rest before the actor gets up.
const REST_SECS: f32 = 1.0;
/// How much of the push is aimed upward: the actor is thrown, not dragged along the floor.
const LIFT: f32 = 0.35;

/// The cap on a push's force.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KnockbackForceMax(pub f32);

impl Resource for KnockbackForceMax {}

/// An actor that is down after a push. `NOT_SAVED_BY_DESIGN`: the ragdoll it follows is not saved either
/// (a save keeps the actor standing).
#[derive(Debug, Clone, Copy)]
pub(crate) struct KnockedDown {
    /// Seconds the ragdoll has been at rest.
    pub(crate) rested: f32,
    /// The target the actor was fighting, to take up again on getting up.
    pub(crate) fighting: Option<EntityId>,
    /// The fight was one `faction_hostility_system` started (it carried an [`AmbientEngagement`]), so getting
    /// up takes it up as an ambient fight again, on the lost-contact timer, not as a scripted one (#7706).
    pub(crate) ambient: bool,
}

impl Component for KnockedDown {
    type Storage = SparseSetStorage<Self>;
}

pub(crate) fn install_force_max(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
    world.insert_resource(KnockbackForceMax(index.game_setting_float("fKnockbackForceMax").unwrap_or(DEFAULT_FORCE_MAX)));
}

fn skeleton_root(world: &World, actor: EntityId) -> EntityId {
    world.get::<AnimationTarget>(actor).map_or(actor, |target| target.skeleton_root)
}

/// Knock down the actors a script pushed this frame.
pub(crate) fn push_actor_system(world: &World, _dt: f32) {
    for (actor, request) in super::take_requests::<PushActorRequest>(world) {
        match knock_down(world, actor, request) {
            Ok(note) => log::info!("PushActorAway: actor {actor}: {note}"),
            Err(why) => log::warn!("PushActorAway: actor {actor} not pushed: {why}"),
        }
    }
}

/// The horizontal direction from `from` to `actor` (a negative force flips it), lifted by [`LIFT`].
fn push_direction(from: Vec3, actor: Vec3, force: f32) -> Vec3 {
    let away = super::level_away(from, actor);
    let sign = if force < 0.0 { -1.0 } else { 1.0 };
    (away * sign + Vec3::Y * LIFT).normalize()
}

fn knock_down(world: &World, actor: EntityId, request: PushActorRequest) -> Result<String, String> {
    if world.has::<Dead>(actor) {
        return Err("it is dead".into());
    }
    // #6230 — the player's visual body is built without a ragdoll, and its idle and controls have no
    // get-up path to come back through.
    if crate::systems::PlayerEntity::get(world) == Some(actor) {
        return Err("it is the player".into());
    }
    let root = skeleton_root(world, actor);
    let positions = (
        world.get::<GlobalTransform>(request.from).map(|t| t.translation),
        world.get::<GlobalTransform>(actor).map(|t| t.translation),
    );
    let (Some(from), Some(at)) = positions else { return Err("the pusher or the actor is not placed".into()) };
    // #6230 — the ragdoll first: an actor it cannot be built for (no template, a refused seed pose)
    // keeps its animation, package and fight, since only a get-up would give them back. Activation seeds
    // from the current pose, which the release below does not touch.
    if world.get::<crate::ragdoll::RagdollActive>(root).is_none() {
        crate::ragdoll::activate_ragdoll(world, root)?;
    }
    // The animation and the AI that would fight the simulation stop, as they do for a death.
    let (fighting, ambient) = fight_to_resume(world, actor);
    release_actor_for_ragdoll(world, actor, root);
    let cap = world.try_resource::<KnockbackForceMax>().map_or(DEFAULT_FORCE_MAX, |max| max.0);
    let speed = request.force.abs().min(cap);
    let direction = push_direction(from, at, request.force);
    let bodies: Vec<_> = world.get::<Ragdoll>(root).map(|ragdoll| ragdoll.bodies.iter().map(|(_, handle, _)| *handle).collect()).unwrap_or_default();
    if let Some(mut physics) = world.try_resource_mut::<PhysicsWorld>() {
        // Every body gets the same velocity change: the impulse is its mass times it.
        for handle in &bodies {
            if let Some(mass) = physics.body_mass(*handle) {
                physics.apply_impulse(*handle, direction * speed * mass);
            }
        }
    }
    if let Some(mut down) = world.query_mut::<KnockedDown>() {
        down.insert(actor, KnockedDown { rested: 0.0, fighting, ambient });
    }
    // An actor that is down neither walks nor thinks: the ambient AI skips it until it gets up.
    if let Some(mut held) = world.query_mut::<byroredux_scripting::AiSuspended>() {
        held.insert(actor, byroredux_scripting::AiSuspended);
    }
    Ok(format!("knocked down ({} bodies) at {speed} u/s", bodies.len()))
}

/// The fight to take up again on getting up, and whether it was an ambient one (#7706). The live fight when
/// there is one; otherwise the one an earlier push already took down: a second push within the actor's down
/// time finds no `AiCombatState` (the first removed it), and must not overwrite what the first kept.
fn fight_to_resume(world: &World, actor: EntityId) -> (Option<EntityId>, bool) {
    if let Some(target) = world.get::<byroredux_scripting::AiCombatState>(actor).map(|state| state.target) {
        let ambient = world.get::<byroredux_scripting::AmbientEngagement>(actor).is_some_and(|engagement| engagement.target == target);
        return (Some(target), ambient);
    }
    world.get::<KnockedDown>(actor).map_or((None, false), |down| (down.fighting, down.ambient))
}

/// Take the fight a [`KnockedDown`] actor kept up again: the combat state, and for an ambient fight the
/// marker `faction_hostility_system` dropped while the actor was down (the combat state was gone, so the
/// marker read as stale), so the fight ends on lost contact like the one it was.
fn resume_fight(world: &World, actor: EntityId, state: KnockedDown) {
    let Some(target) = state.fighting.filter(|&target| !world.has::<Dead>(target)) else {
        return;
    };
    if let Some(mut combat) = world.query_mut::<byroredux_scripting::AiCombatState>() {
        combat.insert(actor, byroredux_scripting::AiCombatState { target, attack_cooldown_remaining: 0.0 });
    }
    if state.ambient
        && let Some(mut engagements) = world.query_mut::<byroredux_scripting::AmbientEngagement>() {
            engagements.insert(actor, byroredux_scripting::AmbientEngagement { target, out_of_contact_secs: 0.0 });
        }
}

/// Stop what would fight the simulation for the pose: the animation on the actor and on its skeleton,
/// the ambient package's mover, and a fight in progress (taken up again on getting up).
fn release_actor_for_ragdoll(world: &World, actor: EntityId, root: EntityId) {
    use byroredux_core::animation::{AnimationPlayer, AnimationStack};
    fn remove<T: Component>(world: &World, entity: EntityId) {
        if let Some(mut query) = world.query_mut::<T>() {
            query.remove(entity);
        }
    }
    crate::npc_spawn::ai_package::clear_ambient_behavior(world, actor);
    remove::<byroredux_scripting::AiCombatState>(world, actor);
    for entity in [actor, root] {
        remove::<AnimationPlayer>(world, entity);
        remove::<AnimationStack>(world, entity);
    }
}

/// The mean position of the ragdoll's bodies.
fn ragdoll_centre(world: &World, root: EntityId) -> Option<(Vec3, f32)> {
    let ragdoll = world.get::<Ragdoll>(root)?;
    let physics = world.try_resource::<PhysicsWorld>()?;
    let (mut sum, mut speed, mut count) = (Vec3::ZERO, 0.0f32, 0.0f32);
    for (_, handle, _) in &ragdoll.bodies {
        let motion = physics.body_motion(*handle)?;
        sum += motion.position;
        speed = speed.max(motion.velocity.length());
        count += 1.0;
    }
    (count > 0.0).then(|| (sum / count, speed))
}

/// Stand the knocked-down actors up once their ragdoll has rested.
pub(crate) fn get_up_system(world: &World, dt: f32) {
    let down: Vec<(EntityId, KnockedDown)> = match world.query::<KnockedDown>() {
        Some(down) if !down.is_empty() => down.iter().map(|(actor, state)| (actor, *state)).collect(),
        _ => return,
    };
    for (actor, state) in down {
        if world.has::<Dead>(actor) {
            // It died while down: the corpse keeps its ragdoll.
            release(world, actor);
            continue;
        }
        let root = skeleton_root(world, actor);
        let Some((centre, speed)) = ragdoll_centre(world, root) else {
            release(world, actor);
            continue;
        };
        let rested = if speed < REST_SPEED { state.rested + dt } else { 0.0 };
        if rested < REST_SECS {
            if let Some(mut downs) = world.query_mut::<KnockedDown>() {
                downs.insert(actor, KnockedDown { rested, ..state });
            }
            continue;
        }
        // Where it came to rest: the placement root moves there, onto the ground under it.
        let ground = world
            .try_resource::<PhysicsWorld>()
            .and_then(|physics| physics.cast_ray_down(centre + Vec3::Y * 64.0, 512.0, None));
        let notes = crate::systems::revive::stand_up(world, actor);
        if let Some(mut transforms) = world.query_mut::<Transform>()
            && let Some(transform) = transforms.get_mut(actor) {
                transform.translation = Vec3::new(centre.x, ground.unwrap_or(transform.translation.y), centre.z);
            }
        resume_fight(world, actor, state);
        release(world, actor);
        log::info!("actor {actor} got up: {}", notes.join("; "));
    }
}

fn release(world: &World, actor: EntityId) {
    if let Some(mut downs) = world.query_mut::<KnockedDown>() {
        downs.remove(actor);
    }
    if let Some(mut held) = world.query_mut::<byroredux_scripting::AiSuspended>() {
        held.remove(actor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_runs_away_from_the_pusher_and_a_pull_toward_it_both_lifted() {
        let pusher = Vec3::new(0.0, 0.0, 0.0);
        let actor = Vec3::new(100.0, 0.0, 0.0);
        let away = push_direction(pusher, actor, 10.0);
        assert!(away.x > 0.0 && away.y > 0.0 && away.z.abs() < 1e-6);
        let toward = push_direction(pusher, actor, -10.0);
        assert!(toward.x < 0.0 && toward.y > 0.0);
        // Standing on the pusher still goes somewhere.
        assert!(push_direction(pusher, pusher, 5.0).length() > 0.99);
    }

    /// An actor and a pusher a short way apart; the actor animates and is fighting `target`.
    fn placed_pair() -> (World, EntityId, EntityId, EntityId) {
        use byroredux_core::animation::AnimationPlayer;
        let mut world = World::new();
        let (pusher, actor, target) = (world.spawn(), world.spawn(), world.spawn());
        world.insert(pusher, GlobalTransform::new(Vec3::ZERO, Default::default(), 1.0));
        world.insert(actor, GlobalTransform::new(Vec3::new(100.0, 0.0, 0.0), Default::default(), 1.0));
        world.insert(actor, AnimationPlayer::new(0));
        world.insert(actor, byroredux_scripting::AiCombatState { target, attack_cooldown_remaining: 0.0 });
        (world, pusher, actor, target)
    }

    fn assert_untouched(world: &World, actor: EntityId, target: EntityId) {
        assert!(world.has::<byroredux_core::animation::AnimationPlayer>(actor), "the idle must survive");
        assert_eq!(world.get::<byroredux_scripting::AiCombatState>(actor).map(|state| state.target), Some(target));
        assert!(!world.has::<KnockedDown>(actor) && !world.has::<byroredux_scripting::AiSuspended>(actor));
    }

    /// #6230 — an actor with no ragdoll to fall into keeps its animation and its fight.
    #[test]
    fn a_push_on_an_actor_without_a_ragdoll_releases_nothing() {
        let (world, pusher, actor, target) = placed_pair();
        let error = knock_down(&world, actor, PushActorRequest { from: pusher, force: 100.0 }).unwrap_err();
        assert!(error.contains("RagdollTemplate"), "{error}");
        assert_untouched(&world, actor, target);
    }

    /// #8205 — an intervening provocation pass must preserve who started the fight.
    #[test]
    fn getting_up_keeps_assault_attribution_only_for_a_player_started_fight() {
        use crate::crime::{AssaultedByPlayer, player_started_fight, player_strike_is_crime};
        use byroredux_scripting::AmbientEngagement;

        for assaulted in [true, false] {
            let (mut world, _, actor, player) = placed_pair();
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            world.insert(actor, AmbientEngagement { target: player, out_of_contact_secs: 0.0 });
            if assaulted {
                world.insert(actor, AssaultedByPlayer);
            }
            let (fighting, ambient) = fight_to_resume(&world, actor);
            release_actor_for_ragdoll(&world, actor, actor);
            let down = KnockedDown { rested: 0.0, fighting, ambient };
            world.insert(actor, down);
            world.insert(actor, byroredux_scripting::AiSuspended);
            crate::systems::faction_hostility::provocation_system(&world, 0.016);
            resume_fight(&world, actor, down);
            release(&world, actor);

            assert!(!player_strike_is_crime(&world, player, actor));
            assert_eq!(player_started_fight(&world, player, actor), assaulted);
        }
    }

    #[test]
    fn a_cancelled_or_retargeted_fight_drops_the_assault_mark() {
        use crate::crime::{AssaultedByPlayer, settle_assault_marks};
        use byroredux_scripting::AiCombatState;

        for retargeted in [true, false] {
            let (mut world, other, actor, player) = placed_pair();
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            world.insert(actor, AssaultedByPlayer);
            release_actor_for_ragdoll(&world, actor, actor);
            world.insert(actor, KnockedDown { rested: 0.0, fighting: Some(player), ambient: true });
            if retargeted {
                world.insert(actor, AiCombatState { target: other, attack_cooldown_remaining: 0.0 });
            } else {
                release(&world, actor);
            }
            settle_assault_marks(&world);
            assert!(!world.has::<AssaultedByPlayer>(actor));
        }
    }

    /// #7706 — a knockdown keeps the fight and whether it was ambient: the get-up gives the actor its
    /// combat state back with the marker the ambient pass would have given it, and a fight against a target
    /// that died meanwhile is not resumed.
    #[test]
    fn getting_up_resumes_an_ambient_fight_as_an_ambient_one() {
        use byroredux_scripting::{AiCombatState, AmbientEngagement};
        let mut world = World::new();
        world.register::<AiCombatState>();
        world.register::<AmbientEngagement>();
        world.register::<Dead>();
        let (actor, target) = (world.spawn(), world.spawn());
        resume_fight(&world, actor, KnockedDown { rested: 1.0, fighting: Some(target), ambient: true });
        assert_eq!(world.get::<AiCombatState>(actor).map(|s| s.target), Some(target));
        assert_eq!(world.get::<AmbientEngagement>(actor).map(|e| (e.target, e.out_of_contact_secs)), Some((target, 0.0)));
        // A scripted fight comes back without the marker.
        let scripted = world.spawn();
        resume_fight(&world, scripted, KnockedDown { rested: 1.0, fighting: Some(target), ambient: false });
        assert!(world.has::<AiCombatState>(scripted) && !world.has::<AmbientEngagement>(scripted));
        // A target that died while the actor was down is not fought.
        world.insert(target, Dead);
        let late = world.spawn();
        resume_fight(&world, late, KnockedDown { rested: 1.0, fighting: Some(target), ambient: true });
        assert!(!world.has::<AiCombatState>(late) && !world.has::<AmbientEngagement>(late));
    }

    /// #7706 — a second push within the down time reads no combat state (the first removed it), and must keep
    /// what the first took down instead of overwriting it with nothing.
    #[test]
    fn a_second_push_keeps_the_fight_the_first_took_down() {
        use byroredux_scripting::{AiCombatState, AmbientEngagement};
        let mut world = World::new();
        world.register::<AiCombatState>();
        world.register::<AmbientEngagement>();
        world.register::<KnockedDown>();
        let (actor, target, other) = (world.spawn(), world.spawn(), world.spawn());
        // First push: a live ambient fight.
        world.insert(actor, AiCombatState { target, attack_cooldown_remaining: 0.0 });
        world.insert(actor, AmbientEngagement { target, out_of_contact_secs: 2.0 });
        assert_eq!(fight_to_resume(&world, actor), (Some(target), true));
        // The marker of a fight against someone else is not this fight's.
        world.insert(actor, AmbientEngagement { target: other, out_of_contact_secs: 0.0 });
        assert_eq!(fight_to_resume(&world, actor), (Some(target), false));
        // The first push took the combat state and the marker away and wrote the row.
        world.query_mut::<AiCombatState>().unwrap().remove(actor);
        world.query_mut::<AmbientEngagement>().unwrap().remove(actor);
        world.insert(actor, KnockedDown { rested: 0.5, fighting: Some(target), ambient: true });
        assert_eq!(fight_to_resume(&world, actor), (Some(target), true), "the second push keeps the first's fight");
        // An actor that was never fighting stays that way.
        let idle = world.spawn();
        assert_eq!(fight_to_resume(&world, idle), (None, false));
    }

    /// #6230 — the player is refused outright.
    #[test]
    fn a_push_on_the_player_is_refused() {
        let (mut world, pusher, actor, target) = placed_pair();
        world.insert_resource(crate::systems::PlayerEntity(Some(actor)));
        let error = knock_down(&world, actor, PushActorRequest { from: pusher, force: 100.0 }).unwrap_err();
        assert!(error.contains("player"), "{error}");
        assert_untouched(&world, actor, target);
    }
}
