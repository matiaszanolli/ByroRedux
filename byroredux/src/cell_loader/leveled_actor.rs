//! Placed references that generate an actor from a leveled list (`LVLC` /
//! `LVLN`): the base is the list (#7811), or a shell whose `TPLT` chain runs
//! through one (#8108). Which actor each one generated.

use byroredux_core::ecs::{Resource, World};
use byroredux_plugin::equip::{
    is_leveled_actor_list, leveled_actor_template, leveled_entry_level, leveled_list_marker_script,
    pick_leveled_actor_by, template_leveled_list, LevelRule,
};
use byroredux_plugin::esm::cell::PlacedRef;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::actor::LeveledPick;
use byroredux_plugin::esm::records::{EsmIndex, NpcRecord};
use byroredux_scripting::{difficulty_multiplier, scaled_level, zone_level, CreatedReferences, CREATED_FORM_ID_BASE};
use std::borrow::Cow;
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
/// nothing. The list is the reference's base, or the one its base templates.
/// Saved, and restored before the cell reload: the pick depends on the
/// player's level when the reference first loaded, and what the reference keeps
/// (inventory, values, death) belongs to that actor.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct LeveledActorPicks {
    #[serde(with = "stable_picks")]
    picks: Picks,
}

impl Resource for LeveledActorPicks {}

/// What a placed reference loads.
pub(crate) struct ActorSpawn {
    pub base: u32,
    /// #7935 — the leveled list's creature template, whose script and AI
    /// packages the generated actor takes in place of its own.
    pub template: Option<u32>,
    /// #7937 — the leveled list's marker script (`LVLC` `SCRI`). In the game it
    /// runs on the marker reference before the marker generates, and a marker it
    /// destroys generates nothing (CS wiki *Leveled Creature*, *SetDestroyed*).
    /// The engine only carries the id: nothing attaches or runs the script yet.
    #[expect(dead_code, reason = "#7937: running the marker script is not implemented")]
    pub marker_script: Option<u32>,
    /// #8108 — the actor the base's template list generated, when it has one.
    pub pick: Option<LeveledPick>,
}

impl ActorSpawn {
    /// The record to build `npc` from, and the base whose script it runs: the
    /// template's script and AI packages replace the actor's own (CS wiki
    /// *Leveled Creature*, #7935). A resurrection re-reads the actor's own
    /// record, so it restores the actor's packages.
    pub(crate) fn with_template<'a>(&self, index: &EsmIndex, npc: &'a NpcRecord) -> (Cow<'a, NpcRecord>, u32) {
        let mut record = Cow::Borrowed(npc);
        if self.pick.is_some() {
            record.to_mut().leveled_pick = self.pick;
        }
        let Some(template) = self.template.and_then(|id| index.actor(id)) else {
            return (record, self.base);
        };
        let own = record.to_mut();
        own.ai_packages = template.ai_packages.clone();
        own.has_script = template.has_script;
        own.script_form_id = template.script_form_id;
        (record, template.form_id)
    }
}

/// What `placed` spawns for `base`: the actor a leveled list generated, else
/// `base` unchanged — including a list that gave nothing, which then loads as a
/// reference with no body. A shell that templates a leveled list keeps its own
/// record and carries the pick (#8108). `enabled` is the placement's state in
/// this load.
///
/// The roll is seeded by the reference and the list, so a run repeats; each
/// spawn point still rolls its own. A list's Chance None is read through its
/// `LVLG` global live, the same way the loot walker does (#7830, #7978).
pub(crate) fn actor_spawn(world: &World, index: &EsmIndex, placed: &PlacedRef, base: u32, enabled: bool) -> ActorSpawn {
    let reference = placed.form_id;
    if !is_leveled_actor_list(base, index) {
        let template = marker_list(world, reference, base).and_then(|list| leveled_actor_template(list, base, index));
        return ActorSpawn { base, template, marker_script: None, pick: template_pick(world, index, placed, base) };
    }
    // #7937 — get the marker script from the leveled list.
    let marker_script = leveled_list_marker_script(base, index);
    let (picked, rolled_count) = generated(world, index, placed, base);
    if let Some(count) = rolled_count
        && picked != 0
        && enabled
        && index.game == GameKind::Oblivion
    {
        create_companions(world, reference, picked, count.saturating_sub(1));
    }
    if picked == 0 {
        return ActorSpawn { base, template: None, marker_script, pick: None };
    }
    ActorSpawn {
        base: picked,
        template: leveled_actor_template(base, picked, index),
        marker_script,
        pick: template_pick(world, index, placed, picked),
    }
}

/// The actor `list` generated for `placed` (`0` for nothing), and the count
/// when this call rolled it rather than remembered it.
fn generated(world: &World, index: &EsmIndex, placed: &PlacedRef, list: u32) -> (u32, Option<u16>) {
    let reference = placed.form_id;
    let remembered = world
        .try_resource::<LeveledActorPicks>()
        .and_then(|ledger| ledger.picks.get(&(reference, list)).copied());
    if let Some(actor) = remembered {
        return (actor, None);
    }
    let (level, rule) = spawn_level(world, index, placed);
    let mut state = u64::from(reference) << 32 | u64::from(list);
    let pick = pick_leveled_actor_by(list, level, rule, index, &mut || {
        state = byroredux_core::hash::splitmix64(state);
        state
    }, &|global| byroredux_scripting::globals::live_value(world, global));
    let picked = pick.map_or(0, |(actor, _)| actor);
    if let Some(mut ledger) = world.try_resource_mut::<LeveledActorPicks>() {
        ledger.picks.insert((reference, list), picked);
    }
    (picked, pick.map(|(_, count)| count))
}

/// #8108 — the pick for the list `actor`'s template chain runs through. Fallout
/// 3 / New Vegas only: the other games' template walks keep the shell's level.
fn template_pick(world: &World, index: &EsmIndex, placed: &PlacedRef, actor: u32) -> Option<LeveledPick> {
    if index.game != GameKind::Fallout3NV {
        return None;
    }
    let list = template_leveled_list(index.actor(actor)?, index)?;
    let (actor, _) = generated(world, index, placed, list);
    let level = leveled_entry_level(list, actor, index)?;
    Some(LeveledPick { list, actor, level })
}

/// The level `placed` rolls its lists at, and which entries it may draw.
///
/// Fallout 3 / New Vegas (GECK *Reference*, "Leveled Actor"): the encounter
/// zone's level (the reference's `XEZN`, else its cell's; no zone, the
/// player's), times its `XLCM` setting's multiplier. With no setting the list's
/// own flag decides. Not modelled: the game fixes a zone's level on the first
/// visit, where this fixes each reference's pick.
fn spawn_level(world: &World, index: &EsmIndex, placed: &PlacedRef) -> (u16, LevelRule) {
    let player = crate::npc_spawn::player_level_for_spawn(world, index).unwrap_or(1);
    if index.game != GameKind::Fallout3NV {
        // #7935 — the reference's offset is added to the player's level. The
        // floor at level 1 is an engine choice: the CS wiki states the addition
        // only, and `Oblivion.esm` authors down to -12.
        let level = i32::from(player)
            .saturating_add(placed.level_offset)
            .clamp(i32::from(player.min(1)), i32::from(u16::MAX)) as u16;
        return (level, LevelRule::ListFlags);
    }
    let zone = placed.encounter_zone_form.or_else(|| index.cells.cell_data_for_refr(placed.form_id)?.encounter_zone_form);
    let resolved = zone
        .and_then(|zone| index.encounter_zones.get(&zone))
        .map_or(u32::from(player), |zone| zone_level(zone, player.into()));
    let setting = placed.level_modifier.and_then(|modifier| {
        let multiplier = difficulty_multiplier(index, modifier.into())?;
        let rule = if modifier == 0 { LevelRule::AllBelow } else { LevelRule::Closest };
        Some((scaled_level(resolved, multiplier), rule))
    });
    let (level, rule) = setting.unwrap_or((resolved, LevelRule::ListFlags));
    (u16::try_from(level).unwrap_or(u16::MAX), rule)
}

/// #7935 — an entry with a count above one: the reference stands for the first
/// actor, and the rest are created references at it, saved like a script's
/// `PlaceAtMe`. Made with the pick, so a reference disabled when it picked
/// yields one actor (26 enable-parented `Oblivion.esm` placements can).
fn create_companions(world: &World, at: u32, base: u32, extra: u16) {
    if extra == 0 {
        return;
    }
    let Some(mut created) = world.try_resource_mut::<CreatedReferences>() else {
        return;
    };
    let ids = created.scripted_ids();
    for _ in 0..extra {
        let Some(form_id) = ids.next() else {
            break;
        };
        created.create_scripted(form_id, base, at, false);
    }
}

/// The list the marker of a created `reference` generated `base` from, so a
/// companion takes the same template as the first actor.
fn marker_list(world: &World, reference: u32, base: u32) -> Option<u32> {
    if reference < CREATED_FORM_ID_BASE {
        return None;
    }
    let at = world.try_resource::<CreatedReferences>()?.iter().find(|record| record.form_id == reference)?.at_reference;
    let ledger = world.try_resource::<LeveledActorPicks>()?;
    let mut of_marker = ledger.picks.range((at, 0)..=(at, u32::MAX));
    of_marker.find(|&(_, &actor)| actor == base).map(|(&(_, list), _)| list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::CharacterLevel;
    use byroredux_plugin::esm::cell::CellData;
    use byroredux_plugin::esm::records::container::{LeveledEntry, LeveledList};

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
            LeveledList { creature_template: None, marker_script: None, form_id: LIST, editor_id: String::new(), chance_none: 0, chance_none_global: None, flags: 0, entries: vec![entry(1, RAT), entry(10, BEAR)] },
        );
        let mut world = World::new();
        world.insert_resource(LeveledActorPicks::default());
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 1, xp: 0 });
        world.insert_resource(crate::components::PlayerEntity(Some(player)));

        let actor_base = |world: &World, index: &EsmIndex, reference, base| {
            actor_spawn(world, index, &PlacedRef::at(reference, base, [0.0; 3], [0.0; 3]), base, true).base
        };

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

    /// #7935 — the reference's level offset, the entry count and the list's
    /// creature template.
    #[test]
    fn a_counted_templated_list_gives_companions_that_share_the_template() {
        const MARKER: u32 = 0x200;
        const DEER: u32 = 0x12;
        const TEMPLATE: u32 = 0x13;
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        for id in [RAT, DEER, TEMPLATE] {
            index.creatures.insert(id, NpcRecord { form_id: id, ..Default::default() });
        }
        let entry = |level, form_id, count| LeveledEntry { level, form_id, count, condition: None };
        index.leveled_creatures.insert(
            LIST,
            LeveledList { creature_template: Some(TEMPLATE), marker_script: None, form_id: LIST, editor_id: String::new(), chance_none: 0, chance_none_global: None, flags: 0, entries: vec![entry(1, RAT, 1), entry(10, DEER, 3)] },
        );
        let mut world = World::new();
        world.insert_resource(LeveledActorPicks::default());
        world.insert_resource(CreatedReferences::default());
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 12, xp: 0 });
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        let placed = |reference, offset| PlacedRef { level_offset: offset, ..PlacedRef::at(reference, LIST, [0.0; 3], [0.0; 3]) };
        let created = |world: &World| world.resource::<CreatedReferences>().iter().cloned().collect::<Vec<_>>();

        // -4 puts a level-12 player below the level-10 entry; -40 stops at 1.
        assert_eq!(actor_spawn(&world, &index, &placed(0x201, -4), LIST, true).base, RAT);
        assert_eq!(actor_spawn(&world, &index, &placed(0x202, -40), LIST, true).base, RAT);
        assert!(created(&world).is_empty(), "a count of one creates nothing");

        let first = actor_spawn(&world, &index, &placed(MARKER, 0), LIST, true);
        assert_eq!((first.base, first.template), (DEER, Some(TEMPLATE)));
        index.creatures.get_mut(&TEMPLATE).unwrap().ai_packages = vec![0x900];
        index.creatures.get_mut(&TEMPLATE).unwrap().script_form_id = 0x901;
        let (record, script_base) = first.with_template(&index, &index.creatures[&DEER]);
        assert_eq!((record.form_id, &record.ai_packages[..], record.script_form_id, script_base), (DEER, &[0x900][..], 0x901, TEMPLATE));
        let companions = created(&world);
        assert_eq!(companions.len(), 2);
        assert!(companions.iter().all(|c| c.base == DEER && c.at_reference == MARKER));

        // The created-reference step places both beside the marker and asks the
        // loader to spawn them.
        let mut cells = EsmIndex::default();
        let marker = PlacedRef::at(MARKER, LIST, [1.0, 2.0, 3.0], [0.0; 3]);
        cells.cells.cells.insert(
            "wild".into(),
            byroredux_plugin::esm::cell::CellData { editor_id: "Wild".into(), references: vec![marker], ..Default::default() },
        );
        world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(cells)));
        assert_eq!(crate::cell_loader::created::place_created_references(&world), 2);
        let here = byroredux_scripting::CreatedCell::Interior { editor_id: "Wild".into() };
        let wanted = crate::cell_loader::created::unspawned_in(&world, &here);
        assert_eq!(wanted.len(), 2);
        assert!(wanted.iter().all(|r| r.base_form_id == DEER && r.position == [1.0, 2.0, 3.0]));

        // A reload makes no more, and a companion takes the marker's template.
        actor_spawn(&world, &index, &placed(MARKER, 0), LIST, true);
        assert_eq!(created(&world).len(), 2);
        let companion = PlacedRef::at(companions[0].form_id, DEER, [0.0; 3], [0.0; 3]);
        assert_eq!(actor_spawn(&world, &index, &companion, DEER, true).template, Some(TEMPLATE));
        let placed_directly = PlacedRef::at(0x300, DEER, [0.0; 3], [0.0; 3]);
        assert_eq!(actor_spawn(&world, &index, &placed_directly, DEER, true).template, None);

        // A marker that picks while disabled gives its one actor.
        actor_spawn(&world, &index, &placed(0x203, 0), LIST, false);
        assert_eq!(created(&world).len(), 2);
    }

    /// #7978 — the picker reads the list's Chance None through its `LVLG`
    /// global from the live table, so a perk's override reaches a placed
    /// creature the same way it reaches container loot.
    #[test]
    fn a_placed_list_reads_its_chance_none_global_live() {
        use byroredux_scripting::globals::Globals;

        const GLOBAL: u32 = 0x77;
        let mut index = EsmIndex::default();
        index.creatures.insert(RAT, NpcRecord { form_id: RAT, ..Default::default() });
        let entry = |level, form_id| LeveledEntry { level, form_id, count: 1, condition: None };
        index.leveled_creatures.insert(
            LIST,
            LeveledList {
                creature_template: None,
                marker_script: None,
                form_id: LIST,
                editor_id: String::new(),
                chance_none: 0,
                chance_none_global: Some(GLOBAL),
                flags: 0,
                entries: vec![entry(1, RAT)],
            },
        );
        let mut world = World::new();
        world.insert_resource(LeveledActorPicks::default());
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 1, xp: 0 });
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        let mut globals = Globals::new();
        globals.set(GLOBAL, 100.0);
        world.insert_resource(globals);
        let actor_base = |world: &World, reference| {
            actor_spawn(world, &index, &PlacedRef::at(reference, LIST, [0.0; 3], [0.0; 3]), LIST, true).base
        };

        // The global the list names still says "nothing": the marker generates no actor.
        assert_eq!(actor_base(&world, 0x400), LIST);
        // A perk lowers the global: the next reference generates the rat.
        world.resource_mut::<Globals>().set(GLOBAL, 0.0);
        assert_eq!(actor_base(&world, 0x401), RAT);
    }

    /// #8108 — a Fallout shell that templates a list rolls it at the zone's
    /// level times the reference's setting, and keeps that pick.
    #[test]
    fn a_templated_shell_rolls_its_list_at_the_placements_level() {
        use byroredux_plugin::equip::{ResolvedNpc, TEMPLATE_FLAG_USE_STATS};
        use byroredux_plugin::esm::cell::PlacedRefExtra;
        use byroredux_plugin::esm::records::{EcznRecord, GameSetting, SettingValue};

        const SHELL: u32 = 0x20;
        const ZONE: u32 = 0x30;
        let mut index = EsmIndex::default();
        for id in [RAT, BEAR, 0x12] {
            index.npcs.insert(id, NpcRecord { form_id: id, level: 1, ..Default::default() });
        }
        index.npcs.insert(SHELL, NpcRecord { form_id: SHELL, level: 1, template_form_id: LIST, template_flags: TEMPLATE_FLAG_USE_STATS, ..Default::default() });
        let entry = |level, form_id| LeveledEntry { level, form_id, count: 1, condition: None };
        index.leveled_npcs.insert(
            LIST,
            LeveledList { creature_template: None, marker_script: None, form_id: LIST, editor_id: String::new(), chance_none: 0, chance_none_global: None, flags: 0, entries: vec![entry(1, RAT), entry(10, BEAR), entry(20, 0x12)] },
        );
        for (form_id, name, value) in [(1, "fLeveledActorMultEasy", 0.5), (2, "fLeveledActorMultBoss", 2.0)] {
            index.game_settings.insert(form_id, GameSetting { form_id, editor_id: name.into(), value: SettingValue::Float(value) });
        }
        index.encounter_zones.insert(
            ZONE,
            EcznRecord { form_id: ZONE, editor_id: String::new(), owner_form: 0, location_form: 0, rank: 0, min_level: 10, max_level: 0, flags: 0 },
        );
        let placed = |reference, modifier| {
            PlacedRef::at(reference, SHELL, [0.0; 3], [0.0; 3]).with_extra(PlacedRefExtra { level_modifier: modifier, ..Default::default() })
        };
        // 0x101 stands in a cell that names the zone; the others name none.
        index.cells.cells.insert(
            "lair".into(),
            CellData { editor_id: "Lair".into(), encounter_zone_form: Some(ZONE), references: vec![placed(0x101, None)], ..Default::default() },
        );
        let mut world = World::new();
        world.insert_resource(LeveledActorPicks::default());
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 1, xp: 0 });
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        let picked = |world: &World, placed: &PlacedRef| {
            let spawn = actor_spawn(world, &index, placed, SHELL, true);
            assert_eq!(spawn.base, SHELL, "the shell stays the base");
            let (record, _) = spawn.with_template(&index, &index.npcs[&SHELL]);
            ResolvedNpc::resolve(&record, &index).stats.form_id
        };

        assert_eq!(picked(&world, &placed(0x100, None)), RAT, "no zone: the player's level 1");
        assert_eq!(picked(&world, &placed(0x101, None)), BEAR, "the cell's zone lifts to 10");
        assert_eq!(picked(&world, &placed(0x102, Some(3))), RAT, "Boss: level 2");
        world.insert(player, CharacterLevel { level: 10, xp: 0 });
        assert_eq!(picked(&world, &placed(0x103, Some(3))), 0x12, "Boss: level 20");
        assert_eq!(picked(&world, &placed(0x100, None)), RAT, "a level-up does not swap a spawned actor");
    }

    /// #8108 corpus check: the Legionary placement the issue names takes a
    /// higher entry of its list for a level-30 player.
    #[test]
    #[ignore = "needs FNV game data on disk; parses the whole master"]
    fn installed_fnv_templated_legionary_takes_the_players_level() {
        let esm = byroredux_plugin::esm::test_paths::fnv_data_dir().join("FalloutNV.esm");
        let Ok(bytes) = std::fs::read(esm) else {
            byroredux_plugin::esm::test_paths::require_or_skip("New Vegas data");
            return;
        };
        let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse FalloutNV.esm");
        let (_, placed) = index.cells.locate_refr(0x0017_B592).expect("the Legionary placement");
        let mut world = World::new();
        world.insert_resource(LeveledActorPicks::default());
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 30, xp: 0 });
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        let pick = actor_spawn(&world, &index, &placed, placed.base_form_id, true).pick.expect("a template pick");
        eprintln!("modifier {:?}: list {:08X} -> {:08X} at entry level {}", placed.level_modifier, pick.list, pick.actor, pick.level);
        assert!(pick.level > 1);
    }

    /// #7951 — the picks ledger's `(reference, list) -> actor` keys and values follow a shifted
    /// plugin; the `0` value sentinel stays `0`, and an absent plugin's row is dropped.
    #[test]
    fn leveled_actor_picks_follow_a_shifted_plugin_and_keep_the_zero_sentinel() {
        use byroredux_core::stable_form_id::test_support::shift;
        let mut ledger = LeveledActorPicks::default();
        ledger.picks.insert((0x0200_0100, 0x0200_0200), 0x0200_0300);
        ledger.picks.insert((0x0200_0101, 0x0200_0201), 0);
        ledger.picks.insert((0x0100_0102, 0x0200_0202), 0x0200_0302);
        let (loaded, _) = shift(&ledger, &[]);
        assert_eq!(loaded.picks.get(&(0x0100_0100, 0x0100_0200)), Some(&0x0100_0300));
        assert_eq!(loaded.picks.get(&(0x0100_0101, 0x0100_0201)), Some(&0), "the no-pick sentinel stays 0");
        assert!(loaded.picks.get(&(0x0100_0102, 0x0100_0202)).is_none(), "an absent reference drops the row");
    }
}
