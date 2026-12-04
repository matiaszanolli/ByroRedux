//! Escort procedure (M42.6) — the fourth AI-package runtime to drive NPC
//! locomotion, reusing `wander_system`/`travel_system`/`follow_system`'s
//! straight-line walk primitive via `super::locomotion::step_toward`.
//! **Live by default since M42.10** (kill-switch:
//! `BYRO_NO_AI_LOCOMOTION=1`; see `boot/schedule/post_update.rs`).
//!
//! Escort is the first M42 procedure that needs no new sub-record decode
//! work — it combines two pieces already parsed for prior procedures:
//! `PTDT` (who to collect, from Follow, M42.5) and `PLDT` (where to lead
//! them, from Travel, M42.4). The runtime is two phases sharing the same
//! locomotion primitive:
//!
//! 1. **Collect** — close to the PTDT target's *live* position (re-read
//!    every tick, exactly like `follow_system`) until within
//!    [`ESCORT_COLLECT_DISTANCE`].
//! 2. **Lead** — resolve the PLDT destination after the shared retry window
//!    for a missing `NearReference`, then use the same hash-pick fallback
//!    as `travel_system` if it remains unavailable. Walk there, tagging
//!    [`Escorted`] on arrival — a terminal marker mirroring
//!    [`super::travel::Traveled`].
//!
//! ## No target to collect
//!
//! Escort starts leading immediately when the package authors no collect target.
//! An authored reference is retried while it is missing, including after
//! streaming evicts its former entity.
//!
//! ## v0 scope (mirrors `wander.rs`/`travel.rs`/`follow.rs`'s documented
//! approximations)
//!
//! - **Single-tile pathing in both phases** (EX-16 item 3 Phase 4,
//!   `docs/engine/navmesh-pathfinding.md`) — the lead phase reuses
//!   `travel_system`'s frozen-goal `crate::components::NavPath` caching
//!   exactly (`0.0` repath threshold); the collect phase reuses
//!   `follow_system`'s live-goal caching exactly
//!   ([`ESCORT_COLLECT_REPATH_THRESHOLD`] — #5587 made it the imported
//!   `follow.rs::FOLLOW_REPATH_THRESHOLD` rather than a same-valued
//!   second declaration; `ESCORT_COLLECT_DISTANCE` stays its own
//!   constant because it genuinely differs from
//!   `FOLLOW_DEFAULT_DISTANCE`). One `NavPath` per
//!   actor serves both phases in sequence — the collect→lead transition
//!   naturally invalidates it (the destination is a different goal than
//!   the collect target's last position), no special-casing needed.
//! - **No animation.** `AnimationPlayer` is untouched.
//! - **Package re-evaluation is per in-game minute, not per frame.** Same
//!   cadence as every other procedure here — see `systems::travel`.
//! - **Collect waits for the authored reference.** If it has yet to spawn or
//!   later streams out, the collect phase retries on the shared Follow clock.
//! - **Destination is frozen once resolved**, exactly like
//!   `TravelState::destination` — if the resolved/picked destination
//!   later becomes stale (e.g. a `NearReference` target moves), Escort
//!   does not re-track it, unlike the collect phase's live tracking.
//! - **No `PTD2`.** Two-target Escort variants aren't decoded (see
//!   `ai.rs`'s `PackRecord::target` doc) — v0 only ever escorts one actor.
//! - **One settle tick on the collect→lead transition.** The tick an
//!   actor is deemed "collected" is the same tick the destination is
//!   resolved and the first lead-phase step is taken (mirrors
//!   `travel_system` moving on the very tick it resolves) — there's no
//!   extra idle tick in between.

use super::locomotion::{LOCOMOTION_ARRIVAL_EPSILON, step_along_waypoints_detailed};
use super::navmesh_path::resolve_cached_waypoints;
use super::travel::{
    defer_unresolved_reference, resolve_destination as resolve_travel_destination,
};
use crate::components::NavPath;
use byroredux_core::ecs::components::{
    EscortBehavior, EscortState, Escorted, Transform,
};
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::{Quat, Vec3};
use std::collections::{HashMap, VecDeque};

/// Distance (world units) within which the target is considered
/// "collected" — the collect phase ends and the lead phase begins.
///
/// Engine **fallback** only, same scale as
/// `follow.rs::FOLLOW_DEFAULT_DISTANCE`. `EscortBehavior::collect_distance`
/// wins whenever the package authored one, which on vanilla FNV is every
/// Escort package there is (#3332) — this constant is reached only by
/// content that authors neither `PKE2` nor a non-zero
/// `PTDT.count_or_distance`.
const ESCORT_COLLECT_DISTANCE: f32 = 128.0;

/// Fallback pick radius (world units) around an actor's current position,
/// used when `EscortBehavior.destination_radius` is `None` (no PLDT /
/// radius 0) *and* `destination_form_id` doesn't resolve. Same scale as
/// `travel.rs::TRAVEL_DEFAULT_RADIUS`.
/// The value itself is the one shared fact
/// `locomotion::AI_PACKAGE_DEFAULT_RADIUS` (#5587).
const ESCORT_DEFAULT_RADIUS: f32 = super::locomotion::AI_PACKAGE_DEFAULT_RADIUS;

/// Collect-phase repath threshold (EX-16 item 3 Phase 4) — #5587: the
/// same fact as `follow.rs::FOLLOW_REPATH_THRESHOLD`, imported rather
/// than re-declared, so a retune of one moves both.
use super::follow::FOLLOW_REPATH_THRESHOLD as ESCORT_COLLECT_REPATH_THRESHOLD;

/// Resolve (or pick) the lead-phase destination — delegates to
/// `travel_system::resolve_destination` (M42.7 extracted it to primitive
/// fields for exactly this kind of second consumer): `NearReference`-type
/// PLDT FormID first, hash-picked point within radius as the fallback.
fn resolve_destination(world: &World, behavior: &EscortBehavior, home: Vec3) -> Vec3 {
    resolve_travel_destination(
        world,
        behavior.destination_form_id,
        behavior.destination_radius.unwrap_or(ESCORT_DEFAULT_RADIUS),
        behavior.form_id,
        home,
    )
}

/// Which phase a staged [`EscortPending`] move belongs to — determines how
/// Pass 1b (which has `PhysicsWorld` available) finishes the decision.
enum EscortPendingKind {
    /// Walking toward a frozen destination — either already leading, or
    /// transitioning into the lead phase this very tick. `new_state` is
    /// `Some` only on the transition tick (Pass 2 must persist the newly
    /// resolved `EscortState`); `None` while already leading with
    /// unchanged state. Pass 1b checks arrival against `destination`.
    Lead {
        destination: Vec3,
        new_state: Option<EscortState>,
    },
    /// Still collecting: walking toward the target's live position.
    /// `new_state` is `Some` only on this actor's first tick with
    /// `EscortState` at all. Never "arrived" (only the lead phase tags
    /// [`Escorted`]).
    Collect { new_state: Option<EscortState> },
}

/// One actor's staged move input, collected in Pass 1a — before
/// `PhysicsWorld` is acquired in Pass 1b (#2134: `PhysicsWorld` must never
/// be live at the same time as a `GlobalTransform` read; both the collect
/// target's live position and `resolve_destination`'s `NearReference`
/// lookup read `GlobalTransform`).
struct EscortPending {
    entity: EntityId,
    /// Authored stride speed (M42.11 `WalkSpeed`), engine default when
    /// absent.
    speed: f32,
    current: Vec3,
    rotation: Quat,
    /// The raw (un-Y-adjusted) point this tick is walking toward —
    /// `step_along_waypoints_detailed` projects it onto the XZ plane itself, same
    /// as `travel_system`/`guard_system`'s usage.
    goal: Vec3,
    /// Resident-tile waypoints toward `goal` (EX-16 item 3 Phase 4).
    waypoints: VecDeque<Vec3>,
    /// The walk's pathgrid switch, resolved with `waypoints` and advanced by this tick's step.
    grid: crate::components::GridWalk,
    /// The goal to persist into `NavPath` alongside `waypoints` —
    /// `resolve_cached_waypoints`'s *effective* goal, not necessarily
    /// `goal` itself. Identical to `goal` for the Lead phase (frozen,
    /// `0.0` threshold); may differ for the Collect phase (live target,
    /// real threshold) — see `follow_system`'s doc for why conflating
    /// the two there would silently defeat the threshold.
    effective_goal: Vec3,
    kind: EscortPendingKind,
}

/// One actor's computed movement/state update for this tick, applied in
/// Pass 2 after all Pass-1 reads have dropped (mirrors
/// `wander_system`/`travel_system`/`follow_system`'s two-pass structure).
struct EscortDecision {
    entity: EntityId,
    translation: Vec3,
    rotation: Option<Quat>,
    /// `Some` when `EscortState` needs to change this tick (first sight,
    /// or the collect→lead transition); `None` when the existing state
    /// already matches (e.g. mid-collect with a previously-resolved
    /// target, or mid-lead with a frozen destination).
    state: Option<EscortState>,
    /// True when this tick's lead-phase move reached the destination.
    arrived: bool,
    /// The updated `NavPath` cache to write in Pass 2 — `None` once
    /// `arrived` (nothing left to cache), `Some` otherwise (mirrors
    /// `TravelDecision`/`FollowDecision`'s identical contract).
    nav_path: Option<NavPath>,
}

impl super::navmesh_path::WalkDecision for EscortDecision {
    fn entity(&self) -> EntityId {
        self.entity
    }
    fn movement(&self) -> Option<(Vec3, Option<Quat>)> {
        Some((self.translation, self.rotation))
    }
    fn take_nav_path(&mut self) -> Option<NavPath> {
        self.nav_path.take()
    }
}

/// Reusable per-frame scratch for [`escort_system_inner`] — captured by
/// [`make_escort_system`] so the `decisions` backing allocation survives
/// across frames instead of being re-declared `Vec::new()` every tick
/// (#2033 / PERF-D1-2026-07-16-01), mirroring `animation_system`'s
/// `AnimScratch` (#1372).
#[derive(Default)]
struct EscortScratch {
    pending: Vec<EscortPending>,
    decisions: Vec<EscortDecision>,
    destination_retry: HashMap<EntityId, f32>,
    collect_retry: HashMap<EntityId, f32>,
}

/// Drive the two-phase collect-then-lead locomotion for every
/// [`EscortBehavior`] actor not yet [`Escorted`]. Registered
/// `add_exclusive(Stage::PostUpdate, …)`, same stage/slot family as
/// `wander_system`/`travel_system`/`follow_system` — NPC placement roots
/// are propagation roots (no `Parent`), so `Transform` == world position
/// for them; both the collect target and the resolved destination
/// reference may be any REFR, so their positions are read via
/// `GlobalTransform`.
fn escort_system_inner(world: &World, dt: f32, scratch: &mut EscortScratch) {
    let Some(behavior_q) = world.query::<EscortBehavior>() else {
        scratch.destination_retry.clear();
        scratch.collect_retry.clear();
        return;
    };
    scratch
        .destination_retry
        .retain(|entity, _| behavior_q.contains(*entity));
    scratch
        .collect_retry
        .retain(|entity, _| behavior_q.contains(*entity));

    // ── Pass 1a: resolve targets/destinations (reads only). Both the
    // collect target's live position and `resolve_destination`'s
    // `NearReference` lookup read `GlobalTransform`, so `PhysicsWorld` is
    // NOT acquired in this scope (#2134). ──
    scratch.pending.clear();
    // #3256 — stamped onto every NavPath this system writes and compared on
    // every cache hit, so a NAVM tile streaming in (or out) invalidates cached
    // paths that goal distance alone would keep forever. Read once at function
    // scope: the resolve pass and the apply pass below are separate blocks and
    // must agree, and nothing can bump the counter between them (cell load /
    // unload runs in a different scheduler stage).
    let residency_generation = crate::components::navmesh_residency_generation(world);
    {
        let Some(transform_q) = world.query::<Transform>() else {
            return;
        };
        let escorted_q = world.query::<Escorted>();
        let state_q = world.query::<EscortState>();
        let tile_q = super::navmesh_path::NavGraphs::of(world);
        let nav_path_q = world.query::<NavPath>();
        let walk_speed_q = world.query::<crate::components::WalkSpeed>();

        for (entity, behavior) in behavior_q.iter() {
            if escorted_q.as_ref().is_some_and(|q| q.contains(entity)) {
                continue; // already arrived (one-shot guard)
            }
            let Some(transform) = transform_q.get(entity) else {
                continue;
            };
            let speed = crate::components::WalkSpeed::or_default(
                walk_speed_q.as_ref().and_then(|q| q.get(entity)),
            );
            // VATS-LIMB-006 - crippled legs shorten the stride.
            let speed = speed * crate::limbs::locomotion_mult(world, entity);
            let current = transform.translation;
            let existing_state = state_q.as_ref().and_then(|q| q.get(entity)).copied();

            // ── Already leading: walk toward the frozen destination. ──
            if let Some(destination) = existing_state.and_then(|s| s.destination) {
                // Effective goal discarded (`_`): with a `0.0` threshold
                // it's always bit-identical to `destination`, whether
                // reused or freshly computed.
                let cached = nav_path_q.as_ref().and_then(|q| q.get(entity));
                let (_, waypoints, grid) = resolve_cached_waypoints(
                    cached,
                    tile_q.as_ref(),
                    current,
                    destination,
                    0.0,
                    residency_generation,
                );
                scratch.pending.push(EscortPending {
                    entity,
                    speed,
                    current,
                    rotation: transform.rotation,
                    goal: destination,
                    waypoints,
                    grid,
                    effective_goal: destination,
                    kind: EscortPendingKind::Lead {
                        destination,
                        new_state: None,
                    },
                });
                continue;
            }

            // ── Not leading yet: check whether the target is collected. ──
            let cached_target = existing_state.and_then(|state| state.target_entity);
            let target = super::follow::tracked_package_target(
                world,
                cached_target,
                behavior.target_form_id,
                entity,
                dt,
                &mut scratch.collect_retry,
            );
            let target_entity = target.map(|(entity, _)| entity);
            let collected = match target {
                None if behavior.target_form_id.is_some() => continue,
                None => true,
                Some((_, pos)) => {
                    let d = Vec3::new(pos.x - current.x, 0.0, pos.z - current.z);
                    d.length()
                        <= behavior.collect_distance.unwrap_or(ESCORT_COLLECT_DISTANCE)
                            + LOCOMOTION_ARRIVAL_EPSILON
                }
            };

            if collected {
                if defer_unresolved_reference(
                    world,
                    behavior.destination_form_id,
                    entity,
                    dt,
                    &mut scratch.destination_retry,
                ) {
                    continue;
                }
                // Transition into the lead phase this tick — resolve the
                // destination and start walking immediately, mirroring
                // travel_system moving on the very tick it resolves. A
                // brand-new destination, so this always misses any cache
                // (nothing was ever computed for it before) and falls
                // through to a fresh resolve — same shape as Travel's
                // first tick.
                let destination = if let Some(anchor) = world
                    .get::<super::travel::PackageAnchorOverride>(entity)
                    .map(|a| a.0)
                {
                    let Some(home) =
                        super::eat_sleep::resolve_anchor(world, entity, Some(current), anchor)
                    else {
                        continue;
                    };
                    match anchor {
                        byroredux_core::ecs::components::EatSleepLocation::NearEditorLocation => {
                            super::wander::pick_wander_target(
                                home,
                                behavior.destination_radius.unwrap_or(0.0),
                                behavior.form_id,
                                0,
                            )
                        }
                        _ => home,
                    }
                } else {
                    resolve_destination(world, behavior, current)
                };
                let cached = nav_path_q.as_ref().and_then(|q| q.get(entity));
                let (_, waypoints, grid) = resolve_cached_waypoints(
                    cached,
                    tile_q.as_ref(),
                    current,
                    destination,
                    0.0,
                    residency_generation,
                );
                scratch.pending.push(EscortPending {
                    entity,
                    speed,
                    current,
                    rotation: transform.rotation,
                    goal: destination,
                    waypoints,
                    grid,
                    effective_goal: destination,
                    kind: EscortPendingKind::Lead {
                        destination,
                        new_state: Some(EscortState {
                            target_entity,
                            destination: Some(destination),
                        }),
                    },
                });
            } else {
                // Still collecting: walk toward the target's live
                // position, with the same repath-threshold reuse
                // `follow_system` uses for its own live target.
                let (_, pos) = target.expect("collected == false implies a live target");
                let cached = nav_path_q.as_ref().and_then(|q| q.get(entity));
                let (effective_goal, waypoints, grid) = resolve_cached_waypoints(
                    cached,
                    tile_q.as_ref(),
                    current,
                    pos,
                    ESCORT_COLLECT_REPATH_THRESHOLD,
                    residency_generation,
                );
                scratch.pending.push(EscortPending {
                    entity,
                    speed,
                    current,
                    rotation: transform.rotation,
                    goal: pos,
                    waypoints,
                    grid,
                    effective_goal,
                    kind: EscortPendingKind::Collect {
                        new_state: (existing_state.is_none() || cached_target != target_entity)
                            .then_some(EscortState {
                                target_entity,
                                destination: None,
                            }),
                    },
                });
            }
        }
    }
    if scratch.pending.is_empty() {
        scratch.decisions.clear();
        return;
    }

    // ── Pass 1b: compute movement via `step_along_waypoints_detailed`. `Transform`
    // and `GlobalTransform` locks from Pass 1a have already dropped, so
    // `PhysicsWorld` is acquired here without ever overlapping either
    // (#2134). ──
    scratch.decisions.clear();
    {
        let physics = world.try_resource::<byroredux_physics::PhysicsWorld>();
        // #3269 — consume `pending` by value: `step_along_waypoints_detailed` takes
        // ownership of the `VecDeque`, so iterating by reference forced a
        // clone of the whole waypoint list per entity per tick purely to
        // satisfy the borrow checker. Nothing reads `pending` after this
        // pass, and `drain` keeps the allocation for next frame, so the
        // scratch buffer's whole purpose is preserved.
        for p in scratch.pending.drain(..) {
            let (new_pos, rotation, waypoints, blocked) = step_along_waypoints_detailed(
                p.current,
                p.rotation,
                p.waypoints,
                p.goal,
                dt,
                p.speed,
                physics.as_deref(),
            );
            let (state, arrived) = match &p.kind {
                EscortPendingKind::Lead {
                    destination,
                    new_state,
                } => {
                    let horiz_delta =
                        Vec3::new(new_pos.x - destination.x, 0.0, new_pos.z - destination.z);
                    let arrived = horiz_delta.length_squared()
                        <= LOCOMOTION_ARRIVAL_EPSILON * LOCOMOTION_ARRIVAL_EPSILON;
                    (*new_state, arrived)
                }
                EscortPendingKind::Collect { new_state } => (*new_state, false),
            };
            scratch.decisions.push(EscortDecision {
                entity: p.entity,
                translation: new_pos,
                rotation,
                state,
                arrived,
                // `effective_goal`, not `p.goal` — see `EscortPending`'s
                // own doc for why those two may differ in the Collect
                // phase (mirrors `follow_system`'s identical concern).
                nav_path: (!arrived).then_some(NavPath {
                    goal: p.effective_goal,
                    residency_generation,
                    waypoints,
                    grid: p.grid.walked(blocked, new_pos, p.speed, dt).0,
                }),
            });
        }
    }
    if scratch.decisions.is_empty() {
        return;
    }

    // ── Pass 2: apply writes (each a scoped single-type lock). The shared
    // Transform + NavPath tail (#5580), then this system's own state. ──
    super::navmesh_path::write_back_walk(world, &mut scratch.decisions);
    if let Some(mut sq) = world.query_mut::<EscortState>() {
        for d in &scratch.decisions {
            if let Some(state) = d.state {
                sq.insert(d.entity, state);
            }
        }
    }
    if let Some(mut eq) = world.query_mut::<Escorted>() {
        for d in &scratch.decisions {
            if d.arrived {
                eq.insert(d.entity, Escorted);
            }
        }
    }
}

/// Escort system factory — returns a closure with a persistent
/// [`EscortScratch`] (#2033 / PERF-D1-2026-07-16-01). Behavior is
/// identical to calling [`escort_system_inner`] fresh every frame; use
/// this when wiring the system into the scheduler.
pub(crate) fn make_escort_system() -> impl FnMut(&World, f32) + Send + Sync {
    let mut scratch = EscortScratch::default();
    move |world: &World, dt: f32| {
        escort_system_inner(world, dt, &mut scratch);
    }
}

/// Kept for test ergonomics — tests call this directly and don't need
/// persistent scratch. Production code uses [`make_escort_system`].
#[cfg(test)]
pub(crate) fn escort_system(world: &World, dt: f32) {
    escort_system_inner(world, dt, &mut EscortScratch::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::NavmeshTile;
    use crate::systems::navmesh_path::test_tiles::two_triangle_quad_scaled;
    use byroredux_core::ecs::components::{FormIdComponent, GlobalTransform};
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};

    fn spawn_entity_at(world: &mut World, form_id_raw: u32, pos: Vec3) -> EntityId {
        let mut pool = world.remove_resource::<FormIdPool>().unwrap_or_default();
        let fid = pool.intern(FormIdPair {
            plugin: PluginId::from_filename("FalloutNV.esm"),
            local: LocalFormId(form_id_raw),
        });
        world.insert_resource(pool);

        let entity = world.spawn();
        world.insert(entity, FormIdComponent(fid));
        world.insert(entity, GlobalTransform::new(pos, Quat::IDENTITY, 1.0));
        entity
    }

    fn register_all(world: &mut World) {
        world.register::<EscortBehavior>();
        world.register::<EscortState>();
        world.register::<Escorted>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();
    }

    #[test]
    fn escort_waits_for_its_authored_charge_and_rebinds_during_collect() {
        let mut world = World::new();
        register_all(&mut world);
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            EscortBehavior {
                target_form_id: Some(0x42),
                destination_form_id: None,
                destination_radius: None,
                collect_distance: None,
                form_id: 0x43,
            },
        );
        let mut tick = make_escort_system();
        tick(&world, 0.1);
        assert!(!world.has::<EscortState>(actor));
        assert!(!world.has::<Escorted>(actor));
        let charge = spawn_entity_at(&mut world, 0x42, Vec3::new(1500.0, 0.0, 0.0));
        tick(&world, super::super::travel::ANCHOR_RETRY_SECS);
        assert_eq!(
            world.get::<EscortState>(actor).unwrap().target_entity,
            Some(charge)
        );
        world.despawn(charge);
        tick(&world, 0.1);
        assert_eq!(world.get::<EscortState>(actor).unwrap().destination, None);
        let respawned = spawn_entity_at(&mut world, 0x42, Vec3::new(1600.0, 0.0, 0.0));
        tick(&world, super::super::travel::ANCHOR_RETRY_SECS);
        let state = world.get::<EscortState>(actor).unwrap();
        assert_eq!(state.target_entity, Some(respawned));
        assert_eq!(state.destination, None);
    }

    #[test]
    fn escort_system_skips_to_lead_when_no_target() {
        let mut world = World::new();
        register_all(&mut world);

        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(Vec3::ZERO));
        world.insert(
            entity,
            EscortBehavior {
                target_form_id: None,
                destination_form_id: None,
                destination_radius: Some(200.0),
                collect_distance: None,
                form_id: 0x0006_0006,
            },
        );

        escort_system(&world, 0.5);

        let tq = world.query::<Transform>().expect("Transform registered");
        assert!(
            tq.get(entity).unwrap().translation.length() > 0.0,
            "no target to collect — actor should skip straight to the lead phase and move"
        );

        let sq = world
            .query::<EscortState>()
            .expect("EscortState registered");
        let state = sq.get(entity).expect("state written on first tick");
        assert_eq!(state.target_entity, None);
        assert!(
            state.destination.is_some(),
            "must resolve a lead-phase destination immediately"
        );
    }

    #[test]
    fn escort_lead_retries_a_destination_that_spawns_after_the_actor() {
        let mut world = World::new();
        register_all(&mut world);

        // No PTDT target means Escort enters its lead phase immediately, but
        // the destination REFR has not been spawned by this load slice yet.
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            EscortBehavior {
                target_form_id: None,
                destination_form_id: Some(0x0007_0001),
                destination_radius: Some(200.0),
                collect_distance: None,
                form_id: 0x0007_0002,
            },
        );
        let mut scratch = EscortScratch::default();
        escort_system_inner(&world, 0.0, &mut scratch);
        assert!(
            world.get::<EscortState>(actor).is_none(),
            "a missing lead destination must not be frozen as the fallback"
        );

        let destination = Vec3::new(300.0, 10.0, 400.0);
        spawn_entity_at(&mut world, 0x0007_0001, destination);
        escort_system_inner(&world, 0.1, &mut scratch);
        assert_eq!(
            world.get::<EscortState>(actor).expect("state").destination,
            Some(destination),
            "the lead phase retries and uses the later-spawned PLDT target"
        );
        assert!(scratch.destination_retry.is_empty());
    }

    /// #7464 — Escort counts a walk that gets nowhere as held.
    #[test]
    fn an_escort_getting_nowhere_takes_the_pathgrid() {
        let mut world = World::new();
        register_all(&mut world);
        world.register::<crate::components::NavPath>();
        spawn_entity_at(&mut world, 0x0007_0001, Vec3::new(1000.0, 0.0, 0.0));
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            EscortBehavior {
                target_form_id: Some(0x0007_0001),
                destination_form_id: None,
                destination_radius: Some(200.0),
                collect_distance: None,
                form_id: 0x0007_0002,
            },
        );

        crate::systems::navmesh_path::test_tiles::assert_a_walk_going_nowhere_takes_the_grid(
            &world,
            actor,
            &mut make_escort_system(),
        );
    }

    #[test]
    fn escort_system_walks_toward_far_target_before_leading() {
        let mut world = World::new();
        register_all(&mut world);

        let target = spawn_entity_at(&mut world, 0x0007_0001, Vec3::new(1000.0, 0.0, 0.0));

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            EscortBehavior {
                target_form_id: Some(0x0007_0001),
                destination_form_id: None,
                destination_radius: Some(200.0),
                collect_distance: None,
                form_id: 0x0007_0002,
            },
        );

        escort_system(&world, 0.1);

        // Transform before EscortState — matches `escort_system_inner`'s
        // acquisition order for this pair (#313).
        let tq = world.query::<Transform>().expect("Transform registered");
        let sq = world
            .query::<EscortState>()
            .expect("EscortState registered");
        let state = sq.get(actor).expect("state written on first tick");
        assert_eq!(state.target_entity, Some(target));
        assert!(
            state.destination.is_none(),
            "still collecting — must not have a destination yet"
        );

        assert!(
            tq.get(actor).unwrap().translation.x > 0.0,
            "actor should be closing toward the far-away target"
        );
    }

    #[test]
    fn escort_system_transitions_to_lead_once_target_is_within_collect_range() {
        let mut world = World::new();
        register_all(&mut world);

        spawn_entity_at(&mut world, 0x0008_0001, Vec3::new(5.0, 0.0, 0.0));

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            EscortBehavior {
                target_form_id: Some(0x0008_0001),
                destination_form_id: None,
                destination_radius: Some(200.0),
                collect_distance: None,
                form_id: 0x0008_0002,
            },
        );

        escort_system(&world, 0.1);

        let sq = world
            .query::<EscortState>()
            .expect("EscortState registered");
        let state = sq.get(actor).expect("state written on first tick");
        assert!(
            state.destination.is_some(),
            "target already within collect range — must begin leading on the very first tick"
        );
    }

    #[test]
    fn escort_system_tags_escorted_on_arrival_and_then_stops() {
        let mut world = World::new();
        register_all(&mut world);

        let entity = world.spawn();
        world.insert(
            entity,
            Transform::from_translation(Vec3::new(50.0, 0.0, 50.0)),
        );
        world.insert(
            entity,
            EscortBehavior {
                target_form_id: None,
                destination_form_id: None,
                destination_radius: Some(100.0),
                collect_distance: None,
                form_id: 0x0009_0009,
            },
        );
        // Seed the lead phase directly at the actor's current position so
        // arrival is immediate — mirrors travel_system's arrival test.
        world.insert(
            entity,
            EscortState {
                target_entity: None,
                destination: Some(Vec3::new(50.0, 0.0, 50.0)),
            },
        );

        escort_system(&world, 0.5);

        {
            let eq = world.query::<Escorted>().expect("Escorted registered");
            assert!(
                eq.get(entity).is_some(),
                "actor at its destination must be tagged Escorted"
            );
        }

        let pos_after_first = {
            let tq = world.query::<Transform>().expect("Transform registered");
            tq.get(entity).expect("actor transform").translation
        };

        escort_system(&world, 0.5); // second tick: one-shot guard must skip it

        let pos_after_second = {
            let tq = world.query::<Transform>().expect("Transform registered");
            tq.get(entity).expect("actor transform").translation
        };
        assert_eq!(
            pos_after_first, pos_after_second,
            "Escorted actors must not move on later ticks"
        );
    }

    /// #2134 regression guard: with a *real* `PhysicsWorld` resource
    /// installed, the collect-phase target's `GlobalTransform` read
    /// (Pass 1a) must still resolve correctly before `PhysicsWorld` is
    /// acquired in Pass 1b — proving the split didn't change behavior,
    /// only lock-acquisition order.
    #[test]
    fn escort_system_collects_target_with_a_real_physics_world_installed() {
        let mut world = World::new();
        register_all(&mut world);
        world.insert_resource(byroredux_physics::PhysicsWorld::new());

        let target = spawn_entity_at(&mut world, 0x000F_0001, Vec3::new(1000.0, 0.0, 0.0));

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            EscortBehavior {
                target_form_id: Some(0x000F_0001),
                destination_form_id: None,
                destination_radius: Some(200.0),
                collect_distance: None,
                form_id: 0x000F_0002,
            },
        );

        escort_system(&world, 0.1);

        {
            let sq = world
                .query::<EscortState>()
                .expect("EscortState registered");
            let state = sq.get(actor).expect("state written on first tick");
            assert_eq!(state.target_entity, Some(target));
        }

        let tq = world.query::<Transform>().expect("Transform registered");
        assert!(
            tq.get(actor).unwrap().translation.x > 0.0,
            "actor should still close toward the target with a real PhysicsWorld present"
        );
    }

    // ── EX-16 item 3 Phase 4: single-tile NAVM pathing integration ──

    /// Shared assertion both phase-specific tests below need: the actor
    /// stepped toward the shared-edge waypoint (500,0,500), not a
    /// straight line toward `raw_goal` that happens to look similar.
    fn assert_routed_through_waypoint(current: Vec3, raw_goal: Vec3, moved_to: Vec3) {
        let expected_toward_waypoint = current.move_towards(Vec3::new(500.0, 0.0, 500.0), 100.0);
        let naive_straight_line = current.move_towards(raw_goal, 100.0);
        assert!(
            (expected_toward_waypoint - naive_straight_line).length() > 10.0,
            "test fixture must be non-degenerate: pathed and naive directions should differ"
        );
        assert!(
            (moved_to - expected_toward_waypoint).length() < 1e-3,
            "actor should step toward the shared-edge waypoint (500,0,500), got {moved_to:?}, \
             expected ~{expected_toward_waypoint:?} (naive straight-line would have been {naive_straight_line:?})"
        );
    }

    /// #3332 — an authored collect distance must win over the engine
    /// constant. Every one of vanilla FNV's 12 Escort packages authors a
    /// `PKE2` larger than `ESCORT_COLLECT_DISTANCE` (200..600 against 128),
    /// and 5 of them additionally carry a non-zero `PTDT.count_or_distance`
    /// (256 x4, 800 x1) — both signals were being discarded, so 100% of the
    /// corpus collected 1.6x-6.25x tighter than authored and the escort
    /// walked into the player's personal space before starting to lead.
    ///
    /// `GomezEscortToAtrium`'s real geometry: the actor stands 300 units from
    /// the player, which is inside its authored 800 but well outside 128.
    #[test]
    fn authored_collect_distance_beats_the_engine_default() {
        fn run(collect_distance: Option<f32>) -> bool {
            let mut world = World::new();
            register_all(&mut world);
            let target_pos = Vec3::new(300.0, 0.0, 0.0);
            spawn_entity_at(&mut world, 0x0011_0001, target_pos);

            let actor = world.spawn();
            world.insert(actor, Transform::from_translation(Vec3::ZERO));
            world.insert(
                actor,
                EscortBehavior {
                    target_form_id: Some(0x0011_0001),
                    destination_form_id: None,
                    destination_radius: Some(200.0),
                    collect_distance,
                    form_id: 0x0011_0002,
                },
            );

            escort_system(&world, 0.0);

            // Reaching the lead phase stamps a resolved destination; still
            // collecting leaves it `None`.
            let sq = world
                .query::<EscortState>()
                .expect("EscortState registered");
            sq.get(actor).unwrap().destination.is_some()
        }

        assert!(
            !run(None),
            "300 units is outside the 128 engine default — still collecting"
        );
        assert!(
            run(Some(800.0)),
            "300 units is inside GomezEscortToAtrium's authored 800 — must \
             already count as collected and switch to the lead phase (#3332)"
        );
        // The authored value is honoured in the tightening direction too, so
        // this is a real read rather than an "any Some means collected".
        assert!(
            !run(Some(64.0)),
            "an authored distance smaller than the default must also be obeyed"
        );
    }

    #[test]
    fn escort_system_routes_through_a_resident_navmesh_tile_during_the_lead_phase() {
        let mut world = World::new();
        register_all(&mut world);
        world.register::<NavmeshTile>();
        world.register::<NavPath>();

        let tile = world.spawn();
        world.insert(tile, NavmeshTile(two_triangle_quad_scaled(1000.0)));

        let current = Vec3::new(900.0, 0.0, 100.0);
        let destination = Vec3::new(600.0, 0.0, 900.0);
        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(current));
        world.insert(
            entity,
            EscortBehavior {
                target_form_id: None,
                destination_form_id: None,
                destination_radius: Some(1.0),
                collect_distance: None,
                form_id: 0x0010_0001,
            },
        );
        // Seed directly into the lead phase, mirroring
        // escort_system_tags_escorted_on_arrival_and_then_stops.
        world.insert(
            entity,
            EscortState {
                target_entity: None,
                destination: Some(destination),
            },
        );

        escort_system(&world, 1.0); // 1s @ 100 u/s = 100 units of travel

        let tq = world.query::<Transform>().expect("Transform registered");
        let moved_to = tq.get(entity).expect("actor transform").translation;
        assert_routed_through_waypoint(current, destination, moved_to);

        let nq = world.query::<NavPath>().expect("NavPath registered");
        let path = nq.get(entity).expect("cached during the lead phase");
        assert_eq!(path.goal, destination);
    }

    #[test]
    fn escort_system_routes_through_a_resident_navmesh_tile_during_the_collect_phase() {
        let mut world = World::new();
        register_all(&mut world);
        world.register::<NavmeshTile>();
        world.register::<NavPath>();

        let tile = world.spawn();
        world.insert(tile, NavmeshTile(two_triangle_quad_scaled(1000.0)));

        let current = Vec3::new(900.0, 0.0, 100.0);
        let target_pos = Vec3::new(600.0, 0.0, 900.0);
        let target = spawn_entity_at(&mut world, 0x0011_0001, target_pos);

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(current));
        world.insert(
            actor,
            EscortBehavior {
                target_form_id: Some(0x0011_0001),
                destination_form_id: None,
                destination_radius: Some(200.0),
                collect_distance: None,
                form_id: 0x0011_0002,
            },
        );

        escort_system(&world, 1.0); // 1s @ 100 u/s = 100 units of travel

        {
            let sq = world
                .query::<EscortState>()
                .expect("EscortState registered");
            assert_eq!(
                sq.get(actor).unwrap().target_entity,
                Some(target),
                "still collecting -- far outside ESCORT_COLLECT_DISTANCE"
            );
        }

        let tq = world.query::<Transform>().expect("Transform registered");
        let moved_to = tq.get(actor).expect("actor transform").translation;
        assert_routed_through_waypoint(current, target_pos, moved_to);
    }
}
