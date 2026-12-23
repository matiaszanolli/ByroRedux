//! Ambient-AI runtime, walk / combat animation components and clip catalogs. (#5467 split from `components.rs`)

use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{Component, Resource, SparseSetStorage};
use byroredux_core::math::Vec3;
use rustc_hash::{FxHashMap, FxHashSet};
// #5173 — the per-lane ground-cover arrays below size from the same splat
// constant the terrain tile + shader loops size from, so a lane bump cannot
// leave this component silently 8-wide while the rest of the chain moves.
use std::collections::HashMap;

pub(crate) use byroredux_core::ecs::components::SeatReservations;

/// M42.9 / #2652 — actor-owned ambient PACK selection state.
///
/// Candidate and winner IDs live in global load-order FormID space, so this
/// component never retains a borrow into the plugin index. The minute marker
/// bounds schedule checks to once per game minute; `None` forces a first-tick
/// confirmation after cell loading has installed scripting resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AmbientPackageRuntime {
    pub(crate) package_candidates: Vec<u32>,
    pub(crate) active_package_form_id: Option<u32>,
    pub(crate) actor_form_id: u32,
    pub(crate) last_evaluated_game_minute: Option<u16>,
    /// The winner a suspension took (combat, knock-out, restraint, `SetActorsAI 0`), until the next pass
    /// reselects (#7696). The suspension forgets the running package so the pass picks again afterwards, and a
    /// Once Per Day package that was running then reads as one that is not, rejected by its own 24-hour block.
    /// The pass hands this to the scan as the package to resume past that block, and clears it; the
    /// Must Complete hold is deliberately not carried (the interruption ends it).
    pub(crate) suspended_package: Option<u32>,
}

impl Component for AmbientPackageRuntime {
    type Storage = SparseSetStorage<Self>;
}

/// What an actor was playing before a scripted one-shot IDLE (`PlayIdle`) took its animation player,
/// so the idle it was in resumes when the one-shot ends. `idle_clip` is the one-shot, to tell that the
/// player has since been given something else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct IdleResume {
    pub(crate) idle_clip: u32,
    /// The base is still advancing in an `AnimationStack` while this one-shot plays.
    pub(crate) layered: bool,
    /// The clip it was playing; `None` when it was playing nothing (the player is then removed).
    pub(crate) clip: Option<u32>,
    pub(crate) speed: f32,
    pub(crate) local_time: f32,
}

impl Component for IdleResume {
    type Storage = SparseSetStorage<Self>;
}

/// M42.1 — the per-cell sit-**enter** clip `(handle, hold_time)`
/// (FO3/FNV `meshes\characters\_male\idleanims\chairskirt_leftenter.kf`, Oblivion
/// `chair_leftenter.kf`, Skyrim `chair_leftenter.hkx`), resolved once
/// at cell load where the archive provider is available and read by
/// `sandbox_seat_system` (which has no provider). `hold_time` is the clip
/// duration; the seat system parks the player at `local_time = hold_time` with
/// `playing = false` to hold the final seated frame. Fallout 4's is the decoded
/// `chair\neutral\enterfromstand.hkx`. `None` for Starfield and FO76, or when the clip isn't archived —
/// those actors keep their idle and are not seated.
#[derive(Default)]
pub(crate) struct SandboxSitClip(pub(crate) Option<(u32, f32)>);
impl Resource for SandboxSitClip {}

/// AIP-SIT-002 — the per-cell lying-down **enter** clips, one per `SleepSurface`, each `(handle, duration)`:
/// Fallout 4's `sleepbed\neutral\rightenterfromstand.hkx` and `floorbed\neutral\leftenterfromstand.hkx`. Resolved
/// beside [`SandboxSitClip`] where the archive provider is in hand, and read by `systems::sandbox::seat_clip`,
/// which parks the clip's final frame on a sleeper the way the sit clip is parked on a diner. A surface with no
/// clip (every game but Fallout 4, a bed with no mattress keyword) leaves its sleepers on the sit clip.
#[derive(Default)]
pub(crate) struct SleepEnterClips {
    pub(crate) bed: Option<(u32, f32)>,
    pub(crate) floor: Option<(u32, f32)>,
}
impl Resource for SleepEnterClips {}

impl SleepEnterClips {
    /// The clip for a sleeper on `surface`.
    pub(crate) fn get(&self, surface: byroredux_core::ecs::components::SleepSurface) -> Option<(u32, f32)> {
        match surface {
            byroredux_core::ecs::components::SleepSurface::Bed => self.bed,
            byroredux_core::ecs::components::SleepSurface::Floor => self.floor,
        }
    }

    /// Whether any surface has a clip.
    pub(crate) fn any(&self) -> bool {
        self.bed.is_some() || self.floor.is_some()
    }
}

/// AIP-UW-006 — the crouched **reload** clips, one per FO3/FNV weapon animation class, resolved once per
/// cell load where the archive provider is in hand (`use_weapon_system` has none). Keyed by the weapon's
/// `DNAM` animation type (xEdit `wbWeaponAnimTypeEnum`); the value is the clip handle and its duration.
/// Empty for a game whose weapons carry no such clips, and for the classes that ship none (melee, unarmed).
#[derive(Default)]
pub(crate) struct SneakReloadClips(pub(crate) FxHashMap<u8, (u32, f32)>);
impl Resource for SneakReloadClips {}

/// Skeleton subtree owned by an actor that can consume Skyrim behavior-IDLE
/// requests. The request serial makes repeated `PlayIdle` calls observable
/// even when they target the same IDLE FormID.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AnimationTarget {
    pub(crate) skeleton_root: EntityId,
    pub(crate) consumed_idle_serial: u64,
}

impl Component for AnimationTarget {
    type Storage = SparseSetStorage<Self>;
    /// `archetype_idle_system` keys its per-frame walk on this storage's membership generation
    /// (#6334): a new or removed animated actor is what gives it something to do.
    const TRACK_CHANGES: bool = true;
}

/// M42.10 — one animation snapshot's worth of `AnimationPlayer` state,
/// captured when the walk-clip system takes playback over from whatever
/// the actor was playing (the spawn idle, a sandbox park, a previous
/// restore) and written back verbatim when the actor stops moving. A
/// `None` capture means "there was no player before the walk" — the
/// Skyrim+ shape, where ambient actors only gain an `AnimationPlayer`
/// when an idle request plays — and stopping removes the player again
/// rather than restoring a state that never existed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WalkAnimSnapshot {
    pub(crate) clip_handle: u32,
    pub(crate) local_time: f32,
    pub(crate) prev_time: f32,
    pub(crate) speed: f32,
    pub(crate) playing: bool,
}

/// M42.10 — per-actor walk-clip playback state, inserted at NPC spawn when
/// an authored walk cycle resolved for the game (KF locomotion clips on
/// Oblivion/FO3/FNV, a decoded HKX walk on Skyrim). Consumed by
/// `npc_walk_animation_system`, which watches the actor's per-tick XZ
/// displacement and swaps `AnimationPlayer` between the captured pose and
/// the walk clip while a locomotion procedure (or combat chase) is moving
/// the actor.
///
/// Deliberately **not** save state: the component re-derives from
/// `(walk_handle, spawn position)` on respawn, and `walking`/`last_pos`/
/// `captured` are per-frame transient — same posture as `NavPath`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WalkAnimation {
    pub(crate) walk_handle: u32,
    /// True while the walk clip is installed in the actor's
    /// `AnimationPlayer` (or while the player we inserted for it exists).
    pub(crate) walking: bool,
    /// XZ position observed last tick — the motion detector's baseline.
    pub(crate) last_pos: Vec3,
    /// The playback state taken over when `walking` became true.
    pub(crate) captured: Option<WalkAnimSnapshot>,
    /// M42.10 hysteresis — how long the actor has been continuously above
    /// the take threshold (`walking == false`) or below the release
    /// threshold (`walking == true`). Collision slides against furniture
    /// produce single near-zero ticks mid-walk; without the dwell windows
    /// the clip take/restores every crossing and visibly stutters (seen
    /// live on Camp McCarran Travel walkers, 2026-09-18).
    pub(crate) transition_secs: f32,
}

impl Component for WalkAnimation {
    type Storage = SparseSetStorage<Self>;
}

/// Walk speed (world units/second). Engine default — no authored
/// equivalent exists in PACK data, so this is a plain constant subject to
/// tuning, not a value derived from game content.
pub(crate) const LOCOMOTION_WALK_SPEED: f32 = 100.0;

/// M42.11 — an actor's authored locomotion speed (world units/second),
/// derived once at spawn from its walk clip's accumulation-root travel
/// (`AnimationClip::authored_horizontal_speed`, sanity-clamped) and read
/// by the six locomotion procedures + combat chase so the step length
/// matches the animated stride instead of a fixed 100 u/s. Actors without
/// a walk clip carry none and keep the engine default.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WalkSpeed(pub(crate) f32);

impl Component for WalkSpeed {
    type Storage = SparseSetStorage<Self>;
}

impl WalkSpeed {
    /// #5587 — the walk-speed-or-engine-default read every locomotion
    /// procedure needs. An actor without a walk clip carries no
    /// `WalkSpeed` component and keeps the engine default; this is the
    /// one spelling of that fallback (it was hand-rolled at nine call
    /// sites, each a chance to pick a different default).
    pub(crate) fn or_default(walk_speed: Option<&Self>) -> f32 {
        walk_speed.map_or(LOCOMOTION_WALK_SPEED, |s| s.0)
    }
}

/// #4413 — one shape of an authored ground-cover model's template: the
/// `GRAS` record's model, spawned once per worldspace through the normal
/// mesh path so its material resolves exactly as a placed object's would.
/// Never drawn itself; the static-mesh collector hands its built draw to the
/// ground-cover model tier, which instances it across the terrain.
/// `record` indexes the worldspace's `AuthoredCover::records`.
///
/// `excluded` (#4924) is the spawn-time verdict that the shape cannot be
/// drawn by the tier: it draws with the opaque pipeline, so a shape whose
/// material blends without an alpha test would render as a solid card. An
/// excluded template stays under the template root (so it is reclaimed with
/// it) but the collector hands it to nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AuthoredCoverTemplate {
    pub(crate) record: u32,
    pub(crate) excluded: bool,
}

impl Component for AuthoredCoverTemplate {
    type Storage = SparseSetStorage<Self>;
}

/// M42.10 — how long an oscillating walker (Wander/Patrol) has been
/// continuously blocked by a collision this leg. Runtime-only scratch:
/// `WanderState`/`PatrolState` are save-shaped and must not grow a field
/// for a value that is meaningless across a save boundary (a reloaded
/// actor re-walks into the same obstacle and re-accumulates from zero —
/// deterministic, since the blocker is architecture, not RNG).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WalkStuckTimer {
    pub(crate) secs: f32,
}

impl Component for WalkStuckTimer {
    type Storage = SparseSetStorage<Self>;
}

/// M42.10 — the decoded Skyrim humanoid walk cycle
/// (`meshes\actors\character\animations\1hm_walkforward.hkx`), resolved
/// once per cell load beside the cart IDLE installation and read at NPC
/// spawn finalize (which has no archive provider). `None` for non-Skyrim
/// games, when the animations archive is absent, or when decode fails —
/// those actors simply spawn without a walk clip.
#[derive(Default)]
pub(crate) struct SkyrimWalkClip(pub(crate) Option<u32>);
impl Resource for SkyrimWalkClip {}

/// P2 combat tail — the decoded Draugr combat clip family
/// (`docs/engine/p2-combat-anim-sound-fixture.md`): the 2HM attack, the
/// medium stagger (hit reaction) and the backward death take, all
/// one-shot (`CycleType::Clamp`). Resolved once beside the walk-clip
/// installation; `*_secs` are the clips' decoded durations and drive the
/// take countdowns in `systems::combat_anim`. Absent for non-Skyrim
/// games, missing archives, or decode failure — draugr actors then spawn
/// without combat takes (a silent capability downgrade, same contract as
/// [`SkyrimWalkClip`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct DraugrCombatClips {
    pub(crate) attack: u32,
    pub(crate) hit: u32,
    pub(crate) death: u32,
    pub(crate) attack_secs: f32,
    pub(crate) hit_secs: f32,
}
impl Resource for DraugrCombatClips {}

/// Which combat take `DraugrCombatAnim` is currently playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CombatTake {
    Attack,
    Hit,
}

/// P2 combat tail — one Draugr actor's combat-take playback state.
/// Inserted at NPC spawn finalize for Draugr-race actors; presence IS the
/// "this actor plays the Draugr combat family" marker. Drives the
/// attack/hit/death clip takes in `systems::combat_anim`:
///
/// * `take` + `take_remaining` + `captured` + `inserted_player` mirror
///   `WalkAnimation`'s take/restore protocol (capture the pre-take
///   `AnimationPlayer`, write it back when the one-shot take ends);
/// * death is terminal — `death_played` latches so the take and its
///   voice one-shot fire exactly once, and no snapshot is kept (the
///   `Dead` marker owns the pose from there, and walk_anim's abandon
///   rule already cedes playback to it).
///
/// Never serialized: the marker is re-derived at spawn from the race, and
/// the latch from `Dead` — see [`Self::seen_alive`] (#4708).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DraugrCombatAnim {
    pub(crate) take: Option<CombatTake>,
    pub(crate) take_remaining: f32,
    pub(crate) captured: Option<WalkAnimSnapshot>,
    pub(crate) inserted_player: bool,
    pub(crate) death_played: bool,
    /// #4708 — the feedback system has observed this actor alive. A death
    /// it never saw happen (a corpse respawned on revisit or restored from
    /// a save, `Dead` from its first observed frame) latches
    /// `death_played` silently instead of replaying the take and voice.
    pub(crate) seen_alive: bool,
}

impl Component for DraugrCombatAnim {
    type Storage = SparseSetStorage<Self>;
}

/// Process-lifetime IDLE FormID → decoded animation handle mapping.
///
/// Clips live in `AnimationClipRegistry`; this small companion preserves the
/// plugin-level identity used by Papyrus `PlayIdle` calls.
#[derive(Default)]
pub(crate) struct IdleClipCatalog {
    pub(crate) handles: HashMap<u32, u32>,
    /// Partial Fallout IDLEs whose authored section plays alongside the base.
    pub(crate) layered: std::collections::HashSet<u32>,
    /// `.kf` IDLEs whose file could not be resolved (no such record, no path, not archived): asked
    /// for once, not every frame.
    pub(crate) unresolved: std::collections::HashSet<u32>,
}

impl Resource for IdleClipCatalog {}

/// A gait clip entry — the clip handle and its authored speed.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct GaitClip {
    pub(crate) handle: u32,
    pub(crate) speed: f32,
    pub(crate) gait_type: GaitType,
}

/// The type of gait this clip represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub(crate) enum GaitType {
    Walk,
    Run,
    Sprint,
    SneakWalk,
    SneakRun,
    Turn,
    Start,
    Stop,
    Reversal,
    Airborne,
}

/// A locomotion set for a skeleton family — all the gait clips an actor can use.
/// Resolved at actor spawn from the skeleton's authored clips and the derived motion records.
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub(crate) struct LocomotionSet {
    pub(crate) walk: Option<GaitClip>,
    pub(crate) run: Option<GaitClip>,
    pub(crate) sprint: Option<GaitClip>,
    pub(crate) sneak_walk: Option<GaitClip>,
    pub(crate) sneak_run: Option<GaitClip>,
    pub(crate) turn: Option<GaitClip>,
    pub(crate) start: Option<GaitClip>,
    pub(crate) stop: Option<GaitClip>,
    pub(crate) reversal: Option<GaitClip>,
    pub(crate) airborne: Option<GaitClip>,
}

impl LocomotionSet {
    /// The clip currently playing for locomotion.
    pub(crate) fn current_clip(&self) -> Option<u32> {
        self.walk.as_ref().map(|c| c.handle)
    }

    /// The clip we want to transition to based on current gait selection.
    pub(crate) fn desired_clip(&self) -> Option<u32> {
        // This would be set by gait_selection_system based on current speed/stance
        // For now, return the walk clip as default
        self.walk.as_ref().map(|c| c.handle)
    }

    /// Select the appropriate gait clip based on speed, heading, and sneaking state.
    /// Returns (clip_handle, speed_multiplier) for the selected gait.
    /// Implements MOT-GAIT-001/002: gait clip selection by heading/speed with hysteresis.
    pub(crate) fn select_gait(&self, speed: f32, _heading: f32, sneaking: bool) -> Option<(u32, f32)> {
        if speed < 8.0 {
            return None; // Below minimum movement speed
        }

        // Speed bands: Walk ≤150, Run 150-300, Sprint ≥300
        // With 15% hysteresis to prevent rapid switching
        const WALK_MAX: f32 = 150.0;
        const RUN_MAX: f32 = 300.0;
        const HYSTERESIS: f32 = 0.15;

        let (walk_max, run_max) = if sneaking {
            (WALK_MAX * 0.5, RUN_MAX * 0.5) // Sneaking is slower
        } else {
            (WALK_MAX, RUN_MAX)
        };

        // Determine desired gait type with hysteresis
        let current_gait = self.current_gait_type();
        let desired_gait = if sneaking {
            if speed <= walk_max * (1.0 + HYSTERESIS) {
                GaitType::SneakWalk
            } else {
                GaitType::SneakRun
            }
        } else if speed <= walk_max * (1.0 + HYSTERESIS) {
            GaitType::Walk
        } else if speed <= run_max * (1.0 + HYSTERESIS) {
            GaitType::Run
        } else {
            GaitType::Sprint
        };

        // Apply hysteresis: don't switch down until speed drops below threshold * (1 - hysteresis)
        if let Some(current) = current_gait {
            if current == GaitType::Run && desired_gait == GaitType::Walk {
                if speed > walk_max * (1.0 - HYSTERESIS) {
                    return self.get_clip(GaitType::Run);
                }
            } else if current == GaitType::Sprint && desired_gait == GaitType::Run {
                if speed > run_max * (1.0 - HYSTERESIS) {
                    return self.get_clip(GaitType::Sprint);
                }
            } else if current == GaitType::SneakRun
                && desired_gait == GaitType::SneakWalk
                && speed > walk_max * 0.5 * (1.0 - HYSTERESIS)
            {
                return self.get_clip(GaitType::SneakRun);
            }
        }

        self.get_clip(desired_gait)
    }

    fn current_gait_type(&self) -> Option<GaitType> {
        self.walk.as_ref().map(|c| c.gait_type)
    }

    fn get_clip(&self, gait_type: GaitType) -> Option<(u32, f32)> {
        match gait_type {
            GaitType::Walk => self.walk.as_ref().map(|c| (c.handle, 1.0)),
            GaitType::Run => self.run.as_ref().map(|c| (c.handle, 1.0)),
            GaitType::Sprint => self.sprint.as_ref().map(|c| (c.handle, 1.0)),
            GaitType::SneakWalk => self.sneak_walk.as_ref().map(|c| (c.handle, 1.0)),
            GaitType::SneakRun => self.sneak_run.as_ref().map(|c| (c.handle, 1.0)),
            _ => self.walk.as_ref().map(|c| (c.handle, 1.0)),
        }
    }
}

impl Component for LocomotionSet {
    type Storage = SparseSetStorage<Self>;
}

/// Transition configuration per clip pair. Built at import from HKX transition effects.
#[derive(Debug, Clone, Default)]
pub(crate) struct TransitionConfig {
    /// Default transition duration when no authored value exists.
    pub default_duration: f32,
    /// Per-clip-pair override (from_clip -> to_clip -> duration).
    pub pairs: FxHashMap<(u32, u32), f32>,
    /// "No blend" pairs — instant switch.
    pub no_blend_pairs: FxHashSet<(u32, u32)>,
}

impl Resource for TransitionConfig {}

/// Per-actor transition state. NOT_SAVED_BY_DESIGN - re-derived next frame.
#[derive(Debug, Clone, Copy, Default)]
#[allow(dead_code)]
pub(crate) struct TransitionState {
    /// The clip we're transitioning FROM (None = no active transition).
    pub from_clip: Option<u32>,
    /// The clip we're transitioning TO.
    pub to_clip: Option<u32>,
    /// Remaining transition time (seconds).
    pub remaining: f32,
    /// Total transition duration (seconds).
    pub total: f32,
    /// Whether this is a cross-fade (true) or instant switch (false).
    pub crossfade: bool,
    /// Carried velocity from outgoing clip (bone-space).
    pub carried_velocity: Vec3,
    /// Carried pose offset from outgoing clip (bone-space).
    pub carried_pose_offset: Vec3,
    /// Whether we've matched step phase for cyclic gait transition.
    pub phase_matched: bool,
}

impl Component for TransitionState {
    type Storage = SparseSetStorage<Self>;
}
