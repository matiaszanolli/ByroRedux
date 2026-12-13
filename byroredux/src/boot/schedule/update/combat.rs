//! Combat system registration for the Update stage.
//! Re-exports from the main combat module.

pub(crate) mod combat_input;

pub(crate) use crate::combat::*;
pub(crate) use crate::combat::register_combat;