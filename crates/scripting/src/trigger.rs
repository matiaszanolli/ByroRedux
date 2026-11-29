//! Trigger-volume detection — the engine emit site for
//! [`OnTriggerEnterEvent`](crate::events::OnTriggerEnterEvent).
//!
//! A trigger volume comes from a placed reference's `XPRM` primitive or its
//! model's Havok phantom. Bethesda's `default*Trigger` script family runs
//! `OnTriggerEnter(akActionRef)` when an actor crosses into that volume.
//! This module is the runtime half
//! the [`quest_advance`](crate::papyrus_demo::quest_advance) recognizer
//! needs: the cell loader attaches a [`TriggerVolume`] to each trigger
//! REFR, and [`trigger_detection_system`] emits `OnTriggerEnterEvent` on
//! the volume entity the frame the player enters it.
//!
//! **Edge-triggered.** Papyrus `OnTriggerEnter` fires once per crossing,
//! not every frame the actor is inside; [`TriggerVolume::occupant_inside`]
//! carries the previous-frame state so only an outside→inside transition
//! emits. Leaving and re-entering fires again — matching the engine.
//!
//! The volume is stored in **world space** (computed once by the cell
//! loader from the placement and shape), so detection uses the player's
//! world position directly.

use crate::events::{OnTriggerEnterEvent, OnTriggerLeaveEvent};
use byroredux_core::ecs::components::GlobalTransform;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::world::World;
use byroredux_core::math::{Quat, Vec3};
use rustc_hash::FxHashSet;

/// The primitive shape of a trigger volume (`XPRM` shape-type 1 / 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerShape {
    /// Oriented box — `half_extents` are per-axis, `rotation` orients it.
    Box,
    /// Sphere — `half_extents.x` is the radius; `rotation` is unused.
    Sphere,
}

/// World-space trigger volume attached to the reference that handles its events.
#[derive(Debug, Clone, Copy)]
pub struct TriggerVolume {
    /// World-space center (the REFR's placed position).
    pub center: Vec3,
    /// Box: per-axis half-extents. Sphere: `x` holds the radius.
    pub half_extents: Vec3,
    /// Box orientation (the REFR's placed rotation). Identity for spheres.
    pub rotation: Quat,
    pub shape: TriggerShape,
    /// Edge-trigger state: was the player inside on the previous tick this
    /// volume was checked? `None` until [`trigger_detection_system`] has
    /// evaluated it at least once — every volume is spawned with `None`
    /// (see the cell loader's `trigger_volume_from_primitive`), so the
    /// very first tick a volume exists for silently seeds this from
    /// whatever the player's actual position is that frame, WITHOUT
    /// emitting an enter event. This is what makes the seed correct
    /// whether the volume was just loaded on initial cell entry, a
    /// door-walk transition, or exterior streaming step-in: none of
    /// those call sites need to know the player's position, because
    /// "no prior tick to compare against" and "player loaded already
    /// standing inside" collapse to the same case — SCR-D6-NEW-02 /
    /// #1817. Fixes #1742-adjacent load-time false positives without
    /// threading player position through every `TriggerVolume` spawn site.
    pub occupant_inside: Option<bool>,
}

impl TriggerVolume {
    /// Whether world-space point `p` lies inside the volume.
    pub fn contains(&self, p: Vec3) -> bool {
        match self.shape {
            TriggerShape::Sphere => {
                let r = self.half_extents.x;
                (p - self.center).length_squared() <= r * r
            }
            TriggerShape::Box => {
                // Map the point into the box's local frame, then test
                // against the half-extents on each axis (OBB containment).
                let local = self.rotation.inverse() * (p - self.center);
                local.x.abs() <= self.half_extents.x
                    && local.y.abs() <= self.half_extents.y
                    && local.z.abs() <= self.half_extents.z
            }
        }
    }

    /// Whether a world-space sphere overlaps this volume. Havok trigger
    /// callbacks are shape contacts, so actor-driven triggers must account
    /// for body extent rather than testing only the actor root point.
    pub fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        let radius = radius.max(0.0);
        match self.shape {
            TriggerShape::Sphere => {
                let combined = self.half_extents.x + radius;
                (center - self.center).length_squared() <= combined * combined
            }
            TriggerShape::Box => {
                let local = self.rotation.inverse() * (center - self.center);
                let closest = local.clamp(-self.half_extents, self.half_extents);
                (local - closest).length_squared() <= radius * radius
            }
        }
    }
}

/// Conservative horizontal/body radius for a native tethered horse. The
/// actor parser does not yet expose NPC/CREA collision bounds to scripting;
/// this matches the broad Havok capsule needed by cart-route trigger gates.
const TETHERED_HORSE_TRIGGER_RADIUS: f32 = 96.0;

impl Component for TriggerVolume {
    type Storage = SparseSetStorage<Self>;
}

/// A trigger whose volume comes from a Havok phantom in its model.
pub struct ModelPhantomTrigger;

impl Component for ModelPhantomTrigger {
    type Storage = SparseSetStorage<Self>;
}

/// Register the [`TriggerVolume`] storage. Called from [`crate::register`].
pub fn register(world: &mut World) {
    world.register::<TriggerVolume>();
    world.register::<ModelPhantomTrigger>();
    world.init_resource::<TriggerOccupancyState>();
}

/// Previous-frame occupancy for non-player quest/scene references. Player
/// occupancy remains embedded in [`TriggerVolume`] for save compatibility;
/// this sparse side table covers NPC-driven patrol/package crossings.
#[derive(Debug, Default)]
struct TriggerOccupancyState {
    // Every actor/volume combination is checked on an observed tick. A pair
    // absent from `inside` was outside iff both IDs were observed, otherwise
    // it is a cold start. This stores O(actors + volumes + overlaps), rather
    // than materializing the usually-outside Cartesian product twice.
    inside: FxHashSet<(EntityId, EntityId)>,
    observed_actors: FxHashSet<EntityId>,
    observed_volumes: FxHashSet<EntityId>,
    next_inside: FxHashSet<(EntityId, EntityId)>,
    tethered_horses: FxHashSet<EntityId>,
    actors: Vec<(EntityId, Vec3, bool, u32)>,
    volumes: Vec<(EntityId, TriggerVolume)>,
    entered: Vec<(EntityId, EntityId)>,
    left: Vec<(EntityId, EntityId)>,
}

impl byroredux_core::ecs::resource::Resource for TriggerOccupancyState {}

/// CK *GetTriggerObjectCount - ObjectReference*: "the number of objects
/// currently inside this trigger volume" — the player (whose occupancy lives on
/// the volume's own edge state) and the actors the occupancy pass has seen inside
/// `volume`; see [`trigger_occupants`] (#5992).
pub fn trigger_object_count(world: &World, volume: EntityId) -> usize {
    trigger_occupants(world, volume).len()
}

/// Everything the occupancy pass has seen inside `volume`: the player when the
/// volume's own edge state says so, and the tracked actors. The legacy `OnTrigger`
/// block runs every frame while this is non-empty.
pub fn trigger_occupants(world: &World, volume: EntityId) -> Vec<EntityId> {
    let mut inside: Vec<EntityId> = world
        .try_resource::<TriggerOccupancyState>()
        .map(|state| state.inside.iter().filter(|(trigger, _)| *trigger == volume).map(|(_, actor)| *actor).collect())
        .unwrap_or_default();
    let player_inside = world.get::<TriggerVolume>(volume).is_some_and(|vol| vol.occupant_inside == Some(true));
    if let (true, Some(player)) = (player_inside, crate::papyrus_demo::PapyrusPlayerEntity::get(world)) {
        inside.push(player);
    }
    inside
}

/// Per-frame detection: for every [`TriggerVolume`], test the player's
/// world position and emit an [`OnTriggerEnterEvent`] on the volume
/// entity the frame the player transitions from outside to inside. The
/// `OnTriggerEnterEvent` marker is drained by `event_cleanup_system` at
/// end-of-frame, so the quest-advance dispatch sees exactly one enter per
/// crossing.
///
/// No-ops gracefully when there's no player, no player transform, or no
/// trigger volumes in the world.
pub fn trigger_detection_system(world: &World) {
    detect_trigger_crossings(world, None);
}

/// Detect crossings with the player controller's capsule dimensions (half-height and radius).
/// Model phantoms also contact the capsule's lower hemisphere: a thin floor trigger can be
/// touched while the player's body center is above it. Point-only primitive triggers keep
/// their authored crossing behavior.
pub fn detect_trigger_crossings(world: &World, player_capsule: Option<(f32, f32)>) {
    let Some(player) = crate::papyrus_demo::PapyrusPlayerEntity::get(world) else {
        return;
    };
    // The player's world position — the only spatial input detection needs.
    let Some(player_pos) = player_world_position(world, player) else {
        return;
    };

    // This resource is private to this detector, and its buffers survive ticks. #7471 — they leave it for the
    // pass: the pass evaluates conditions, which read `QuestStageState`, and the VM native `GetTriggerObjectCount`
    // reads this resource while the quest write guards are held. So no guard on it is held across the pass.
    let Some(mut occupancy) = world
        .try_resource_mut::<TriggerOccupancyState>()
        .map(|mut state| std::mem::take(&mut *state))
    else {
        return;
    };
    detect_with_occupancy(world, player, player_pos, player_capsule, &mut occupancy);
    if let Some(mut slot) = world.try_resource_mut::<TriggerOccupancyState>() {
        *slot = occupancy;
    }
}

/// The pass of [`detect_trigger_crossings`], over the buffers it lifted out of [`TriggerOccupancyState`].
/// Spatial queries are released before conditions are evaluated.
fn detect_with_occupancy(
    world: &World,
    player: EntityId,
    player_pos: Vec3,
    player_capsule: Option<(f32, f32)>,
    occupancy: &mut TriggerOccupancyState,
) {
    let TriggerOccupancyState {
        inside: previous_inside,
        observed_actors,
        observed_volumes,
        next_inside,
        tethered_horses,
        actors,
        volumes,
        entered,
        left,
    } = occupancy;
    entered.clear();
    left.clear();
    volumes.clear();

    // Phase 1 (read+update): flip each volume's occupancy and record the
    // entities that just entered. Mutating `occupant_inside` here keeps
    // the edge-trigger state on the component itself.
    {
        let phantoms = player_capsule.and_then(|_| world.query::<ModelPhantomTrigger>());
        let lower_cap = player_capsule.map(|(half_height, radius)| (player_pos - Vec3::Y * half_height, radius));
        let Some(mut vols) = world.query_mut::<TriggerVolume>() else {
            return;
        };
        for (entity, vol) in vols.iter_mut() {
            let inside = vol.contains(player_pos)
                || (phantoms.as_ref().is_some_and(|phantoms| phantoms.get(entity).is_some())
                    && lower_cap.is_some_and(|(center, radius)| vol.intersects_sphere(center, radius)));
            // SCR-D6-NEW-02 / #1817 — `None` means this volume has never
            // been checked before (just spawned, this tick). Seed the
            // state silently instead of comparing against a synthetic
            // "was outside" default — a player who loads already standing
            // inside the volume must not see a spurious enter on its
            // first tick.
            if let Some(was_inside) = vol.occupant_inside {
                if inside && !was_inside {
                    entered.push((entity, player));
                } else if was_inside && !inside {
                    left.push((entity, player));
                }
            }
            vol.occupant_inside = Some(inside);
            volumes.push((entity, *vol));
        }
    }

    if volumes.is_empty() && observed_volumes.is_empty() {
        return;
    }

    // Quest/scene references can drive triggers too (vanilla MQ101 uses a
    // specific cart horse to set stage 22). Candidate identity keeps this
    // scan on logical placed references instead of every render child with a
    // GlobalTransform. Tethered horses are active native movers: if exterior
    // streaming first materializes a trigger around one already inside, that
    // first observation is a real entry rather than the player's load-time
    // cold-start case and must be delivered.
    tethered_horses.clear();
    if let Some(query) = world.query::<crate::HorseTetherState>() {
        tethered_horses.extend(query.iter().map(|(_, tether)| tether.horse));
    }
    actors.clear();
    if let Some(query) = world.query::<crate::scene::SceneAliasCandidate>() {
        actors.extend(query.iter().filter(|(entity, _)| *entity != player).map(
            |(entity, identity)| {
                (
                    entity,
                    Vec3::ZERO,
                    tethered_horses.contains(&entity),
                    identity.base_form_id,
                )
            },
        ));
    }
    // One storage lock for the complete candidate list. Keep it separate
    // from the identity query so no nested component lock order is needed.
    if let Some(transforms) = world.query::<GlobalTransform>() {
        actors.retain_mut(|(entity, position, _, _)| {
            if let Some(transform) = transforms.get(*entity) {
                *position = transform.translation;
                true
            } else {
                false
            }
        });
    } else {
        actors.clear();
    }
    if !actors.is_empty() {
        let advances = world.query::<crate::papyrus_demo::quest_advance::QuestAdvanceOnActivate>();
        next_inside.clear();
        for &(trigger, volume) in volumes.iter() {
            for (actor, position, active_mover, base_form_id) in actors.iter() {
                let inside = if *active_mover {
                    volume.intersects_sphere(*position, TETHERED_HORSE_TRIGGER_RADIUS)
                } else {
                    volume.contains(*position)
                };
                if *active_mover
                    && (*position - volume.center).length_squared() <= 2048.0 * 2048.0
                    && advances.as_ref().is_some_and(|advances| {
                        advances.get(trigger).is_some_and(|advance| {
                            matches!(
                                advance.activator_gate,
                                crate::papyrus_demo::quest_advance::ActivatorGate::BaseForm(
                                    expected
                                ) if expected == *base_form_id
                            )
                        })
                    })
                {
                    log::debug!(
                        "base-gated trigger {trigger} actor {actor} base=0x{base_form_id:08X} position={position:?} center={:?} inside={inside}",
                        volume.center
                    );
                }
                // Outside pairs need neither an entry nor a hash lookup.
                // Their previous state is encoded by the observed ID sets.
                if !inside {
                    continue;
                }
                let key = (trigger, *actor);
                next_inside.insert(key);
                let was_inside = if previous_inside.contains(&key) {
                    Some(true)
                } else if observed_actors.contains(actor) && observed_volumes.contains(&trigger) {
                    Some(false)
                } else {
                    None
                };
                // If a native mover entered before this trigger's quest
                // prerequisites became true, Papyrus declined the first
                // event while the actor remained inside. Re-deliver once
                // the authored condition becomes ready; the target-stage
                // done check makes this an edge, not a per-frame pulse.
                let became_ready_inside = inside
                    && *active_mover
                    && was_inside == Some(true)
                    && advances.as_ref().is_some_and(|advances| {
                        advances.get(trigger).is_some_and(|advance| {
                            matches!(
                                advance.activator_gate,
                                crate::papyrus_demo::quest_advance::ActivatorGate::BaseForm(
                                    expected
                                ) if expected == *base_form_id
                            ) && {
                                // #3580 — bind and DROP the
                                // `QuestStageState` guard before
                                // `condition::evaluate` runs. A
                                // `try_resource(...).is_some_and(..) &&
                                // evaluate(..)` chain keeps the guard's
                                // temporary alive to the end of the whole
                                // expression, so `evaluate` ran underneath
                                // it — and its `IsSceneActionComplete` arm
                                // takes `SceneRegistry`. That recorded
                                // `QuestStageState -> SceneRegistry`,
                                // closing a cycle against
                                // `actor_quest_trigger_is_in_sequence`
                                // below, which holds `SceneRegistry`
                                // across its own `QuestStageState`
                                // acquisition.
                                let already_done = world
                                    .try_resource::<crate::quest_stages::QuestStageState>()
                                    .is_some_and(|stages| {
                                        stages.get_stage_done(
                                            advance.owning_quest,
                                            advance.target_stage,
                                        )
                                    });
                                !already_done
                            } && crate::condition::evaluate_modeled(
                                &advance.conditions,
                                world,
                                &crate::condition::ConditionContext::for_subject(trigger),
                            )
                        })
                    });
                if inside
                    && (was_inside == Some(false)
                        || (was_inside.is_none() && *active_mover)
                        || became_ready_inside)
                {
                    entered.push((trigger, *actor));
                }
            }
        }
        // A pair that was inside and is not now, with both still tracked, left. An
        // actor that despawned (or a volume that unloaded) is not in the lists, so
        // it is not reported leaving.
        left.extend(previous_inside.iter().filter(|key| {
            !next_inside.contains(*key)
                && actors.iter().any(|(actor, ..)| *actor == key.1)
                && volumes.iter().any(|(trigger, _)| *trigger == key.0)
        }));
        std::mem::swap(previous_inside, next_inside);
        observed_actors.clear();
        observed_actors.extend(actors.iter().map(|(entity, ..)| *entity));
        observed_volumes.clear();
        observed_volumes.extend(volumes.iter().map(|(entity, _)| *entity));
    } else {
        // #5992 — no candidate remains (every tracked actor despawned). The
        // pass above is skipped for an empty list, which left the last frame's
        // pairs in `inside`, so `GetTriggerObjectCount` and `OnTrigger` kept
        // seeing occupants that no longer exist. A despawned actor is not
        // reported leaving (see above); its pairs are simply forgotten.
        previous_inside.clear();
        observed_actors.clear();
        observed_volumes.clear();
        observed_volumes.extend(volumes.iter().map(|(entity, _)| *entity));
    }

    // Phase 2 (write): emit the leave and enter markers. Separate borrow so the
    // TriggerVolume write lock is released first. Leaves go first: the early
    // return below is for a frame with no enter.
    if !left.is_empty()
        && let Some(mut events) = world.query_mut::<OnTriggerLeaveEvent>() {
            for &(entity, triggerer) in left.iter() {
                log::debug!("trigger {entity} emitted OnTriggerLeave for actor {triggerer}");
                match events.get_mut(entity) {
                    Some(event) if !event.triggerers.contains(&triggerer) => event.triggerers.push(triggerer),
                    Some(_) => {}
                    None => {
                        events.insert(entity, OnTriggerLeaveEvent { triggerers: vec![triggerer] });
                    }
                }
            }
        }
    if entered.is_empty() {
        return;
    }
    entered.retain(|(trigger, _)| actor_quest_trigger_is_in_sequence(world, *trigger));
    if entered.is_empty() {
        return;
    }
    let Some(mut events) = world.query_mut::<OnTriggerEnterEvent>() else {
        return;
    };
    for &(entity, triggerer) in entered.iter() {
        log::debug!("trigger {entity} emitted OnTriggerEnter for actor {triggerer}");
        if let Some(event) = events.get_mut(entity) {
            if !event.triggerers.contains(&triggerer) {
                event.triggerers.push(triggerer);
            }
        } else {
            events.insert(
                entity,
                OnTriggerEnterEvent {
                    triggerers: vec![triggerer],
                },
            );
        }
    }
}

/// The `GetStageDone(quest, stage)` wait a running scene phase's
/// completion condition expresses, if it is one *and* the scene that
/// authors it belongs to the quest it is waiting on.
///
/// #3954 — the same-quest requirement is the whole point. The gate
/// applied it (`scene.quest_form_id == advance.owning_quest.0` plus
/// `condition.param_1 == advance.owning_quest.0`); the router did not,
/// collecting `(param_1, param_2)` from *every* running scene's phase. A
/// scene owned by quest Q₀ waiting on `GetStageDone(Q, S)` therefore
/// routed Q's actor toward a trigger that Q's own between-scenes rule
/// then refused — the cart stalls with no diagnostic. Both sides now call
/// this, so the filter cannot be present on one side and absent on the
/// other.
pub fn scene_phase_awaited_stage(
    scene_quest: Option<u32>,
    condition: &byroredux_plugin::esm::records::condition::Condition,
) -> Option<(u32, u16)> {
    use byroredux_plugin::esm::records::condition::{ComparisonOp, ConditionValue};

    // Function 59 is `GetStageDone`; the wait is "== 1".
    if condition.function_index != 59 || condition.comparator != ComparisonOp::Eq {
        return None;
    }
    if !matches!(
        condition.comparand,
        ConditionValue::Literal(value) if (value - 1.0).abs() <= f32::EPSILON
    ) {
        return None;
    }
    // The scene must belong to the quest whose stage it waits on.
    if scene_quest != Some(condition.param_1) {
        return None;
    }
    Some((condition.param_1, condition.param_2 as u16))
}

/// Is `candidate` eligible to be the next BaseForm-gated advance for
/// `quest` between scenes?
///
/// #3954 — extracted so the router's target selection and the gate's
/// `next_ready` share one predicate. They had drifted in a second way:
/// the router additionally required a resolvable trigger center inside
/// this filter, so a centerless lowest-stage trigger dropped out of the
/// router's `min` and it routed to the next-lowest — which the gate then
/// refused, because *its* `min` still returned the centerless one. The
/// center is a routing concern (you cannot walk toward a place with no
/// position) and is now applied *after* the stage is chosen, never as
/// part of choosing it.
pub fn base_form_advance_is_eligible(
    candidate: &crate::papyrus_demo::quest_advance::QuestAdvanceOnActivate,
    quest: crate::quest_stages::QuestFormId,
    current_stage: u16,
    stages: &crate::quest_stages::QuestStageState,
) -> bool {
    candidate.owning_quest == quest
        && matches!(
            candidate.activator_gate,
            crate::papyrus_demo::quest_advance::ActivatorGate::BaseForm(_)
        )
        && candidate.target_stage >= current_stage
        && !stages.get_stage_done(candidate.owning_quest, candidate.target_stage)
}

/// Prevent already-occupied actor triggers from skipping ahead of the scene
/// that authors their ordering. During a scene, only stages up to the current
/// phase's explicit `GetStageDone` wait may fire. Between scenes, only the
/// lowest ready stage at or above the quest's current stage may fire.
fn actor_quest_trigger_is_in_sequence(world: &World, trigger: EntityId) -> bool {
    let Some(advances) =
        world.query::<crate::papyrus_demo::quest_advance::QuestAdvanceOnActivate>()
    else {
        return true;
    };
    let Some(advance) = advances.get(trigger) else {
        return true;
    };
    if !matches!(
        advance.activator_gate,
        crate::papyrus_demo::quest_advance::ActivatorGate::BaseForm(_)
    ) {
        return true;
    }
    let Some(players) = world.query::<crate::ScenePlayer>() else {
        return true;
    };
    // #3580 — this scope exists so the `SceneRegistry` guard is DROPPED
    // before the `QuestStageState` acquisition below. Holding it across that
    // read recorded `SceneRegistry -> QuestStageState`, which closed a cycle
    // against the opposite edge the trigger scan records
    // (`QuestStageState -> SceneRegistry`, via `condition::evaluate`'s
    // `IsSceneActionComplete` arm). Nothing here needs the registry after the
    // loop — only the three summary values it produces.
    let (has_running_scene, has_finished_scene, awaited_stages) = {
        let Some(registry) = world.try_resource::<crate::SceneRegistry>() else {
            return true;
        };

        let mut has_running_scene = false;
        let mut has_finished_scene = false;
        let mut awaited_stages = Vec::new();
        for (_, player) in players.iter() {
            let Some(scene) = registry.definition(player.scene_form_id) else {
                continue;
            };
            if scene.quest_form_id != Some(advance.owning_quest.0) {
                continue;
            }
            if player.is_running() {
                has_running_scene = true;
                if let Some(phase) = scene.phases.get(player.current_phase as usize) {
                    // #3954 — shared with the router; see
                    // `scene_phase_awaited_stage`.
                    awaited_stages.extend(phase.completion_conditions.iter().filter_map(
                        |condition| {
                            scene_phase_awaited_stage(scene.quest_form_id, condition)
                                .filter(|(quest, _)| *quest == advance.owning_quest.0)
                                .map(|(_, stage)| stage)
                        },
                    ));
                }
            } else if player.state == crate::ScenePlaybackState::Finished {
                has_finished_scene = true;
            }
        }
        (has_running_scene, has_finished_scene, awaited_stages)
    };
    if has_running_scene {
        let allowed = awaited_stages
            .into_iter()
            .any(|stage| advance.target_stage <= stage);
        if !allowed {
            log::debug!(
                "actor trigger {trigger} target {} held for its owning scene phase",
                advance.target_stage
            );
        }
        return allowed;
    }
    if !has_finished_scene {
        return true;
    }

    let Some(stages) = world.try_resource::<crate::quest_stages::QuestStageState>() else {
        return true;
    };
    let current_stage = stages.get_stage(advance.owning_quest);
    let next_ready = advances
        .iter()
        // #3954 — shared with the router; see `base_form_advance_is_eligible`.
        .filter(|(_, candidate)| {
            base_form_advance_is_eligible(candidate, advance.owning_quest, current_stage, &stages)
        })
        .filter(|(entity, candidate)| {
            crate::condition::evaluate_modeled(
                &candidate.conditions,
                world,
                &crate::condition::ConditionContext::for_subject(*entity),
            )
        })
        .map(|(_, candidate)| candidate.target_stage)
        .min();
    let allowed = next_ready == Some(advance.target_stage);
    if !allowed {
        log::debug!(
            "actor trigger {trigger} target {} held between scenes; next ready={next_ready:?}",
            advance.target_stage
        );
    }
    allowed
}

/// The player's world-space translation, via its [`GlobalTransform`].
fn player_world_position(world: &World, player: EntityId) -> Option<Vec3> {
    let q = world.query::<GlobalTransform>()?;
    q.get(player).map(|gt| gt.translation)
}

#[cfg(test)]
mod tests {
    use crate::papyrus_demo::PapyrusPlayerEntity;

    /// #3954 — the router and the gate diverged on cross-quest waits.
    /// The gate filtered scenes to the owning quest; the router collected
    /// `(param_1, param_2)` from every running scene's phase. A scene of
    /// quest Q₀ waiting on `GetStageDone(Q, S)` therefore routed Q's
    /// actor toward a trigger that Q's own between-scenes rule refused —
    /// a silent stall. Both now call this recogniser, so the filter is
    /// structurally present on both sides.
    #[test]
    fn scene_phase_awaited_stage_rejects_a_cross_quest_wait() {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        const Q: u32 = 0x0001_0000;
        const Q_OTHER: u32 = 0x0002_0000;

        let wait_on_q = Condition {
            function_index: 59,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(1.0),
            param_1: Q,
            param_2: 40,
            ..Default::default()
        };

        // A scene owned by Q, waiting on Q's own stage: this is the case
        // both sides always agreed on.
        assert_eq!(
            scene_phase_awaited_stage(Some(Q), &wait_on_q),
            Some((Q, 40)),
            "a quest's own scene waiting on its own stage is a real wait"
        );

        // The divergent input: a scene owned by some *other* quest that
        // happens to wait on Q's stage. The router used to accept this.
        assert_eq!(
            scene_phase_awaited_stage(Some(Q_OTHER), &wait_on_q),
            None,
            "a cross-quest wait must be rejected — the gate never honoured \
             it, so the router must not route on it"
        );

        // A scene with no owning quest cannot express an in-sequence wait.
        assert_eq!(scene_phase_awaited_stage(None, &wait_on_q), None);

        // Non-GetStageDone conditions are not waits at all.
        let not_a_wait = Condition {
            function_index: 14,
            ..wait_on_q
        };
        assert_eq!(scene_phase_awaited_stage(Some(Q), &not_a_wait), None);

        // `GetStageDone(...) == 0` is a *forbid*, not a wait.
        let forbid = Condition {
            comparand: ConditionValue::Literal(0.0),
            ..wait_on_q
        };
        assert_eq!(scene_phase_awaited_stage(Some(Q), &forbid), None);
    }

    /// #3954 — the eligibility predicate the gate's `next_ready` and the
    /// router's target selection now share. The router used to fold a
    /// "has a resolvable center" test into this same filter, so a
    /// centerless lowest-stage trigger dropped out of its `min` while
    /// remaining in the gate's — the router routed to the next-lowest and
    /// the gate refused it. The center is deliberately *not* part of this
    /// predicate.
    #[test]
    fn base_form_eligibility_ignores_routing_concerns() {
        use crate::papyrus_demo::quest_advance::{ActivatorGate, QuestAdvanceOnActivate};
        use crate::quest_stages::{QuestFormId, QuestStageState};

        const Q: QuestFormId = QuestFormId(0x0001_0000);
        const OTHER: QuestFormId = QuestFormId(0x0002_0000);

        let advance =
            |quest: QuestFormId, stage: u16, gate: ActivatorGate| QuestAdvanceOnActivate {
                owning_quest: quest,
                conditions: Vec::new(),
                target_stage: stage,
                activator_gate: gate,
                disable_after_advance: false,
                disable_reference_after_advance: false,
                start_if_stopped: false,
            };
        let stages = QuestStageState::default();

        assert!(
            base_form_advance_is_eligible(
                &advance(Q, 30, ActivatorGate::BaseForm(0xB9E1D)),
                Q,
                10,
                &stages
            ),
            "a BaseForm advance of the right quest at or above the current \
             stage is eligible — with no reference to a trigger center"
        );
        assert!(
            !base_form_advance_is_eligible(
                &advance(OTHER, 30, ActivatorGate::BaseForm(0xB9E1D)),
                Q,
                10,
                &stages
            ),
            "another quest's advance is never eligible"
        );
        assert!(
            !base_form_advance_is_eligible(
                &advance(Q, 5, ActivatorGate::BaseForm(0xB9E1D)),
                Q,
                10,
                &stages
            ),
            "a stage below the quest's current stage is behind, not next"
        );
    }
    use super::*;

    /// CK *GetTriggerObjectCount*: the objects inside this volume, none for
    /// another.
    #[test]
    fn trigger_object_count_counts_the_volumes_occupants() {
        let mut world = World::new();
        world.insert_resource(TriggerOccupancyState::default());
        let (volume, other, a, b) = (world.spawn(), world.spawn(), world.spawn(), world.spawn());
        {
            let mut state = world.resource_mut::<TriggerOccupancyState>();
            state.inside.insert((volume, a));
            state.inside.insert((volume, b));
            state.inside.insert((other, a));
        }
        assert_eq!(trigger_object_count(&world, volume), 2);
        assert_eq!(trigger_object_count(&world, other), 1);
        assert_eq!(trigger_object_count(&world, a), 0);
    }
    use crate::events::OnTriggerEnterEvent;
    use byroredux_core::ecs::components::{GlobalTransform, Transform};
    use byroredux_core::ecs::world::World;

    /// Builds an already-primed volume (known outside on the previous
    /// tick) — the steady-state shape most tests below want. Tests
    /// exercising the fresh-spawn seeding behavior construct
    /// `TriggerVolume` directly with `occupant_inside: None`.
    fn axis_box(center: Vec3, half: Vec3) -> TriggerVolume {
        TriggerVolume {
            center,
            half_extents: half,
            rotation: Quat::IDENTITY,
            shape: TriggerShape::Box,
            occupant_inside: Some(false),
        }
    }

    #[test]
    fn aabb_contains_interior_and_rejects_exterior() {
        let v = axis_box(Vec3::ZERO, Vec3::new(2.0, 1.0, 3.0));
        assert!(v.contains(Vec3::ZERO));
        assert!(v.contains(Vec3::new(1.9, -0.9, 2.9)));
        assert!(v.contains(Vec3::new(2.0, 1.0, 3.0))); // on the face
        assert!(!v.contains(Vec3::new(2.1, 0.0, 0.0)));
        assert!(!v.contains(Vec3::new(0.0, 0.0, 3.5)));
    }

    #[test]
    fn obb_rotation_is_respected() {
        // A box rotated 45° about Y: a point that's outside the AABB on
        // the X axis but inside the rotated box must register inside, and
        // vice-versa.
        let rot = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        let v = TriggerVolume {
            center: Vec3::ZERO,
            half_extents: Vec3::new(1.0, 1.0, 1.0),
            rotation: rot,
            shape: TriggerShape::Box,
            occupant_inside: Some(false),
        };
        // Along the box-local X (rotated), a diagonal world point lands
        // inside; the same distance along world X is past the corner.
        let local_x_dir = rot * Vec3::X; // box's +X in world space
        assert!(v.contains(local_x_dir * 0.9));
        // World-space corner direction at the same radius is outside.
        assert!(!v.contains(Vec3::new(1.4, 0.0, 1.4)));
    }

    #[test]
    fn actor_sphere_contacts_box_even_when_root_point_misses() {
        let v = axis_box(Vec3::ZERO, Vec3::ONE);
        assert!(!v.contains(Vec3::new(1.5, 0.0, 0.0)));
        assert!(v.intersects_sphere(Vec3::new(1.5, 0.0, 0.0), 0.6));
        assert!(!v.intersects_sphere(Vec3::new(1.5, 0.0, 0.0), 0.4));
    }

    #[test]
    fn the_players_lower_capsule_contacts_a_thin_model_phantom() {
        let volume = axis_box(Vec3::new(0.0, 7.0, 0.0), Vec3::new(77.0, 7.0, 79.0));
        let (mut world, trigger, entered) = run_once(Vec3::new(-150.0, 64.0, 0.0), volume);
        assert!(!entered);
        let player = PapyrusPlayerEntity::get(&world).unwrap();
        let point_trigger = world.spawn();
        world.insert(point_trigger, volume);
        world.insert(trigger, ModelPhantomTrigger);
        world.insert(player, GlobalTransform::new(Vec3::new(0.0, 64.0, 0.0), Quat::IDENTITY, 1.0));

        detect_trigger_crossings(&world, Some((46.0, 18.0)));

        assert_eq!(world.get::<OnTriggerEnterEvent>(trigger).unwrap().triggerers, [player]);
        assert!(!world.has::<OnTriggerEnterEvent>(point_trigger));
    }

    #[test]
    fn sphere_contains_by_radius() {
        let v = TriggerVolume {
            center: Vec3::new(5.0, 0.0, 0.0),
            half_extents: Vec3::new(2.0, 0.0, 0.0), // radius 2
            rotation: Quat::IDENTITY,
            shape: TriggerShape::Sphere,
            occupant_inside: Some(false),
        };
        assert!(v.contains(Vec3::new(5.0, 1.9, 0.0)));
        assert!(!v.contains(Vec3::new(5.0, 2.1, 0.0)));
    }

    /// #5992 — `GetTriggerObjectCount` counts every object inside, the player
    /// included (their occupancy lives on the volume's edge state, not in the
    /// actor pairs), and an occupant that vanishes is not counted forever: with
    /// no candidate left the stale pairs are forgotten.
    #[test]
    fn trigger_object_count_includes_the_player_and_forgets_vanished_occupants() {
        let mut world = World::new();
        crate::register(&mut world);
        let player = world.spawn();
        world.insert(player, Transform::from_translation(Vec3::ZERO));
        world.insert(player, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert_resource(PapyrusPlayerEntity(player));
        let volume = world.spawn();
        world.insert(volume, axis_box(Vec3::ZERO, Vec3::splat(1.0)));
        // The occupancy pass saw a (since despawned) actor inside last frame.
        let ghost = world.spawn();
        world.resource_mut::<TriggerOccupancyState>().inside.insert((volume, ghost));
        world.resource_mut::<TriggerOccupancyState>().observed_actors.insert(ghost);

        trigger_detection_system(&world);
        assert_eq!(
            trigger_object_count(&world, volume),
            1,
            "the player standing in the volume counts, the vanished actor does not"
        );
        assert!(world.resource::<TriggerOccupancyState>().inside.is_empty());
    }

    /// Build a world with a player at `player_pos` and one box trigger,
    /// run the detection system once, and report whether an enter fired.
    fn run_once(player_pos: Vec3, vol: TriggerVolume) -> (World, EntityId, bool) {
        let mut world = World::new();
        crate::register(&mut world);
        let player = world.spawn();
        world.insert(player, Transform::from_translation(player_pos));
        world.insert(
            player,
            GlobalTransform::new(player_pos, Quat::IDENTITY, 1.0),
        );
        world.insert_resource(PapyrusPlayerEntity(player));
        let trigger = world.spawn();
        world.insert(trigger, vol);

        trigger_detection_system(&world);
        let fired = world.has::<OnTriggerEnterEvent>(trigger);
        (world, trigger, fired)
    }

    #[test]
    fn emits_event_when_player_inside() {
        let (world, trigger, fired) = run_once(Vec3::ZERO, axis_box(Vec3::ZERO, Vec3::splat(1.0)));
        assert!(fired, "player inside an unoccupied volume must emit enter");
        let ev = world.get::<OnTriggerEnterEvent>(trigger).unwrap();
        assert_eq!(
            ev.triggerers,
            vec![world.resource::<PapyrusPlayerEntity>().0]
        );
    }

    #[test]
    fn no_event_when_player_outside() {
        let (_w, _t, fired) = run_once(
            Vec3::new(10.0, 0.0, 0.0),
            axis_box(Vec3::ZERO, Vec3::splat(1.0)),
        );
        assert!(!fired, "player outside the volume must not emit");
    }

    #[test]
    fn edge_triggered_not_level_triggered() {
        // Steady state: the volume was already known-occupied on the
        // previous tick (not a fresh spawn — see the None-sentinel tests
        // below for that case) and the player is still inside: no re-fire.
        let mut vol = axis_box(Vec3::ZERO, Vec3::splat(1.0));
        vol.occupant_inside = Some(true);
        let (_w, _t, fired) = run_once(Vec3::ZERO, vol);
        assert!(
            !fired,
            "a volume already occupied must not re-fire while still inside",
        );
    }

    /// SCR-D6-NEW-02 / #1817 — a freshly-spawned volume (`occupant_inside:
    /// None`, exactly what the cell loader's `trigger_volume_from_primitive`
    /// produces) with the player already standing inside must NOT fire on
    /// its very first detection tick — that first tick only seeds the
    /// state. This is the actual load-already-inside bug: pre-fix, spawning
    /// with a bare `false` made this indistinguishable from "known outside,
    /// player just crossed in," firing a spurious enter.
    #[test]
    fn fresh_spawn_seeds_silently_even_when_player_already_inside() {
        let vol = TriggerVolume {
            center: Vec3::ZERO,
            half_extents: Vec3::splat(1.0),
            rotation: Quat::IDENTITY,
            shape: TriggerShape::Box,
            occupant_inside: None,
        };
        let (_w, _t, fired) = run_once(Vec3::ZERO, vol);
        assert!(
            !fired,
            "a volume's first-ever detection tick must seed occupant_inside, \
             not fire — a player loading already inside a trigger volume \
             must not see a spurious OnTriggerEnter (#1817)"
        );
    }

    /// Counterpart: a freshly-spawned volume with the player OUTSIDE also
    /// doesn't fire on the seed tick (nothing surprising there), but the
    /// subsequent genuine crossing still fires normally — the seed doesn't
    /// permanently wedge the volume into a non-firing state.
    #[test]
    fn fresh_spawn_still_fires_on_a_later_genuine_crossing() {
        let mut world = World::new();
        crate::register(&mut world);
        let player = world.spawn();
        let outside = Vec3::new(10.0, 0.0, 0.0);
        world.insert(player, Transform::from_translation(outside));
        world.insert(player, GlobalTransform::new(outside, Quat::IDENTITY, 1.0));
        world.insert_resource(PapyrusPlayerEntity(player));
        let trigger = world.spawn();
        world.insert(
            trigger,
            TriggerVolume {
                center: Vec3::ZERO,
                half_extents: Vec3::splat(1.0),
                rotation: Quat::IDENTITY,
                shape: TriggerShape::Box,
                occupant_inside: None,
            },
        );

        // Seed tick — player outside, nothing fires.
        trigger_detection_system(&world);
        assert!(!world.has::<OnTriggerEnterEvent>(trigger));

        // Genuine crossing — must fire.
        {
            let mut q = world.query_mut::<GlobalTransform>().unwrap();
            q.get_mut(player).unwrap().translation = Vec3::ZERO;
        }
        trigger_detection_system(&world);
        assert!(
            world.has::<OnTriggerEnterEvent>(trigger),
            "a later genuine crossing must still fire after the seed tick"
        );
    }

    /// The exit half: a player known to be inside a volume who steps out raises
    /// `OnTriggerLeaveEvent` on it, and `trigger_occupants` follows the state.
    #[test]
    fn the_player_stepping_out_emits_a_leave_and_stops_being_an_occupant() {
        let mut vol = axis_box(Vec3::ZERO, Vec3::splat(1.0));
        vol.occupant_inside = Some(true);
        let (world, trigger, fired) = run_once(Vec3::new(10.0, 0.0, 0.0), vol);
        let player = world.resource::<PapyrusPlayerEntity>().0;
        assert!(!fired, "leaving is not an enter");
        assert_eq!(world.get::<crate::OnTriggerLeaveEvent>(trigger).unwrap().triggerers, vec![player]);
        assert!(trigger_occupants(&world, trigger).is_empty());

        // Still inside: no leave, and the player is an occupant.
        let mut vol = axis_box(Vec3::ZERO, Vec3::splat(1.0));
        vol.occupant_inside = Some(true);
        let (world, trigger, _) = run_once(Vec3::ZERO, vol);
        assert!(!world.has::<crate::OnTriggerLeaveEvent>(trigger));
        assert_eq!(trigger_occupants(&world, trigger), vec![world.resource::<PapyrusPlayerEntity>().0]);
    }

    /// A tracked actor that walks out of a volume it was inside leaves; one that
    /// is despawned (no longer tracked) does not.
    #[test]
    fn a_tracked_actor_leaving_emits_a_leave_but_a_despawn_does_not() {
        let mut world = World::new();
        crate::register(&mut world);
        let player = world.spawn();
        let far = Vec3::new(50.0, 0.0, 0.0);
        world.insert(player, GlobalTransform::new(far, Quat::IDENTITY, 1.0));
        world.insert_resource(PapyrusPlayerEntity(player));
        let candidate = || crate::scene::SceneAliasCandidate {
            reference_form_id: 0x100,
            base_form_id: 0x1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        };
        let (walker, vanisher) = (world.spawn(), world.spawn());
        for actor in [walker, vanisher] {
            world.insert(actor, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
            world.insert(actor, candidate());
        }
        let trigger = world.spawn();
        world.insert(trigger, axis_box(Vec3::ZERO, Vec3::splat(1.0)));

        trigger_detection_system(&world); // observed inside
        assert_eq!(trigger_occupants(&world, trigger).len(), 2);
        {
            let mut transforms = world.query_mut::<GlobalTransform>().unwrap();
            transforms.get_mut(walker).unwrap().translation = Vec3::new(10.0, 0.0, 0.0);
        }
        world.remove::<crate::scene::SceneAliasCandidate>(vanisher);
        trigger_detection_system(&world);
        assert_eq!(world.get::<crate::OnTriggerLeaveEvent>(trigger).unwrap().triggerers, vec![walker]);
        assert!(trigger_occupants(&world, trigger).is_empty());
    }

    #[test]
    fn quest_actor_crossing_emits_triggerer_identity() {
        let mut world = World::new();
        crate::register(&mut world);
        let outside = Vec3::new(10.0, 0.0, 0.0);
        let player = world.spawn();
        world.insert(player, GlobalTransform::new(outside, Quat::IDENTITY, 1.0));
        world.insert_resource(PapyrusPlayerEntity(player));

        let actor = world.spawn();
        world.insert(actor, GlobalTransform::new(outside, Quat::IDENTITY, 1.0));
        world.insert(
            actor,
            crate::scene::SceneAliasCandidate {
                reference_form_id: 0x100,
                base_form_id: 0x654E5,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        );
        let trigger = world.spawn();
        world.insert(
            trigger,
            TriggerVolume {
                center: Vec3::ZERO,
                half_extents: Vec3::splat(1.0),
                rotation: Quat::IDENTITY,
                shape: TriggerShape::Box,
                occupant_inside: None,
            },
        );

        trigger_detection_system(&world); // silently seed both occupants
        world
            .query_mut::<GlobalTransform>()
            .unwrap()
            .get_mut(actor)
            .unwrap()
            .translation = Vec3::ZERO;
        trigger_detection_system(&world);

        assert_eq!(
            world
                .get::<OnTriggerEnterEvent>(trigger)
                .expect("NPC crossing event")
                .triggerers,
            vec![actor]
        );
    }

    #[test]
    fn freshly_streamed_trigger_emits_for_tethered_horse_already_inside() {
        let mut world = World::new();
        crate::register(&mut world);
        let outside = Vec3::new(10.0, 0.0, 0.0);
        let player = world.spawn();
        world.insert(player, GlobalTransform::new(outside, Quat::IDENTITY, 1.0));
        world.insert_resource(PapyrusPlayerEntity(player));

        let horse = world.spawn();
        world.insert(horse, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(
            horse,
            crate::scene::SceneAliasCandidate {
                reference_form_id: 0x100,
                base_form_id: 0x654E5,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        );
        let cart = world.spawn();
        world.insert(
            cart,
            crate::HorseTetherState {
                horse,
                horse_local_translation: Vec3::ZERO,
                horse_local_rotation: Quat::IDENTITY,
                route_target_form_id: None,
            },
        );
        let trigger = world.spawn();
        world.insert(
            trigger,
            TriggerVolume {
                center: Vec3::ZERO,
                half_extents: Vec3::splat(1.0),
                rotation: Quat::IDENTITY,
                shape: TriggerShape::Box,
                occupant_inside: None,
            },
        );

        trigger_detection_system(&world);

        assert_eq!(
            world
                .get::<OnTriggerEnterEvent>(trigger)
                .expect("streamed tethered-horse entry")
                .triggerers,
            vec![horse]
        );
    }

    #[test]
    fn tethered_horse_inside_reemits_when_quest_prerequisite_becomes_ready() {
        use crate::papyrus_demo::quest_advance::{ActivatorGate, QuestAdvanceOnActivate};
        use crate::quest_stages::{QuestFormId, QuestStageState};
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};

        let mut world = World::new();
        crate::register(&mut world);
        world.insert_resource(QuestStageState::default());
        let player = world.spawn();
        world.insert(
            player,
            GlobalTransform::new(Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
        );
        world.insert_resource(PapyrusPlayerEntity(player));

        let horse = world.spawn();
        world.insert(horse, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(
            horse,
            crate::scene::SceneAliasCandidate {
                reference_form_id: 0x100,
                base_form_id: 0xB9E1D,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        );
        let cart = world.spawn();
        world.insert(
            cart,
            crate::HorseTetherState {
                horse,
                horse_local_translation: Vec3::ZERO,
                horse_local_rotation: Quat::IDENTITY,
                route_target_form_id: None,
            },
        );
        let trigger = world.spawn();
        world.insert(
            trigger,
            TriggerVolume {
                center: Vec3::ZERO,
                half_extents: Vec3::splat(1.0),
                rotation: Quat::IDENTITY,
                shape: TriggerShape::Box,
                occupant_inside: None,
            },
        );
        let quest = QuestFormId(0x3372B);
        world.insert(
            trigger,
            QuestAdvanceOnActivate {
                owning_quest: quest,
                conditions: vec![Condition {
                    function_index: 59,
                    comparator: ComparisonOp::Eq,
                    comparand: ConditionValue::Literal(1.0),
                    param_1: quest.0,
                    param_2: 20,
                    ..Default::default()
                }],
                target_stage: 30,
                activator_gate: ActivatorGate::BaseForm(0xB9E1D),
                disable_after_advance: true,
                disable_reference_after_advance: false,
                start_if_stopped: false,
            },
        );

        // #7471 — the VM native `GetTriggerObjectCount` reads the occupancy while the quest write guards are held.
        // Recording that order makes the lock-order detector fail a pass that reads quest state under its occupancy.
        {
            let _stages = world.resource_mut::<QuestStageState>();
            crate::trigger_object_count(&world, trigger);
        }
        trigger_detection_system(&world);
        world.remove::<OnTriggerEnterEvent>(trigger);
        assert!(world.get::<OnTriggerEnterEvent>(trigger).is_none());
        assert_eq!(crate::trigger_object_count(&world, trigger), 1, "the pass hands its occupancy back");

        world.resource_mut::<QuestStageState>().set_stage(quest, 20);
        trigger_detection_system(&world);

        assert_eq!(
            world
                .get::<OnTriggerEnterEvent>(trigger)
                .expect("late-ready tethered-horse entry")
                .triggerers,
            vec![horse]
        );
    }

    #[test]
    fn preserves_all_actors_entering_one_volume_in_the_same_frame() {
        let mut world = World::new();
        crate::register(&mut world);
        let outside = Vec3::new(10.0, 0.0, 0.0);
        let player = world.spawn();
        world.insert(player, GlobalTransform::new(outside, Quat::IDENTITY, 1.0));
        world.insert_resource(PapyrusPlayerEntity(player));

        let actors: Vec<_> = (0..2)
            .map(|index| {
                let actor = world.spawn();
                world.insert(actor, GlobalTransform::new(outside, Quat::IDENTITY, 1.0));
                world.insert(
                    actor,
                    crate::scene::SceneAliasCandidate {
                        reference_form_id: 0x100 + index,
                        base_form_id: 0x200 + index,
                        linked_refs: Vec::new(),
                        location_ref_types: Vec::new(),
                    },
                );
                actor
            })
            .collect();
        let trigger = world.spawn();
        world.insert(
            trigger,
            TriggerVolume {
                center: Vec3::ZERO,
                half_extents: Vec3::splat(1.0),
                rotation: Quat::IDENTITY,
                shape: TriggerShape::Box,
                occupant_inside: None,
            },
        );
        trigger_detection_system(&world);
        for actor in &actors {
            world
                .query_mut::<GlobalTransform>()
                .unwrap()
                .get_mut(*actor)
                .unwrap()
                .translation = Vec3::ZERO;
        }

        trigger_detection_system(&world);

        let event = world.get::<OnTriggerEnterEvent>(trigger).unwrap();
        assert_eq!(event.triggerers.len(), 2);
        assert!(actors.iter().all(|actor| event.triggerers.contains(actor)));
    }

    #[test]
    fn actor_triggers_follow_scene_phase_and_between_scene_stage_order() {
        use crate::papyrus_demo::quest_advance::{ActivatorGate, QuestAdvanceOnActivate};
        use crate::quest_stages::{QuestFormId, QuestStageState};
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        use byroredux_plugin::esm::records::{ScenRecord, ScenePhase};

        let mut world = World::new();
        crate::register(&mut world);
        let quest = QuestFormId(0x3372B);
        world.insert_resource(QuestStageState::default());
        crate::install_scene_records(
            &mut world,
            [ScenRecord {
                form_id: 0xBECD4,
                quest_form_id: Some(quest.0),
                phases: vec![
                    ScenePhase::default(),
                    ScenePhase {
                        completion_conditions: vec![Condition {
                            function_index: 59,
                            comparator: ComparisonOp::Eq,
                            comparand: ConditionValue::Literal(1.0),
                            param_1: quest.0,
                            param_2: 37,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
        );
        let scene = world
            .resource::<crate::SceneRegistry>()
            .scene_entity(0xBECD4)
            .unwrap();
        world.get_mut::<crate::ScenePlayer>(scene).unwrap().state =
            crate::ScenePlaybackState::Finished;
        let trigger_32 = world.spawn();
        let trigger_37 = world.spawn();
        for (trigger, target_stage) in [(trigger_32, 32), (trigger_37, 37)] {
            world.insert(
                trigger,
                QuestAdvanceOnActivate {
                    owning_quest: quest,
                    conditions: Vec::new(),
                    target_stage,
                    activator_gate: ActivatorGate::BaseForm(0xB9E1D),
                    disable_after_advance: true,
                    disable_reference_after_advance: false,
                    start_if_stopped: false,
                },
            );
        }
        {
            let mut stages = world.resource_mut::<QuestStageState>();
            stages.start_quest(quest, Some(0));
            stages.set_stage(quest, 26);
        }

        assert!(actor_quest_trigger_is_in_sequence(&world, trigger_32));
        assert!(!actor_quest_trigger_is_in_sequence(&world, trigger_37));

        {
            let player = world.get_mut::<crate::ScenePlayer>(scene).unwrap();
            player.state = crate::ScenePlaybackState::Playing;
            player.current_phase = 0;
        }
        assert!(!actor_quest_trigger_is_in_sequence(&world, trigger_37));
        world
            .get_mut::<crate::ScenePlayer>(scene)
            .unwrap()
            .current_phase = 1;
        assert!(actor_quest_trigger_is_in_sequence(&world, trigger_37));
    }

    #[test]
    fn re_entry_fires_again() {
        // Inside → emits and sets occupied; stays inside → silent; moves
        // out → clears; comes back → fires again.
        let mut world = World::new();
        crate::register(&mut world);
        let player = world.spawn();
        world.insert(player, Transform::from_translation(Vec3::ZERO));
        world.insert(
            player,
            GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0),
        );
        world.insert_resource(PapyrusPlayerEntity(player));
        let trigger = world.spawn();
        world.insert(trigger, axis_box(Vec3::ZERO, Vec3::splat(1.0)));

        let move_player = |world: &World, p: Vec3| {
            let mut q = world.query_mut::<GlobalTransform>().unwrap();
            q.get_mut(player).unwrap().translation = p;
        };
        let clear_event = |world: &World| {
            if world.has::<OnTriggerEnterEvent>(trigger) {
                world
                    .query_mut::<OnTriggerEnterEvent>()
                    .unwrap()
                    .remove(trigger);
            }
        };

        // Frame 1 — inside: fires.
        trigger_detection_system(&world);
        assert!(world.has::<OnTriggerEnterEvent>(trigger));
        clear_event(&world);

        // Frame 2 — still inside: no re-fire.
        trigger_detection_system(&world);
        assert!(!world.has::<OnTriggerEnterEvent>(trigger));

        // Frame 3 — moved out: no fire, occupancy clears.
        move_player(&world, Vec3::new(10.0, 0.0, 0.0));
        trigger_detection_system(&world);
        assert!(!world.has::<OnTriggerEnterEvent>(trigger));

        // Frame 4 — back inside: fires again.
        move_player(&world, Vec3::ZERO);
        trigger_detection_system(&world);
        assert!(world.has::<OnTriggerEnterEvent>(trigger));
    }
}
