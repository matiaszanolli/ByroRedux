//! Placed references whose base is a leveled actor list (`LVLC` / `LVLN`,
//! #7811): which actor each one generated.

use byroredux_core::ecs::{Resource, World};
use byroredux_plugin::equip::{is_leveled_actor_list, pick_leveled_actor};
use byroredux_plugin::esm::records::EsmIndex;
use std::collections::BTreeMap;

type Picks = BTreeMap<(u32, u32), u32>;

/// `stable_form_id::map_forms` named at the one map type. Called generically
/// from this crate, its `&M: IntoIterator` bound overflows the trait search
/// (a dependency adds a recursive `IntoIterator` impl).
mod stable_picks {
    use super::Picks;
    use byroredux_core::stable_form_id::map_forms;

    pub(super) fn serialize<S: serde::Serializer>(picks: &Picks, serializer: S) -> Result<S::Ok, S::Error> {
        map_forms::serialize::<Picks, (u32, u32), u32, S>(picks, serializer)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Picks, D::Error> {
        map_forms::deserialize::<Picks, (u32, u32), u32, D>(deserializer)
    }
}

/// The actor each `(reference, list)` generated; `0` is a list that gave
/// nothing. Saved, and restored before the cell reload: the pick depends on the
/// player's level when the reference first loaded, and what the reference keeps
/// (inventory, values, death) belongs to that actor.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct LeveledActorPicks {
    #[serde(with = "stable_picks")]
    picks: Picks,
}

impl Resource for LeveledActorPicks {}

/// The base `reference` spawns for `base`: the actor a leveled list generated,
/// else `base` unchanged — including a list that gave nothing, which then loads
/// as a reference with no body.
///
/// The roll is seeded by the reference and the list, so a run repeats; each
/// spawn point still rolls its own.
pub(crate) fn actor_base(world: &World, index: &EsmIndex, reference: u32, base: u32) -> u32 {
    if !is_leveled_actor_list(base, index) {
        return base;
    }
    let remembered = world
        .try_resource::<LeveledActorPicks>()
        .and_then(|ledger| ledger.picks.get(&(reference, base)).copied());
    let picked = remembered.unwrap_or_else(|| {
        let level = crate::npc_spawn::player_level_for_spawn(world, index).unwrap_or(1);
        let mut state = u64::from(reference) << 32 | u64::from(base);
        let picked = pick_leveled_actor(base, level, index, &mut || {
            state = crate::skill_use_emit::splitmix64(state);
            state
        })
        .unwrap_or(0);
        if let Some(mut ledger) = world.try_resource_mut::<LeveledActorPicks>() {
            ledger.picks.insert((reference, base), picked);
        }
        picked
    });
    if picked == 0 { base } else { picked }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::CharacterLevel;
    use byroredux_plugin::esm::records::container::{LeveledEntry, LeveledList};
    use byroredux_plugin::esm::records::NpcRecord;

    const LIST: u32 = 0x343DD;
    const RAT: u32 = 0x10;
    const BEAR: u32 = 0x11;

    #[test]
    fn a_reference_keeps_the_actor_it_first_generated() {
        let mut index = EsmIndex::default();
        for id in [RAT, BEAR] {
            index.creatures.insert(id, NpcRecord { form_id: id, ..Default::default() });
        }
        let entry = |level, form_id| LeveledEntry { level, form_id, count: 1, condition: None };
        index.leveled_creatures.insert(
            LIST,
            LeveledList { form_id: LIST, editor_id: String::new(), chance_none: 0, flags: 0, entries: vec![entry(1, RAT), entry(10, BEAR)] },
        );
        let mut world = World::new();
        world.insert_resource(LeveledActorPicks::default());
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 1, xp: 0 });
        world.insert_resource(crate::components::PlayerEntity(Some(player)));

        assert_eq!(actor_base(&world, &index, 0x100, LIST), RAT);
        world.insert(player, CharacterLevel { level: 12, xp: 0 });
        assert_eq!(actor_base(&world, &index, 0x100, LIST), RAT, "a level-up does not swap a spawned actor");
        assert_eq!(actor_base(&world, &index, 0x101, LIST), BEAR, "a reference not yet loaded picks at the new level");
        assert_eq!(actor_base(&world, &index, 0x102, RAT), RAT, "a direct actor base is untouched");

        // The save column round-trips, so the reload sees the same picks.
        let saved = serde_json::to_string(&*world.resource::<LeveledActorPicks>()).unwrap();
        world.insert_resource(serde_json::from_str::<LeveledActorPicks>(&saved).unwrap());
        assert_eq!(actor_base(&world, &index, 0x100, LIST), RAT);

        // A list with nothing to give leaves the list as the base, and is remembered.
        world.insert(player, CharacterLevel { level: 0, xp: 0 });
        assert_eq!(actor_base(&world, &index, 0x103, LIST), LIST);
        world.insert(player, CharacterLevel { level: 12, xp: 0 });
        assert_eq!(actor_base(&world, &index, 0x103, LIST), LIST);
    }
}
