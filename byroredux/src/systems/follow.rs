//! Follow procedure (M42.5) — the third AI-package runtime to drive NPC
//! locomotion, reusing `wander_system`/`travel_system`'s straight-line
//! walk primitive via `super::locomotion::step_toward`. **Registered only
//! M42.10 made this live by default (kill-switch:
//! `BYRO_NO_AI_LOCOMOTION=1`; see `boot/schedule/post_update.rs`).
//!
//! Follow reads the target's live transform each tick. If the target has
//! not streamed in yet or has despawned, Follow retries the authored reference
//! on the shared anchor retry interval and waits until it resolves.
//!
//! ## v0 scope (mirrors `wander.rs`/`travel.rs`'s documented approximations)
//!
//! - **Single-tile pathing only** (EX-16 item 3 Phase 4,
//!   `docs/engine/navmesh-pathfinding.md`), with a repath threshold
//!   instead of `travel_system`'s exact-match reuse: the target's live
//!   position changes every tick, so requiring an *exact* match would
//!   never reuse a cached path at all, and recomputing full single-tile
//!   A\* every tick against a moving goal would be needlessly expensive
//!   for a target that's barely moved (design doc §6). The cached path
//!   is kept as long as the live target hasn't moved more than
//!   [`FOLLOW_REPATH_THRESHOLD`] from the goal it was last computed
//!   against; a value flagged in the design doc's own §10 as a tunable
//!   engine default to land empirically, not derived from content — same
//!   posture as `LOCOMOTION_WALK_SPEED`.
//! - **No animation.** `AnimationPlayer` is untouched.
//! - **Package re-evaluation is per in-game minute, not per frame.** Same
//!   cadence as every other procedure here — see `systems::travel`.
//! - **No distance/relationship reasoning beyond stand-off.** Real Follow
//!   packages also gate on combat state, dialogue, etc. — none of that
//!   exists here; this is straight-line stand-off tracking only.

use super::locomotion::{step_along_waypoints_detailed, LOCOMOTION_ARRIVAL_EPSILON};
use super::navmesh_path::resolve_cached_waypoints;
use crate::components::NavPath;
use byroredux_core::ecs::components::{FollowBehavior, FollowState, GlobalTransform, Transform};
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_scripting::condition::resolve_entity_by_global_form_id;
use std::collections::{HashMap, VecDeque};

/// Fallback stand-off distance (world units), used when
/// `FollowBehavior.follow_distance` is `None` (no PTDT / distance 0).
/// Engine default — no authored equivalent enforced beyond PTDT's own
/// `count_or_distance`, same convention as `WANDER_DEFAULT_RADIUS`.
const FOLLOW_DEFAULT_DISTANCE: f32 = 128.0;

/// How far (world units) the live target may move from the goal a
/// cached `NavPath` was last resolved against before `follow_system`
/// recomputes it. See this module's doc for why this differs from
/// `travel_system`'s exact-match reuse. Engine default, not derived from
/// content — chosen as half of `FOLLOW_DEFAULT_DISTANCE`, the scale this
/// system already reasons in.
pub(crate) const FOLLOW_REPATH_THRESHOLD: f32 = 64.0;

/// Read a cached live target or retry its authored reference. Follow and
/// Escort's collect phase share the clock and never cache a despawned entity.
pub(super) fn tracked_package_target(
    world: &World,
    cached: Option<EntityId>,
    target_form_id: Option<u32>,
    actor: EntityId,
    dt: f32,
    retries: &mut HashMap<EntityId, f32>,
) -> Option<(EntityId, Vec3)> {
    let with_position = |target| world.get::<GlobalTransform>(target).map(|gt| (target, gt.translation));
    if let Some(live) = cached.and_then(with_position) {
        retries.remove(&actor);
        return Some(live);
    }
    let Some(form_id) = target_form_id else {
        retries.remove(&actor);
        return None;
    };
    if let Some(remaining) = retries.get_mut(&actor) {
        *remaining -= dt.max(0.0);
        if *remaining > 0.0 {
            return None;
        }
    }
    let resolved = resolve_entity_by_global_form_id(world, form_id).and_then(with_position);
    if resolved.is_some() {
        retries.remove(&actor);
    } else {
        retries.insert(actor, super::travel::ANCHOR_RETRY_SECS);
    }
    resolved
}

/// One actor's computed movement update for this tick, applied in Pass 2
/// after all Pass-1 reads have dropped (mirrors `wander_system`'s/
/// `travel_system`'s two-pass read-then-write structure).
struct FollowDecision {
    entity: EntityId,
    /// Authored stride speed (M42.11 `WalkSpeed`), engine default when
    /// absent.
    speed: f32,
    /// Staged move inputs (current position, rotation, target XZ)
    /// collected in Pass 1a while `Transform`/`GlobalTransform` are held
    /// but `PhysicsWorld` is NOT — filled into `movement` by Pass 1b,
    /// which acquires `PhysicsWorld` only after those locks have
    /// dropped (#2134: `PhysicsWorld` must never be live at the same
    /// time as a `GlobalTransform` read, matching `sync.rs::push_kinematic`'s
    /// GlobalTransform-before-PhysicsWorld order).
    pending_move: Option<(Vec3, Quat, Vec3)>,
    /// Resident-tile waypoints toward `pending_move`'s target XZ (EX-16
    /// item 3 Phase 4) — only meaningful when `pending_move` is `Some`;
    /// empty otherwise (nothing to walk toward this tick).
    waypoints: VecDeque<Vec3>,
    /// The goal to persist into `NavPath` alongside `waypoints` —
    /// `resolve_cached_waypoints`'s returned *effective* goal, not this
    /// tick's raw live target position; see that function's doc for why
    /// those two must not be conflated for a live-goal (repath-threshold)
    /// caller like this one.
    effective_goal: Vec3,
    /// The walk's pathgrid switch, resolved with `waypoints` and advanced by this tick's step.
    grid: crate::components::GridWalk,
    /// `None` when the actor didn't move this tick (already within
    /// stand-off distance, or has no resolvable target).
    movement: Option<(Vec3, Option<Quat>)>,
    /// The updated `NavPath` cache to write in Pass 2 — mirrors
    /// `TravelDecision::nav_path`'s contract (`None` removes any stale
    /// entry, `Some` caches even an empty "no path found" result).
    nav_path: Option<NavPath>,
    /// Written on every tick this actor lacks `FollowState` yet (first
    /// sight) — resolved once and then never changed again.
    state_to_insert: Option<FollowState>,
}

impl super::navmesh_path::WalkDecision for FollowDecision {
    fn entity(&self) -> EntityId {
        self.entity
    }
    fn movement(&self) -> Option<(Vec3, Option<Quat>)> {
        self.movement
    }
    fn take_nav_path(&mut self) -> Option<NavPath> {
        self.nav_path.take()
    }
}

/// Reusable per-frame scratch for [`follow_system_inner`] — captured by
/// [`make_follow_system`] so the `decisions` backing allocation survives
/// across frames instead of being re-declared `Vec::new()` every tick
/// (#2033 / PERF-D1-2026-07-16-01), mirroring `animation_system`'s
/// `AnimScratch` (#1372).
#[derive(Default)]
struct FollowScratch {
    decisions: Vec<FollowDecision>,
    target_retry: HashMap<EntityId, f32>,
}

/// Drive straight-line stand-off tracking for every [`FollowBehavior`]
/// actor. Registered `add_exclusive(Stage::PostUpdate, …)`, same
/// stage/slot family as `wander_system`/`travel_system` — NPC placement
/// roots are propagation roots (no `Parent`), so `Transform` == world
/// position for them; the *target*'s live position is read via
/// `GlobalTransform` since it may be any REFR, not necessarily a
/// propagation root.
fn follow_system_inner(world: &World, dt: f32, scratch: &mut FollowScratch) {
    let Some(behavior_q) = world.query::<FollowBehavior>() else {
        scratch.target_retry.clear();
        return;
    };
    scratch.target_retry.retain(|actor, _| behavior_q.contains(*actor));

    // ── Pass 1a: resolve targets + stage move inputs. `Transform` and
    // `GlobalTransform` are read here; `PhysicsWorld` is NOT acquired in
    // this scope (#2134). ──
    scratch.decisions.clear();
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
        let state_q = world.query::<FollowState>();
        let tile_q = super::navmesh_path::NavGraphs::of(world);
        let nav_path_q = world.query::<NavPath>();
        let walk_speed_q = world.query::<crate::components::WalkSpeed>();

        for (entity, behavior) in behavior_q.iter() {
            let Some(transform) = transform_q.get(entity) else {
                continue;
            };
            let speed = crate::components::WalkSpeed::or_default(
                walk_speed_q.as_ref().and_then(|q| q.get(entity)),
            );
            // VATS-LIMB-006 - crippled legs shorten the stride.
            let speed = speed * crate::limbs::locomotion_mult(world, entity);
            let existing_state = state_q.as_ref().and_then(|q| q.get(entity)).copied();
            let cached = existing_state.and_then(|state| state.target_entity);
            let target = tracked_package_target(world, cached, behavior.target_form_id, entity, dt, &mut scratch.target_retry);
            let target_entity = target.map(|(entity, _)| entity);
            let state_to_insert = (existing_state.is_none() || cached != target_entity)
                .then_some(FollowState { target_entity });
            let Some((_, target_pos)) = target else {
                scratch.decisions.push(FollowDecision {
                    entity,
                    speed,
                    pending_move: None,
                    waypoints: VecDeque::new(),
                    effective_goal: Vec3::ZERO,
                    grid: Default::default(),
                    movement: None,
                    nav_path: None,
                    state_to_insert,
                });
                continue;
            };
            let current = transform.translation;
            let distance = behavior.follow_distance.unwrap_or(FOLLOW_DEFAULT_DISTANCE);
            let target_xz = Vec3::new(target_pos.x, current.y, target_pos.z);
            let horiz_delta = Vec3::new(target_xz.x - current.x, 0.0, target_xz.z - current.z);

            let pending_move = if horiz_delta.length() > distance + LOCOMOTION_ARRIVAL_EPSILON {
                Some((current, transform.rotation, target_xz))
            } else {
                None
            };

            // EX-16 item 3 Phase 4: only bother resolving a path when
            // actually moving this tick — mirrors `guard_system`'s same
            // "skip the resident-tile scan when not walking" shape.
            let (effective_goal, waypoints, grid) = if pending_move.is_some() {
                let cached = nav_path_q.as_ref().and_then(|q| q.get(entity));
                resolve_cached_waypoints(
                    cached,
                    tile_q.as_ref(),
                    current,
                    target_xz,
                    FOLLOW_REPATH_THRESHOLD,
                    residency_generation,
                )
            } else {
                (Vec3::ZERO, VecDeque::new(), Default::default())
            };

            scratch.decisions.push(FollowDecision {
                entity,
                speed,
                pending_move,
                waypoints,
                effective_goal,
                grid,
                movement: None,
                nav_path: None,
                state_to_insert,
            });
        }
    }
    if scratch.decisions.is_empty() {
        return;
    }

    // ── Pass 1b: compute movement via `step_along_waypoints_detailed`. `Transform`
    // and `GlobalTransform` locks from Pass 1a have already dropped, so
    // `PhysicsWorld` is acquired here without ever overlapping either
    // (#2134). ──
    {
        let physics = world.try_resource::<byroredux_physics::PhysicsWorld>();
        for d in &mut scratch.decisions {
            if let Some((current, rotation, target_xz)) = d.pending_move {
                let (new_pos, new_rotation, waypoints, blocked) = step_along_waypoints_detailed(
                    current,
                    rotation,
                    // #3269 — `step_along_waypoints_detailed` consumes the deque and
                    // `d.waypoints` is dead after this call (Pass 2 reads
                    // only `movement` / `nav_path` / `state_to_insert`), so
                    // hand the list over instead of cloning it every tick.
                    // Unlike its three siblings this scratch cannot be
                    // drained — Pass 2 still needs the decisions.
                    std::mem::take(&mut d.waypoints),
                    target_xz,
                    dt,
                    d.speed,
                    physics.as_deref(),
                );
                d.movement = Some((new_pos, new_rotation));
                // `effective_goal`, NOT `target_xz` — see FollowDecision's
                // own doc and `resolve_cached_waypoints`'s for why using
                // the raw per-tick live position here would silently
                // defeat the repath threshold.
                d.nav_path = Some(NavPath {
                    goal: d.effective_goal,
                    residency_generation,
                    waypoints,
                    grid: d.grid.walked(blocked, new_pos, d.speed, dt).0,
                });
            }
            // `None` when not moving this tick — drops any stale cached
            // path (nothing to walk toward, mirrors `guard_system`'s
            // within-leash clearing) rather than leaving it to linger.
        }
    }

    // ── Pass 2: apply writes (each a scoped single-type lock). The shared
    // Transform + NavPath tail (#5580), then this system's own state. ──
    super::navmesh_path::write_back_walk(world, &mut scratch.decisions);
    if let Some(mut sq) = world.query_mut::<FollowState>() {
        for d in &scratch.decisions {
            if let Some(state) = d.state_to_insert {
                sq.insert(d.entity, state);
            }
        }
    }
}

/// Follow system factory — returns a closure with a persistent
/// [`FollowScratch`] (#2033 / PERF-D1-2026-07-16-01). Behavior is
/// identical to calling [`follow_system_inner`] fresh every frame; use
/// this when wiring the system into the scheduler.
pub(crate) fn make_follow_system() -> impl FnMut(&World, f32) + Send + Sync {
    let mut scratch = FollowScratch::default();
    move |world: &World, dt: f32| {
        follow_system_inner(world, dt, &mut scratch);
    }
}

/// Kept for test ergonomics — tests call this directly and don't need
/// persistent scratch. Production code uses [`make_follow_system`].
#[cfg(test)]
pub(crate) fn follow_system(world: &World, dt: f32) {
    follow_system_inner(world, dt, &mut FollowScratch::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::NavmeshTile;
    use crate::systems::navmesh_path::test_tiles::two_triangle_quad_scaled;
    use byroredux_core::ecs::components::FormIdComponent;
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};

    #[test]
    fn follow_system_stands_still_with_no_target() {
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();

        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(Vec3::ZERO));
        world.insert(
            entity,
            FollowBehavior {
                target_form_id: None,
                follow_distance: None,
            },
        );

        follow_system(&world, 0.5);

        let tq = world.query::<Transform>().expect("Transform registered");
        assert_eq!(
            tq.get(entity).unwrap().translation,
            Vec3::ZERO,
            "no target — actor must not move"
        );

        let sq = world
            .query::<FollowState>()
            .expect("FollowState registered");
        assert_eq!(
            sq.get(entity).copied(),
            Some(FollowState {
                target_entity: None
            }),
            "must persist a resolved-to-None state on first tick, not retry every frame"
        );
    }

    /// Spawns a target entity with a resolvable global FormID (inserting
    /// a fresh `FormIdPool` — call at most once per test `World`).
    fn spawn_target(world: &mut World, form_id_raw: u32, pos: Vec3) -> EntityId {
        let mut pool = FormIdPool::new();
        let fid = pool.intern(FormIdPair {
            plugin: PluginId::from_filename("FalloutNV.esm"),
            local: LocalFormId(form_id_raw),
        });
        world.insert_resource(pool);

        let target = world.spawn();
        world.insert(target, FormIdComponent(fid));
        world.insert(target, GlobalTransform::new(pos, Quat::IDENTITY, 1.0));
        target
    }

    #[test]
    fn follow_retries_a_late_target_and_reacquires_it_after_streaming() {
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(actor, FollowBehavior { target_form_id: Some(0x42), follow_distance: None });
        let mut tick = make_follow_system();
        tick(&world, 0.1);
        assert_eq!(world.get::<FollowState>(actor).unwrap().target_entity, None);

        let target = spawn_target(&mut world, 0x42, Vec3::new(500.0, 0.0, 0.0));
        tick(&world, 0.1);
        assert_eq!(world.get::<FollowState>(actor).unwrap().target_entity, None);
        tick(&world, super::super::travel::ANCHOR_RETRY_SECS);
        assert_eq!(world.get::<FollowState>(actor).unwrap().target_entity, Some(target));

        world.despawn(target);
        tick(&world, 0.1);
        assert_eq!(world.get::<FollowState>(actor).unwrap().target_entity, None);
        let respawned = spawn_target(&mut world, 0x42, Vec3::new(600.0, 0.0, 0.0));
        tick(&world, super::super::travel::ANCHOR_RETRY_SECS);
        assert_eq!(world.get::<FollowState>(actor).unwrap().target_entity, Some(respawned));
    }

    #[test]
    fn follow_system_resolves_target_and_closes_distance() {
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();

        spawn_target(&mut world, 0x0001_59E2, Vec3::new(1000.0, 10.0, 0.0));

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            FollowBehavior {
                target_form_id: Some(0x0001_59E2),
                follow_distance: Some(50.0),
            },
        );

        follow_system(&world, 0.1);

        // Transform before FollowState — matches `follow_system_inner`'s
        // acquisition order for this pair (#313).
        let tq = world.query::<Transform>().expect("Transform registered");
        let sq = world
            .query::<FollowState>()
            .expect("FollowState registered");
        assert!(
            sq.get(actor).unwrap().target_entity.is_some(),
            "target must resolve on first tick"
        );

        let pos = tq.get(actor).unwrap().translation;
        assert!(
            pos.x > 0.0,
            "actor should have started closing toward the target"
        );
    }

    /// #4694 (GAME-D5-2026-09-21-01) — `target_form_id: Some(0x14)` is
    /// the PlayerRef sentinel, and the shared resolver now resolves it to
    /// the `PapyrusPlayerEntity` body: the follower must start closing on
    /// the player instead of going terminal-idle (the pre-#4694 behaviour,
    /// since no entity carries local 0x14).
    #[test]
    fn follow_system_follows_the_playerref_sentinel() {
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();

        // The player body, somewhere the follower can walk toward.
        let player = spawn_target(&mut world, 0x0000_0007, Vec3::new(600.0, 0.0, 0.0));
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            FollowBehavior {
                // The sentinel, NOT the player's real FormID — that is the
                // entire point of the sentinel contract.
                target_form_id: Some(0x14),
                follow_distance: Some(50.0),
            },
        );

        follow_system(&world, 0.1);

        let sq = world
            .query::<FollowState>()
            .expect("FollowState registered");
        assert_eq!(
            sq.get(actor).unwrap().target_entity,
            Some(player),
            "0x14 must resolve to the PapyrusPlayerEntity body"
        );
        // #4984 — drop before the Transform read: production takes
        // `Transform → FollowState`, so holding the reverse here closes a
        // cycle under BYRO_LOCK_ORDER_CHECK.
        drop(sq);
        let tq = world.query::<Transform>().expect("Transform registered");
        assert!(
            tq.get(actor).unwrap().translation.x > 0.0,
            "the follower must start closing on the player, not idle"
        );
    }

    #[test]
    fn follow_system_tracks_a_moving_target_live() {
        // The behavior that actually distinguishes Follow from Travel:
        // move the target between ticks and confirm the actor's direction
        // changes to chase the new position, rather than a frozen one.
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();

        let target = spawn_target(&mut world, 0x0002_AAAA, Vec3::new(1000.0, 0.0, 0.0));

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            FollowBehavior {
                target_form_id: Some(0x0002_AAAA),
                follow_distance: Some(10.0),
            },
        );

        follow_system(&world, 0.1);
        let pos_after_first = {
            let tq = world.query::<Transform>().expect("Transform registered");
            tq.get(actor).unwrap().translation
        };
        assert!(pos_after_first.x > 0.0 && pos_after_first.z.abs() < 1e-3);

        // Move the target far in Z instead — a frozen destination
        // (Travel-style) would keep chasing +X; Follow must re-read the
        // live position and turn toward +Z.
        if let Some(mut gq) = world.query_mut::<GlobalTransform>()
            && let Some(gt) = gq.get_mut(target) {
                gt.translation = Vec3::new(pos_after_first.x, 0.0, 1000.0);
            }

        follow_system(&world, 0.1);
        let pos_after_second = {
            let tq = world.query::<Transform>().expect("Transform registered");
            tq.get(actor).unwrap().translation
        };
        assert!(
            pos_after_second.z > pos_after_first.z + 1e-3,
            "actor must chase the target's NEW live position, not a frozen one"
        );
    }

    /// #2134 regression guard: with a *real* `PhysicsWorld` resource
    /// installed (not `try_resource` returning `None`), the resolved
    /// target's `GlobalTransform` must still be readable and movement
    /// still computed correctly — proving the Pass 1a/1b split (target
    /// resolution before `PhysicsWorld` is acquired) didn't change
    /// behavior, only lock-acquisition order.
    #[test]
    fn follow_system_resolves_target_with_a_real_physics_world_installed() {
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();
        world.insert_resource(byroredux_physics::PhysicsWorld::new());

        spawn_target(&mut world, 0x000D_0001, Vec3::new(1000.0, 10.0, 0.0));

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(
            actor,
            FollowBehavior {
                target_form_id: Some(0x000D_0001),
                follow_distance: Some(50.0),
            },
        );

        follow_system(&world, 0.1);

        let tq = world.query::<Transform>().expect("Transform registered");
        assert!(
            tq.get(actor).unwrap().translation.x > 0.0,
            "actor should still close toward the target with a real PhysicsWorld present"
        );
    }

    // ── EX-16 item 3 Phase 4: single-tile NAVM pathing integration ──

    #[test]
    fn follow_system_routes_through_a_resident_navmesh_tile_instead_of_straight_line() {
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();
        world.register::<NavmeshTile>();
        world.register::<NavPath>();

        let tile = world.spawn();
        world.insert(tile, NavmeshTile(two_triangle_quad_scaled(1000.0)));

        // Same non-mirror-symmetric pair travel_system's/guard_system's
        // equivalent tests use.
        let current = Vec3::new(900.0, 0.0, 100.0);
        let target_pos = Vec3::new(600.0, 0.0, 900.0);
        spawn_target(&mut world, 0x0009_0001, target_pos);

        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(current));
        world.insert(
            actor,
            FollowBehavior {
                target_form_id: Some(0x0009_0001),
                follow_distance: Some(1.0), // small stand-off: well within range to keep moving
            },
        );

        follow_system(&world, 1.0); // 1s @ 100 u/s = 100 units of travel

        let expected_toward_waypoint = current.move_towards(Vec3::new(500.0, 0.0, 500.0), 100.0);
        let naive_straight_line = current.move_towards(target_pos, 100.0);
        assert!(
            (expected_toward_waypoint - naive_straight_line).length() > 10.0,
            "test fixture must be non-degenerate: pathed and naive directions should differ"
        );

        let tq = world.query::<Transform>().expect("Transform registered");
        let moved_to = tq.get(actor).expect("actor transform").translation;
        assert!(
            (moved_to - expected_toward_waypoint).length() < 1e-3,
            "actor should step toward the shared-edge waypoint (500,0,500), got {moved_to:?}, \
             expected ~{expected_toward_waypoint:?} (naive straight-line would have been {naive_straight_line:?})"
        );
    }

    #[test]
    fn follow_system_reuses_the_cached_path_when_the_target_barely_moves() {
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();
        world.register::<NavmeshTile>();
        world.register::<NavPath>();

        let tile = world.spawn();
        world.insert(tile, NavmeshTile(two_triangle_quad_scaled(1000.0)));

        let target = spawn_target(&mut world, 0x000A_0001, Vec3::new(600.0, 0.0, 900.0));

        let actor = world.spawn();
        world.insert(
            actor,
            Transform::from_translation(Vec3::new(900.0, 0.0, 100.0)),
        );
        world.insert(
            actor,
            FollowBehavior {
                target_form_id: Some(0x000A_0001),
                follow_distance: Some(1.0),
            },
        );

        follow_system(&world, 0.1);
        let goal_after_first = {
            let nq = world.query::<NavPath>().expect("NavPath registered");
            nq.get(actor).expect("cached after first tick").goal
        };

        // Move the target by less than FOLLOW_REPATH_THRESHOLD -- the
        // cached path must be reused (same `goal`), not recomputed
        // against the barely-moved position.
        if let Some(mut gq) = world.query_mut::<GlobalTransform>() {
            gq.get_mut(target).unwrap().translation += Vec3::new(5.0, 0.0, 0.0);
        }
        follow_system(&world, 0.1);
        let goal_after_second = {
            let nq = world.query::<NavPath>().expect("NavPath registered");
            nq.get(actor).expect("still tracking").goal
        };
        assert_eq!(
            goal_after_first, goal_after_second,
            "a sub-threshold target move must reuse the cached path's goal, not recompute"
        );
    }

    /// AIP-WALK-003 — a follower whose target is behind a wall takes the pathgrid once the
    /// controller has held it, and closes to its stand-off.
    #[test]
    fn a_follower_blocked_by_a_wall_takes_the_pathgrid() {
        use crate::systems::navmesh_path::test_tiles::{grid_round_the_wall, walled_physics};
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<NavPath>();
        world.insert_resource(walled_physics());
        crate::components::spawn_pathgrid_tiles(&mut world, [&grid_round_the_wall()]);
        let target_at = Vec3::new(400.0, 0.0, 0.0);
        let target = world.spawn();
        world.insert(target, GlobalTransform::new(target_at, Quat::IDENTITY, 1.0));
        let follower = world.spawn();
        world.insert(follower, Transform::from_translation(Vec3::new(-400.0, 0.0, 0.0)));
        world.insert(follower, FollowBehavior { target_form_id: None, follow_distance: Some(50.0) });
        world.insert(follower, FollowState { target_entity: Some(target) });

        let mut switched = false;
        let mut tick = make_follow_system();
        for _ in 0..400 {
            tick(&world, 0.1);
            switched |= world.get::<NavPath>(follower).is_some_and(|p| p.grid.on_grid);
            let at = world.get::<Transform>(follower).expect("transform").translation;
            if (at - target_at).length() <= 60.0 {
                assert!(switched, "it cannot have got round the wall on the straight walk");
                return;
            }
        }
        panic!("a follower held against a wall must take the pathgrid");
    }

    /// #7464 — Follow counts a walk that gets nowhere as held.
    #[test]
    fn a_follower_getting_nowhere_takes_the_pathgrid() {
        let mut world = World::new();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<NavPath>();
        let target = world.spawn();
        world.insert(target, GlobalTransform::new(Vec3::new(400.0, 0.0, 0.0), Quat::IDENTITY, 1.0));
        let follower = world.spawn();
        world.insert(follower, Transform::from_translation(Vec3::ZERO));
        world.insert(follower, FollowBehavior { target_form_id: None, follow_distance: Some(50.0) });
        world.insert(follower, FollowState { target_entity: Some(target) });

        crate::systems::navmesh_path::test_tiles::assert_a_walk_going_nowhere_takes_the_grid(&world, follower, &mut make_follow_system());
    }
}
