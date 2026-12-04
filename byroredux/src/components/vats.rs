//! VATS mode state (#6350) — the engine-side targeting-mode resource,
//! mirroring `GetVATSMode`'s five engine states, and the wall-clock
//! escape hatch the overlay/camera run on while the world is frozen.
//!
//! Split from the tuning model ([`byroredux_core::character::VatsModel`],
//! which is *data*: what VATS costs and how chances compute) the way
//! [`crate::components::GameTimeRes`] splits from the weather system:
//! this module is *state* — which mode the engine is in, what the scan
//! sees, what the player queued.

use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::EntityId;
use byroredux_core::math::{Quat, Vec3};

/// The engine states `GetVATSMode` exposes to scripts (GECK wiki,
/// function index 0 = none through 4 = playback). The numeric values
/// ARE the script-facing contract — keep them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
// `MenuMode`/`ScanMode` exist because `GetVATSMode`'s contract exposes all
// five states; their constructors are the Phase-3c scan/queue lanes.
#[allow(dead_code, reason = "GetVATSMode contract surface; constructed by the 3c lanes")]
pub(crate) enum VatsMode {
    #[default]
    None = 0,
    TargetSelect = 1,
    MenuMode = 2,
    ScanMode = 3,
    Playback = 4,
}

impl VatsMode {
    /// The integer `GetVATSMode` returns.
    #[allow(dead_code, reason = "consumed by the GetVATSMode condition function / ObScript native (3d)")]
    pub(crate) fn as_u32(self) -> u32 {
        self as u8 as u32
    }
}


/// One body part of one target, as the targeting scan sees it (Phase 3c
/// fills the list; the overlay and `vats.status` read it).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VatsTargetPart {
    pub entity: EntityId,
    /// Index into the resolved BPTD part array of the target's body
    /// data.
    pub part_index: usize,
    /// `BPTN` — display name ("Head", "Left Legs").
    pub part_name: String,
    /// Computed to-hit chance, percent.
    pub hit_chance: f32,
    /// The part's AP cost through the equipped weapon (weapon-authored
    /// cost, or the per-anim-type standard).
    pub ap_cost: f32,
    /// `BPND` @0 - the multiplier on health damage from a hit on this part (VATS-LIMB-003). `1.0` for the implicit
    /// whole-body target of an actor with no limb table.
    pub damage_mult: f32,
    /// `BPND` @5 - the part's body location (VATS-LIMB-002), `None` for the implicit whole-body target.
    pub body_location: Option<u8>,
    /// `BPND` @7 - the limb-condition actor value enum the part names (`255` = none).
    pub limb_actor_value: u8,
    /// The position the scan priced, usually the part's authored VATS node.
    pub anchor: Option<byroredux_core::math::Vec3>,
}

impl VatsTargetPart {
    /// The part that stands in for a whole body when the actor's limb table did not resolve.
    pub(crate) const NO_LIMB_DATA: (f32, Option<u8>, u8) = (1.0, None, 255);
}

/// The numeric values supplied to the installed menu on its last feed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VatsMenuFeed {
    pub target: Option<EntityId>,
    pub parts: Vec<VatsTargetPart>,
    pub queue: Vec<VatsTargetPart>,
    pub ap: Option<f32>,
    pub reserved: f32,
}

/// VATS mode state — a `Resource`, transient by design (never saved:
/// the mode dies with the session, like vanilla; the AP pool persists
/// through `ActorValues`).
#[derive(Debug, Default)]
pub(crate) struct VatsState {
    pub mode: VatsMode,
    /// The last targeting scan's flattened results (targets × parts).
    pub targets: Vec<VatsTargetPart>,
    /// Attacks the player queued and confirmed; executed on playback.
    pub queue: Vec<VatsTargetPart>,
    /// AP reserved by the queue (charged on confirm; cancelled queues
    /// drop the reservation).
    pub ap_reserved: f32,
    /// Session-deterministic LCG state for the execution die rolls —
    /// gates and tests rely on replayable outcomes, not wall-clock rng.
    pub roll_state: u32,
    /// The targets of the sequence just confirmed, until `vats_sequence_end_system` settles it: the sequence
    /// "ends with a kill" when one of them is dead then (PERK-HOOK-004). Empty outside a sequence.
    pub sequence_targets: Vec<byroredux_core::ecs::EntityId>,
    pub menu_feed: Option<VatsMenuFeed>,
    /// The confirmed queue while it plays (VATS-PLAY-001): `Some` exactly while `mode` is [`VatsMode::Playback`].
    pub playback: Option<VatsPlayback>,
}

impl Resource for VatsState {}

/// A confirmed VATS queue, played back one attack at a time (VATS-PLAY-001 / -002).
///
/// Confirm spends the AP and hands the queue here; `vats_playback_system` lands the attacks in order, each
/// when its slot comes up on [`VatsClock`], and ends the mode after the last.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct VatsPlayback {
    /// The queued attacks, in the order they were queued.
    pub attacks: Vec<VatsTargetPart>,
    /// Index of the next attack to land; `attacks.len()` once every attack has landed.
    pub next: usize,
    /// Seconds of the player's animation time since the last attack landed.
    pub since_landing: f32,
    /// How long the slot that began with the last landing lasts before the next attack may land.
    pub slot_secs: f32,
    /// Every target a landed (rolled-hit) attack struck, in landing order: the sequence's targets once it ends.
    pub struck: Vec<EntityId>,
    /// The camera path the current attack plays under, and where it is in its shots (VATS-PLAY-004 / -005).
    pub camera: VatsCamera,
    /// An attack landed this frame whose camera is still to be picked: the target it struck, if it struck one.
    /// `vats_camera_select_system` takes it once the damage funnel has resolved the hit.
    pub pending_camera: Option<Option<EntityId>>,
}

impl VatsPlayback {
    pub(crate) fn new(attacks: Vec<VatsTargetPart>) -> Self {
        Self { attacks, ..Self::default() }
    }

    /// How fast the player moves per second of [`VatsClock`] (VATS-PLAY-005): the active shot's Global times
    /// Player multiplier. With no shot (the first-person fallback) and for a shot that would stop the player,
    /// the player's attack plays in real time, or the sequence could never finish.
    pub(crate) fn player_rate(&self) -> f32 {
        let rate = self
            .camera
            .active_shot()
            .map_or(1.0, |shot| shot.global_mult * shot.player_mult);
        if rate.is_finite() && rate > 0.0 {
            rate
        } else {
            1.0
        }
    }

    /// The target of the attack being played and how fast it moves per second of [`VatsClock`]: the active shot's
    /// Global times Target multiplier (VATS-PLAY-005). `None` before the first landing and with no shot, where the
    /// target stays as frozen as the world.
    pub(crate) fn target_clock(&self) -> Option<(EntityId, f32)> {
        let target = self.attacks.get(self.next.checked_sub(1)?)?.entity;
        let shot = self.camera.active_shot()?;
        let rate = shot.global_mult * shot.target_mult;
        Some((target, if rate.is_finite() { rate.max(0.0) } else { 0.0 }))
    }

    /// The attack due to land at `dt` further seconds on the clock, or `None` while the current slot runs or the
    /// queue is spent. Advances the slot clock, which counts the player's animation time: `dt` at
    /// [`Self::player_rate`].
    pub(crate) fn advance(&mut self, dt: f32) -> PlaybackStep {
        let rate = self.player_rate();
        self.camera.advance(dt);
        if self.next > 0 {
            self.since_landing += dt.max(0.0) * rate;
            if self.since_landing < self.slot_secs {
                return PlaybackStep::Waiting;
            }
        }
        match self.attacks.get(self.next) {
            Some(attack) => PlaybackStep::Land(attack.clone()),
            None => PlaybackStep::Done,
        }
    }

    /// Record that the attack `advance` named has landed, opening its slot.
    pub(crate) fn landed(&mut self, slot_secs: f32) {
        self.next += 1;
        self.since_landing = 0.0;
        self.slot_secs = slot_secs.max(0.0);
    }
}

/// One camera shot of the selected path: the fields playback acts on (VATS-PLAY-005).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VatsShot {
    /// The `CAMS` record.
    pub form_id: u32,
    /// GECK *CameraShot* "Global": modifies the global time multiplier, "everything in the scene except for the
    /// VATS playback CameraShot".
    pub global_mult: f32,
    /// "Player Multiplier": how fast the player moves in comparison to the modified global time.
    pub player_mult: f32,
    /// "Target Multiplier": how fast the target moves in comparison to the modified global time.
    pub target_mult: f32,
    /// Seconds the shot plays before the next shot may take over (`0` = no limit).
    pub max_time: f32,
    /// Where the shot's camera stands and what it looks at; `None` keeps the player's own view.
    pub view: Option<VatsShotView>,
}

/// The two actors a shot can be placed on or aimed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VatsShotActor {
    Attacker,
    Target,
}

/// The authored camera of one shot (`CAMS` location, target and flags).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VatsShotView {
    /// The actor the camera mesh's offset is taken from ("Camera Location").
    pub location: VatsShotActor,
    /// The actor the camera is pointed at ("Camera Target").
    pub aim: VatsShotActor,
    /// "Position Follows": the camera stays with its location actor as it moves.
    pub follow_location: bool,
    /// "Rotation Follows Target": the camera keeps turning to its target.
    pub follow_aim: bool,
    /// The attacker's camera hangs from the weapon bone ("Don't Follow Bone" unset).
    pub weapon_bone: bool,
    /// "Target % Between Actors" as a fraction: how far the point looked at lies from the aim actor to the other.
    pub aim_between: f32,
}

/// The camera path an attack plays under: the path the selector picked, its resolved shots, and the clock into the
/// shot that is active. Empty when no path resolved a shot, which is the first-person fallback (VATS-PLAY-007).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct VatsCamera {
    /// The `CPTH` the selector picked, `None` when no path's conditions were met.
    pub path: Option<u32>,
    pub shots: Vec<VatsShot>,
    /// Index of the active shot.
    pub active: usize,
    /// Seconds of [`VatsClock`] into the active shot.
    pub elapsed: f32,
}

impl VatsCamera {
    /// The shot whose multipliers the simulation follows now; `None` is the first-person fallback.
    pub(crate) fn active_shot(&self) -> Option<&VatsShot> {
        self.shots.get(self.active)
    }

    /// Run the active shot's clock, handing over to the next shot once `max_time` has elapsed. The last shot
    /// stays active.
    pub(crate) fn advance(&mut self, dt: f32) {
        if self.shots.is_empty() {
            return;
        }
        self.elapsed += dt.max(0.0);
        while self.active + 1 < self.shots.len() {
            let max = self.shots[self.active].max_time;
            if max <= 0.0 || self.elapsed < max {
                break;
            }
            self.elapsed -= max;
            self.active += 1;
        }
    }
}

/// What a playback tick does next.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PlaybackStep {
    /// The current attack's slot is still running.
    Waiting,
    /// Land this attack now.
    Land(VatsTargetPart),
    /// Every attack has landed and its slot has run out.
    Done,
}

impl VatsState {
    /// The world time scale this state publishes: FO3/FNV freeze the
    /// world solid while any VATS mode is active (the FO4 slow-mo
    /// dialect is a follow-up lane and would publish its own scale).
    pub(crate) fn world_time_scale(&self) -> f32 {
        match self.mode {
            VatsMode::None => 1.0,
            // VATS-PLAY-005: playback follows the active shot's Global multiplier. No shot (no path resolved one:
            // the first-person fallback) keeps the world as frozen as target select leaves it.
            VatsMode::Playback => self
                .playback
                .as_ref()
                .and_then(|playback| playback.camera.active_shot())
                .map_or(0.0, |shot| shot.global_mult.max(0.0)),
            _ => 0.0,
        }
    }

    /// The active shot's (player, target) multipliers, relative to the world scale (VATS-PLAY-005); `(1, 1)`
    /// outside playback and under the first-person fallback.
    pub(crate) fn actor_time_scales(&self) -> (f32, f32) {
        self.playback
            .as_ref()
            .and_then(|playback| playback.camera.active_shot())
            .map_or((1.0, 1.0), |shot| (shot.player_mult.max(0.0), shot.target_mult.max(0.0)))
    }

    /// The frame's [`VatsClock`] value: the un-scaled `dt` whenever a VATS mode is up, 0 otherwise. Playback
    /// timing (VATS-PLAY-006) reads it, so it must tick whatever scale the world runs at.
    pub(crate) fn clock_dt(&self, dt: f32) -> f32 {
        if self.mode == VatsMode::None { 0.0 } else { dt }
    }

    /// Leave every mode and drop any un-executed AP reservation, without
    /// refunding it.
    pub(crate) fn exit_all(&mut self) {
        self.mode = VatsMode::None;
        self.targets.clear();
        self.queue.clear();
        self.menu_feed = None;
        self.playback = None;
        // The reservation is dropped rather than refunded here: the
        // caller owns the ActorValues write (and on execution the spend
        // is already committed).
        self.ap_reserved = 0.0;
    }
}

/// The camera meshes loaded so far, by archive path. `None` is a mesh that gave no camera path, so it is not
/// retried.
#[derive(Debug, Default)]
pub(crate) struct VatsCameraModels(
    pub std::collections::HashMap<String, Option<std::sync::Arc<byroredux_nif::anim::CameraPath>>>,
);

impl Resource for VatsCameraModels {}

/// The pose and lens the renderer draws from during a staged VATS shot, in place of the player's own. The camera
/// entity keeps the player's eye, so gameplay rays, audio and the camera rig are untouched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VatsCameraPose {
    pub position: Vec3,
    pub rotation: Quat,
    /// Vertical field of view, radians.
    pub fov_y: f32,
}

/// What a staged shot holds from the frame it started.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VatsStagedShot {
    /// ([`VatsPlayback::next`], [`VatsCamera::active`], the `CAMS` form): a change is a cut.
    pub key: (usize, usize, u32),
    /// The camera mesh's file stem, as `vats.status` reports it.
    pub model: String,
    /// Where the camera's offset is measured from, for a shot whose position does not follow.
    pub anchor: Vec3,
    /// The line of attack's heading: the offset's frame.
    pub frame: Quat,
    /// The aim held by a shot whose rotation does not follow.
    pub rotation: Quat,
}

/// The VATS camera this frame (`systems::vats_view`). Both `None` is the player's own view.
#[derive(Debug, Default)]
pub(crate) struct VatsCameraRig {
    pub pose: Option<VatsCameraPose>,
    pub shot: Option<VatsStagedShot>,
}

impl Resource for VatsCameraRig {}

/// #6350 — the wall-clock escape hatch while VATS freezes the world:
/// carries the frame's UN-scaled dt so the overlay and camera keep
/// animating (the `LoadingCoverClock` pattern, `components/render.rs`).
#[derive(Debug, Default)]
pub(crate) struct VatsClock(pub f32);

impl Resource for VatsClock {}

/// One attack animation resolved for a weapon.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VatsAttackClip {
    pub handle: u32,
    /// The KF file's stem (`1hpattackright`), as `vats.status` reports it.
    pub name: String,
}

/// The attack animations looked up so far, keyed by (weapon animation type, `DNAM` attack group). `None` is a
/// lookup that found no clip, so it is not retried (VATS-PLAY-010).
#[derive(Debug, Default)]
pub(crate) struct VatsAttackClips(pub std::collections::HashMap<(u8, u8), Option<VatsAttackClip>>);

impl Resource for VatsAttackClips {}

/// The attack take the player's body is playing, and what to put back when playback ends.
#[derive(Debug, Default)]
pub(crate) struct VatsAttackTake(pub Option<ActiveAttackTake>);

impl Resource for VatsAttackTake {}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ActiveAttackTake {
    /// [`VatsPlayback::next`] of the attack the take was started for.
    pub attack: usize,
    pub handle: u32,
    /// The player's animation state before the first take; `None` when it had no player.
    pub snapshot: Option<super::WalkAnimSnapshot>,
}

/// An actor running at its own rate this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ActorTime {
    pub entity: EntityId,
    /// Seconds the actor's animation advances this frame, in place of the world's `dt`. Not zero just because the
    /// world is stopped: the player's attack still plays.
    pub animation_dt: f32,
    /// The actor's rate relative to the world's `dt`, for what steps by that `dt`: movement, the walk-cycle
    /// timers and the attack cooldown.
    pub scale: f32,
}

/// The actors running at their own rate this frame (VATS-PLAY-005): the player and the attacked target during
/// playback. Rewritten every frame by `vats_attack_anim_system`.
#[derive(Debug, Default)]
pub(crate) struct ActorTimeOverrides(pub Vec<ActorTime>);

impl Resource for ActorTimeOverrides {}

/// `actor`'s rate relative to the world's `dt` this frame: 1.0 for every actor without an override. Holds no
/// guard on return.
pub(crate) fn actor_time_scale(world: &byroredux_core::ecs::World, actor: EntityId) -> f32 {
    world
        .try_resource::<ActorTimeOverrides>()
        .and_then(|times| times.0.iter().find(|time| time.entity == actor).map(|time| time.scale))
        .unwrap_or(1.0)
}
