//! Combat system registration for the Update stage.
//! Re-exports from the main combat module.

pub(crate) mod combat_input;
pub(crate) mod npc_combat_ai;

pub(crate) use crate::combat::*;
pub(crate) use crate::combat::register_combat;