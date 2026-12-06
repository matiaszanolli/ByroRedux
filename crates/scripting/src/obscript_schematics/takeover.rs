//! The run-time half of the schematic workbench (CRFT-DATA-007): which compiled arms the crafting
//! transaction owns, and the door the binary gives it.
//!
//! The VM runs the workbench script as before. When it enters a recognized branch's commit arm,
//! the authority makes the whole exchange, and the arm's own remove and add statements are skipped,
//! so the inventory changes once. A refusal ends the script there, so it reports no success. A
//! script, or a branch, that was not recognized is not in the table and runs as authored.

use std::collections::HashMap;
use std::sync::Arc;

use byroredux_core::ecs::Resource;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;

use super::Schematic;

/// Makes one recognized branch at the workbench `(bench, script, button)`. `Err` is why nothing
/// changed.
pub type ScriptCraftAuthority =
    Arc<dyn Fn(&World, EntityId, u32, i32) -> Result<(), String> + Send + Sync>;

struct Taken {
    button: i32,
    mutations: Arc<[usize]>,
}

/// The commit arms the transaction owns. `NOT_SAVED_BY_DESIGN`: rebuilt with the crafting catalog
/// from the load order, and it holds a function.
pub struct ScriptCrafting {
    /// Keyed by the script and the offset its commit arm starts at.
    branches: HashMap<(u32, usize), Taken>,
    authority: ScriptCraftAuthority,
}

impl Resource for ScriptCrafting {}

impl ScriptCrafting {
    /// `schematics` pairs each recognized branch with the script it was read from.
    pub fn new<'a>(
        authority: ScriptCraftAuthority,
        schematics: impl IntoIterator<Item = (u32, &'a Schematic)>,
    ) -> Self {
        let branches = schematics
            .into_iter()
            .map(|(script, schematic)| {
                let taken = Taken {
                    button: schematic.button,
                    mutations: schematic.mutations.as_slice().into(),
                };
                ((script, schematic.commit), taken)
            })
            .collect();
        Self {
            branches,
            authority,
        }
    }
}

/// What entering an arm came to.
pub(crate) enum Takeover {
    /// Not a commit arm the transaction owns: the script runs it.
    Untouched,
    /// The exchange is made; these statements of the arm are not to run.
    Made {
        button: i32,
        mutations: Arc<[usize]>,
    },
    Refused {
        button: i32,
        reason: String,
    },
}

/// The script at workbench `bench` is entering the arm at `offset`.
pub(crate) fn take_over(world: &World, bench: EntityId, script: u32, offset: usize) -> Takeover {
    // Copied out so no resource guard is held while the transaction takes its own locks.
    let found = world.try_resource::<ScriptCrafting>().and_then(|crafting| {
        let taken = crafting.branches.get(&(script, offset))?;
        Some((
            taken.button,
            Arc::clone(&taken.mutations),
            Arc::clone(&crafting.authority),
        ))
    });
    let Some((button, mutations, authority)) = found else {
        return Takeover::Untouched;
    };
    match authority(world, bench, script, button) {
        Ok(()) => Takeover::Made { button, mutations },
        Err(reason) => Takeover::Refused { button, reason },
    }
}
