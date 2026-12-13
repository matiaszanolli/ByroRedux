//! First playable melee-combat vertical slice.
//!
//! A physical Attack action casts from the active camera, resolves a hit
//! ragdoll bone through [`ActorColliderOwner`], and emits the canonical
//! scripting [`HitEvent`]. A same-frame consumer applies weapon/unarmed
//! damage to the target's Health actor value and owns the alive→dead
//! transition. Transient HitEvent cleanup remains in the scripting Late stage.

mod input;
mod damage;
mod defense;
mod death;
mod experience;
mod common;

pub(crate) use input::*;
pub(crate) use damage::*;
pub(crate) use defense::*;
pub(crate) use death::*;
pub(crate) use experience::*;
pub(crate) use common::*;

// Re-export types
pub(crate) use common::{CombatState, MeleeState, CombatTraceEntry, ReachMiss, DamageThresholdRules};
pub(crate) use damage::*;
pub(crate) use defense::*;
pub(crate) use death::*;
pub(crate) use experience::*;
pub(crate) use common::*;

// Re-export constants from their owning modules
pub(crate) use input::{MELEE_REACH_BU, MELEE_SWING_CORRIDOR_RADIUS_BU, MELEE_COOLDOWN_SECONDS, UNARMED_DAMAGE};