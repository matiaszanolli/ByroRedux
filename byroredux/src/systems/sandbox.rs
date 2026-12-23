//! Sandbox seat procedure (M42) — seats sandboxing actors in nearby free
//! furniture. **Live by default since M42.10** (kill-switch:
//! `BYRO_NO_AI_LOCOMOTION=1`; registered from
//! `boot/schedule/post_update/ambient_ai.rs`), the seat placement + clip-swap
//! pipeline having been verified live on FNV/FO3 content (see the M42.1
//! mechanism below for the one cross-game caveat that remains).
//!
//! For each [`SandboxBehavior`] actor not yet [`Seated`], find the nearest
//! unreserved [`Furniture`] with a sit marker within a radius, reserve it,
//! snap the actor's placement-root [`Transform`] onto the seat (the marker
//! `offset` is the actor's floor-root position per nif.xml), and park its
//! [`AnimationPlayer`] on the sit-enter clip's final (fully-seated) frame.
//!
//! ## The body-lowering mechanism (M42.1)
//!
//! M42.0 first swapped to the generic `dynamicidle_chairsit` / `dynamicidle_sit`
//! **loop** — but those carry **no `Bip01` / `Pelvis` / `NonAccum` channel**:
//! they fold the limbs but never lower the body, so the actor floated ~90 units
//! above the seat (feet measured world-y ≈ 3540 over a 3456 floor). Placement
//! and clip binding were verified correct at the time (a seated actor's
//! `Bip01 L Thigh` local rotation matched the clip's authored folded pose).
//!
//! The loops are meant to run *after* a sit-**enter** transition that lowers the
//! body. FNV ships those enter clips (e.g. `chairskirt_leftenter`): they drive
//! the accum root `Bip01` (y→0) and `Bip01 NonAccum` (y 66.67→36.87) down onto
//! the seat, and their **final frame is a complete grounded seated pose**. So
//! Phase A parks the player on that final frame: `local_time = duration`,
//! `playing = false` (the enter clip's `Reverse` cycle would otherwise ping-pong
//! back to standing). The engine applies the accum root's vertical translation
//! as pose (`split_root_motion` keeps Y; horizontal X/Z is discarded — no
//! `RootMotionDelta` consumer), so no approach-walk handling is needed.
//!
//! Each sit marker on a furniture is an independently reservable seat
//! (M42.2 seat-polish), keyed `(furniture, marker index)` — a multi-seat
//! piece (counter / bench / multi-chair table authored as one FURN with
//! several markers) now seats one actor per marker instead of one actor for
//! the whole piece.
//!
//! v0 scope (documented approximations): nearest free seat, seat once, no
//! scoring / scheduling / meals / wander / ownership, no pathing (snap-to-seat),
//! one verified chair enter for all sit markers (per-furniture-type enter/loop
//! mapping is Phase C), static held pose (fidget-loop blend is Phase B),
//! furniture-rotation facing. Legacy (FO3/FNV/Oblivion) markers carry no
//! AnimationType, so sleep/lean markers are still over-matched as sit — that
//! disambiguation needs the marker's furniture-type resolved and is visually
//! validated on-device (Phase C), not decodable from the marker alone.

use rustc_hash::FxHashMap;
use std::collections::HashMap;

use byroredux_core::animation::AnimationPlayer;
use byroredux_core::ecs::components::{
    CreatureActor, Furniture, FurnitureMarker, FurnitureMarkerKind, GlobalTransform, SandboxBehavior,
    Seated,
    SeatedAnimationRestore, SleepSurface, Transform,
};
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::{Quat, Vec3};

use super::locomotion::facing;

use crate::components::{SandboxSitClip, SeatReservations, SleepEnterClips};
use crate::inventory::ActorHolds;
use byroredux_core::character::FurnitureOwnership;

/// Fallback max distance (world units) an actor claims a seat from the
/// centre of its search (its current position, or its `EditorPlacement` for
/// a Near Editor Location package, #7262), used when `SandboxBehavior.search_radius` is `None`
/// (no PLDT / radius 0 / a location type the parser doesn't resolve a
/// center for). Most sandboxing actors carry a real authored radius from
/// PLDT (`npc_spawn/ai_package.rs`); 512 was the estimate before that landed — still a
/// reasonable FNV-interior-scale default for the no-PLDT case.
pub(crate) const SEAT_SEARCH_RADIUS: f32 = 512.0;

/// True when a furniture marker is a *sit* entry. Reads the already-
/// resolved [`FurnitureMarkerKind`] (#2010 / NIFAL-D4-01) — the era
/// discriminant (Skyrim+ `AnimationType` vs. legacy no-AnimationType
/// v0 default) is resolved once at the translate boundary
/// (`furniture_component`), not re-derived here from
/// `heading_z_radians`'s presence.
pub(crate) fn is_sit_marker(m: &FurnitureMarker) -> bool {
    m.kind == FurnitureMarkerKind::Sit
}

/// World-space seat transform: the furniture's world transform ∘ the
/// marker's entity-local offset.
///
/// **Placement (M42.0b).** Per nif.xml `FurniturePosition`, the marker
/// `offset` **is** the actor's root (floor, between-feet) position in
/// furniture-local space — not an approach point outside the footprint.
/// So the root goes exactly there; the `dynamicidle_*` sit loop poses the
/// pelvis onto the seat relative to that root. (My earlier "centre the root
/// at X/Z = 0" attempt discarded the marker's real XZ and planted actors at
/// the furniture pivot — wrong for anything but a chair whose pivot is the
/// seat.)
///
/// **Skyrim+ height.** Their marker `offset` is the seat's height above the furniture's floor origin,
/// not the actor's root (AIP-SIT-002): the sit clip lowers `NPC COM` to 39.00 over its root, so the
/// root is placed on the floor (`offset.y = 0`) and the pose reaches the seat. The original engine's
/// rule is not sourced; the evidence is the clip's own COM height against the markers' 32-34.
///
/// **Facing.** Skyrim+/FO4 markers carry a radian `heading` about +Z
/// (`heading_z_radians`). Legacy Oblivion/FO3/FNV markers carry only an
/// `Orientation` ushort that indexes `furnituremarkerNN.nif` (undecoded), so
/// legacy facing points the actor's local `-Z` from the marker toward the
/// furniture centre. The legacy parked sit clip is aligned to that facing
/// when loaded (#7485). `compose` rotates this direction into world space.
/// A marker at the pivot inherits the furniture's yaw. Exact legacy
/// `Orientation` decoding remains a Phase C follow-up.
pub(crate) fn seat_world_transform(furn: &GlobalTransform, m: &FurnitureMarker) -> GlobalTransform {
    let mut seat_local = Vec3::from_array(m.local_offset);
    if m.heading_z_radians.is_some() && m.kind == FurnitureMarkerKind::Sit {
        seat_local.y = 0.0;
    }
    let rotation = match m.heading_z_radians {
        Some(h) => Quat::from_rotation_y(h),
        None if seat_local.x.abs() > 1e-3 || seat_local.z.abs() > 1e-3 => {
            facing(-seat_local.x, -seat_local.z)
        }
        None => Quat::IDENTITY, // degenerate → inherit furniture facing
    };
    GlobalTransform::compose(furn, seat_local, rotation, 1.0)
}

/// Pick the nearest unreserved seat to `actor_pos` within `radius` that `usable` allows. Pure —
/// the selection core, unit-tested. Generic over the seat key `K` so the
/// same logic serves both a bare furniture-entity key (tests) and the
/// production `(furniture, marker index)` key, which lets several markers on
/// one multi-seat furniture reserve independently. `usable` is asked last, of the seats already in
/// range and free: it is the one test that reads the world (who owns the furniture, [`ActorHolds`]).
pub(crate) fn pick_nearest_seat<K: Copy + Eq + std::hash::Hash>(
    actor_pos: Vec3,
    seats: &[(K, GlobalTransform)],
    reserved: &HashMap<K, EntityId>,
    radius: f32,
    usable: impl Fn(&K) -> bool,
) -> Option<(K, GlobalTransform)> {
    let r2 = radius * radius;
    seats
        .iter()
        .filter(|(e, _)| !reserved.contains_key(e))
        .map(|(e, seat)| (*e, *seat, (seat.translation - actor_pos).length_squared()))
        .filter(|(_, _, d2)| *d2 <= r2)
        .filter(|(e, _, _)| usable(e))
        .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(e, seat, _)| (e, seat))
}

/// What one actor may take when it searches for furniture (#6660): who it is — its NPC_ base and the factions it
/// holds — and the game's own rule for owned furniture ([`FurnitureOwnership`]). Built once per search, so the scan
/// over a cell's seats reads only each piece's owner; a game whose profile is `Open` reads nothing about the actor.
///
/// A piece a package names outright never reaches it: the search is what ownership limits (CS *Sleep Package*, "as
/// specific as the third bed from the left").
pub(crate) struct FurnitureAccess {
    rule: FurnitureOwnership,
    /// `None` under an `Open` rule: nothing to compare the owner with.
    holds: Option<ActorHolds>,
    bed: bool,
    responsibility: Option<f32>,
}

impl FurnitureAccess {
    /// The access of `actor` to the furniture it searches, `bed` being whether it means to sleep.
    pub(crate) fn of(world: &World, actor: EntityId, bed: bool) -> Self {
        let index = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone());
        let rule = index.as_ref().map_or(FurnitureOwnership::Open, |index| index.character_rules.furniture_ownership());
        // Only Oblivion's rule asks for a sleeper's Responsibility, its actor value the loader's own slot. A sitter
        // never reads `ActorValues`: the sandbox pass holds `GlobalTransform`, and `ActorValues` is taken before it
        // elsewhere (see the `CreatureActor` note there).
        let responsibility = (bed && matches!(rule, FurnitureOwnership::BedsOfOtherNpcs { .. }))
            .then(|| {
                let avif = index.as_ref()?.actor_value_form_id("Responsibility")?;
                world.get::<byroredux_core::ecs::components::ActorValues>(actor)?.get(avif).map(|value| value.current())
            })
            .flatten();
        Self {
            rule,
            holds: (rule != FurnitureOwnership::Open).then(|| ActorHolds::of(world, actor)),
            bed,
            responsibility,
        }
    }

    /// The owner that bars the actor from `furniture`, or `None` when its search may take it: nobody owns it, the
    /// actor holds its owner, or the game's rule does not refuse what it does not hold.
    pub(crate) fn refused_by(&self, world: &World, furniture: EntityId) -> Option<u32> {
        let owner = self.holds.as_ref()?.foreign_owner(world, furniture)?;
        self.rule
            .refuses(self.bed, byroredux_scripting::is_faction(world, owner), self.responsibility)
            .then_some(owner)
    }

    /// Whether the actor's search may take `furniture` (see [`Self::refused_by`]).
    pub(crate) fn allows(&self, world: &World, furniture: EntityId) -> bool {
        self.refused_by(world, furniture).is_none()
    }
}

/// Reusable per-frame scratch for [`sandbox_seat_system_inner`] — captured
/// by [`make_sandbox_seat_system`] so `assignments`/`seats`' backing
/// allocations survive across frames instead of being re-declared fresh
/// every tick (#2033 / PERF-D1-2026-07-16-01), mirroring
/// `animation_system`'s `AnimScratch` (#1372).
///
/// #3354 removed a third field, `seat_meta: HashMap<_, _>`. It existed only
/// to feed the one-shot diagnostic log emitted per *assignment*, yet it was
/// re-cleared and re-hashed in full — one insert per sit marker in the cell —
/// on every frame, forever. The two values it carried are now read straight
/// off the furniture in the assignment branch, so they cost nothing on the
/// overwhelmingly common frame where nobody is being seated.
#[derive(Default)]
struct SandboxScratch {
    assignments: Vec<(EntityId, EntityId, GlobalTransform)>,
    seats: Vec<((EntityId, u32), GlobalTransform)>,
    /// Seconds an actor that found no seat waits before it looks again (#7700), the retry clock
    /// Eat/Sleep has (#5449). Without it one sandboxer that cannot seat (no chair in reach, every chair
    /// taken) re-gathered every marker of the loaded set each frame for the life of the cell.
    retry: FxHashMap<EntityId, f32>,
}

/// Seconds between seat attempts for a sandboxer that found none: one in-game minute at the default
/// `time_scale`, the cadence the ambient pass re-evaluates at and the Eat/Sleep retry's own value.
const SEAT_RETRY_SECS: f32 = 2.0;

/// Gather the world-space seat transform of every furniture marker
/// matching `accept`, keyed `(furniture entity, marker index)` so a
/// multi-seat piece offers one seat per marker. Shared by the sandbox
/// seat system (sit markers) and the M42 eat/sleep procedures (eat =
/// sit markers, sleep = sleep markers with a sit fallback) — the gather
/// half of the seating path, kept identical so reservation semantics
/// can't drift between consumers.
pub(crate) fn collect_marker_seats(
    world: &World,
    out: &mut Vec<((EntityId, u32), GlobalTransform)>,
    accept: impl Fn(&FurnitureMarker) -> bool,
) {
    let Some(gq) = world.query::<GlobalTransform>() else {
        return;
    };
    let Some(furn_q) = world.query::<Furniture>() else {
        return;
    };
    for (furn_e, furn) in furn_q.iter() {
        let Some(furn_g) = gq.get(furn_e) else {
            continue;
        };
        for (idx, marker) in furn.markers.iter().enumerate() {
            if !accept(marker) {
                continue;
            }
            out.push(((furn_e, idx as u32), seat_world_transform(furn_g, marker)));
        }
    }
}

/// The clip a seat parks on its actor: a sleeper on a bed whose mattress has a lying-down enter clip
/// (`SleepEnterClips`, keyed by the furniture's [`SleepSurface`]) holds that clip's final frame, so it lies on
/// the bed; every other seat — a diner, a sleeper on a bed with no such clip — holds the sit clip
/// ([`SandboxSitClip`]), the v0 pose that a sleeper without a lying clip keeps. `None` when neither exists.
/// The one choice shared by the live seat paths and the streamed-cell restore, so a restored sleeper lands on
/// the clip it was parked on. Per-game knowledge stays in the loaders (AIP-SIT-004): nothing here reads the game.
pub(crate) fn seat_clip(world: &World, furniture: EntityId, sleeping: bool) -> Option<(u32, f32)> {
    let sit = || world.try_resource::<SandboxSitClip>().and_then(|r| r.0);
    if !sleeping {
        return sit();
    }
    let surface = world.get::<SleepSurface>(furniture).map(|surface| *surface);
    surface
        .and_then(|surface| world.try_resource::<SleepEnterClips>().and_then(|clips| clips.get(surface)))
        .or_else(sit)
}

/// Apply one frame's seat assignments — the write half of the seating
/// path, shared by the sandbox seat system and the M42 eat/sleep
/// procedures: snap each root to its marker's world transform, park the
/// sit-enter clip's final frame (`playing = false`, #3333 restore
/// captured pre-park), and tag `Seated` so the one-shot guard skips the
/// actor next frame. `sit_handle`/`hold_time` come from the
/// [`SandboxSitClip`] resource the caller resolved.
pub(crate) fn apply_seat_assignments(
    world: &World,
    sit_handle: u32,
    hold_time: f32,
    assignments: &[(EntityId, EntityId, GlobalTransform)],
) {
    if assignments.is_empty() {
        return;
    }
    // Snap the placement root — a propagation root, so local == world.
    if let Some(mut tq) = world.query_mut::<Transform>() {
        for (npc, _, seat) in assignments {
            if let Some(t) = tq.get_mut(*npc) {
                t.translation = seat.translation;
                t.rotation = seat.rotation;
                // scale left as-authored
            }
        }
    }
    let mut restores: Vec<SeatedAnimationRestore> = Vec::with_capacity(assignments.len());
    // AIP-SIT-002 — an animated actor with no player yet (Skyrim's ambient actors gain one only when
    // something plays on them) is given one on its skeleton. The roots are read under their own lock,
    // before the player storage is taken.
    let skeleton_roots: Vec<Option<EntityId>> = match world.query::<crate::components::AnimationTarget>() {
        Some(targets) => assignments
            .iter()
            .map(|(npc, _, _)| targets.get(*npc).map(|target| target.skeleton_root))
            .collect(),
        None => vec![None; assignments.len()],
    };
    if let Some(mut pq) = world.query_mut::<AnimationPlayer>() {
        for ((npc, _, _), skeleton_root) in assignments.iter().zip(&skeleton_roots) {
            if let Some(p) = pq.get_mut(*npc) {
                restores.push(SeatedAnimationRestore {
                    clip_handle: p.clip_handle,
                    local_time: p.local_time,
                    prev_time: p.prev_time,
                    playing: p.playing,
                    speed: p.speed,
                });
                p.clip_handle = sit_handle;
                p.local_time = hold_time;
                p.prev_time = hold_time;
                p.playing = false;
                p.speed = 1.0;
            } else if let Some(root) = skeleton_root {
                let mut player = AnimationPlayer::new(sit_handle).with_root(*root);
                player.local_time = hold_time;
                player.prev_time = hold_time;
                player.playing = false;
                pq.insert(*npc, player);
                restores.push(SeatedAnimationRestore::inserted_player());
            } else {
                restores.push(SeatedAnimationRestore::default());
            }
        }
    } else {
        restores.resize(assignments.len(), SeatedAnimationRestore::default());
    }
    // A graph-driven actor (Fallout 4's) would blend its own pose over the parked clip: its graph
    // pauses until the seat lets go.
    for (npc, _, _) in assignments {
        byroredux_scripting::pause_graph_for_seat(world, *npc);
    }
    if let Some(mut sq) = world.query_mut::<Seated>() {
        for ((npc, furn, _), animation_restore) in assignments.iter().zip(restores) {
            sq.insert(
                *npc,
                Seated {
                    furniture: *furn,
                    animation_restore,
                },
            );
        }
    }
}

/// Seat sandboxing actors in nearby furniture. Registered
/// `add_exclusive(Stage::PostUpdate, …)` so it reads this frame's
/// propagated `GlobalTransform`s; the snapped root propagates to the
/// skeleton next frame.
fn sandbox_seat_system_inner(world: &World, dt: f32, scratch: &mut SandboxScratch) {
    // No sit-enter clip → nothing to seat (Skyrim+/Havok games, or the clip
    // wasn't archived). Resolved once per cell into this resource as
    // `(handle, hold_time)` — `hold_time` is the clip duration; parking the
    // player there with `playing = false` holds the final seated frame.
    let Some((sit_handle, hold_time)) = world.try_resource::<SandboxSitClip>().and_then(|r| r.0)
    else {
        return;
    };
    let Some(sandbox_q) = world.query::<SandboxBehavior>() else {
        return;
    };

    // ── Pass 1: gather assignments (reads + within-frame reservation). ──
    // All held guards are distinct component/resource types, so the
    // lock-tracker sees no conflict; writes happen in Pass 2 after these
    // read guards drop.
    scratch.assignments.clear();
    // #7700 — the retry clocks run down once per frame, and an expired one is dropped.
    scratch.retry.retain(|_, wait| {
        *wait -= dt;
        *wait > 0.0
    });
    // #3354 — the real steady-state early-out. None of the guards above
    // ("no sit clip", "no furniture", "no seats") is "everyone who wants a
    // seat already has one", and `SandboxBehavior` is never removed on
    // seating (only `Seated` is added), so `sandbox_q` stays non-empty and
    // the seat build below used to run every frame for the life of the
    // cell — long after the last actor sat down. This scan is
    // O(sandboxing actors) with no allocation, against the
    // O(furniture x markers) `GlobalTransform::compose` sweep it guards.
    // Scoped (not held across the seat gather below) so
    // `collect_marker_seats`' own `Seated`-free guards never nest inside
    // another same-type acquisition.
    //
    // #7700 — "wants a seat" is narrower than "unseated": a creature never takes furniture (#5495) and an
    // actor that has just failed to find one is waiting out its retry clock. Counting either kept the
    // early-out from ever holding in a cell with a sandboxing creature. `CreatureActor` is taken before
    // `Seated`, the order the main pass below documents.
    {
        let creature_q = world.query::<CreatureActor>();
        let seated_q = world.query::<Seated>();
        let any_wants_a_seat = sandbox_q.iter().any(|(npc, _)| {
            !seated_q.as_ref().is_some_and(|s| s.contains(npc))
                && !creature_q.as_ref().is_some_and(|c| c.contains(npc))
                && !scratch.retry.contains_key(&npc)
        });
        if !any_wants_a_seat {
            return;
        }
    }

    // World-space seat transform for *every* sit marker on each
    // furniture, keyed `(furniture entity, marker index)` so a multi-seat
    // piece (counter / bench / multi-chair table) offers one seat per
    // marker instead of just its first (M42.2 seat-polish). The gather
    // lives in [`collect_marker_seats`] (shared with the M42 eat/sleep
    // procedures).
    scratch.seats.clear();
    collect_marker_seats(world, &mut scratch.seats, is_sit_marker);
    if scratch.seats.is_empty() {
        return; // no furniture in this cell (or no sit markers)
    }

    {
        // #5495 — creatures never take furniture (see CreatureActor's
        // doc): skip them before any seat scan or reservation write.
        // Taken first: elsewhere a `CreatureActor` read is held while
        // `ActorValues` and then `GlobalTransform` are taken, so acquiring it
        // after `GlobalTransform` / `Seated` closed a lock-order cycle the
        // ABBA detector (BYRO_LOCK_ORDER_CHECK) aborts on.
        let creature_q = world.query::<CreatureActor>();
        let Some(gq) = world.query::<GlobalTransform>() else {
            return;
        };
        let Some(furn_q) = world.query::<Furniture>() else {
            return;
        };
        let seated_q = world.query::<Seated>();
        let mut reservations = world.resource_mut::<SeatReservations>();
        for (npc, behavior) in sandbox_q.iter() {
            if seated_q.as_ref().is_some_and(|s| s.contains(npc)) {
                continue; // already seated (one-shot guard)
            }
            if creature_q.as_ref().is_some_and(|c| c.contains(npc)) {
                continue; // creature — furniture is a humanoid activity
            }
            if scratch.retry.contains_key(&npc) {
                continue; // #7700 — failed a moment ago; waits out its clock
            }
            let Some(npc_g) = gq.get(npc) else {
                continue;
            };
            let radius = behavior.search_radius.unwrap_or(SEAT_SEARCH_RADIUS);
            // #7262 — a Near Editor Location Sandbox searches around the actor's editor placement; its
            // `EditorPlacement` read is the leaf of this pass's locks, as in Eat/Sleep's anchor.
            let Some(centre) = super::travel::package_home(
                world,
                npc,
                behavior.near_editor_location,
                npc_g.translation,
            ) else {
                scratch.retry.insert(npc, SEAT_RETRY_SECS);
                continue;
            };
            // #7339 — the seat is taken by a snap (no pathing, v0), so it must also lie within the search radius
            // of where the actor stands: before #7262 the centre WAS the actor, and that bounded the snap. A
            // Near Editor Location sandboxer displaced from its placement waits rather than teleport home.
            let within_reach =
                |seat: &GlobalTransform| (seat.translation - npc_g.translation).length() <= radius;
            // CK *Sandbox*: "A sandboxing actor will only use idle markers and furniture if they are not
            // owned, or if they are owned by the NPC or its faction" (the game's rule: `FurnitureAccess`).
            let access = FurnitureAccess::of(world, npc, false);
            if let Some((seat_id, seat)) = pick_nearest_seat(
                centre,
                &scratch.seats,
                &reservations.0,
                radius,
                |&(furniture, _)| access.allows(world, furniture),
            )
            .filter(|(_, seat)| within_reach(seat))
            {
                // Record the claimant as well as the seat. Exterior streaming
                // may despawn the actor while leaving cross-cell furniture
                // resident; claimant ownership lets the next cell-load prune
                // release that otherwise-stranded seat (#2392).
                reservations.0.insert(seat_id, npc);
                let (furn_e, marker_idx) = seat_id;
                // One-shot per NPC (Seated is tagged in pass 2, skipping it
                // next frame) — safe to log at info without spamming.
                // #3354 — read the two diagnostic values straight off the
                // furniture instead of from a map rebuilt every frame. This
                // runs once per actual seat assignment, which is once per NPC
                // for the life of the cell.
                let offset = furn_q
                    .get(furn_e)
                    .and_then(|f| f.markers.get(marker_idx as usize))
                    .map_or([0.0; 3], |m| m.local_offset);
                let furn_world = gq.get(furn_e).map_or(Vec3::ZERO, |g| g.translation);
                log::info!(
                    "[sandbox] seat npc={} npc_pos=({:.1},{:.1},{:.1}) -> furn={} marker={} \
                     furn_world=({:.1},{:.1},{:.1}) marker_offset=({:.1},{:.1},{:.1}) \
                     seat_world=({:.1},{:.1},{:.1}) dist={:.1}",
                    npc,
                    npc_g.translation.x,
                    npc_g.translation.y,
                    npc_g.translation.z,
                    furn_e,
                    marker_idx,
                    furn_world.x,
                    furn_world.y,
                    furn_world.z,
                    offset[0],
                    offset[1],
                    offset[2],
                    seat.translation.x,
                    seat.translation.y,
                    seat.translation.z,
                    (seat.translation - npc_g.translation).length(),
                );
                scratch.assignments.push((npc, furn_e, seat));
            } else {
                // #7700 — nothing free in reach: look again after the clock, not next frame.
                scratch.retry.insert(npc, SEAT_RETRY_SECS);
            }
        }
    }
    if scratch.assignments.is_empty() {
        return;
    }

    // ── Pass 2: apply writes (each a scoped single-type lock) — snap,
    // sit-enter final-frame park (#3333 restore captured pre-park),
    // `Seated` tag. Shared with the M42 eat/sleep procedures through
    // [`apply_seat_assignments`].
    apply_seat_assignments(world, sit_handle, hold_time, &scratch.assignments);
}


/// Sandbox seat system factory — returns a closure with a persistent
/// [`SandboxScratch`] (#2033 / PERF-D1-2026-07-16-01). Behavior is
/// identical to calling [`sandbox_seat_system_inner`] fresh every frame;
/// use this when wiring the system into the scheduler.
pub(crate) fn make_sandbox_seat_system() -> impl FnMut(&World, f32) + Send + Sync {
    let mut scratch = SandboxScratch::default();
    move |world: &World, dt: f32| {
        sandbox_seat_system_inner(world, dt, &mut scratch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One sandboxing actor beside one single-seat piece of furniture, with a sit clip.
    fn world_with_one_actor(seated: bool) -> World {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{Furniture, GlobalTransform, Seated};

        let mut world = World::new();
        world.register::<SandboxBehavior>();
        world.register::<Seated>();
        world.register::<Furniture>();
        world.register::<GlobalTransform>();
        world.register::<AnimationPlayer>();
        world.insert_resource(SandboxSitClip(Some((1, 2.0))));
        world.insert_resource(SeatReservations::default());

        let furn = world.spawn();
        world.insert(furn, GlobalTransform::default());
        world.insert(
            furn,
            Furniture {
                markers: vec![marker([0.0, 0.0, 0.0], None, 0)],
            },
        );

        let actor = world.spawn();
        world.insert(actor, GlobalTransform::default());
        world.insert(
            actor,
            SandboxBehavior {
                search_radius: Some(1000.0),
                near_editor_location: false,
            },
        );
        if seated {
            world.insert(
                actor,
                Seated {
                    furniture: furn,
                    animation_restore: Default::default(),
                },
            );
        }
        world
    }

    /// Regression for #2033 / PERF-D1-2026-07-16-01 — the persistent scratch holds only the current
    /// frame's rows. One scratch runs two worlds in turn: a missing `clear()` leaves the first world's
    /// seat or assignment behind in the second.
    #[test]
    fn sandbox_scratch_holds_only_the_current_frame() {
        let mut scratch = SandboxScratch::default();
        for frame in 0..2 {
            let world = world_with_one_actor(false);
            sandbox_seat_system_inner(&world, 0.0, &mut scratch);
            assert_eq!(scratch.seats.len(), 1, "frame {frame}: only this world's seat");
            assert_eq!(scratch.assignments.len(), 1, "frame {frame}: only this world's assignment");
        }
    }

    /// #3354 — once every sandboxing actor is seated, the whole Pass-1 seat
    /// build must stop running. None of the pre-existing guards ("no sit
    /// clip", "no furniture", "no seats") covers that case, and
    /// `SandboxBehavior` is never removed on seating (only `Seated` is
    /// added), so the O(furniture x markers) `GlobalTransform::compose` sweep
    /// plus one `HashMap` insert per sit marker used to run every frame for
    /// the life of the cell.
    ///
    /// Pinned behaviourally through the scratch: the early-out returns before
    /// `scratch.seats` is repopulated, so a fully-seated world leaves it as
    /// the previous frame left it — here, empty.
    #[test]
    fn fully_seated_world_skips_the_seat_table_rebuild() {
        // Control: an unseated actor still builds the table and seats.
        let world = world_with_one_actor(false);
        let mut scratch = SandboxScratch::default();
        sandbox_seat_system_inner(&world, 0.0, &mut scratch);
        assert_eq!(
            scratch.seats.len(),
            1,
            "an unseated actor must still reach the seat build"
        );

        // The fix: everyone already seated → bail before the rebuild.
        let world = world_with_one_actor(true);
        let mut scratch = SandboxScratch::default();
        sandbox_seat_system_inner(&world, 0.0, &mut scratch);
        assert!(
            scratch.seats.is_empty(),
            "a fully-seated world must not rebuild the seat table (#3354)"
        );
    }

    /// #7700 — a sandboxer that finds no seat looks again after a retry clock, not every frame: the seat
    /// table is not re-gathered in between, and is again once the clock runs out. The same actor seats the
    /// moment a seat is in reach.
    #[test]
    fn a_sandboxer_that_found_no_seat_waits_out_its_retry_clock() {
        use byroredux_core::ecs::components::{GlobalTransform, Seated};
        let world = world_with_one_actor(false);
        // Too far for the seat (radius 1000): the first attempt fails.
        let actor = world.query::<SandboxBehavior>().unwrap().iter().next().unwrap().0;
        world.query_mut::<GlobalTransform>().unwrap().insert(
            actor,
            GlobalTransform::new(Vec3::new(5000.0, 0.0, 0.0), Default::default(), 1.0),
        );
        let mut scratch = SandboxScratch::default();
        sandbox_seat_system_inner(&world, 0.1, &mut scratch);
        assert_eq!(scratch.seats.len(), 1, "the first frame gathers the markers");
        assert!(scratch.assignments.is_empty());

        scratch.seats.clear();
        sandbox_seat_system_inner(&world, 0.1, &mut scratch);
        assert!(scratch.seats.is_empty(), "no re-gather while the actor waits");
        sandbox_seat_system_inner(&world, SEAT_RETRY_SECS, &mut scratch);
        assert_eq!(scratch.seats.len(), 1, "the clock ran out: it looks again");

        // A seat comes within reach: the next attempt after the clock seats it.
        world.query_mut::<GlobalTransform>().unwrap().insert(actor, GlobalTransform::default());
        sandbox_seat_system_inner(&world, SEAT_RETRY_SECS, &mut scratch);
        assert!(world.query::<Seated>().is_some_and(|q| q.contains(actor)), "seated once a seat is in reach");
    }

    /// #7700 — a cell whose only sandboxer is a creature never gathers the markers: a creature does not
    /// want a seat, so the early-out holds (it could not while creatures counted as unseated).
    #[test]
    fn a_creature_alone_never_builds_the_seat_table() {
        use byroredux_core::ecs::components::CreatureActor;
        let mut world = world_with_one_actor(false);
        world.register::<CreatureActor>();
        let actor = world.query::<SandboxBehavior>().unwrap().iter().next().unwrap().0;
        world.insert(actor, CreatureActor);
        let mut scratch = SandboxScratch::default();
        sandbox_seat_system_inner(&world, 0.1, &mut scratch);
        assert!(scratch.seats.is_empty(), "a creature is not a reason to rebuild the seat table");
    }

    /// #5495 — a creature-marked actor never takes furniture. Creatures
    /// reach `sandbox_seat_system_inner` like any SandboxBehavior actor
    /// (their CREA PKID list parses through the shared actor walk), but
    /// seating them snaps the root to the marker and parks the humanoid
    /// sit clip on a rig that either lacks the clip's bones (plays
    /// nothing) or shares `Bip01` names (human seated pose) — 59 FNV
    /// placements frozen inside furniture, each holding a reservation no
    /// NPC could take. The gate skips the creature before any reservation
    /// write; the marker-carrying actor stays unseated and the seat
    /// stays free for the humanoid control actor in the same world.
    #[test]
    fn a_creature_actor_never_takes_furniture() {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{CreatureActor, Furniture, GlobalTransform, Seated};

        let mut world = World::new();
        world.register::<SandboxBehavior>();
        world.register::<Seated>();
        world.register::<CreatureActor>();
        world.register::<Furniture>();
        world.register::<GlobalTransform>();
        world.register::<AnimationPlayer>();
        world.insert_resource(SandboxSitClip(Some((1, 2.0))));
        world.insert_resource(SeatReservations::default());

        let furn = world.spawn();
        world.insert(furn, GlobalTransform::default());
        world.insert(
            furn,
            Furniture {
                markers: vec![marker([0.0, 0.0, 0.0], None, 0)],
            },
        );

        let creature = world.spawn();
        world.insert(creature, GlobalTransform::default());
        world.insert(creature, CreatureActor);
        world.insert(
            creature,
            SandboxBehavior {
                search_radius: Some(1000.0),
                near_editor_location: false,
            },
        );

        let mut scratch = SandboxScratch::default();
        sandbox_seat_system_inner(&world, 0.0, &mut scratch);
        assert!(
            world.query::<Seated>().is_none_or(|q| !q.contains(creature)),
            "a creature must never be seated (#5495)"
        );
        assert!(
            world.resource::<SeatReservations>().0.is_empty(),
            "a creature must not hold a seat reservation"
        );

        // Control: strip the marker and the same actor seats — the gate
        // is the marker, not something else about the fixture.
        world.remove::<CreatureActor>(creature);
        let mut scratch = SandboxScratch::default();
        sandbox_seat_system_inner(&world, 0.0, &mut scratch);
        assert!(
            world
                .query::<Seated>()
                .is_some_and(|q| q.contains(creature)),
            "control: the same actor without CreatureActor seats normally"
        );
    }

    /// AIP-SIT-002 — a Skyrim ambient actor has no `AnimationPlayer` until something plays on it, so
    /// seating it on a parked clip needs one. The seat inserts it on the actor's skeleton, held on the
    /// final frame, and records that it did (`SeatedAnimationRestore::player_was_inserted`) so un-seating
    /// removes it instead of restoring a clip. An actor that already has a player keeps the captured
    /// restore (#3333).
    #[test]
    fn an_animated_actor_without_a_player_gets_one_parked_on_the_sit_clip() {
        use crate::components::{AnimationTarget, SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{Furniture, GlobalTransform, Seated};

        let mut world = World::new();
        world.register::<SandboxBehavior>();
        world.register::<Seated>();
        world.register::<Furniture>();
        world.register::<GlobalTransform>();
        world.register::<AnimationPlayer>();
        world.register::<AnimationTarget>();
        world.insert_resource(SandboxSitClip(Some((7, 1.77))));
        world.insert_resource(SeatReservations::default());

        let furn = world.spawn();
        world.insert(furn, GlobalTransform::default());
        world.insert(furn, Furniture { markers: vec![marker([0.0, 0.0, 0.0], None, 0), marker([50.0, 0.0, 0.0], None, 0)] });

        let spawn_actor = |world: &mut World, at: f32| {
            let skeleton = world.spawn();
            let actor = world.spawn();
            let mut at_pose = GlobalTransform::default();
            at_pose.translation.x = at;
            world.insert(actor, at_pose);
            world.insert(actor, SandboxBehavior { search_radius: Some(1000.0), near_editor_location: false });
            world.insert(actor, AnimationTarget { skeleton_root: skeleton, consumed_idle_serial: 0 });
            (actor, skeleton)
        };
        let (bare, bare_skeleton) = spawn_actor(&mut world, 0.0);
        let (animated, animated_skeleton) = spawn_actor(&mut world, 50.0);
        let mut idle = AnimationPlayer::new(3).with_root(animated_skeleton);
        idle.local_time = 0.4;
        world.insert(animated, idle);

        sandbox_seat_system_inner(&world, 0.0, &mut SandboxScratch::default());

        let players = world.query::<AnimationPlayer>().unwrap();
        let inserted = players.get(bare).expect("the seat inserts a player");
        assert_eq!((inserted.clip_handle, inserted.local_time, inserted.playing), (7, 1.77, false));
        assert_eq!(inserted.root_entity, Some(bare_skeleton));
        let seated = world.query::<Seated>().unwrap();
        assert!(seated.get(bare).unwrap().animation_restore.player_was_inserted());

        let kept = seated.get(animated).unwrap().animation_restore;
        assert!(!kept.player_was_inserted(), "an existing player is restored, not removed");
        assert_eq!((kept.clip_handle, kept.local_time, kept.playing), (3, 0.4, true));
    }

    /// `seat_clip` — a diner always holds the sit clip; a sleeper holds the lying clip of its bed's mattress
    /// when there is one and falls back to the sit clip otherwise; with nothing to hold it is `None`.
    #[test]
    fn seat_clip_chooses_the_lying_clip_for_a_sleeper_only() {
        use crate::components::{SandboxSitClip, SleepEnterClips};
        let mut world = World::new();
        world.register::<SleepSurface>();
        let (plain, floor, raised) = (world.spawn(), world.spawn(), world.spawn());
        world.insert(floor, SleepSurface::Floor);
        world.insert(raised, SleepSurface::Bed);
        assert_eq!(seat_clip(&world, raised, true), None, "no resource, no clip");

        world.insert_resource(SleepEnterClips { bed: Some((11, 8.0)), floor: Some((12, 9.0)) });
        assert_eq!(seat_clip(&world, raised, true), Some((11, 8.0)));
        assert_eq!(seat_clip(&world, floor, true), Some((12, 9.0)));
        assert_eq!(seat_clip(&world, plain, true), None, "a bed with no mattress and no sit clip has none");
        assert_eq!(seat_clip(&world, raised, false), None, "a diner never holds a lying clip");

        world.insert_resource(SandboxSitClip(Some((7, 0.5))));
        assert_eq!(seat_clip(&world, plain, true), Some((7, 0.5)), "the sit pose is the fallback");
        assert_eq!(seat_clip(&world, raised, false), Some((7, 0.5)));
        assert_eq!(seat_clip(&world, raised, true), Some((11, 8.0)));
    }

    /// A graph-driven actor (Fallout 4's) is seated like any other, and its behaviour graph is paused with
    /// the stack it was blending dropped: left running, the graph's pose would be applied over the parked
    /// clip and the actor would sit down in the standing idle.
    #[test]
    fn seating_a_graph_driven_actor_pauses_its_graph() {
        use crate::components::{AnimationTarget, SandboxSitClip, SeatReservations};
        use byroredux_core::animation::AnimationStack;
        use byroredux_core::ecs::components::{Furniture, GlobalTransform, Seated};
        use byroredux_hkx::{BehaviorGraph, ClipMode, State, StateClip, StateMachine};
        use byroredux_scripting::{GraphClip, LoadedGraph, ObjectAnimationGraph};
        use std::collections::HashMap;
        use std::sync::Arc;

        let mut world = World::new();
        world.register::<SandboxBehavior>();
        world.register::<Seated>();
        world.register::<Furniture>();
        world.register::<GlobalTransform>();
        world.register::<AnimationPlayer>();
        world.register::<AnimationStack>();
        world.register::<AnimationTarget>();
        world.register::<ObjectAnimationGraph>();
        world.insert_resource(SandboxSitClip(Some((7, 3.5))));
        world.insert_resource(SeatReservations::default());

        let furn = world.spawn();
        world.insert(furn, GlobalTransform::default());
        world.insert(furn, Furniture { markers: vec![marker([0.0, 0.0, 0.0], None, 0)] });

        let skeleton = world.spawn();
        let actor = world.spawn();
        world.insert(actor, GlobalTransform::default());
        world.insert(actor, SandboxBehavior { search_radius: Some(1000.0), near_editor_location: false });
        world.insert(actor, AnimationTarget { skeleton_root: skeleton, consumed_idle_serial: 0 });
        let machine = StateMachine {
            start_state: 0,
            start_state_variable: None,
            states: vec![State {
                id: 0,
                name: "Idle".into(),
                transitions: Vec::new(),
                clip: Some(StateClip {
                    animation: "idle".into(),
                    mode: ClipMode::Looping,
                    playback_speed: 1.0,
                    start_time: 0.0,
                    user_fraction: 0.0,
                    triggers: Vec::new(),
                    playback_speed_variable: None,
                }),
                content: Default::default(),
            }],
            wildcard: Vec::new(),
        };
        let behavior = BehaviorGraph { variables: Vec::new(), events: Vec::new(), machine: Some(machine) };
        let mut clips = HashMap::new();
        clips.insert(("idle".to_owned(), true), GraphClip { handle: 1, duration: 2.0 });
        let loaded = Arc::new(LoadedGraph { graph: behavior, clips, sequences: HashMap::new(), lazy: None });
        let graph = ObjectAnimationGraph::new(loaded, actor).unwrap().with_animated_root(skeleton);
        world.insert(actor, graph);
        let mut blending = AnimationStack::new();
        blending.root_entity = Some(skeleton);
        world.insert(actor, blending);

        sandbox_seat_system_inner(&world, 0.0, &mut SandboxScratch::default());

        assert!(world.query::<Seated>().unwrap().contains(actor), "the actor took the seat");
        assert!(world.get::<AnimationStack>(actor).is_none(), "the graph's blend no longer shadows the parked clip");
        assert!(world.get::<ObjectAnimationGraph>(actor).unwrap().is_paused());
        let players = world.query::<AnimationPlayer>().unwrap();
        let held = players.get(actor).expect("the seat parks its clip");
        assert_eq!((held.clip_handle, held.local_time, held.playing), (7, 3.5, false));
    }

    /// #7262 — a Near Editor Location Sandbox searches for its seat around the actor's editor placement;
    /// any other Sandbox searches around where the actor stands. #7339 — and the seat must also be within the
    /// search radius of the actor, since seating is a snap: a displaced sandboxer is not teleported home.
    #[test]
    fn a_near_editor_location_sandbox_seats_near_the_editor_placement() {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{EditorPlacement, Furniture, GlobalTransform, Seated};

        let at = |x: f32| {
            let mut pose = GlobalTransform::default();
            pose.translation.x = x;
            pose
        };
        // #7339 — (where the actor stands, near_editor_location, the chair it should claim): at home it seats at
        // home; displaced 4000 units away it claims nothing, since the seat is taken by a snap and the old pass
        // teleported it across the cell; a plain Sandbox seats where it stands.
        for (stand, near_editor_location, expect_home) in
            [(-1900.0, true, Some(true)), (2000.0, true, None), (2000.0, false, Some(false))]
        {
            let mut world = World::new();
            world.register::<SandboxBehavior>();
            world.register::<Seated>();
            world.register::<Furniture>();
            world.register::<GlobalTransform>();
            world.register::<AnimationPlayer>();
            world.register::<EditorPlacement>();
            world.insert_resource(SandboxSitClip(Some((7, 1.77))));
            world.insert_resource(SeatReservations::default());

            let chair_at_home = world.spawn();
            world.insert(chair_at_home, at(-2000.0));
            world.insert(chair_at_home, Furniture { markers: vec![marker([0.0; 3], None, 0)] });
            let chair_here = world.spawn();
            world.insert(chair_here, at(2000.0));
            world.insert(chair_here, Furniture { markers: vec![marker([0.0; 3], None, 0)] });

            let actor = world.spawn();
            world.insert(actor, at(stand));
            world.insert(actor, EditorPlacement { translation: Vec3::new(-2000.0, 0.0, 0.0) });
            world.insert(actor, SandboxBehavior { search_radius: Some(500.0), near_editor_location });

            sandbox_seat_system_inner(&world, 0.0, &mut SandboxScratch::default());

            let claimed: Vec<EntityId> =
                world.resource::<SeatReservations>().0.keys().map(|(furniture, _)| *furniture).collect();
            let expected: Vec<EntityId> = match expect_home {
                Some(true) => vec![chair_at_home],
                Some(false) => vec![chair_here],
                None => Vec::new(),
            };
            assert_eq!(claimed, expected, "standing at {stand}, near_editor_location {near_editor_location}");
            assert_eq!(world.get::<Seated>(actor).is_some(), expect_home.is_some(), "standing at {stand}");
        }
    }

    /// CK *Sandbox*: "A sandboxing actor will only use idle markers and furniture if they are not owned, or if
    /// they are owned by the NPC or its faction." The nearer chair goes to the actor only when nobody, its own
    /// base, or a faction it is in owns it; another NPC's chair is passed over for the farther free one.
    #[test]
    fn a_sandboxer_passes_over_a_chair_another_npc_owns() {
        use crate::components::{SandboxSitClip, SeatReservations};
        use byroredux_core::ecs::components::{FactionRanks, Furniture, GlobalTransform, Owned, Seated};
        const ME: u32 = 0x0100_0A01;
        const STRANGER: u32 = 0x0100_0A02;
        const HOUSE: u32 = 0x0100_0F01;
        let at = |x: f32| {
            let mut pose = GlobalTransform::default();
            pose.translation.x = x;
            pose
        };
        // (the nearer chair's owner, the sandboxer's factions, does it sit in the nearer chair)
        let cases: [(&str, Option<u32>, &[(u32, i8)], bool); 5] = [
            ("nobody's", None, &[], true),
            ("its own", Some(ME), &[], true),
            ("another NPC's", Some(STRANGER), &[], false),
            ("a faction it is in", Some(HOUSE), &[(HOUSE, 1)], true),
            ("a faction it is not in", Some(HOUSE), &[], false),
        ];
        for (label, owner, ranks, sits_near) in cases {
            let mut world = World::new();
            world.register::<SandboxBehavior>();
            world.register::<Seated>();
            world.register::<Furniture>();
            world.register::<GlobalTransform>();
            world.register::<AnimationPlayer>();
            world.register::<Owned>();
            world.register::<FactionRanks>();
            world.register::<byroredux_scripting::SceneAliasCandidate>();
            world.insert_resource(SandboxSitClip(Some((7, 1.77))));
            world.insert_resource(SeatReservations::default());
            let mut index = byroredux_plugin::esm::records::EsmIndex::default();
            index.character_rules = byroredux_core::character::CharacterRulesProfile::SKYRIM;
            world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(index)));

            let near = world.spawn();
            world.insert(near, at(100.0));
            world.insert(near, Furniture { markers: vec![marker([0.0; 3], None, 0)] });
            if let Some(owner_form_id) = owner {
                world.insert(near, Owned { owner_form_id, faction_rank: None, global_var_form_id: None });
            }
            let far = world.spawn();
            world.insert(far, at(300.0));
            world.insert(far, Furniture { markers: vec![marker([0.0; 3], None, 0)] });

            let actor = world.spawn();
            world.insert(actor, at(0.0));
            world.insert(
                actor,
                byroredux_scripting::SceneAliasCandidate { reference_form_id: 0x5EED, base_form_id: ME, ..Default::default() },
            );
            world.insert(actor, FactionRanks::from_pairs(ranks.iter().copied()));
            world.insert(actor, SandboxBehavior { search_radius: Some(500.0), near_editor_location: false });

            sandbox_seat_system_inner(&world, 0.0, &mut SandboxScratch::default());

            let claimed: Vec<EntityId> =
                world.resource::<SeatReservations>().0.keys().map(|(furniture, _)| *furniture).collect();
            assert_eq!(claimed, vec![if sits_near { near } else { far }], "the nearer chair is {label}");
        }
    }

    /// Built through `furniture_component`, so these unit tests exercise
    /// `is_sit_marker` against the `kind` production markers carry.
    fn marker(offset: [f32; 3], heading: Option<f32>, anim: u16) -> FurnitureMarker {
        let imported = byroredux_nif::import::ImportedFurnitureMarker { offset, heading_z_radians: heading, animation_type: anim };
        crate::cell_loader::references::furniture_component(&[imported]).markers.remove(0)
    }

    /// Regression for #2010 / NIFAL-D4-01 — `is_sit_marker` must read the
    /// resolved `kind` field, not re-derive an era discriminant from
    /// `heading_z_radians`'s presence.
    #[test]
    fn is_sit_marker_modern_sit_and_legacy() {
        assert!(is_sit_marker(&marker([0.0; 3], Some(0.0), 1))); // Skyrim+ sit
        assert!(!is_sit_marker(&marker([0.0; 3], Some(0.0), 2))); // Skyrim+ sleep
        assert!(!is_sit_marker(&marker([0.0; 3], Some(0.0), 4))); // Skyrim+ lean (AIP-SEAT-003: no seat on a lean marker)
        assert!(is_sit_marker(&marker([0.0; 3], None, 0))); // legacy → sit (v0)

        // The resolved `kind` field itself drives the answer, independent
        // of `heading_z_radians` — a marker with a heading but no resolved
        // AnimationType (can't happen on real content, but pins the no-leak
        // contract) must NOT be treated as sit just because heading is Some.
        let mut m = marker([0.0; 3], Some(0.0), 2);
        assert_eq!(m.kind, FurnitureMarkerKind::Sleep);
        assert!(!is_sit_marker(&m));
        m.kind = FurnitureMarkerKind::Sit;
        assert!(is_sit_marker(&m));
    }

    #[test]
    fn seat_world_places_root_at_marker_offset() {
        // Furniture at (10,0,0) identity; marker 3 +X, 30 down. The root lands
        // AT the marker in world space (13,-30,0) — the marker offset is the
        // actor root position, not the furniture pivot.
        let furn = GlobalTransform::new(Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY, 1.0);
        let seat = seat_world_transform(&furn, &marker([3.0, -30.0, 0.0], None, 0));
        assert!(
            (seat.translation - Vec3::new(13.0, -30.0, 0.0)).length() < 1e-5,
            "root should land at the marker offset, got {:?}",
            seat.translation
        );
    }

    /// AIP-SIT-002 — a Skyrim+ sit marker (it carries a heading) sits 34 units *above* the furniture origin
    /// (live on WhiterunBanneredMare: 32-34 on every chair and bench), where a legacy marker sits below its
    /// pivot (-30 above). The Skyrim sit clip ends with `NPC COM` 39.00 above the root, so a root left on
    /// the marker put the pelvis 34 units over the cushion; the root goes to the furniture's floor
    /// instead and the pose supplies the rest. How the original engine reads that height is not sourced.
    #[test]
    fn a_headed_sit_marker_roots_the_actor_on_the_furniture_floor() {
        let furn = GlobalTransform::new(Vec3::new(10.0, 65.0, 0.0), Quat::IDENTITY, 1.0);
        let seat = seat_world_transform(&furn, &marker([2.0, 34.0, -1.0], Some(0.5), 3));
        assert!((seat.translation - Vec3::new(12.0, 65.0, -1.0)).length() < 1e-5, "{:?}", seat.translation);
    }

    #[test]
    fn seat_world_legacy_faces_furniture_centre() {
        // Legacy marker (no heading) offset toward +X of an identity furniture:
        // the actor should face back toward the centre (−X), not sideways.
        let furn = GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0);
        let seat = seat_world_transform(&furn, &marker([30.0, -30.0, 0.0], None, 0));
        let fwd = seat.rotation * Vec3::NEG_Z;
        assert!(
            (fwd - (-Vec3::X)).length() < 1e-5,
            "should face the furniture centre (−X), got {fwd:?}"
        );
    }

    #[test]
    fn seat_world_legacy_degenerate_offset_inherits_furniture_rotation() {
        // Marker at the furniture pivot (near-zero XZ) → no centre direction;
        // fall back to the furniture's own facing.
        let furn = GlobalTransform::new(
            Vec3::ZERO,
            Quat::from_rotation_y(core::f32::consts::FRAC_PI_2),
            1.0,
        );
        let seat = seat_world_transform(&furn, &marker([0.0, -30.0, 0.0], None, 0));
        let furn_fwd = furn.rotation * Vec3::NEG_Z;
        let seat_fwd = seat.rotation * Vec3::NEG_Z;
        assert!(
            (seat_fwd - furn_fwd).length() < 1e-5,
            "degenerate offset should inherit furniture facing, got {seat_fwd:?}"
        );
    }

    #[test]
    fn seat_world_modern_heading_sets_facing() {
        // A quarter-turn marker composes with the furniture's quarter-turn yaw.
        let quarter_turn = core::f32::consts::FRAC_PI_2;
        let furn = GlobalTransform::new(Vec3::ZERO, Quat::from_rotation_y(quarter_turn), 1.0);
        let seat = seat_world_transform(&furn, &marker([20.0, -30.0, 0.0], Some(quarter_turn), 1));
        let fwd = seat.rotation * Vec3::NEG_Z;
        assert!(
            (fwd - Vec3::Z).length() < 1e-5,
            "two quarter turns face +Z, got {fwd:?}"
        );
    }

    #[test]
    fn pick_nearest_seat_picks_closest_free_in_range() {
        let seats = vec![
            (
                1,
                GlobalTransform::new(Vec3::new(100.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
            ),
            (
                2,
                GlobalTransform::new(Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
            ),
            (
                3,
                GlobalTransform::new(Vec3::new(5000.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
            ),
        ];
        let mut reserved = HashMap::new();
        // Nearest free is entity 2.
        assert_eq!(
            pick_nearest_seat(Vec3::ZERO, &seats, &reserved, SEAT_SEARCH_RADIUS, |_| true).map(|(e, _)| e),
            Some(2)
        );
        // Reserve 2 → next nearest is 1 (3 is out of radius).
        reserved.insert(2, 100);
        assert_eq!(
            pick_nearest_seat(Vec3::ZERO, &seats, &reserved, SEAT_SEARCH_RADIUS, |_| true).map(|(e, _)| e),
            Some(1)
        );
        // Reserve 1 too → only the out-of-range seat 3 remains → None.
        reserved.insert(1, 101);
        assert!(pick_nearest_seat(Vec3::ZERO, &seats, &reserved, SEAT_SEARCH_RADIUS, |_| true).is_none());
    }

    #[test]
    fn pick_nearest_seat_respects_per_actor_radius() {
        let seats = vec![(
            1,
            GlobalTransform::new(Vec3::new(300.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
        )];
        let reserved = HashMap::new();
        // A small authored radius excludes a seat the default 512 would include.
        assert!(pick_nearest_seat(Vec3::ZERO, &seats, &reserved, 128.0, |_| true).is_none());
        assert_eq!(
            pick_nearest_seat(Vec3::ZERO, &seats, &reserved, 512.0, |_| true).map(|(e, _)| e),
            Some(1)
        );
    }

    /// Ownership is asked last, of what is in range and free: the nearest seat the actor may not use
    /// gives way to the next, and when none is usable there is no seat.
    #[test]
    fn pick_nearest_seat_skips_a_seat_the_actor_may_not_use() {
        let seat = |x: f32| GlobalTransform { translation: Vec3::new(x, 0.0, 0.0), ..Default::default() };
        let (near, mid, far) = (1u32, 2u32, 3u32);
        let seats = [(near, seat(10.0)), (mid, seat(50.0)), (far, seat(90.0))];
        let reserved: HashMap<u32, EntityId> = HashMap::new();
        let pick = |usable: &dyn Fn(&u32) -> bool| {
            pick_nearest_seat(Vec3::ZERO, &seats, &reserved, SEAT_SEARCH_RADIUS, usable).map(|(e, _)| e)
        };
        assert_eq!(pick(&|_| true), Some(near));
        assert_eq!(pick(&|e| *e != near), Some(mid), "the nearest is refused: the next nearest");
        assert_eq!(pick(&|e| *e == far), Some(far));
        assert_eq!(pick(&|_| false), None, "nothing usable is no seat");
        // A reservation and the radius still apply before the question is asked.
        let asked = std::cell::Cell::new(0);
        let _ = pick_nearest_seat(Vec3::ZERO, &seats, &reserved, 20.0, |_| {
            asked.set(asked.get() + 1);
            true
        });
        assert_eq!(asked.get(), 1, "only the seat in range is asked about");
    }

    #[test]
    fn pick_nearest_seat_empty_is_none() {
        assert!(pick_nearest_seat(
            Vec3::ZERO,
            &[] as &[((EntityId, u32), GlobalTransform)],
            &HashMap::new(),
            SEAT_SEARCH_RADIUS,
            |_| true
        )
        .is_none());
    }

    #[test]
    fn distinct_markers_of_one_furniture_reserve_independently() {
        // The M42.2 seat-polish invariant: two markers on the SAME furniture
        // entity (a counter/bench) are two seats. Reserving one must not lock
        // the other — a second actor takes marker 1 of the same furniture.
        let furn = 42; // one furniture entity, two sit markers
        let seats = vec![
            (
                (furn, 0u32),
                GlobalTransform::new(Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
            ),
            (
                (furn, 1u32),
                GlobalTransform::new(Vec3::new(20.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
            ),
        ];
        let mut reserved: HashMap<(EntityId, u32), EntityId> = HashMap::new();
        // Actor A near marker 0 claims it.
        let a = pick_nearest_seat(Vec3::ZERO, &seats, &reserved, SEAT_SEARCH_RADIUS, |_| true);
        assert_eq!(a.map(|(id, _)| id), Some((furn, 0)));
        reserved.insert((furn, 0), 100);
        // Actor B still finds marker 1 of the *same* furniture — pre-fix this
        // returned None because the whole furniture was reserved.
        let b = pick_nearest_seat(Vec3::ZERO, &seats, &reserved, SEAT_SEARCH_RADIUS, |_| true);
        assert_eq!(b.map(|(id, _)| id), Some((furn, 1)));
        reserved.insert((furn, 1), 101);
        // Both markers taken → the furniture is full.
        assert!(pick_nearest_seat(Vec3::ZERO, &seats, &reserved, SEAT_SEARCH_RADIUS, |_| true).is_none());
    }
}
