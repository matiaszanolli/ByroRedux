//! Sandbox AI-behavior markers (M42).
//!
//! An actor whose form `ai_packages` include a **Sandbox** package
//! (FO3/FNV procedure type 12 — "idle activities in an area: sit, wander,
//! use furniture") gets a [`SandboxBehavior`] marker at spawn. The
//! `sandbox_seat_system` (binary crate) walks these and seats each actor
//! in a nearby free [`Furniture`](super::furniture::Furniture), tagging it
//! [`Seated`] so the one-shot seat runs once.
//!
//! This is the M42 bootstrap: the full Sandbox algorithm (target scoring,
//! scheduling, meals/sleep, wander, ownership, reservations-with-timeout)
//! is out of scope — v0 is "sit in the nearest free chair, once".
//!
//! Both are `SparseSetStorage`: only sandboxing actors carry them, a
//! small fraction of entities.

use crate::ecs::resource::Resource;
use crate::ecs::sparse_set::SparseSetStorage;
use crate::ecs::storage::{Component, EntityId};

/// Marks an actor that runs the Sandbox idle procedure. Attached at NPC
/// spawn when the actor's form packages include a Sandbox-type PACK.
///
/// `search_radius` carries the active package's authored PLDT radius
/// (game units) when one was decoded and is `> 0.0`; spawn falls back to
/// `sandbox_seat_system`'s own default otherwise (radius-0 / no-PLDT
/// packages).
///
/// The search *center* is the actor's own `GlobalTransform`, except for a
/// Near Editor Location package (`near_editor_location`, #7262), which
/// centres on the actor's `EditorPlacement` — the GECK *Sandbox Package*
/// page's Wander Location is Standard Location data, whose default is Near
/// Editor Location. FormID center resolution (`PackLocationTarget::NearReference` → a live
/// entity's position) was investigated 2026-07-14 (see `npc_spawn/ai_package.rs`)
/// and found low-value: only ~12% of vanilla FNV NearReference packages
/// resolve to anything spawnable, since most target either an
/// unparsed/unloaded cell or the hardcoded XMarker family that
/// `cell_loader` never spawns as an entity. Not planned as a near-term
/// follow-up unless that changes.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct SandboxBehavior {
    pub search_radius: Option<f32>,
    /// #7262 — the PLDT is Near Editor Location: the seat search centres on
    /// the actor's `EditorPlacement`, not where it stands.
    pub near_editor_location: bool,
}

impl Component for SandboxBehavior {
    type Storage = SparseSetStorage<Self>;
}

/// Marks a creature on its placement root. Legacy games identify it by a
/// `CREA` record (#5495). Skyrim and later also identify creature `NPC_`
/// records by authored actor-type keywords on the resolved race (#7681).
///
/// The M42 seating paths consult it: furniture seating is a humanoid
/// activity — the per-cell sit clip's channel names are human-rig bones,
/// so seating a creature either plays nothing or drives shared `Bip01`
/// channels into a human pose, freezing it inside the furniture for the
/// life of the cell (`Seated` is a one-shot guard). On FNV that posed 59
/// placed creatures in 14 cells (Vault 11's mantises, REPCONN's ghouls,
/// and friendly Primm Slim), each also holding a `SeatReservations`
/// entry a sandboxing NPC could never take. Creatures keep Sandbox's
/// wander/idle half and never take furniture, matching the vanilla
/// engine, which has no creature sit idles for human furniture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct CreatureActor;

impl Component for CreatureActor {
    type Storage = SparseSetStorage<Self>;
}

/// Marks a [`SandboxBehavior`] actor that has taken a furniture seat.
/// The wrapped `EntityId` is the furniture entity it occupies — kept so a
/// future stand-up / reservation-release path can free the seat. Its
/// presence is the one-shot guard that stops `sandbox_seat_system` from
/// re-seating an already-seated actor.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct Seated {
    /// The furniture entity this actor is seated on.
    pub furniture: EntityId,
    /// The actor's `AnimationPlayer` playback state as it was immediately
    /// *before* `sandbox_seat_system` parked it on the sit-enter clip's final
    /// frame — see [`SeatedAnimationRestore`].
    ///
    /// #3333 — seating overwrites five `AnimationPlayer` fields to hold the
    /// seated end pose, including `playing = false`. Nothing used to undo
    /// that: `clear_ambient_behavior` removed `Seated` and the fourteen AI
    /// components but never touched `AnimationPlayer`, so an actor un-seated
    /// at a package handover walked its next package frozen in a chair pose
    /// and never animated again. Carrying the pre-seat snapshot here makes
    /// the restore a pure component read — no archive access, no idle-clip
    /// re-resolution, and correct even for an actor whose idle differs from
    /// the spawn default.
    pub animation_restore: SeatedAnimationRestore,
}

/// The `AnimationPlayer` playback fields `sandbox_seat_system` overwrites
/// when it parks an actor in a seat, captured before the overwrite so
/// un-seating can put them back verbatim (#3333).
///
/// Exactly the five fields the park writes — no more, so a restore can never
/// clobber state the seat never touched (`reverse_direction`, `root_entity`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct SeatedAnimationRestore {
    pub clip_handle: u32,
    pub local_time: f32,
    pub prev_time: f32,
    pub playing: bool,
    pub speed: f32,
}

impl SeatedAnimationRestore {
    /// `clip_handle` value no clip registry hands out: the actor had **no** `AnimationPlayer` when it
    /// was seated, so the seat inserted one (Skyrim's ambient actors only gain a player when something
    /// plays on them) and un-seating must remove it rather than restore a clip. Kept in the existing
    /// field so the saved shape does not change.
    pub const NO_PLAYER_CLIP: u32 = u32::MAX;

    /// The snapshot of an actor whose `AnimationPlayer` was inserted by the seat.
    pub const fn inserted_player() -> Self {
        Self { clip_handle: Self::NO_PLAYER_CLIP, local_time: 0.0, prev_time: 0.0, playing: true, speed: 1.0 }
    }

    /// Whether the seat inserted the actor's `AnimationPlayer` (see [`Self::NO_PLAYER_CLIP`]).
    pub const fn player_was_inserted(&self) -> bool {
        self.clip_handle == Self::NO_PLAYER_CLIP
    }
}

impl Default for SeatedAnimationRestore {
    /// A neutral *playing* idle at normal speed — deliberately not
    /// `#[derive(Default)]`, which would give `playing: false, speed: 0.0`,
    /// i.e. the frozen state this type exists to undo. Used when an actor is
    /// seated without an `AnimationPlayer` at all; restoring it is a no-op
    /// because the teardown only writes to actors that have one.
    fn default() -> Self {
        Self {
            clip_handle: 0,
            local_time: 0.0,
            prev_time: 0.0,
            playing: true,
            speed: 1.0,
        }
    }
}

impl Component for Seated {
    type Storage = SparseSetStorage<Self>;
}

/// M42 — furniture seats currently occupied (or claimed this frame) by a
/// sandboxing actor. Each `(furniture entity, sit-marker index)` key maps to
/// its claimant so streaming cleanup can release a seat when either side
/// despawns. The per-marker key means a
/// single multi-seat furniture (bar counter, bench, table with several
/// chair markers — one FURN, many `BSFurnitureMarker` positions) can seat
/// one actor *per marker* rather than one actor for the whole piece (M42.2
/// seat-polish; before this the key was the furniture entity alone and a
/// six-stool counter seated exactly one NPC). `sandbox_seat_system` checks
/// this before assigning a seat so two NPCs never share one marker, and
/// inserts on assignment. Pruned on each cell-reference load against both
/// live furniture and the claimant's [`Seated`] component. The companion
/// [`Seated`](byroredux_core::ecs::components::Seated) component on the
/// actor is the per-actor one-shot guard. Lives in core so the Papyrus VM can
/// answer `IsFurnitureInUse`.
#[derive(Default)]
pub struct SeatReservations(pub std::collections::HashMap<(EntityId, u32), EntityId>);
impl Resource for SeatReservations {}
