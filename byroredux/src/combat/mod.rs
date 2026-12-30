//! First playable melee-combat vertical slice.
//!
//! A physical Attack action casts from the active camera, resolves a hit
//! ragdoll bone through [`ActorColliderOwner`], and emits the canonical
//! scripting [`HitEvent`]. A same-frame consumer applies weapon/unarmed
//! damage to the target's Health actor value and owns the alive→dead
//! transition. Transient HitEvent cleanup remains in the scripting Late stage.

mod common;
mod critical;
mod damage;
mod death;
mod defense;
mod experience;
mod input;
mod throwing;
mod weapon_handling;

pub(crate) use common::*;
pub(crate) use critical::*;
pub(crate) use damage::*;
pub(crate) use death::*;
pub(crate) use defense::*;
pub(crate) use experience::*;
pub(crate) use input::*;
pub(crate) use throwing::*;
pub(crate) use weapon_handling::*;

#[cfg(test)]
mod death_voice_source_tests;

/// M65 PRD §7.2 scenario 8 (A8, SNK-ATK-001, -003) on FO3 and FNV.
#[cfg(test)]
mod sneak_attack_tests;

#[cfg(test)]
mod tests;

/// #6133 — a load-time corpse waits for its cell's reference load, and a
/// release is idempotent and de-duplicating.
#[cfg(test)]
mod held_death_reconciliation_tests;

/// #7236 — each player rule-row installer carries its own doc, naming the model it installs. One was inserted between
/// `install_block_model` and its doc, which then read as the first paragraph of `install_fall_model`'s.
#[cfg(test)]
mod installer_doc_source_tests;

/// #7302 — the two melee `HitEvent` producers resolve the weapon's resistance flag before they take
/// the HitEvent write guard: reading `EquippedWeapon` and the loaded-cell index under it is an edge
/// the lock-order detector would record. A call back inside the guarded region is the regression.
#[cfg(test)]
mod hit_guard_tests;
