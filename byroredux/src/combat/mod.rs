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

pub(crate) use input::*;
pub(crate) use damage::*;
pub(crate) use defense::*;
pub(crate) use death::*;
pub(crate) use experience::*;

// Re-export constants from their owning modules
pub(crate) use input::{MELEE_REACH_BU, MELEE_SWING_CORRIDOR_RADIUS_BU, MELEE_COOLDOWN_SECONDS, UNARMED_DAMAGE};
pub(crate) use damage::{MELEE_REACH_BU as _, MELEE_SWING_CORRIDOR_RADIUS_BU as _, MELEE_COOLDOWN_SECONDS as _, UNARMED_DAMAGE as _};