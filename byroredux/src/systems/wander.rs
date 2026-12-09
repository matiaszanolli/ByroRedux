//! Wander procedure (M42.3) — the first non-Sandbox AI-package runtime and
//! the first NPC locomotion primitive in the engine. **Live by default
//! since M42.10** (kill-switch: `BYRO_NO_AI_LOCOMOTION=1`), alongside the
//! other five locomotion procedures; the per-tick move is physics-backed
//! through the KCC (`locomotion::step_toward_detailed`), and the walk
//! itself is animated by `npc_walk_animation_system` swapping in the
//! game's walk clip while the actor moves.
//!
//! For each [`WanderBehavior`] actor, walk toward a randomly picked point
//! within `wander_radius` of the actor's own spawn position, pause for a few
//! seconds on arrival, then pick a new point and repeat indefinitely. The
//! walk is NAVM-routed within the actor's own resident tile (`navmesh_path`,
//! via `locomotion::step_along_waypoints_detailed`) and degrades to a straight line
//! for any remainder that leaves it — Phase 2 cross-tile search is blocked,
//! not merely unscheduled (see `docs/engine/navmesh-pathfinding.md` §9). [`WanderState`] is the
//! per-actor runtime state — lazily inserted the first tick an actor is
//! seen, since (unlike Sandbox's seat assignment) Wander never reaches a
//! terminal state.
//!
//! Randomness is **deterministic, not a `rand`-crate RNG** — target points
//! and pause durations are derived from a SplitMix64-style avalanche hash
//! seeded on `(WanderBehavior::form_id, WanderState::pick_count)`, the
//! same no-RNG-dependency convention `npc_spawn/anim_clips.rs::idle_desync` uses for
//! per-actor idle phase/speed desync. This keeps wandering save/reload-
//! stable without adding a dependency.
//!
//! ## v0 scope (documented approximations, mirroring `sandbox.rs`'s style)
//!
//! - **Single-tile pathing** (EX-16 item 3 Phase 4,
//!   `docs/engine/navmesh-pathfinding.md`) — landed alongside
//!   `patrol_system` (M42.8), which shares [`step_oscillating_wander`]
//!   verbatim and needed the exact same signature extension; deferred out
//!   of Phase 3 specifically to avoid rushing that shared-primitive
//!   change in alongside `travel_system`'s simpler (non-shared, one-shot)
//!   integration. [`step_oscillating_wander`] itself still only decides
//!   *when* to pause/re-pick — the resident-tile waypoint queue is
//!   resolved and consumed by the caller (the generic
//!   [`oscillating_walk_system_inner`] both procedures run, #5580) and
//!   passed in as an override, since
//!   `WanderState`/`PatrolState` are save-registered `MUTABLE_DELTA_COLUMNS`
//!   and must not gain a path field (see `crate::components::NavPath`'s
//!   own doc for why the cache lives outside them entirely, same as
//!   every other locomotion system's).
//! - **No target-reference resolution.** The wander *center* is always the
//!   actor's own position on first tick, never a resolved PLDT FormID
//!   target — the same v0 simplification `SandboxBehavior` uses (Sandbox's
//!   2026-07-14 investigation into `NearReference` resolution found only
//!   ~12% of vanilla packages resolve to anything spawnable; the same
//!   reasoning applies here without needing a second investigation).
//! - **Walk cycle animated, locomotion engine-driven (M42.10).** While the
//!   actor moves, `npc_walk_animation_system` swaps its `AnimationPlayer`
//!   to the game's authored walk clip; the movement itself stays the
//!   fixed-speed `LOCOMOTION_WALK_SPEED` XZ step rather than the clip's
//!   root-motion delta, so feet can slide slightly where the authored
//!   stride disagrees with 100 u/s. Consuming `RootMotionDelta` as the
//!   movement source is the deferred polish pass.
//! - **Package re-evaluation is per in-game minute, not per frame.**
//!   `WanderBehavior` is installed at spawn (`npc_spawn/ai_package.rs`) and
//!   thereafter maintained by `ambient_ai_package_system` (M42.9 / #2652),
//!   which re-runs selection once per in-game minute per actor — and on an
//!   explicit `EvaluatePackageRequest` — replacing the behavior component
//!   when the winning PACK FormID changes. An actor whose Wander package
//!   falls out of schedule therefore does stop wandering, within a minute.
//!   What is *not* re-evaluated mid-package is this system's own state
//!   (target point, phase), which persists while the same package keeps
//!   winning.
//! - **Blocked legs re-pick, they don't grind (M42.10).** With the KCC
//!   behind every step, a straight-line fallback aimed into architecture
//!   now *hits* it. When the leg stays held for
//!   [`LOCOMOTION_STUCK_REPICK_SECS`] continuously (each step gaining under
//!   [`LOCOMOTION_BLOCKED_FRACTION`] of the requested move, or the walk
//!   stalled: [`crate::components::Headway`]), the walker re-picks a
//!   fresh deterministic target instead of pressing into the wall
//!   forever. Travel/Follow/Escort/Guard keep their authored semantics
//!   and may press against an obstacle until their own state machine
//!   resolves the leg.

use super::locomotion::{advance_stuck_repick, pop_reached_waypoint, step_toward_detailed};
use super::navmesh_path::resolve_cached_waypoints;
use crate::components::{NavPath, WalkStuckTimer};
use byroredux_core::ecs::components::{Transform, WanderBehavior, WanderPhase, WanderState};
use byroredux_core::ecs::{Component, EntityId, World};
use byroredux_core::math::{Quat, Vec3};
use std::collections::VecDeque;

/// Fallback wander radius (world units) around an actor's spawn position,
/// used when `WanderBehavior.wander_radius` is `None` (no PLDT / radius 0).
/// Reuses `sandbox.rs::SEAT_SEARCH_RADIUS`'s scale for consistency — both
/// are "how far does this ambient behavior reach without an authored
/// radius" defaults for the same class of FNV-interior/yard-scale content.
/// The value itself is the one shared fact
/// `locomotion::AI_PACKAGE_DEFAULT_RADIUS` (#5587).
const WANDER_DEFAULT_RADIUS: f32 = super::locomotion::AI_PACKAGE_DEFAULT_RADIUS;

/// Pause duration range (seconds) between walks. Engine default.
const WANDER_PAUSE_MIN: f32 = 3.0;
const WANDER_PAUSE_MAX: f32 = 8.0;

/// SplitMix64-style avalanche — same core as `npc_spawn/anim_clips.rs::idle_desync`,
/// extracted as a standalone step since Wander needs more than the two
/// fractions `idle_desync` packs from one seed (target angle, target
/// distance, and pause duration each need their own draw).
fn avalanche(seed: u64) -> u64 {
    let mut z = seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Deterministic per-(actor, pick, draw) seed. `draw_index` distinguishes
/// independent draws from the same `(form_id, pick_count)` pair (angle vs.
/// distance vs. pause duration) without them collapsing to the same value.
fn wander_seed(form_id: u32, pick_count: u32, draw_index: u64) -> u64 {
    let base = (form_id as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((pick_count as u64) << 32)
        .wrapping_add(draw_index)
        .wrapping_add(0x1234_5678);
    avalanche(base)
}

/// Map an avalanche hash to `[0, 1)`.
fn unit_frac(h: u64) -> f32 {
    ((h & 0xFFFF_FFFF) as f32) / (u32::MAX as f32 + 1.0)
}

/// Pick a new wander target: a random point within `radius` of `home` on
/// the XZ plane (Y is ground-snapped independently by the caller). Pure —
/// unit-tested directly, mirroring `idle_desync`'s test style.
///
/// `pub(crate)` — `travel_system` (M42.4) reuses this directly (always
/// with `pick_count = 0`, since Travel only picks once) as its
/// no-target-resolved fallback, rather than duplicating the hash logic.
pub(crate) fn pick_wander_target(home: Vec3, radius: f32, form_id: u32, pick_count: u32) -> Vec3 {
    let angle = unit_frac(wander_seed(form_id, pick_count, 0)) * std::f32::consts::TAU;
    let dist = unit_frac(wander_seed(form_id, pick_count, 1)) * radius;
    home + Vec3::new(angle.cos() * dist, 0.0, angle.sin() * dist)
}

/// Pick a new pause duration in `[WANDER_PAUSE_MIN, WANDER_PAUSE_MAX)`.
/// Pure — unit-tested directly.
///
/// `pub(crate)` — `step_oscillating_wander` below needs it, and
/// (transitively) so does `patrol_system` (M42.8).
pub(crate) fn pick_pause_duration(form_id: u32, pick_count: u32) -> f32 {
    let frac = unit_frac(wander_seed(form_id, pick_count, 2));
    WANDER_PAUSE_MIN + frac * (WANDER_PAUSE_MAX - WANDER_PAUSE_MIN)
}

/// Plain-value shape of one oscillating-walk actor's state, decoupled from
/// any specific ECS component type — both `WanderState` and `PatrolState`
/// (M42.8) convert to/from this rather than either depending on the
/// other's component type.
#[derive(Clone, Copy)]
pub(crate) struct OscillateWalk {
    pub home: Vec3,
    pub target: Vec3,
    pub phase: WanderPhase,
    pub pick_count: u32,
}

/// One tick of the shared "walk to a random point within `radius`, pause,
/// repeat" state machine — the core algorithm `wander_system` runs,
/// extracted so `patrol_system` (M42.8) can reuse it verbatim rather than
/// duplicating the phase-transition logic. v0 Patrol has no route data to
/// differ on (see `crates/plugin`'s `PROCEDURE_PATROL` doc for why), so
/// the two procedures share this exactly; only the ECS component types
/// (and their opt-in env gates) differ. Returns the new translation, the
/// new rotation (`None` when paused or already at target), and the
/// updated state.
///
/// `waypoint_override` (EX-16 item 3 Phase 4) — when `Some`, this is what
/// `step_toward` actually walks toward this tick instead of `state.target`
/// directly; the arrival/Walking→Paused-transition check still compares
/// against `state.target` unconditionally, so pausing only triggers once
/// the actor has truly walked the whole path to the final wander target,
/// not just reached an intermediate waypoint. `None` reproduces the exact
/// pre-Phase-4 straight-line behavior — the caller's own resident-tile
/// waypoint queue is what decides which one this call gets; this function
/// itself has no NAVM awareness at all, matching the "landed ahead of a
/// consumer that owns the actual pathing decision" shape every other
/// locomotion system in this codebase already uses (`step_toward` itself
/// knows nothing about NAVM either).
#[allow(clippy::too_many_arguments)] // Pure locomotion step with explicit authored inputs.
pub(crate) fn step_oscillating_wander(
    current: Vec3,
    current_rotation: Quat,
    dt: f32,
    physics: Option<&byroredux_physics::PhysicsWorld>,
    speed: f32,
    radius: f32,
    form_id: u32,
    mut state: OscillateWalk,
    waypoint_override: Option<Vec3>,
    stuck_secs: &mut f32,
    headway: &mut crate::components::Headway,
) -> (Vec3, Option<Quat>, OscillateWalk) {
    match state.phase {
        WanderPhase::Paused { remaining } => {
            let remaining = remaining - dt;
            if remaining <= 0.0 {
                state.pick_count = state.pick_count.wrapping_add(1);
                state.target = pick_wander_target(state.home, radius, form_id, state.pick_count);
                state.phase = WanderPhase::Walking;
            } else {
                state.phase = WanderPhase::Paused { remaining };
            }
            (current, None, state)
        }
        WanderPhase::Walking => {
            // Move on the XZ plane only — Y is re-derived from the ground
            // below, not interpolated toward the target's Y (which was
            // only ever a copy of `home.y` at pick time and drifts from
            // real terrain on sloped ground).
            let step_point = waypoint_override.unwrap_or(state.target);
            let step_xz = Vec3::new(step_point.x, current.y, step_point.z);
            let (new_pos, rotation, blocked) =
                step_toward_detailed(current, current_rotation, step_xz, dt, speed, physics);

            // M42.10 — a leg that grinds against a wall (straight-line
            // fallback aimed into architecture, or a hash-picked target
            // inside a collider), or that goes nowhere, re-picks instead of
            // pressing forever.
            let blocked = headway.held(blocked, new_pos, speed, dt);
            // The stuck timer rides the runtime-only `WalkStuckTimer`
            // component, not the save-shaped `WanderState`.
            if advance_stuck_repick(stuck_secs, blocked, dt) {
                state.pick_count = state.pick_count.wrapping_add(1);
                state.target = pick_wander_target(state.home, radius, form_id, state.pick_count);
            }

            let horiz_delta =
                Vec3::new(new_pos.x - state.target.x, 0.0, new_pos.z - state.target.z);
            if horiz_delta.length_squared()
                <= super::locomotion::LOCOMOTION_ARRIVAL_EPSILON
                    * super::locomotion::LOCOMOTION_ARRIVAL_EPSILON
            {
                state.phase = WanderPhase::Paused {
                    remaining: pick_pause_duration(form_id, state.pick_count),
                };
            }
            (new_pos, rotation, state)
        }
    }
}

/// What separates the oscillating-walk procedures at the ECS seam (#5580):
/// the behavior/state component pair and the authored radius field. The
/// gather, the [`step_oscillating_wander`] core, the cache handling and the
/// write-back are one generic [`oscillating_walk_system_inner`]; Wander and
/// Patrol (M42.8) each implement this on their behavior component and stay
/// independently selectable and inspectable, matching every other M42
/// procedure having its own component pair. Before #5580 `patrol.rs` carried
/// a ~130-line copy of the Wander system body with only these names changed.
pub(crate) trait OscillatingWalkProcedure: Component {
    /// The save-registered per-actor state (`WanderState` / `PatrolState`).
    type State: Component + Copy;
    /// Radius (world units) around spawn when the PLDT authors none.
    const DEFAULT_RADIUS: f32;
    /// The authored PLDT radius, `None` for none / zero.
    fn authored_radius(&self) -> Option<f32>;
    fn form_id(&self) -> u32;
    fn walk_of(state: &Self::State) -> OscillateWalk;
    fn state_of(walk: OscillateWalk) -> Self::State;
    /// Whether the walk's home is the actor's `EditorPlacement` rather than where it stood when the
    /// procedure began (a Near Editor Location package, #7225).
    fn homes_at_editor_placement(&self) -> bool {
        false
    }
}

impl OscillatingWalkProcedure for WanderBehavior {
    type State = WanderState;
    const DEFAULT_RADIUS: f32 = WANDER_DEFAULT_RADIUS;
    fn authored_radius(&self) -> Option<f32> {
        self.wander_radius
    }
    fn form_id(&self) -> u32 {
        self.form_id
    }
    fn homes_at_editor_placement(&self) -> bool {
        self.near_editor_location
    }
    fn walk_of(state: &WanderState) -> OscillateWalk {
        OscillateWalk {
            home: state.home,
            target: state.target,
            phase: state.phase,
            pick_count: state.pick_count,
        }
    }
    fn state_of(walk: OscillateWalk) -> WanderState {
        WanderState {
            home: walk.home,
            target: walk.target,
            phase: walk.phase,
            pick_count: walk.pick_count,
        }
    }
}

/// One actor's computed movement/state update for this tick, applied in
/// Pass 2 after all Pass-1 reads have dropped (mirrors `sandbox_seat_system`'s
/// two-pass read-then-write structure). Procedure-agnostic: the state rides
/// as the plain [`OscillateWalk`] and converts back at the write.
pub(crate) struct OscillateDecision {
    entity: EntityId,
    source_rotation: Quat,
    radius: f32,
    form_id: u32,
    /// `WalkStuckTimer.secs` snapshot (M42.10) — `0.0` when the component
    /// is absent. Mutated by the movement pass, written back in Pass 2.
    stuck_secs: f32,
    /// Authored stride speed (M42.11 `WalkSpeed`), engine default when
    /// absent.
    speed: f32,
    waypoint_override: Option<Vec3>,
    effective_goal: Vec3,
    waypoints: VecDeque<Vec3>,
    /// The leg's pathgrid switch, resolved with `waypoints`.
    grid: crate::components::GridWalk,
    translation: Vec3,
    /// `None` when the actor didn't move enough this tick to have a
    /// meaningful facing direction (e.g. paused, or already at target).
    rotation: Option<Quat>,
    state: OscillateWalk,
    /// The updated `NavPath` cache to write in Pass 2 (EX-16 item 3
    /// Phase 4) — `None` while paused (nothing to walk toward) or once
    /// the final wander target is reached (mirrors every other
    /// locomotion system's "drop the stale cache" posture), `Some`
    /// while actively walking a resident-tile path.
    nav_path: Option<NavPath>,
}

impl super::navmesh_path::WalkDecision for OscillateDecision {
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

/// Reusable per-frame scratch for [`oscillating_walk_system_inner`] —
/// captured by [`make_wander_system`] / `make_patrol_system` so the
/// `decisions` backing allocation survives across frames instead of being
/// re-declared `Vec::new()` every tick (#2033 / PERF-D1-2026-07-16-01),
/// mirroring `animation_system`'s `AnimScratch` (#1372).
#[derive(Default)]
pub(crate) struct OscillateScratch {
    decisions: Vec<OscillateDecision>,
}

/// Drive the walk-to-a-random-point-then-pause procedure `B` (Wander or
/// Patrol) for every actor carrying `B`. Registered
/// `add_exclusive(Stage::PostUpdate, …)` so it reads this frame's position
/// via `Transform` directly — NPC placement roots are propagation roots (no
/// `Parent`), so `Transform` == world position for them, same as
/// `sandbox_seat_system`.
pub(crate) fn oscillating_walk_system_inner<B: OscillatingWalkProcedure>(
    world: &World,
    dt: f32,
    scratch: &mut OscillateScratch,
) {
    // ── Pass 1a: gather component snapshots. `PhysicsWorld` is NOT
    // acquired in this scope, so it never overlaps the five storage read
    // guards (#3262, mirroring the #2134 sibling shape). ──
    scratch.decisions.clear();
    // #3256 — stamped onto every NavPath this system writes and compared on
    // every cache hit, so a NAVM tile streaming in (or out) invalidates cached
    // paths that goal distance alone would keep forever. Read once at function
    // scope: the resolve pass and the apply pass below are separate blocks and
    // must agree, and nothing can bump the counter between them (cell load /
    // unload runs in a different scheduler stage).
    let residency_generation = crate::components::navmesh_residency_generation(world);
    {
        let Some(behavior_q) = world.query::<B>() else {
            return;
        };
        let Some(transform_q) = world.query::<Transform>() else {
            return;
        };
        let state_q = world.query::<B::State>();
        let tile_q = super::navmesh_path::NavGraphs::of(world);
        let nav_path_q = world.query::<NavPath>();
        let stuck_q = world.query::<WalkStuckTimer>();
        let walk_speed_q = world.query::<crate::components::WalkSpeed>();
        for (entity, behavior) in behavior_q.iter() {
            let Some(transform) = transform_q.get(entity) else {
                continue;
            };
            let radius = behavior.authored_radius().unwrap_or(B::DEFAULT_RADIUS);
            let form_id = behavior.form_id();
            let state = match state_q.as_ref().and_then(|q| q.get(entity)) {
                Some(state) => B::walk_of(state),
                None => {
                    let Some(home) = super::travel::package_home(world, entity, behavior.homes_at_editor_placement(), transform.translation)
                        else { continue };
                    OscillateWalk {
                        home,
                        target: pick_wander_target(home, radius, form_id, 0),
                        phase: WanderPhase::Walking,
                        pick_count: 0,
                    }
                }
            };
            let stuck_secs = stuck_q
                .as_ref()
                .and_then(|q| q.get(entity))
                .map(|t| t.secs)
                .unwrap_or(0.0);
            let speed = crate::components::WalkSpeed::or_default(
                walk_speed_q.as_ref().and_then(|q| q.get(entity)),
            );
            // VATS-LIMB-006 - crippled legs shorten the stride.
            let speed = speed * crate::limbs::locomotion_mult(world, entity);

            // EX-16 item 3 Phase 4: only bother resolving a path while
            // actually walking this leg — mirrors `guard_system`'s same
            // "skip the resident-tile scan while nothing to walk toward"
            // shape (here: while `Paused`).
            let (waypoint_override, effective_goal, waypoints, grid) =
                if matches!(state.phase, WanderPhase::Walking) {
                    let cached = nav_path_q.as_ref().and_then(|q| q.get(entity));
                    let (effective_goal, waypoints, grid) = resolve_cached_waypoints(
                        cached,
                        tile_q.as_ref(),
                        transform.translation,
                        state.target,
                        0.0,
                        residency_generation,
                    );
                    (waypoints.front().copied(), effective_goal, waypoints, grid)
                } else {
                    (None, state.target, VecDeque::new(), Default::default())
                };

            scratch.decisions.push(OscillateDecision {
                entity,
                source_rotation: transform.rotation,
                radius,
                form_id,
                stuck_secs,
                speed,
                waypoint_override,
                effective_goal,
                waypoints,
                grid,
                translation: transform.translation,
                rotation: None,
                state,
                nav_path: None,
            });
        }
    }
    if scratch.decisions.is_empty() {
        return;
    }

    // ── Pass 1b: finish movement with only `PhysicsWorld` live. All
    // component guards from Pass 1a have dropped before this acquisition
    // (#3262). ──
    {
        let physics = world.try_resource::<byroredux_physics::PhysicsWorld>();
        for d in &mut scratch.decisions {
            let (new_pos, rotation, new_state) = step_oscillating_wander(
                d.translation,
                d.source_rotation,
                dt,
                physics.as_deref(),
                d.speed,
                d.radius,
                d.form_id,
                d.state,
                d.waypoint_override,
                &mut d.stuck_secs,
                &mut d.grid.headway,
            );
            if !d.waypoints.is_empty() {
                pop_reached_waypoint(new_pos, &mut d.waypoints);
            }
            d.translation = new_pos;
            d.rotation = rotation;
            d.state = new_state;
            // `Some` only while still walking — arriving (transition to
            // Paused) drops the cache, same "arrived, remove" posture
            // every other locomotion system in this codebase uses.
            d.nav_path = matches!(new_state.phase, WanderPhase::Walking).then(|| NavPath {
                goal: d.effective_goal,
                residency_generation,
                waypoints: std::mem::take(&mut d.waypoints),
                // The leg is held while the stuck clock runs: it is zeroed by a step that is
                // not held and by the re-pick it triggers.
                grid: d.grid.stepped(d.stuck_secs > 0.0, dt),
            });
        }
    }

    // ── Pass 2: apply writes (each a scoped single-type lock). The shared
    // Transform + NavPath tail (#5580), then the procedure's state. ──
    super::navmesh_path::write_back_walk(world, &mut scratch.decisions);
    if let Some(mut sq) = world.query_mut::<B::State>() {
        for d in &scratch.decisions {
            sq.insert(d.entity, B::state_of(d.state));
        }
    }
    // M42.10 — the stuck timer is runtime scratch: insert while it holds a
    // nonzero value, remove once cleared, so the sparse storage doesn't
    // accumulate zero-timers for every actor that ever brushed a corner.
    if let Some(mut sq) = world.query_mut::<WalkStuckTimer>() {
        for d in &scratch.decisions {
            if d.stuck_secs > 0.0 {
                sq.insert(d.entity, WalkStuckTimer { secs: d.stuck_secs });
            } else {
                sq.remove(d.entity);
            }
        }
    }
}

/// Wander system factory — returns a named system with a persistent
/// [`OscillateScratch`] (#2033 / PERF-D1-2026-07-16-01). Behavior is
/// identical to calling [`oscillating_walk_system_inner`] fresh every frame;
/// use this when wiring the system into the scheduler.
pub(crate) fn make_wander_system() -> impl FnMut(&World, f32) + Send + Sync {
    let mut scratch = OscillateScratch::default();
    move |world: &World, dt: f32| {
        oscillating_walk_system_inner::<WanderBehavior>(world, dt, &mut scratch);
    }
}

/// Named wrapper for `make_wander_system` so the scheduler sees a unique name.
pub(crate) struct WanderSystem {
    scratch: OscillateScratch,
}

impl WanderSystem {
    pub(crate) fn new() -> Self {
        Self { scratch: OscillateScratch::default() }
    }
}

impl byroredux_core::ecs::System for WanderSystem {
    fn run(&mut self, world: &byroredux_core::ecs::World, dt: f32) {
        oscillating_walk_system_inner::<WanderBehavior>(world, dt, &mut self.scratch);
    }

    fn name(&self) -> &'static str {
        "wander_system"
    }
}

/// Kept for test ergonomics — tests call this directly and don't need
/// persistent scratch. Production code uses [`make_wander_system`].
#[cfg(test)]
pub(crate) fn wander_system(world: &World, dt: f32) {
    oscillating_walk_system_inner::<WanderBehavior>(world, dt, &mut OscillateScratch::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::NavmeshTile;
    use crate::systems::navmesh_path::test_tiles::two_triangle_quad_scaled;

    #[test]
    fn pick_wander_target_is_deterministic_per_form_id_and_pick() {
        // Same (form_id, pick_count) → identical target every call (save/
        // reload + cell re-stream must re-derive the same point).
        let a = pick_wander_target(Vec3::ZERO, 512.0, 0x0010_A2F3, 3);
        let b = pick_wander_target(Vec3::ZERO, 512.0, 0x0010_A2F3, 3);
        assert_eq!(a, b);
    }

    #[test]
    fn pick_wander_target_stays_within_radius_and_varies_by_pick() {
        let home = Vec3::new(100.0, 20.0, -50.0);
        let radius = 300.0;
        let mut targets = Vec::new();
        for pick in 0..5 {
            let t = pick_wander_target(home, radius, 0x0100_0001, pick);
            let horiz = Vec3::new(t.x - home.x, 0.0, t.z - home.z);
            assert!(
                horiz.length() <= radius + 1e-3,
                "target {t:?} escaped radius {radius} around {home:?}"
            );
            assert_eq!(
                t.y, home.y,
                "target Y must stay at home.y (re-derived from terrain by the caller)"
            );
            targets.push(t);
        }
        // Sequential picks diverge (avalanche hash, not a fixed offset).
        assert!((targets[0] - targets[1]).length() > 1e-3);
        assert!((targets[1] - targets[2]).length() > 1e-3);
    }

    #[test]
    fn pick_wander_target_diverges_across_adjacent_form_ids() {
        // Bethesda hands FormIds out in sequential runs — adjacent ids must
        // not collapse to near-identical targets (avalanche, not linear).
        let home = Vec3::ZERO;
        let t0 = pick_wander_target(home, 500.0, 0x0100_0001, 0);
        let t1 = pick_wander_target(home, 500.0, 0x0100_0002, 0);
        assert!((t0 - t1).length() > 1.0);
    }

    #[test]
    fn pick_pause_duration_is_deterministic_and_in_range() {
        let a = pick_pause_duration(0xDEAD_BEEF, 1);
        let b = pick_pause_duration(0xDEAD_BEEF, 1);
        assert_eq!(a, b);
        for pick in 0..10 {
            let d = pick_pause_duration(0xABCD_EF01, pick);
            assert!(
                (WANDER_PAUSE_MIN..WANDER_PAUSE_MAX).contains(&d),
                "pause {d} outside [{WANDER_PAUSE_MIN},{WANDER_PAUSE_MAX})"
            );
        }
    }

    /// #7225 — a Near Editor Location Wander homes on the actor's editor placement, not on where it stood when
    /// the package began; any other Wander homes where it stands.
    #[test]
    fn a_near_editor_location_wander_homes_on_the_editor_placement() {
        let placement = Vec3::new(-300.0, 0.0, 40.0);
        let away = Vec3::new(500.0, 0.0, 500.0);
        for near_editor_location in [true, false] {
            let mut world = World::new();
            world.register::<WanderBehavior>();
            world.register::<WanderState>();
            world.register::<Transform>();
            world.register::<byroredux_core::ecs::components::EditorPlacement>();
            let actor = world.spawn();
            world.insert(actor, Transform::from_translation(away));
            world.insert(actor, byroredux_core::ecs::components::EditorPlacement { translation: placement });
            world.insert(actor, WanderBehavior { wander_radius: Some(200.0), form_id: 0x0002_0002, near_editor_location });
            wander_system(&world, 0.016);
            let home = world.get::<WanderState>(actor).expect("state inserted").home;
            assert_eq!(home, if near_editor_location { placement } else { away }, "near_editor_location {near_editor_location}");
        }
    }

    #[test]
    fn wander_system_moves_actor_toward_target_with_no_physics_world() {
        // Synthetic World with no PhysicsWorld resource — the ground-snap
        // raycast must be skipped (not panic), falling back to the
        // XZ-moved Y.
        let mut world = World::new();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<Transform>();

        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(Vec3::ZERO));
        world.insert(
            entity,
            WanderBehavior {
                wander_radius: Some(200.0),
                form_id: 0x0002_0002,
                near_editor_location: false,
            },
        );

        wander_system(&world, 0.5);

        let tq = world.query::<Transform>().expect("Transform registered");
        let t = tq.get(entity).expect("actor transform");
        assert!(
            t.translation.length() > 0.0,
            "actor should have moved from the origin on the first tick"
        );

        let sq = world
            .query::<WanderState>()
            .expect("WanderState registered");
        assert!(
            sq.get(entity).is_some(),
            "wander_system must lazily insert WanderState on first tick"
        );
    }

    /// #3262 regression guard: the component snapshot phase must finish
    /// before a real `PhysicsWorld` guard is acquired. Behavior remains
    /// unchanged when the optional resource is present.
    #[test]
    fn wander_system_moves_actor_with_a_real_physics_world_installed() {
        let mut world = World::new();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<Transform>();
        world.insert_resource(byroredux_physics::PhysicsWorld::new());

        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(Vec3::ZERO));
        world.insert(
            entity,
            WanderBehavior {
                wander_radius: Some(200.0),
                form_id: 0x0002_3262,
                near_editor_location: false,
            },
        );

        wander_system(&world, 0.5);

        let tq = world.query::<Transform>().expect("Transform registered");
        assert!(
            tq.get(entity).unwrap().translation.length() > 0.0,
            "actor should still move with a real PhysicsWorld present"
        );
    }

    /// Regression for #2033 / PERF-D1-2026-07-16-01. Pre-fix,
    /// `wander_system` declared `let mut decisions: Vec<WanderDecision> =
    /// Vec::new()` fresh every call — a per-frame allocation regardless of
    /// how it was driven. Post-fix, [`OscillateScratch::decisions`] is
    /// captured once by [`make_wander_system`] and reused via `clear()`
    /// each tick. Drives [`oscillating_walk_system_inner`] directly against the same
    /// persistent scratch across two ticks and asserts (a) the backing
    /// allocation's capacity doesn't grow on the second tick (the actual
    /// perf property this fix delivers) and (b) `len()` resets to 1 each
    /// tick rather than accumulating — the second assertion is what would
    /// actually catch a missing `clear()` call, since a growing `Vec`
    /// alone wouldn't be visible from outside without it.
    #[test]
    fn wander_scratch_reuses_allocation_across_frames() {
        let mut world = World::new();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<Transform>();

        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(Vec3::ZERO));
        world.insert(
            entity,
            WanderBehavior {
                wander_radius: Some(200.0),
                form_id: 0x0002_0002,
                near_editor_location: false,
            },
        );

        let mut scratch = OscillateScratch::default();
        oscillating_walk_system_inner::<WanderBehavior>(&world, 0.5, &mut scratch);
        assert_eq!(
            scratch.decisions.len(),
            1,
            "first tick must populate exactly one decision"
        );
        let cap_after_first = scratch.decisions.capacity();
        assert!(cap_after_first > 0);

        oscillating_walk_system_inner::<WanderBehavior>(&world, 0.5, &mut scratch);
        assert_eq!(
            scratch.decisions.len(),
            1,
            "clear() must reset len each frame, not accumulate stale decisions"
        );
        assert_eq!(
            scratch.decisions.capacity(),
            cap_after_first,
            "capacity must not grow on a second frame with the same entity count — \
             the backing allocation must be reused via clear(), not reallocated"
        );
    }

    // ── EX-16 item 3 Phase 4: single-tile NAVM pathing integration ──

    #[test]
    fn wander_system_routes_through_a_resident_navmesh_tile_instead_of_straight_line() {
        let mut world = World::new();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<Transform>();
        world.register::<NavmeshTile>();
        world.register::<NavPath>();

        let tile = world.spawn();
        world.insert(tile, NavmeshTile(two_triangle_quad_scaled(1000.0)));

        // Same non-mirror-symmetric pair every other locomotion module's
        // equivalent test uses.
        let current = Vec3::new(900.0, 0.0, 100.0);
        let target = Vec3::new(600.0, 0.0, 900.0);
        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(current));
        world.insert(
            entity,
            WanderBehavior {
                wander_radius: Some(1.0), // irrelevant: WanderState below fixes the target
                form_id: 0x0003_0001,
                near_editor_location: false,
            },
        );
        // Seed directly into a Walking leg toward a known target, instead
        // of the (deterministic but arithmetic-derived) hash-picked one.
        world.insert(
            entity,
            WanderState {
                home: current,
                target,
                phase: WanderPhase::Walking,
                pick_count: 0,
            },
        );

        wander_system(&world, 1.0); // 1s @ 100 u/s = 100 units of travel

        let expected_toward_waypoint = current.move_towards(Vec3::new(500.0, 0.0, 500.0), 100.0);
        let naive_straight_line = current.move_towards(target, 100.0);
        assert!(
            (expected_toward_waypoint - naive_straight_line).length() > 10.0,
            "test fixture must be non-degenerate: pathed and naive directions should differ"
        );

        let tq = world.query::<Transform>().expect("Transform registered");
        let moved_to = tq.get(entity).expect("actor transform").translation;
        assert!(
            (moved_to - expected_toward_waypoint).length() < 1e-3,
            "actor should step toward the shared-edge waypoint (500,0,500), got {moved_to:?}, \
             expected ~{expected_toward_waypoint:?} (naive straight-line would have been {naive_straight_line:?})"
        );

        let nq = world.query::<NavPath>().expect("NavPath registered");
        let path = nq.get(entity).expect("cached while walking this leg");
        assert_eq!(path.goal, target);
    }

    #[test]
    fn wander_system_skips_the_resident_tile_scan_and_drops_the_cache_while_paused() {
        let mut world = World::new();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<Transform>();
        world.register::<NavmeshTile>();
        world.register::<NavPath>();

        let tile = world.spawn();
        world.insert(tile, NavmeshTile(two_triangle_quad_scaled(1000.0)));

        let entity = world.spawn();
        world.insert(
            entity,
            Transform::from_translation(Vec3::new(10.0, 0.0, 10.0)),
        );
        world.insert(
            entity,
            WanderBehavior {
                wander_radius: Some(200.0),
                form_id: 0x0003_0002,
                near_editor_location: false,
            },
        );
        // Already paused, with a stale cached path left over from a
        // previous leg — must be dropped, not reused or extended.
        world.insert(
            entity,
            WanderState {
                home: Vec3::new(10.0, 0.0, 10.0),
                target: Vec3::new(10.0, 0.0, 10.0),
                phase: WanderPhase::Paused { remaining: 5.0 },
                pick_count: 0,
            },
        );
        world.insert(
            entity,
            NavPath {
                goal: Vec3::new(999.0, 0.0, 999.0),
                residency_generation: 0,
                waypoints: std::collections::VecDeque::from(vec![Vec3::new(999.0, 0.0, 999.0)]),
                grid: Default::default(),
            },
        );

        wander_system(&world, 0.5);

        let nq = world.query::<NavPath>().expect("NavPath registered");
        assert!(
            nq.get(entity).is_none(),
            "paused — nothing to walk toward this tick, stale cache must be cleared"
        );
    }

    /// AIP-WALK-003 — a leg that grinds against a wall takes the pathgrid after the controller has
    /// held it for 1.5 s, before the 2.5 s stuck clock re-picks the target.
    #[test]
    fn a_wander_leg_blocked_by_a_wall_takes_the_pathgrid_before_it_re_picks() {
        use crate::systems::navmesh_path::test_tiles::{grid_round_the_wall, walled_physics};
        let mut world = World::new();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<Transform>();
        world.register::<NavPath>();
        world.register::<WalkStuckTimer>();
        world.insert_resource(walled_physics());
        crate::components::spawn_pathgrid_tiles(&mut world, [&grid_round_the_wall()]);
        let home = Vec3::new(-100.0, 0.0, 0.0);
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(home));
        world.insert(actor, WanderBehavior { wander_radius: Some(1000.0), form_id: 0x0012_0001, near_editor_location: false });
        world.insert(
            actor,
            WanderState {
                home,
                target: Vec3::new(400.0, 0.0, 0.0),
                phase: WanderPhase::Walking,
                pick_count: 0,
            },
        );

        let mut tick = make_wander_system();
        let mut switched_at = None;
        // 100 units from the wall at 100 units/s: held from about 0.65 s, so the 1.5 s switch comes
        // at about 2.2 s and the 2.5 s re-pick would not come before 3.2 s.
        for i in 0..30 {
            tick(&world, 0.1);
            if world.get::<NavPath>(actor).is_some_and(|p| p.grid.on_grid) {
                switched_at = Some((i + 1) as f32 * 0.1);
                break;
            }
        }
        let t = switched_at.expect("a leg held against a wall must take the grid before the re-pick at 2.5 s");
        assert!(t >= crate::components::GridWalk::AFTER_BLOCKED_SECS, "switched at {t}s");
    }

    /// #7464 — Wander counts a leg that gets nowhere as held: it takes the pathgrid, then
    /// re-picks its target.
    #[test]
    fn a_wander_leg_getting_nowhere_takes_the_pathgrid_and_then_re_picks() {
        let mut world = World::new();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<Transform>();
        world.register::<NavPath>();
        world.register::<WalkStuckTimer>();
        let actor = world.spawn();
        world.insert(actor, Transform::from_translation(Vec3::ZERO));
        world.insert(actor, WanderBehavior { wander_radius: Some(1000.0), form_id: 0x0012_0001, near_editor_location: false });
        world.insert(actor, WanderState { home: Vec3::ZERO, target: Vec3::new(400.0, 0.0, 0.0), phase: WanderPhase::Walking, pick_count: 0 });
        let mut tick = make_wander_system();

        crate::systems::navmesh_path::test_tiles::assert_a_walk_going_nowhere_takes_the_grid(&world, actor, &mut tick);
        let picks = |world: &World| world.get::<WanderState>(actor).expect("state").pick_count;
        assert_eq!(picks(&world), 0, "the grid is tried before the target is given up");
        for _ in 0..13 {
            tick(&world, 0.1);
            world.query_mut::<Transform>().unwrap().get_mut(actor).unwrap().translation = Vec3::ZERO;
        }
        assert_eq!(picks(&world), 1, "still nowhere a second later: the 2.5 s clock re-picks");
    }
}
