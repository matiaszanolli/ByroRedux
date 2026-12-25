//! Starfield research progress (crafting-support PRD, CRFT-SAVE-001): what has been contributed to each
//! project (`RSPJ`) and which projects are complete. `IsResearchComplete` reads it, and the crafting
//! transaction is its only writer.

use std::collections::{BTreeMap, BTreeSet};

use byroredux_core::ecs::{Resource, World};

/// The player's research. A project is named by its `RSPJ` FormID.
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct ResearchState {
    /// `(project, item)` to how many of the item the project has been given.
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map"))]
    contributed: BTreeMap<(u32, u32), u32>,
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::vec"))]
    completed: BTreeSet<u32>,
}

impl Resource for ResearchState {}

impl ResearchState {
    /// How many of `item` `project` has been given.
    pub fn given(&self, project: u32, item: u32) -> u32 {
        self.contributed.get(&(project, item)).copied().unwrap_or(0)
    }

    /// Record `count` more of `item` given to `project`.
    pub fn contribute(&mut self, project: u32, item: u32, count: u32) {
        let held = self.contributed.entry((project, item)).or_insert(0);
        *held = held.saturating_add(count);
    }

    /// Mark `project` complete; `false` when it already was.
    pub fn complete(&mut self, project: u32) -> bool {
        self.completed.insert(project)
    }

    pub fn is_complete(&self, project: u32) -> bool {
        self.completed.contains(&project)
    }
}

/// This subsystem's resource.
pub(crate) fn install(world: &mut World) {
    world.init_resource::<ResearchState>();
}

/// This subsystem's saved column.
#[cfg(feature = "save")]
pub fn register_saved(registry: &mut byroredux_save::SaveRegistry) {
    registry.register_resource::<ResearchState>("ResearchState");
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    use byroredux_plugin::esm::reader::GameKind;

    /// `IsResearchComplete` (874) and `GetPerkRank` (507) read the state on Starfield, and no other game claims
    /// either index.
    #[test]
    fn the_research_and_perk_rank_conditions_answer_on_starfield_only() {
        use crate::condition::{evaluate, is_modeled, ConditionContext};
        use byroredux_core::character::components::{PerkRank, Perks};
        const PROJECT: u32 = 0x000C_11A5;
        const PERK: u32 = 0x27CB;
        let ask = |index, param, value| Condition {
            function_index: index,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(value),
            param_1: param,
            ..Default::default()
        };
        let mut world = World::new();
        world.register::<Perks>();
        world.init_resource::<ResearchState>();
        world.insert_resource(crate::ScriptGame(GameKind::Starfield));
        let player = world.spawn();
        world.insert(player, Perks { entries: vec![PerkRank { perk_form_id: PERK, rank: 2 }] });
        let holds = |world: &World, condition| evaluate(&vec![condition], world, &ConditionContext::for_subject(player));

        assert!(is_modeled(&world, &ask(874, PROJECT, 1.0)) && is_modeled(&world, &ask(507, PERK, 2.0)));
        assert!(holds(&world, ask(874, PROJECT, 0.0)));
        assert!(holds(&world, ask(507, PERK, 2.0)));
        assert!(world.resource_mut::<ResearchState>().complete(PROJECT));
        assert!(holds(&world, ask(874, PROJECT, 1.0)));

        world.insert_resource(crate::ScriptGame(GameKind::Fallout4));
        assert!(!is_modeled(&world, &ask(874, PROJECT, 1.0)) && !is_modeled(&world, &ask(507, PERK, 2.0)));
    }
}
