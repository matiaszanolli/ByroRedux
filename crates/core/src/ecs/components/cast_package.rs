//! Cast AI-behavior marker (M42, Skyrim+ procedure: UseMagic).
//!
//! An actor whose active package tree has a **UseMagic** leaf gets a
//! [`CastPackageBehavior`] at spawn: cast a spell at a target. The
//! binary crate's `cast_package_system` uses the shared `cast_spell`
//! runtime once per cast cycle, and marks the actor
//! [`CastPackageStarted`] so the package fires one cast per cycle
//! rather than every frame.
//!
//! In the vanilla data the leaf's `PTDA` target is the spell to cast
//! (or the target to cast on), and data inputs carry `CastTimeMin`,
//! `CastTimeMax`, `CoolDownTimeMin`, `CoolDownTimeMax` and
//! `HoldWhenBlocked` (see `PackRecord::use_magic`).

use crate::ecs::sparse_set::SparseSetStorage;
use crate::ecs::storage::Component;

/// Marks an actor that runs the UseMagic procedure.
///
/// `spell_form_id` is the specific `SPEL` the package names (leaf's `PTDA` type 1).
/// `target_form_id` is the target reference (leaf's `PTDA` type 0), or
/// `CAST_FACING_DIRECTION` for a package with no target: the actor casts along
/// its own facing.
///
/// `cast_time_min`/`cast_time_max` bound the cast duration (seconds).
/// `cooldown_min`/`cooldown_max` bound the cooldown between casts (seconds).
/// `hold_when_blocked` withholds the cast while an actor other than the target
/// is in the way (AIP-CAST-003).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct CastPackageBehavior {
    /// The spell base to cast.
    pub spell_form_id: u32,
    /// The target reference, or [`CAST_FACING_DIRECTION`] for a package with no target.
    pub target_form_id: u32,
    /// Minimum cast time (seconds).
    pub cast_time_min: f32,
    /// Maximum cast time (seconds).
    pub cast_time_max: f32,
    /// Minimum cooldown between casts (seconds).
    pub cooldown_min: f32,
    /// Maximum cooldown between casts (seconds).
    pub cooldown_max: f32,
    /// Hold the cast while an actor other than the target blocks the line of fire.
    pub hold_when_blocked: bool,
    /// The `PLDT` location and its radius the actor must stand inside before the cast is raised.
    pub place: Option<(super::eat_sleep::EatSleepLocation, f32)>,
}

/// [`CastPackageBehavior::target_form_id`] for a package that names no target: no reference is the null FormID.
pub const CAST_FACING_DIRECTION: u32 = 0;

impl Component for CastPackageBehavior {
    type Storage = SparseSetStorage<Self>;
}

/// The one-shot guard: the package's cast has been requested for this
/// install. Removed with the behavior when the package hands over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct CastPackageStarted;

impl Component for CastPackageStarted {
    type Storage = SparseSetStorage<Self>;
}