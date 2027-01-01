//! Shared straight-line walk-to-point locomotion step, used by every AI
//! locomotion procedure (Wander/Travel/Follow/Escort/Guard/Patrol) — the
//! systems that need an actor to physically move. Extracted once a
//! second consumer needed the exact same ground-snap + turn-to-face math;
//! each system still owns its own higher-level state machine (Wander
//! oscillates Walking ⇄ Paused forever, Travel goes Walking → terminal
//! once), only the per-tick move itself is shared.
//!
//! M42.10 — the per-tick move is now physics-backed: with a
//! `PhysicsWorld` present, [`step_toward`] drives the XZ displacement
//! through Rapier's kinematic character controller (collide-and-slide,
//! autostep, ground snap — see [`step_toward_detailed`] for the full
//! parameterization), so a walking NPC is blocked by walls and clutter
//! instead of ghosting through them, and only falls back to the raw XZ
//! move + `cast_ray_down` snap when no physics world is installed.
//!
//! [`step_toward`] itself still knows nothing about NAVM — it walks
//! straight at whatever point it's given. Single-tile NAVM pathing
//! (EX-16 item 3, `docs/engine/navmesh-pathfinding.md`) sits one layer
//! up: [`step_along_waypoints_detailed`]/[`pop_reached_waypoint`] below turn a
//! cached waypoint queue (`crate::components::NavPath`, resolved via
//! `navmesh_path::path_from_resident_tiles`) into the single point
//! `step_toward` steps toward each tick, so a wall or obstacle *within* a
//! resident tile's navmesh is routed around; a destination beyond the
//! actor's own tile (Phase 2, genuinely blocked — see the design doc)
//! still falls back to a straight line for the unreachable remainder.

use byroredux_core::math::{Quat, Vec3};
use std::collections::VecDeque;

// #6711 — the constant lives in `components::ai_anim` beside `WalkSpeed::or_default`,
// its fallback reader, so `components` does not reach up into `systems`.
pub(crate) use crate::components::LOCOMOTION_WALK_SPEED;

/// #5587 — the fallback radius (world units) every M42 AI procedure uses
/// when its `PACK` data authors no radius (a missing PLDT or radius 0):
/// "how far does this ambient behavior reach without an authored radius"
/// for FNV-interior/yard-scale content. One fact — it was copied as five
/// per-procedure `*_DEFAULT_RADIUS` constants that cross-referenced each
/// other in prose to stay in step; wander/patrol/travel/guard/escort all
/// point here now, and a retune moves them together.
pub(crate) const AI_PACKAGE_DEFAULT_RADIUS: f32 = 512.0;

/// Distance (world units) within which an actor is considered to have
/// arrived at its target.
pub(crate) const LOCOMOTION_ARRIVAL_EPSILON: f32 = 8.0;

/// Facing turn rate (fraction of the remaining turn closed per second,
/// clamped to `[0,1]` per tick via `(LOCOMOTION_TURN_RATE * dt).clamp(0.0, 1.0)`
/// as the `Quat::slerp` interpolation factor). Engine default.
pub(crate) const LOCOMOTION_TURN_RATE: f32 = 4.0;

/// Turn an actor's local forward axis (`-Z`) along a horizontal direction.
pub(crate) fn facing(dx: f32, dz: f32) -> Quat {
    Quat::from_rotation_y((-dx).atan2(-dz))
}

/// Raycast origin is lifted this far above the actor's last known Y
/// before casting down, so walking uphill doesn't cast from underground:
/// the capsule's centre, which is under the head and so under any ceiling
/// the actor fits beneath. It was 256, and in an interior the first solid
/// under a ray from that high is the roof: an actor the KCC reported
/// airborne for one tick under a low ceiling was set down on top of the
/// building (Moth catacombs, 595 to 916 in two ticks, AIP-WALK-003).
pub(crate) const LOCOMOTION_GROUND_RAY_UP_OFFSET: f32 =
    LOCOMOTION_NPC_CAPSULE_HALF_HEIGHT + LOCOMOTION_NPC_CAPSULE_RADIUS;

/// M42.10 — NPC KCC capsule half-height (BU, excludes caps), matching the
/// shape-less-actor fallback collider (`install_fallback_actor_collider`,
/// `npc_spawn/fallback_physics.rs`) so every walking NPC sweeps with the same body the
/// combat ray targeting already assumes. Derived from the shared const
/// pair, not copied (#4689 — a retune of the fallback body now moves the
/// KCC with it instead of silently diverging).
pub(crate) const LOCOMOTION_NPC_CAPSULE_HALF_HEIGHT: f32 =
    crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_HALF_HEIGHT;
/// M42.10 — NPC KCC capsule radius (BU). Total height
/// `2 * (32 + 20) = 104` BU ≈ 1.5 m at the 70 BU/m Havok scale.
pub(crate) const LOCOMOTION_NPC_CAPSULE_RADIUS: f32 =
    crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_RADIUS;
/// M42.10 — autostep ceiling (BU). The KCC default 32 BU (~46 cm at 70
/// BU/m) is sized to canonical Bethesda stair treads; NPC locomotion has
/// no reason to diverge from the player controller's step, so this reads
/// `CharacterController::HUMAN` directly (#4689).
pub(crate) const LOCOMOTION_NPC_STEP_HEIGHT: f32 =
    byroredux_physics::CharacterController::HUMAN.step_height;
/// M42.10 — autostep minimum platform width (BU). 8 BU handles FNV
/// doorsteps whose treads are often 8-16 BU deep (same rationale as the
/// player's `CharacterController::step_min_width`, shared by derivation).
pub(crate) const LOCOMOTION_NPC_STEP_MIN_WIDTH: f32 =
    byroredux_physics::CharacterController::HUMAN.step_min_width;
/// M42.10 / #5539 — ground-snap distance (BU) for the NPC KCC. **0**:
/// disabled. Rapier 0.36 fires snap on every horizontal move from inside
/// the contact-offset band, and its snap cast — applied unchecked, past
/// the collision clamp — misreads CONVEX floors there; against the
/// probe-bounded vertical request that produced a runaway (probe reads a
/// phantom-deep surface → requests descent → snap pushes below the band
/// → deeper phantom; measured sinking 1.3+ BU in 100 frames on a cuboid
/// slab). The stay-attached-to-downslopes job snap used to do now belongs
/// to the pre-move support probe (`step_toward_detailed`): it requests
/// exactly the descent to resting contact each frame, bounded by the
/// step height, and the collision clamp bounds it — no unchecked
/// application. TriMesh terrain was never affected either way. Ledges
/// are the [`LOCOMOTION_MAX_DROP`] fallback ray's job, unchanged.
pub(crate) const LOCOMOTION_NPC_SNAP_TO_GROUND: f32 = 0.0;
/// M42.10 — max climbable slope (degrees). KCC default 50°, shared with
/// the player controller by derivation (#4689).
pub(crate) const LOCOMOTION_NPC_MAX_SLOPE_DEG: f32 =
    byroredux_physics::CharacterController::HUMAN.max_slope_climb_deg;
/// M42.10 — KCC contact skin offset (BU). Derived from `ContactConfig::
/// DEFAULT.kcc_offset_bu` (4 BU ≈ 5.7 cm at the Havok scale); NPC
/// locomotion reads no resource, so the default is pinned as a constant
/// and the invariant `> 2 * contact skin` from #2885 is inherited. A
/// retune of the resource default now reaches NPCs in the same commit
/// (#4689 — the copy previously aged independently).
pub(crate) const LOCOMOTION_NPC_KCC_OFFSET_BU: f32 =
    byroredux_physics::ContactConfig::DEFAULT.kcc_offset_bu;
/// M42.10 — when the KCC reports the actor airborne after a step (walked
/// off a ledge, or spawned over a hole), the legacy downward ray may only
/// relocate the actor this far before it is judged to be genuinely
/// falling/floating rather than "standing on ground far below". The
/// pre-KCC behavior snapped to *any* solid within 4096 BU below —
/// walking off an exterior ledge teleported the actor to the terrain
/// under the interior shell in a single tick.
pub(crate) const LOCOMOTION_MAX_DROP: f32 = 256.0;
/// M42.10 — a step counts as **blocked** when it gained less than this fraction
/// of the requested horizontal move **toward where it was aimed** (the rest eaten
/// by a wall/furniture contact). Deliberately lenient: a 50-degree climb still
/// gains 0.41, and a slide along a wall met up to 30 degrees off head-on reads
/// as blocked, a more glancing one does not.
///
/// #7464 — it measured how far the step moved in any direction. The Moth priest
/// walked into a diagonal wall in a two-step cycle, one step sliding along it and
/// away from the target and the next straight back, which gained nothing but
/// moved about a quarter of a step each time. Often enough one cleared the
/// quarter to restart both stuck timers.
pub(crate) const LOCOMOTION_BLOCKED_FRACTION: f32 = 0.25;
/// How far from where it is embedded (BU, nearest first) a blocked walker looks for a place to stand
/// when its capsule is inside solid geometry. Beds and benches are a body-length or two across, so the
/// last ring clears any of them; a wider search would start to cross walls.
pub(crate) const LOCOMOTION_STAND_UP_RADII: [f32; 5] = [16.0, 32.0, 48.0, 72.0, 96.0];
/// Directions tried on each [`LOCOMOTION_STAND_UP_RADII`] ring: evenly spaced, the one the walker is
/// heading in first, then alternating either side of it.
pub(crate) const LOCOMOTION_STAND_UP_DIRECTIONS: usize = 16;
/// M42.10 — how long (seconds) an oscillating walker (Wander/Patrol) may
/// stay continuously blocked before it re-picks its target instead of
/// grinding into the obstacle forever. Straight-line fallback legs (no
/// resident navmesh tile) can legitimately aim into architecture; a
/// deterministic re-pick gives the actor a fresh direction, matching the
/// save-stable no-RNG convention of the rest of Wander.
pub(crate) const LOCOMOTION_STUCK_REPICK_SECS: f32 = 2.5;

/// One tick of straight-line walk-toward-target (M42.10 revision).
///
/// With a `PhysicsWorld` present, the XZ move is driven through Rapier's
/// `KinematicCharacterController` via `PhysicsWorld::move_character`
/// (collide-and-slide against fixed colliders, autostep up stair treads,
/// ground snap on terrain rolls) — the same body the player controller
/// uses, parameterized for NPCs. This is the "active physics" half of
/// NPC locomotion: an NPC no longer ghosts through walls. What the sweep
/// does NOT do (#4690 — the old doc overclaimed both): it does not SHOVE
/// dynamic clutter (blocked, but no collision impulses, and autostep
/// refuses dynamic bodies), and the `ACTOR_BONE_GROUP` mask excludes
/// EVERY actor's bones, so NPC-vs-NPC contact is ghosted by design
/// (`byroredux_physics::
/// actor_move_interaction_groups`), the multi-body analogue of the
/// `cast_ray_down` self-hit fix (#2873). When the KCC reports the actor
/// airborne after the step, a downward ray (clamped to
/// [`LOCOMOTION_MAX_DROP`]) decides between "ground just out of snap
/// range" and "genuinely over a drop".
///
/// Without a `PhysicsWorld` (synthetic test worlds), falls back to the
/// original unobstructed XZ move so the pure-geometry tests stay
/// meaningful.
///
/// `target_xz` should have `.y` pre-set to `current.y` by the caller
/// (only `.x`/`.z` are meaningful here — `.y` is re-derived from the
/// ground below, not interpolated toward a stale authored/picked Y that
/// drifts from real terrain on sloped ground). Returns the new position,
/// and, when the actor moved enough this tick to have a meaningful
/// facing direction, the new rotation (`None` when already at the
/// target — e.g. paused, or arrived).
pub(crate) fn step_toward(
    current: Vec3,
    current_rotation: Quat,
    target_xz: Vec3,
    dt: f32,
    speed: f32,
    physics: Option<&byroredux_physics::PhysicsWorld>,
) -> (Vec3, Option<Quat>) {
    let (new_pos, rotation, _blocked) =
        step_toward_detailed(current, current_rotation, target_xz, dt, speed, physics);
    (new_pos, rotation)
}

/// The unit horizontal direction from `from` to `to`, level (no Y); `+X` when the two stand on one
/// spot, so a push or a flight always goes somewhere. What fleeing and a knockdown push share (#6150).
pub(crate) fn level_away(from: Vec3, to: Vec3) -> Vec3 {
    let away = Vec3::new(to.x - from.x, 0.0, to.z - from.z).normalize_or_zero();
    if away == Vec3::ZERO {
        Vec3::X
    } else {
        away
    }
}

/// [`step_toward`], plus a `blocked` flag: `true` when the tick asked for
/// meaningful horizontal motion and gained less than
/// [`LOCOMOTION_BLOCKED_FRACTION`] of it toward the target. `step_toward` discards the flag;
/// the oscillating walkers (Wander/Patrol) consume it to re-pick targets
/// they are grinding against instead of pressing into a wall forever.
///
/// A blocked step of an actor whose capsule axis is inside solid geometry is not a wall to re-pick
/// around but a start the sweep cannot leave (a seat's root left in the furniture's collision):
/// [`stand_up_point`] sets it down on the nearest clear floor and the step reports `blocked = false`.
pub(crate) fn step_toward_detailed(
    current: Vec3,
    current_rotation: Quat,
    target_xz: Vec3,
    dt: f32,
    speed: f32,
    physics: Option<&byroredux_physics::PhysicsWorld>,
) -> (Vec3, Option<Quat>, bool) {
    let desired_xz = Vec3::new(target_xz.x - current.x, 0.0, target_xz.z - current.z);
    let desired_length = desired_xz.length();

    let mut new_pos = current.move_towards(target_xz, speed * dt);
    let mut blocked = false;

    if let Some(pw) = physics {
        // KCC sweep. The capsule is centered at `position`, so the actor's
        // feet position is lifted by half the capsule height before the
        // query and the resulting translation delta applied back to the
        // feet directly (a delta is reference-point independent).
        let lift = LOCOMOTION_NPC_CAPSULE_HALF_HEIGHT + LOCOMOTION_NPC_CAPSULE_RADIUS;
        // #5539 — rapier 0.36's snap-to-ground now fires on every
        // horizontal move (the `<= 0.0` vertical trigger, 0.36
        // `character_controller.rs:466`), and from a configuration already
        // inside the 4 BU contact-offset band the downward shape cast
        // against a CONVEX floor misreads its time of impact — snap then
        // applied the misread unchecked, sinking NPCs knee- to waist-deep
        // into box / convex-hull floors and through thin ones, while the
        // KCC still reported `grounded`, so the clamped fallback ray below
        // never corrected it. The NPC step now owns its vertical exactly,
        // in the spirit of the player's #2857 treatment but with a RAY
        // for the gap measurement: the capsule shape-cast misreads
        // against convex slabs from inside the band by a little every
        // time, and feeding that phantom into an "exact" request ran away
        // (measured: a steady ~0.4 BU/frame descent that neither the
        // probe nor the collision clamp caught, because the capsule never
        // leaves the band the clamp lives in). A straight-down ray hits
        // the floor's top face exactly on every geometry kind, so the
        // requested descent is exact and snap (now 0,
        // [`LOCOMOTION_NPC_SNAP_TO_GROUND`]) has nothing to amplify.
        let kcc_offset = LOCOMOTION_NPC_KCC_OFFSET_BU.max(0.0);
        let probe = pw.cast_ray_down(
            Vec3::new(current.x, current.y + lift, current.z),
            lift + LOCOMOTION_NPC_STEP_HEIGHT + kcc_offset,
            None,
        )
;
        // Clamped to the remaining distance (`move_towards` semantics) so
        // the final step of a leg lands on the target instead of
        // overshooting past it. `speed` is the actor's authored stride
        // (M42.11 `WalkSpeed`) falling back to LOCOMOTION_WALK_SPEED.
        let desired = if desired_length > 1e-6 {
            let step = (speed * dt).min(desired_length);
            desired_xz * (step / desired_length)
        } else {
            Vec3::ZERO
        };
        // What this tick asked for horizontally: one step, not the whole way to the target.
        let requested = desired.length();
        // Exactly to resting contact — `offset` above the support — and no
        // further. Signed on purpose: a capsule that crept slightly BELOW
        // the band is lifted back (the player controller's anti-drift
        // property, `character.rs` #2857). Bounded below by the step height
        // (a legitimate step-down still resolves in one frame) and above by
        // the offset (the correction can never launch the capsule). No
        // support within a step of the feet = walked off a ledge or a
        // hole: request the horizontal move alone and let the clamped
        // fallback ray below decide.
        let horizontal = desired;
        let desired = match probe {
            Some(surface_y) => {
                let correction = -(current.y - surface_y - kcc_offset);
                desired + Vec3::Y * correction.clamp(-LOCOMOTION_NPC_STEP_HEIGHT, kcc_offset)
            }
            None => desired,
        };
        // `from` is how far from the actor's current feet the sweep starts.
        let sweep = |from: Vec3, desired_translation: Vec3| {
            pw.move_character(byroredux_physics::CharacterMoveParams {
                capsule_half_height: LOCOMOTION_NPC_CAPSULE_HALF_HEIGHT,
                capsule_radius: LOCOMOTION_NPC_CAPSULE_RADIUS,
                position: Vec3::new(current.x, current.y + lift, current.z) + from,
                desired_translation,
                dt,
                max_slope_climb_deg: LOCOMOTION_NPC_MAX_SLOPE_DEG,
                step_height: LOCOMOTION_NPC_STEP_HEIGHT,
                step_min_width: LOCOMOTION_NPC_STEP_MIN_WIDTH,
                snap_to_ground: LOCOMOTION_NPC_SNAP_TO_GROUND,
                exclude_collider: None,
                filter_groups: Some(byroredux_physics::actor_move_interaction_groups()),
                kcc_offset_bu: LOCOMOTION_NPC_KCC_OFFSET_BU,
            })
        };
        // #7454 — a sweep moves in a straight line, so where the ground bends away it ends a little above
        // it, and past Rapier's 0.05-unit ground tolerance that reads as airborne. How far above grows with
        // the step: the Moth priest's ramp held at long frames and let him through at short ones. A walker
        // that had support under it is lowered back on, by no more than the step it took. Left airborne,
        // the move goes to the ledge fallback ray below, which reads the floor under the capsule's centre
        // and on a slope sets the feet down inside it.
        let supported = probe.is_some();
        let settle = |mut moved: byroredux_physics::CharacterMoveResult| {
            let reach = requested.min(LOCOMOTION_NPC_STEP_HEIGHT);
            if !moved.grounded && supported && reach > 1e-6 {
                let lowered = sweep(moved.translation, Vec3::NEG_Y * reach);
                if lowered.grounded {
                    moved.translation += lowered.translation;
                    moved.grounded = true;
                }
            }
            moved
        };
        let mut result = settle(sweep(Vec3::ZERO, desired));
        // AIP-WALK-003 — the support correction above is a *descent* request whenever the capsule rests a
        // little above its contact band, and the support ray reads the floor under the feet, not the slope
        // ahead. Into a climbable upslope the downward part cancels the climb: on the Moth catacombs'
        // 47-degree ramp (limit 50) the projected step along the slope came to zero and the priest stood
        // against it for ever. A step that made no horizontal headway is repeated without the vertical
        // part, which is how the player controller climbs it.
        if desired.y < 0.0 && requested > 1e-6 {
            let headway = |t: Vec3| Vec3::new(t.x, 0.0, t.z).length();
            if headway(result.translation) < requested * LOCOMOTION_BLOCKED_FRACTION {
                let retry = settle(sweep(Vec3::ZERO, horizontal));
                // Grounded only: see `settle` for what the fallback ray does with an airborne move.
                if retry.grounded && headway(retry.translation) > headway(result.translation) {
                    result = retry;
                }
            }
        }
        new_pos = current + result.translation;

        if !result.grounded {
            // Airborne after the step — ledge or hole. The KCC's snap only
            // reaches [`LOCOMOTION_NPC_SNAP_TO_GROUND`]; use the legacy
            // downward ray, clamped to [`LOCOMOTION_MAX_DROP`], to catch
            // "ground slightly beyond snap range" without teleporting the
            // actor to the bottom of an exterior cell. `None` is correct
            // here, not a gap (#2873, fixed) — the actor's own ~18
            // keyframed bone bodies all carry `ACTOR_BONE_GROUP` and are
            // masked out by the group filter, exactly as in the KCC sweep.
            let ray_origin = Vec3::new(new_pos.x, new_pos.y + LOCOMOTION_GROUND_RAY_UP_OFFSET, new_pos.z);
            if let Some(ground_y) = pw.cast_ray_down(
                ray_origin,
                LOCOMOTION_GROUND_RAY_UP_OFFSET + LOCOMOTION_MAX_DROP,
                None,
            ) {
                new_pos.y = ground_y;
            }
            // No collider hit (synthetic world, or a genuinely bottomless
            // drop) → keep the KCC result rather than snapping to a wrong
            // height.
        }

        if requested > 1e-6 {
            let moved_xz = Vec3::new(new_pos.x - current.x, 0.0, new_pos.z - current.z);
            // `requested` is positive only when there is somewhere to go, so the length is too.
            let gained = moved_xz.dot(desired_xz) / desired_length;
            blocked = gained < requested * LOCOMOTION_BLOCKED_FRACTION;
        }
        // A walker that cannot move because it starts inside solid geometry is not blocked by it: the
        // sweep meets the surface it is already in at time zero and goes nowhere, for ever.
        if blocked
            && let Some(stood) = stand_up_point(pw, current, desired_xz / desired_length)
        {
            log::debug!(
                "[locomotion] embedded in solid geometry at ({:.1},{:.1},{:.1}): stood up at ({:.1},{:.1},{:.1})",
                current.x, current.y, current.z, stood.x, stood.y, stood.z,
            );
            new_pos = stood;
            blocked = false;
        }
    }

    let delta = Vec3::new(target_xz.x - current.x, 0.0, target_xz.z - current.z);
    let rotation = if delta.length_squared() > 1e-6 {
        let desired_rot = facing(delta.x, delta.z);
        let t = (LOCOMOTION_TURN_RATE * dt).clamp(0.0, 1.0);
        Some(current_rotation.slerp(desired_rot, t))
    } else {
        None
    };

    (new_pos, rotation, blocked)
}

/// The NPC walk capsule as the spawn probes take a body: the walker's dimensions on the human step and
/// slope limits, so the stand-up search judges a floor walkable by the rule the sweep walks it by.
fn npc_body() -> byroredux_physics::CharacterController {
    byroredux_physics::CharacterController {
        half_height: LOCOMOTION_NPC_CAPSULE_HALF_HEIGHT,
        radius: LOCOMOTION_NPC_CAPSULE_RADIUS,
        step_height: LOCOMOTION_NPC_STEP_HEIGHT,
        step_min_width: LOCOMOTION_NPC_STEP_MIN_WIDTH,
        max_slope_climb_deg: LOCOMOTION_NPC_MAX_SLOPE_DEG,
        ..byroredux_physics::CharacterController::HUMAN
    }
}

/// Where an actor standing at `feet` with its capsule's axis inside solid geometry can stand instead — the
/// nearest clear, walkable spot, looked for ring by ring ([`LOCOMOTION_STAND_UP_RADII`]) with the way
/// it is heading (`toward`, unit, level) tried first. `None` when the capsule is not embedded at all,
/// or when nothing within reach is clear.
///
/// Rapier's character sweep cannot walk an actor out of a collider it already overlaps: it meets the
/// surface at time zero and every step gains nothing. An actor gets there when something sets it
/// down on a marker inside the furniture's own collision — a sandbox seat is exactly that, and the
/// package handover that ends the seat leaves the root where the seat put it. Skyrim's Alvor and
/// Dorthe stood in their beds' collision at boot and never moved. Standing up means getting out of
/// the furniture; this is the one place every walker passes, so it does that for all of them.
///
/// Every candidate goes through the spawn ladder's floor probe ([`crate::scene::probe_walkable_floor_in`]:
/// walkable support below, room for the capsule on it), so the stand-up never sets an actor inside
/// something else. Support above a step's height from the feet is refused, so a bed's headboard rail
/// or a table top is not somewhere to stand. The route must also clear every solid except
/// the furniture the walker is already inside (#8202).
pub(crate) fn stand_up_point(
    pw: &byroredux_physics::PhysicsWorld,
    feet: Vec3,
    toward: Vec3,
) -> Option<Vec3> {
    let body = npc_body();
    let kcc_offset = LOCOMOTION_NPC_KCC_OFFSET_BU.max(0.0);
    // Embedded is the capsule's AXIS, thickened by the contact skin, inside geometry — not its shell. The
    // sweep leaves a walker with the shell several units into a mesh's edge (measured against Skyrim's beds:
    // up to 12 BU deep, then blocked there for good), and standing that actor up would only walk it back into
    // the same edge; an actor set down on a marker inside the furniture overlaps even a 1 BU capsule.
    // Tested where the walk holds the capsule, `kcc_offset` above its support, over the body's own height: an
    // actor placed with its feet on the floor's surface (authored spawns, a seat's root) touches the floor,
    // and that is not being inside anything.
    let lift = Vec3::Y * (body.half_height + body.radius);
    let centre = feet + Vec3::Y * kcc_offset + lift;
    let path_clear = pw.capsule_escape_probe(centre, body.half_height, body.radius, kcc_offset)?;
    let step = std::f32::consts::TAU / LOCOMOTION_STAND_UP_DIRECTIONS as f32;
    for radius in LOCOMOTION_STAND_UP_RADII {
        for k in 0..LOCOMOTION_STAND_UP_DIRECTIONS {
            // 0, +1, -1, +2, -2 ... +8 steps off the heading: every direction once, nearest the heading first.
            let steps = k.div_ceil(2) as f32 * if k % 2 == 1 { 1.0 } else { -1.0 };
            let direction = Quat::from_rotation_y(steps * step) * toward;
            let (x, z) = (feet.x + direction.x * radius, feet.z + direction.z * radius);
            let Some(surface_y) = crate::scene::probe_walkable_floor_in(pw, x, z, feet.y, body, kcc_offset, None) else {
                continue;
            };
            let stood = Vec3::new(x, surface_y + kcc_offset, z);
            if surface_y <= feet.y + body.step_height && path_clear(stood + lift) {
                return Some(stood);
            }
        }
    }
    None
}

/// M42.10 — accumulate a blocked-stuck timer and decide whether the
/// oscillating walker should re-pick its target this tick. Shared by
/// `step_oscillating_wander` (Wander) and Patrol's identical conversion so
/// both procedures unstick identically. The `secs` cell is the caller's
/// per-actor [`crate::components::WalkStuckTimer`] scratch; persistence
/// across ticks lives there, not in the save-shaped `WanderState`/
/// `PatrolState`.
///
/// Returns `true` exactly when the timer crossed
/// [`LOCOMOTION_STUCK_REPICK_SECS`] this tick (the caller re-picks and the
/// timer resets). Unblocked ticks clear the timer immediately — brushing a
/// corner for a frame must not poison the next leg.
pub(crate) fn advance_stuck_repick(secs: &mut f32, blocked: bool, dt: f32) -> bool {
    if !blocked {
        *secs = 0.0;
        return false;
    }
    *secs += dt;
    if *secs >= LOCOMOTION_STUCK_REPICK_SECS {
        *secs = 0.0;
        true
    } else {
        false
    }
}

/// Pop `waypoints`' front entry once `new_pos` has arrived within
/// [`LOCOMOTION_ARRIVAL_EPSILON`] of it. Split out from
/// [`step_along_waypoints_detailed`] below so a caller whose own `step_toward`
/// call is nested inside another function — `wander_system`'s
/// `step_oscillating_wander`, which must keep deciding the Walking→Paused
/// transition itself — can still share the exact same pop decision
/// rather than re-deriving the epsilon comparison.
pub(crate) fn pop_reached_waypoint(new_pos: Vec3, waypoints: &mut VecDeque<Vec3>) {
    let Some(&next) = waypoints.front() else {
        return;
    };
    let delta = Vec3::new(new_pos.x - next.x, 0.0, new_pos.z - next.z);
    if delta.length_squared() <= LOCOMOTION_ARRIVAL_EPSILON * LOCOMOTION_ARRIVAL_EPSILON {
        waypoints.pop_front();
    }
}

/// [`step_toward`], but stepping toward the *next unconsumed waypoint* in
/// `waypoints` instead of straight at `goal` — the shape every "frozen
/// destination" locomotion system (Travel, Guard, Escort's lead phase)
/// and every "live destination" one (Follow, Escort's collect phase)
/// both need, once each resolves its own `waypoints` queue via
/// `navmesh_path::resolve_cached_waypoints`. Falls back to walking
/// straight at `goal` when `waypoints` is empty (no resident-tile path
/// was found) — identical to every pre-pathing caller's prior behavior.
///
/// Deliberately does **not** decide "has the actor arrived at `goal`
/// overall" — callers already compute that themselves against their own
/// criterion (an epsilon for Travel/Guard/Escort's lead phase, a
/// stand-off distance for Follow/Escort's collect phase), so this only
/// owns the waypoint-consumption mechanics every caller shares. Returns
/// the new position/rotation from the underlying `step_toward` call and
/// `waypoints` with the just-reached entry (if any) popped.
///
/// Also returns the underlying step's `blocked` flag (see
/// [`step_toward_detailed`]) — for movers that must notice a held walk
/// (through [`crate::components::GridWalk::walked`], which adds the stall test)
/// to take the pathgrid (AIP-WALK-003) rather than grinding into an obstacle.
pub(crate) fn step_along_waypoints_detailed(
    current: Vec3,
    current_rotation: Quat,
    mut waypoints: VecDeque<Vec3>,
    goal: Vec3,
    dt: f32,
    speed: f32,
    physics: Option<&byroredux_physics::PhysicsWorld>,
) -> (Vec3, Option<Quat>, VecDeque<Vec3>, bool) {
    let step_point = waypoints.front().copied().unwrap_or(goal);
    let step_xz = Vec3::new(step_point.x, current.y, step_point.z);
    let (new_pos, rotation, blocked) =
        step_toward_detailed(current, current_rotation, step_xz, dt, speed, physics);
    pop_reached_waypoint(new_pos, &mut waypoints);
    (new_pos, rotation, waypoints, blocked)
}

#[cfg(test)]
mod stuck_tests {
    use super::advance_stuck_repick;

    /// #5587 — the v0 fallback radius and the walk-speed fallback are one
    /// fact each, not per-procedure copies: the `512.0` literal lives only
    /// in `AI_PACKAGE_DEFAULT_RADIUS` (the five procedure consts alias it),
    /// `64.0` repath thresholds exist only in `follow.rs`, and every
    /// walk-speed read goes through `WalkSpeed::or_default` instead of a
    /// hand-rolled `.map(|s| s.0).unwrap_or(LOCOMOTION_WALK_SPEED)` chain.
    #[test]
    fn ai_package_defaults_have_one_home_each() {
        let procedures = [
            "wander", "patrol", "travel", "guard", "escort", "follow",
            "forcegreet", "eat_sleep", "combat_ai",
        ];
        for name in procedures {
            let path = format!("{}/src/systems/{name}.rs", env!("CARGO_MANIFEST_DIR"));
            let src = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
            assert!(
                !src.contains(": f32 = 512.0"),
                "{name}.rs re-declares the 512.0 default radius — alias \
                 locomotion::AI_PACKAGE_DEFAULT_RADIUS instead (#5587)"
            );
            assert!(
                !src.contains(".map(|s| s.0)\n")
                    || !src.contains("LOCOMOTION_WALK_SPEED"),
                "{name}.rs hand-rolls the walk-speed fallback chain — use \
                 WalkSpeed::or_default (#5587)"
            );
            // #7702 — the fallback has other spellings than `.map(|s| s.0)`: a `map_or` / `unwrap_or` over
            // `LOCOMOTION_WALK_SPEED` is the same hand-rolled chain.
            for (n, line) in src.lines().enumerate() {
                assert!(
                    !(line.contains("LOCOMOTION_WALK_SPEED") && (line.contains("map_or(") || line.contains("unwrap_or("))),
                    "{name}.rs:{} hand-rolls the walk-speed fallback — use WalkSpeed::or_default (#7702)",
                    n + 1
                );
            }
            // A 64.0 that is not a repath threshold (eat_sleep's
            // ARRIVE_RADIUS) is a different fact and stays.
            assert!(
                !src.contains("REPATH_THRESHOLD: f32 = 64.0") || name == "follow",
                "{name}.rs re-declares the 64.0 repath threshold — import \
                 follow.rs::FOLLOW_REPATH_THRESHOLD (#5587)"
            );
        }
        // #7702 — the shared speed read: the seat approach of a Travel package walked at the bare `WalkSpeed`.
        let travel = std::fs::read_to_string(format!("{}/src/systems/travel.rs", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(travel.contains("limbs::actor_walk_speed("), "travel.rs must walk its seat approach at `limbs::actor_walk_speed` (crippled legs, #7702)");
        let limbs = std::fs::read_to_string(format!("{}/src/limbs.rs", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(
            limbs.lines().all(|l| !(l.contains("LOCOMOTION_WALK_SPEED") && l.contains("map_or(")) || l.trim_start().starts_with("//")),
            "limbs.rs hand-rolls the walk-speed fallback — use WalkSpeed::or_default (#7702)"
        );
        // The shared homes themselves exist and keep their values.
        assert_eq!(super::AI_PACKAGE_DEFAULT_RADIUS, 512.0);
        assert_eq!(super::LOCOMOTION_WALK_SPEED, 100.0);
    }

    /// A walker turns its front to where it is going. An actor's front is its local -Z: the shipped
    /// skeletons' toes point +Y in Gamebryo's Z-up space (Oblivion, FO3, FNV, Skyrim SE), and their
    /// forward-walk clips travel the same way. Turning +Z to the target walks everyone backwards.
    #[test]
    fn a_walker_faces_where_it_is_going() {
        use byroredux_core::math::{Quat, Vec3};
        for toward in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z, Vec3::new(0.6, 0.0, -0.8)] {
            // A long tick saturates the turn slerp, so the rotation is the settled one.
            let (position, rotation) =
                super::step_toward(Vec3::ZERO, Quat::IDENTITY, toward * 1000.0, 1.0, 100.0, None);
            let front = rotation.expect("a moving walker turns") * Vec3::NEG_Z;
            assert!(position.normalize().dot(toward) > 0.999, "moved {position:?}, toward {toward:?}");
            assert!(front.dot(toward) > 0.999, "faces {front:?} while walking toward {toward:?}");
        }
    }

    #[test]
    fn blocked_ticks_accumulate_and_fire_repick_once_at_the_threshold() {
        let mut secs = 0.0;
        // Unblocked ticks never accumulate and clear any prior accumulation.
        assert!(!advance_stuck_repick(&mut secs, false, 1.0));
        assert_eq!(secs, 0.0);

        // 2 s of continuous blocking at the 2.5 s threshold: not yet.
        assert!(!advance_stuck_repick(&mut secs, true, 1.0));
        assert!(!advance_stuck_repick(&mut secs, true, 1.0));
        assert!((secs - 2.0).abs() < 1e-6);
        // The tick that crosses the threshold fires exactly once and resets.
        assert!(advance_stuck_repick(&mut secs, true, 1.0));
        assert_eq!(secs, 0.0);
        // Post-fire blocking starts accumulating from zero again.
        assert!(!advance_stuck_repick(&mut secs, true, 1.0));
        assert!((secs - 1.0).abs() < 1e-6);
    }

    #[test]
    fn one_unblocked_tick_clears_the_timer() {
        let mut secs = 0.0;
        assert!(!advance_stuck_repick(&mut secs, true, 2.0));
        assert!(!advance_stuck_repick(&mut secs, true, 0.4)); // 2.4 s, just under
        // Brushing a corner for a frame must not poison the next leg.
        assert!(!advance_stuck_repick(&mut secs, false, 0.1));
        assert_eq!(secs, 0.0);
        assert!(!advance_stuck_repick(&mut secs, true, 2.4));
    }

    /// #4689 (PHYS-D4-2026-09-21-01) — the NPC locomotion constants are
    /// DERIVED from their sources (`ContactConfig::DEFAULT`,
    /// `CharacterController::HUMAN`, the fallback-capsule const pair), not
    /// copied. The const initializers make divergence structurally
    /// impossible today; this pin survives a future revert-to-literal and
    /// fails on a one-sided retune (#2885 moved these values once and the
    /// copies would have silently aged, the #2193
    /// blocked-but-never-grounded shape).
    #[allow(clippy::assertions_on_constants)] // intentional cross-crate const pin — a retuned ContactConfig::DEFAULT that violates it must fail here (#2885)
    #[test]
    fn npc_locomotion_constants_match_their_sources() {
        use super::{
            LOCOMOTION_NPC_CAPSULE_HALF_HEIGHT, LOCOMOTION_NPC_CAPSULE_RADIUS,
            LOCOMOTION_NPC_KCC_OFFSET_BU, LOCOMOTION_NPC_MAX_SLOPE_DEG,
            LOCOMOTION_NPC_STEP_HEIGHT, LOCOMOTION_NPC_STEP_MIN_WIDTH,
        };
        use byroredux_physics::{CharacterController, ContactConfig};

        assert_eq!(
            LOCOMOTION_NPC_CAPSULE_HALF_HEIGHT,
            crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_HALF_HEIGHT
        );
        assert_eq!(
            LOCOMOTION_NPC_CAPSULE_RADIUS,
            crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_RADIUS
        );
        assert_eq!(LOCOMOTION_NPC_STEP_HEIGHT, CharacterController::HUMAN.step_height);
        assert_eq!(
            LOCOMOTION_NPC_STEP_MIN_WIDTH,
            CharacterController::HUMAN.step_min_width
        );
        assert_eq!(
            LOCOMOTION_NPC_MAX_SLOPE_DEG,
            CharacterController::HUMAN.max_slope_climb_deg
        );
        assert_eq!(LOCOMOTION_NPC_KCC_OFFSET_BU, ContactConfig::DEFAULT.kcc_offset_bu);
        // The #2885 invariant the derivation inherits, restated here so a
        // retuned `ContactConfig::DEFAULT` that violates it fails on the
        // consumer side too, not just in the physics crate's own pin.
        assert!(
            LOCOMOTION_NPC_KCC_OFFSET_BU > 2.0 * ContactConfig::DEFAULT.default_contact_skin_bu,
            "KCC offset must clear the combined contact skin (#2885)"
        );
    }

    /// #5559 — rapier 0.36's `move_shape` runs `check_and_fix_penetrations`
    /// whenever `|desired| < 1e-5`, pushing the capsule out of every
    /// collider until the offset gap is restored (up to a quarter of the
    /// capsule's height per call); 0.22 had only a commented-out stub. The
    /// boot tick (`scheduler.run(&world, 0.0)`) steps every walking NPC with
    /// `dt = 0`, so a zero `desired` would pop an NPC whose feet are embedded
    /// in its floor by `offset + embed` at spawn.
    ///
    /// It does not, because `step_toward_detailed` never sends a zero
    /// request: its anti-drift vertical correction (`desired += Y·clamp(
    /// −(feet − support − offset), −step, offset)`, #5539) is nonzero for any
    /// NPC not already exactly at the offset gap, so the move is a normal
    /// slide and a `dt = 0` first step is IDENTICAL to a normal first step.
    /// (The audit's probe P2 measured the pop with a bare `Vec3::ZERO`,
    /// which no production caller sends.) Pinned over the embeds the probe
    /// used, so removing the vertical correction — which would route boot
    /// ticks onto the depenetration path — fails here.
    #[test]
    fn a_zero_dt_boot_step_matches_a_normal_first_step_for_embedded_npcs() {
        use super::step_toward_detailed;
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        for embed in [0.0_f32, 0.5, 2.0, 6.0] {
            let first_step = |dt: f32| {
                let mut pw = byroredux_physics::PhysicsWorld::new();
                // Top face at y = 0.
                let _floor =
                    pw.spawn_fixed_cuboid(Vec3::new(500.0, 20.0, 500.0), Vec3::new(0.0, -20.0, 0.0));
                let start = Vec3::new(0.0, -embed, 0.0);
                let target = Vec3::new(100.0 * PHYSICS_DT, start.y, 0.0);
                let (next, _, _) =
                    step_toward_detailed(start, Quat::IDENTITY, target, dt, 100.0, Some(&pw));
                next.y - start.y
            };
            let boot = first_step(0.0);
            let normal = first_step(PHYSICS_DT);
            assert!(
                (boot - normal).abs() < 0.05,
                "embed {embed}: the dt = 0 boot step lifts {boot} BU but a normal \
                 first step lifts {normal} — the zero-motion depenetration path fired"
            );
            assert!(
                boot <= super::LOCOMOTION_NPC_KCC_OFFSET_BU + 1e-3,
                "embed {embed}: a boot step must not lift beyond the {} BU offset (got {boot})",
                super::LOCOMOTION_NPC_KCC_OFFSET_BU
            );
        }
    }

    /// AIP-WALK-003 — a walk into a climbable upslope. The support correction asks the capsule to settle
    /// `offset` above the floor under its feet; once the slope has lifted it a little that is a descent, and
    /// into a 47-degree ramp (limit 50) the downward part cancelled the climb: the Moth catacombs priest stood
    /// at the foot of one for ever. The step repeated without the vertical part climbs it.
    #[test]
    fn an_npc_walks_up_a_ramp_below_the_slope_limit() {
        use super::step_toward_detailed;
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        let angle = 47.0_f32.to_radians();
        let mut pw = byroredux_physics::PhysicsWorld::new();
        let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        // The ramp's top face passes through (40, 0) and rises toward +x.
        let normal = Vec3::new(-angle.sin(), angle.cos(), 0.0);
        let _ramp = pw.spawn_fixed_cuboid_rotated(
            Vec3::new(300.0, 5.0, 200.0),
            Vec3::new(40.0, 0.0, 0.0) - normal * 5.0,
            Quat::from_rotation_z(angle),
        );
        let goal = Vec3::new(400.0, 0.0, 0.0);
        let mut pos = Vec3::new(-100.0, super::LOCOMOTION_NPC_KCC_OFFSET_BU, 0.0);
        // 250 ticks put it half way up the 205-unit ramp; running on would walk off its top.
        for _ in 0..250 {
            let (next, _, _) = step_toward_detailed(pos, Quat::IDENTITY, Vec3::new(goal.x, pos.y, goal.z), PHYSICS_DT, 100.0, Some(&pw));
            pos = next;
        }
        assert!(pos.x > 150.0 && pos.y > 100.0, "the walker should be well up the ramp, stood at {pos:?}");
    }

    /// #7454 — a ramp whose slope eases toward its top (47, 40 and 30 degrees, then flat; limit 50), walked
    /// with the step lengths a wall clock gives. A sweep moves in a straight line, so past a bend it ends a
    /// little above the surface; once that passed Rapier's 0.05-unit ground tolerance the climbing retry was
    /// thrown away and the walker stood at the bend for good. How far above grows with the step, so the Moth
    /// priest's ramp held at long frames and let him through at short ones. The same airborne reading on the
    /// first sweep sent the walker to the fallback ray, which set it down below where it was standing.
    #[test]
    fn an_npc_reaches_the_top_of_an_easing_ramp_with_uneven_step_lengths() {
        use super::step_toward_detailed;
        use byroredux_core::math::{Quat, Vec3};

        let walk = |frames: &[f32]| {
            let mut pw = byroredux_physics::PhysicsWorld::new();
            let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
            let mut foot = Vec3::new(40.0, 0.0, 0.0);
            for (degrees, length) in [(47.0_f32, 60.0_f32), (40.0, 40.0), (30.0, 40.0)] {
                let angle = degrees.to_radians();
                let along = Vec3::new(angle.cos(), angle.sin(), 0.0);
                let normal = Vec3::new(-angle.sin(), angle.cos(), 0.0);
                let _facet = pw.spawn_fixed_cuboid_rotated(
                    Vec3::new(length / 2.0, 5.0, 200.0),
                    foot + along * (length / 2.0) - normal * 5.0,
                    Quat::from_rotation_z(angle),
                );
                foot += along * length;
            }
            let _top = pw.spawn_fixed_cuboid(Vec3::new(300.0, 5.0, 200.0), foot + Vec3::new(300.0, -5.0, 0.0));
            let goal_x = foot.x + 100.0;
            let mut pos = Vec3::new(-60.0, super::LOCOMOTION_NPC_KCC_OFFSET_BU, 0.0);
            // 600 steps is several times what the walk needs at any of these lengths.
            for dt in frames.iter().cycle().take(600) {
                if pos.x >= goal_x - 1.0 {
                    break;
                }
                let (next, _, _) = step_toward_detailed(pos, Quat::IDENTITY, Vec3::new(goal_x, pos.y, 0.0), *dt, 108.0, Some(&pw));
                assert!(next.y > pos.y - 1.0, "step lengths {frames:?}: climbing, the walker was set down from {pos:?} to {next:?}");
                pos = next;
            }
            (pos, goal_x, foot.y)
        };

        let steady: [&[f32]; 5] = [&[1.0 / 120.0], &[1.0 / 60.0], &[1.0 / 30.0], &[1.0 / 20.0], &[1.0 / 10.0]];
        // The lengths logged at the wedge (28 to 33 Hz) with the two hitches that ended it, and a worse mix.
        let uneven: [&[f32]; 2] = [&[0.0298, 0.0315, 0.0362, 0.0366, 0.0350, 0.1186, 0.1470], &[1.0 / 500.0, 1.0 / 15.0, 1.0 / 60.0, 1.0 / 25.0]];
        for frames in steady.into_iter().chain(uneven) {
            let (pos, goal_x, top) = walk(frames);
            assert!(
                pos.x >= goal_x - 1.0 && pos.y > top - 1.0,
                "step lengths {frames:?}: the walker should be over the top (x {goal_x}, y {top}), stood at {pos:?}"
            );
        }
    }

    /// AIP-WALK-003 — the airborne fallback ray starts at the capsule's centre, so a roof over a low ceiling
    /// is not "the ground": an actor with no support under it (here 40 units up, past the step height) under a
    /// slab 150 units over the floor was set down on the slab's top, 170 up.
    #[test]
    fn an_airborne_npc_is_not_set_down_on_the_roof_over_its_head() {
        use super::step_toward_detailed;
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        let mut pw = byroredux_physics::PhysicsWorld::new();
        let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        let _roof = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 10.0, 2000.0), Vec3::new(0.0, 160.0, 0.0));
        let start = Vec3::new(0.0, 40.0, 0.0);
        let (next, _, _) = step_toward_detailed(start, Quat::IDENTITY, Vec3::new(100.0, start.y, 0.0), PHYSICS_DT, 100.0, Some(&pw));
        assert!(next.y < 60.0, "set down at y = {}, on the roof (170) or the floor (0)?", next.y);
    }

    /// `blocked` is measured against the step the tick asked for, not the whole distance to
    /// the target: a long walk across open floor is never blocked, and the same walk into a
    /// wall is. Measured against the distance, every walk with more than four steps to go
    /// read as blocked, so Travel's pathgrid fallback (and Wander's stuck re-pick) fired on
    /// walks that were clear — Renote, sent down a prison stair, was routed over a grid
    /// whose first point lay across a wall and stood there.
    #[test]
    fn a_long_clear_walk_is_not_blocked_and_the_same_walk_into_a_wall_is() {
        use super::step_toward_detailed;
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        let mut open = byroredux_physics::PhysicsWorld::new();
        let _floor = open.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        let start = Vec3::new(0.0, super::LOCOMOTION_NPC_KCC_OFFSET_BU, 0.0);
        let far = Vec3::new(1500.0, start.y, 0.0);
        let (_, _, blocked) = step_toward_detailed(start, Quat::IDENTITY, far, PHYSICS_DT, 100.0, Some(&open));
        assert!(!blocked, "1500 units of open floor to go is a clear step, not a blocked one");

        let mut walled = byroredux_physics::PhysicsWorld::new();
        let _floor = walled.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        let _wall = walled.spawn_fixed_cuboid(Vec3::new(10.0, 200.0, 500.0), Vec3::new(30.0, 200.0, 0.0));
        let mut pos = start;
        let mut last = false;
        for _ in 0..120 {
            let (next, _, blocked) = step_toward_detailed(pos, Quat::IDENTITY, far, PHYSICS_DT, 100.0, Some(&walled));
            pos = next;
            last = blocked;
        }
        assert!(last, "pressed against a wall the walk reads as blocked (stopped at x = {})", pos.x);
    }

    /// #7464 — a walker that moves on every step and gains almost nothing is stuck. Slid along a wall met
    /// 20 degrees off head-on it covers 0.34 of each step but only 0.12 of it toward the target, so both
    /// timers must run: the pathgrid switch and the give-up. Measured by distance moved it never read as
    /// blocked. A slide met at 45 degrees gains half of each step and is a walk, not a stall.
    #[test]
    fn a_walker_that_moves_but_gains_nothing_toward_its_target_counts_as_stuck() {
        use super::{advance_stuck_repick, step_toward_detailed};
        use crate::components::GridWalk;
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        // Walks +x for four seconds into a long wall met `degrees` off head-on. Returns the distance
        // moved, the distance gained toward the target, and what the two stuck timers made of it.
        let slide = |degrees: f32| {
            let turn = Quat::from_rotation_y(degrees.to_radians());
            let mut pw = byroredux_physics::PhysicsWorld::new();
            let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
            let _wall = pw.spawn_fixed_cuboid_rotated(Vec3::new(10.0, 200.0, 1000.0), Vec3::new(60.0, 200.0, 0.0), turn);
            let start = Vec3::new(0.0, super::LOCOMOTION_NPC_KCC_OFFSET_BU, 0.0);
            let mut pos = start;
            let (mut grid, mut stuck, mut gave_up) = (GridWalk::default(), 0.0, false);
            let (mut moved, mut gained) = (0.0, 0.0);
            for tick in 0..240 {
                let aim = Vec3::new(pos.x + 1000.0, pos.y, pos.z);
                let (next, _, blocked) = step_toward_detailed(pos, Quat::IDENTITY, aim, PHYSICS_DT, 100.0, Some(&pw));
                // The first second reaches the wall; measure the slide along it.
                if tick >= 60 {
                    moved += Vec3::new(next.x - pos.x, 0.0, next.z - pos.z).length();
                    gained += next.x - pos.x;
                }
                grid = grid.stepped(blocked, PHYSICS_DT);
                gave_up |= advance_stuck_repick(&mut stuck, blocked, PHYSICS_DT);
                pos = next;
            }
            let asked = 180.0 * 100.0 * PHYSICS_DT;
            (moved / asked, gained / asked, grid.on_grid, gave_up)
        };

        let (moved, gained, on_grid, gave_up) = slide(20.0);
        let quarter = super::LOCOMOTION_BLOCKED_FRACTION;
        assert!(moved > quarter && gained < quarter, "the case under test: moved {moved} and gained {gained} of each step");
        assert!(on_grid && gave_up, "gaining {gained}: pathgrid switch {on_grid}, give-up {gave_up}");

        let (_, gained, on_grid, gave_up) = slide(45.0);
        assert!(gained > quarter, "the glancing case still gets somewhere: {gained}");
        assert!(!on_grid && !gave_up, "gaining {gained}: pathgrid switch {on_grid}, give-up {gave_up}");
    }

    /// #7464 — progress is judged over time too. A walker thrown a long way forward and back on
    /// alternate steps, none of them blocked, goes nowhere and is stuck. One that creeps at 0.3 of its
    /// stride, or walks out and doubles back at full stride, gets somewhere and is not.
    #[test]
    fn a_walk_that_goes_nowhere_is_held_though_no_single_step_is() {
        use super::advance_stuck_repick;
        use crate::components::{GridWalk, Headway};
        use byroredux_core::math::Vec3;
        use byroredux_physics::world::PHYSICS_DT;
        const SPEED: f32 = 100.0;
        const STRIDE: f32 = SPEED * PHYSICS_DT;
        // Eight seconds of a walk that stands at `x(n)` after step `n`, with no step blocked. Returns
        // when it first read as held, when it took the pathgrid and when it gave up.
        let run = |x: &dyn Fn(u32) -> f32| {
            let (mut grid, mut stuck) = (GridWalk::default(), 0.0);
            let (mut held_at, mut grid_at, mut gave_up_at) = (None, None, None);
            for n in 0..480 {
                let (next, held) = grid.walked(false, Vec3::new(x(n), 0.0, 0.0), SPEED, PHYSICS_DT);
                grid = next;
                let t = n as f32 * PHYSICS_DT;
                if held {
                    held_at.get_or_insert(t);
                }
                if grid.on_grid {
                    grid_at.get_or_insert(t);
                }
                if advance_stuck_repick(&mut stuck, held, PHYSICS_DT) {
                    gave_up_at.get_or_insert(t);
                }
            }
            (held_at, grid_at, gave_up_at)
        };

        // Swings of twelve strides, 20 units each way.
        let (held_at, grid_at, gave_up_at) = run(&|n| if n % 2 == 0 { 0.0 } else { 12.0 * STRIDE });
        let near = |at: Option<f32>, expected: f32| at.is_some_and(|t| (t - expected).abs() < 0.1);
        let stalled = Headway::STALL_SECS;
        assert!(near(held_at, stalled), "held at {held_at:?}");
        assert!(near(grid_at, stalled + GridWalk::AFTER_BLOCKED_SECS), "pathgrid at {grid_at:?}");
        assert!(near(gave_up_at, stalled + super::LOCOMOTION_STUCK_REPICK_SECS), "gave up at {gave_up_at:?}");

        let creeping = run(&|n| n as f32 * 0.3 * STRIDE);
        assert_eq!(creeping, (None, None, None), "a slow walk gets somewhere");

        let doubled_back = run(&|n| {
            let walked = n as f32 * STRIDE;
            if walked <= 200.0 { walked } else { 400.0 - walked }
        });
        assert_eq!(doubled_back, (None, None, None), "turning back at full stride is no stall");

        // Stalled for four seconds, then off at full stride: held no longer once it is clear.
        let mut headway = Headway::default();
        let held: Vec<bool> = (0..300_u32)
            .map(|n| {
                let x = n.saturating_sub(240) as f32 * STRIDE;
                headway.held(false, Vec3::new(x, 0.0, 0.0), SPEED, PHYSICS_DT)
            })
            .collect();
        assert!(held[239] && !held[299], "a walk that gets going again is let go");
    }

    /// #5539 — the NPC analogue of the player's #2857 convex-floor sink
    /// gate, driving the REAL `step_toward_detailed` parameters. Under
    /// rapier 0.36 the snap-to-ground cast fires on every horizontal move
    /// from inside the 4 BU offset band, and against a CONVEX floor it
    /// intermittently returns a large bogus time of impact which snap
    /// applies — the audit's probe measured NPCs sinking > 1 BU on 82/336
    /// height × thickness × heading configurations and below the slab's
    /// bottom face on 63/336. The pre-fix step (a purely horizontal
    /// request) reproduced that here; the probe-bounded vertical request
    /// must hold the capsule within 1 BU of the floor on every
    /// configuration and never through a thin slab.
    #[test]
    fn grounded_npc_does_not_sink_through_convex_floors_across_absolute_y() {
        use super::step_toward_detailed;
        use byroredux_core::math::Vec3;
        use byroredux_physics::world::PHYSICS_DT;

        let speed = 100.0_f32;
        // #2857's floor-height set is absolute-Y sensitive (float precision
        // of the resting gap selects the failure); walk a representative
        // slice of it × 4 headings × a thick and a thin convex slab.
        let heights = [0.0_f32, 137.0, -60.0 + 7.3 * 5.0];
        let headings = [0.0_f32, std::f32::consts::FRAC_PI_2, -0.75, 2.4];
        let thicknesses = [20.0_f32, 4.0];
        for &top in &heights {
            for &half in &thicknesses {
                let mut pw = byroredux_physics::PhysicsWorld::new();
                // `spawn_fixed_cuboid` refreshes the query pipeline; the
                // zero gravity keeps the gate about the KCC snap alone.
                let _floor =
                    pw.spawn_fixed_cuboid(Vec3::new(500.0, half, 500.0), Vec3::new(0.0, top - half, 0.0));
                for &yaw in &headings {
                    // Start grounded: feet `offset` above the top face.
                    let start = Vec3::new(-400.0, top + super::LOCOMOTION_NPC_KCC_OFFSET_BU, 0.0);
                    let dir = Vec3::new(yaw.sin(), 0.0, yaw.cos());
                    let mut pos = start;
                    for frame in 0..240 {
                        let target = pos + dir * (speed * PHYSICS_DT * 2.0);
                        let (next, _, _) = step_toward_detailed(
                            pos,
                            byroredux_core::math::Quat::IDENTITY,
                            Vec3::new(target.x, pos.y, target.z),
                            PHYSICS_DT,
                            speed,
                            Some(&pw),
                        );
                        pos = next;
                        if pos.y < top - 1.0 {
                            panic!(
                                "NPC sank to y={} on a convex floor topped at {top} \
                                 (half {half}, yaw {yaw}, frame {frame})",
                                pos.y
                            );
                        }
                        if pos.y < top - 2.0 * half {
                            panic!(
                                "NPC dropped THROUGH the slab to y={} (top {top}, \
                                 half {half}, yaw {yaw}, frame {frame})",
                                pos.y
                            );
                        }
                    }
                }
            }
        }
    }

    /// A walker whose capsule starts inside a collider cannot walk out of it: the sweep meets the surface it
    /// is already in at time zero and gains nothing, tick after tick. Skyrim's Alvor and Dorthe stood like
    /// that in their beds' collision at boot (a sandbox seat sets the root on a marker inside the furniture,
    /// and the handover to a walking package leaves it there), and never moved. The step stands the actor
    /// up on the nearest clear floor on the side it is heading, and the walk goes on from there.
    #[test]
    fn a_walker_embedded_in_furniture_stands_up_on_the_side_it_is_heading_and_walks_on() {
        use super::{step_toward_detailed, LOCOMOTION_NPC_KCC_OFFSET_BU as OFFSET};
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        // A bed 80 long, 60 wide and 60 tall as a triangle mesh, its middle where the walker stands.
        let mut pw = byroredux_physics::PhysicsWorld::new();
        let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        let _bed = pw.spawn_fixed_trimesh_box(Vec3::new(40.0, 30.0, 30.0), Vec3::new(0.0, 30.0, 0.0));
        let start = Vec3::new(0.0, OFFSET, 0.0);

        for heading in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            let goal = start + heading * 1500.0;
            let (stood, _, blocked) = step_toward_detailed(start, Quat::IDENTITY, goal, PHYSICS_DT, 100.0, Some(&pw));
            assert!(!blocked, "heading {heading}: standing up is a move, not a stall");
            assert!(
                (stood - start).dot(heading) > 40.0,
                "heading {heading}: stood at {stood:?}, on the other side of the bed from where it is going"
            );
            assert!(
                !pw.capsule_overlaps_solid(stood + Vec3::Y * 52.0, 32.0, 20.0, None),
                "heading {heading}: stood up at {stood:?}, still inside the bed"
            );
            assert!((stood.y - OFFSET).abs() < 1.0, "heading {heading}: stood on the floor, not at y = {}", stood.y);

            // And from there it walks: the rest of the way past the bed.
            let mut pos = stood;
            for _ in 0..120 {
                let aim = Vec3::new(goal.x, pos.y, goal.z);
                pos = step_toward_detailed(pos, Quat::IDENTITY, aim, PHYSICS_DT, 100.0, Some(&pw)).0;
            }
            assert!(
                (pos - start).dot(heading) > 150.0,
                "heading {heading}: after the stand-up it walked to {pos:?} and no further"
            );
        }
    }

    #[test]
    fn standing_up_from_a_bed_finds_an_exit_on_the_near_side_of_a_thin_wall() {
        use super::{npc_body, step_toward_detailed, LOCOMOTION_NPC_KCC_OFFSET_BU as OFFSET};
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        // #8202: x=72 is clear beyond the partition. Also try a wall that
        // already overlaps the outer shell, but misses the walker's axis.
        for wall_x in [45.0, 15.0] {
            let mut pw = byroredux_physics::PhysicsWorld::new();
            let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
            let _bed = pw.spawn_fixed_trimesh_box(Vec3::new(40.0, 30.0, 40.0), Vec3::new(0.0, 30.0, 0.0));
            let _wall = pw.spawn_fixed_cuboid(Vec3::new(1.5, 200.0, 500.0), Vec3::new(wall_x + 1.5, 200.0, 0.0));
            let start = Vec3::new(0.0, OFFSET, 0.0);
            let goal = start + Vec3::X * 1500.0;
            let (stood, _, blocked) = step_toward_detailed(start, Quat::IDENTITY, goal, PHYSICS_DT, 100.0, Some(&pw));
            let body = npc_body();
            assert!(!blocked, "a clear exit remains on this side of the wall at x={wall_x}");
            assert!(stood.x + body.radius < wall_x, "crossed the wall at x={wall_x} to {stood:?}");
            let centre = stood + Vec3::Y * (body.half_height + body.radius);
            assert!(
                !pw.capsule_overlaps_solid(centre, body.half_height, body.radius, None),
                "still embedded at {stood:?}"
            );
        }
    }

    /// The stand-up is for an actor INSIDE geometry only. One pressed against a wall is blocked, and stays
    /// where the sweep left it: no step of the walk is longer than a step.
    #[test]
    fn a_walker_blocked_by_a_wall_it_is_not_inside_is_never_stood_up() {
        use super::{stand_up_point, step_toward_detailed, LOCOMOTION_NPC_KCC_OFFSET_BU as OFFSET};
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        let mut pw = byroredux_physics::PhysicsWorld::new();
        let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        let _wall = pw.spawn_fixed_cuboid(Vec3::new(10.0, 200.0, 500.0), Vec3::new(60.0, 200.0, 0.0));
        let far = Vec3::new(1500.0, OFFSET, 0.0);
        let mut pos = Vec3::new(0.0, OFFSET, 0.0);
        let mut blocked = false;
        for tick in 0..240 {
            let (next, _, was_blocked) = step_toward_detailed(pos, Quat::IDENTITY, far, PHYSICS_DT, 100.0, Some(&pw));
            assert!(
                Vec3::new(next.x - pos.x, 0.0, next.z - pos.z).length() < 100.0 * PHYSICS_DT * 1.5,
                "tick {tick}: jumped from {pos:?} to {next:?} — stood up out of a wall it was only touching"
            );
            pos = next;
            blocked = was_blocked;
        }
        assert!(blocked, "pressed against the wall, the walker reads as blocked (at x = {})", pos.x);
        assert!(stand_up_point(&pw, pos, Vec3::X).is_none(), "touching a wall is not being inside it");
        // Nor is standing with the feet exactly on the floor (where authored spawns and seat roots put an actor).
        assert!(
            stand_up_point(&pw, Vec3::new(pos.x, 0.0, pos.z), Vec3::X).is_none(),
            "touching the floor is not being inside it"
        );
    }

    /// The sweep leaves a walker pressed against a mesh edge with the capsule's SHELL some units inside it
    /// (Skyrim's beds, measured: up to 12 BU) and blocked there. That is a walker at an obstacle, not one set
    /// down inside it: stood up, it would walk back into the same edge and be stood up again, a jitter at
    /// every bed it cannot reach.
    #[test]
    fn a_walker_whose_shell_grazes_furniture_is_not_stood_up() {
        use super::{stand_up_point, LOCOMOTION_NPC_KCC_OFFSET_BU as OFFSET};
        use byroredux_core::math::Vec3;

        let mut pw = byroredux_physics::PhysicsWorld::new();
        let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        let _bed = pw.spawn_fixed_trimesh_box(Vec3::new(40.0, 30.0, 30.0), Vec3::new(0.0, 30.0, 0.0));
        // 10 BU into the bed's side by the shell (the capsule's radius is 20), its axis 10 BU outside it.
        let grazing = Vec3::new(50.0, OFFSET, 0.0);
        assert!(
            pw.capsule_overlaps_solid(grazing + Vec3::Y * 52.0, 32.0, 20.0, None),
            "the case under test: the capsule overlaps the bed"
        );
        assert!(stand_up_point(&pw, grazing, Vec3::NEG_X).is_none());
        // Its axis inside the bed's volume, the same walker is embedded.
        assert!(stand_up_point(&pw, Vec3::new(30.0, OFFSET, 0.0), Vec3::X).is_some());
    }

    /// Embedded with no clear floor within reach: nothing is invented. The walker stays where it is, blocked,
    /// for the caller's own stuck handling (a re-pick, the pathgrid) to deal with.
    #[test]
    fn an_embedded_walker_with_no_clear_floor_nearby_stays_blocked() {
        use super::{step_toward_detailed, LOCOMOTION_NPC_KCC_OFFSET_BU as OFFSET};
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::world::PHYSICS_DT;

        let mut pw = byroredux_physics::PhysicsWorld::new();
        let _floor = pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        // A solid block wider than the search reaches, and taller than a step.
        let _block = pw.spawn_fixed_trimesh_box(Vec3::new(400.0, 40.0, 400.0), Vec3::new(0.0, 40.0, 0.0));
        let start = Vec3::new(0.0, OFFSET, 0.0);
        let (next, _, blocked) =
            step_toward_detailed(start, Quat::IDENTITY, Vec3::new(1500.0, OFFSET, 0.0), PHYSICS_DT, 100.0, Some(&pw));
        assert!(blocked, "no clear floor within reach: still blocked");
        assert!((next - start).length() < 100.0 * PHYSICS_DT * 1.5, "and not moved to {next:?}");
    }
}
