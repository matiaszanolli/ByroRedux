//! The session's version-probe groups and script principals. Version probes use the winning compiled scripts of a
//! mod root, including loose and archived files ([`crate::extender_catalog::probe_answer_for`], LMC-SCR-010). A mod
//! event uses the persistent principal of the tier that supplied the calling script ([`crate::fragment`]'s mod
//! events, LMC-SCR-004). The binary implements both lookups over its script provider.

use byroredux_core::ecs::{Resource, World};
use byroredux_sdk::identity::PrincipalId;

/// The session's script sources.
pub trait ScriptSources: Send + Sync {
    /// The resolved script's version-probe group, by index. A missing script has no group.
    fn source_of(&self, world: &World, script: &str) -> Option<usize>;
    /// The winning compiled scripts owned by this version-probe group.
    fn scripts(&self, world: &World, source: usize) -> Vec<Vec<u8>>;
    /// The principal of the loose tier or archive that supplies the resolved script.
    fn principal_of(&self, world: &World, script: &str) -> Option<PrincipalId>;
}

/// The session's [`ScriptSources`].
pub struct ScriptSourceIndex(pub Box<dyn ScriptSources>);

impl Resource for ScriptSourceIndex {}
