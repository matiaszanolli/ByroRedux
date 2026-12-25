use super::*;
use crate::esm::records::container::{LeveledEntry, LeveledList};
use crate::esm::records::{NpcInventoryEntry, NpcRecord};

fn list(id: u32, entries: &[(u16, u32)]) -> LeveledList {
    LeveledList {
        creature_template: None,
        marker_script: None,
        form_id: id,
        editor_id: String::new(),
        chance_none: 0,
        chance_none_global: None,
        flags: 0,
        entries: entries
            .iter()
            .map(|&(level, form_id)| LeveledEntry {
                level,
                form_id,
                count: 1,
                condition: None,
            })
            .collect(),
    }
}

fn shell() -> NpcRecord {
    NpcRecord {
        form_id: 1,
        template_form_id: 2,
        template_flags: TEMPLATE_FLAG_USE_TRAITS
            | TEMPLATE_FLAG_USE_STATS
            | TEMPLATE_FLAG_USE_INVENTORY
            | TEMPLATE_FLAG_USE_FACTIONS
            | TEMPLATE_FLAG_USE_AI_PACKAGES,
        ..Default::default()
    }
}

fn fixture(creature: bool) -> (NpcRecord, EsmIndex) {
    let mut index = EsmIndex::default();
    let leaf = NpcRecord {
        form_id: 4,
        race_form_id: 0xD53,
        inventory: vec![NpcInventoryEntry {
            item_form_id: 100,
            count: 1,
            condition: None,
        }],
        ..Default::default()
    };
    if creature {
        index.creatures.insert(4, leaf);
        index.leveled_creatures.insert(2, list(2, &[(1, 3)]));
        index.leveled_creatures.insert(3, list(3, &[(1, 4)]));
    } else {
        index.npcs.insert(4, leaf);
        index.leveled_npcs.insert(2, list(2, &[(1, 3)]));
        index.leveled_npcs.insert(3, list(3, &[(1, 4)]));
    }
    (shell(), index)
}

#[test]
fn nested_actor_lists_feed_every_inherited_category() {
    for creature in [false, true] {
        let (npc, index) = fixture(creature);
        assert_eq!(resolve_inherited_traits(&npc, 1, &index).form_id, 4);
        assert_eq!(resolve_inherited_stats(&npc, 1, &index).form_id, 4);
        assert_eq!(resolve_inherited_factions(&npc, 1, &index).form_id, 4);
        assert_eq!(resolve_inherited_ai_packages(&npc, 1, &index).form_id, 4);
        assert_eq!(
            resolve_inherited_inventory(&npc, 1, &index)[0].item_form_id,
            100
        );
    }
}

#[test]
fn nested_lists_keep_level_gate_tie_order_and_category_flag() {
    let (mut npc, mut index) = fixture(false);
    index.npcs.insert(
        5,
        NpcRecord {
            form_id: 5,
            ..Default::default()
        },
    );
    index.npcs.insert(
        6,
        NpcRecord {
            form_id: 6,
            ..Default::default()
        },
    );
    index
        .leveled_npcs
        .insert(3, list(3, &[(1, 4), (8, 5), (8, 6)]));
    assert_eq!(resolve_inherited_traits(&npc, 7, &index).form_id, 4);
    assert_eq!(resolve_inherited_traits(&npc, 8, &index).form_id, 6);
    assert_eq!(resolve_inherited_traits(&npc, 0, &index).form_id, 1);
    npc.template_flags &= !TEMPLATE_FLAG_USE_TRAITS;
    assert_eq!(resolve_inherited_traits(&npc, 8, &index).form_id, 1);
    assert_eq!(resolve_inherited_stats(&npc, 8, &index).form_id, 6);
}

#[test]
fn nested_list_missing_target_and_list_cycle_retain_shell() {
    let (npc, mut index) = fixture(false);
    index.leveled_npcs.insert(3, list(3, &[(1, 999)]));
    assert_eq!(resolve_inherited_traits(&npc, 1, &index).form_id, 1);
    index.leveled_npcs.insert(3, list(3, &[(1, 2)]));
    assert_eq!(resolve_inherited_traits(&npc, 1, &index).form_id, 1);
}

#[test]
fn mixed_npc_list_cycles_share_one_budget() {
    let (npc, mut index) = fixture(false);
    let leaf = index.npcs.get_mut(&4).unwrap();
    leaf.template_form_id = 2;
    leaf.template_flags = TEMPLATE_FLAG_USE_TRAITS;
    let mut visits = 0;
    let result = resolve_inherited_field(&npc, 1, &index, TEMPLATE_FLAG_USE_TRAITS, |n| {
        Some(n.form_id)
    });
    assert_eq!(result, Some(4));
    walk_inherited_records(
        &npc,
        1,
        &index,
        TEMPLATE_FLAG_USE_TRAITS,
        0,
        &mut |_| visits += 1,
        &mut None,
        None,
    );
    assert!(visits <= TPLT_MAX_DEPTH + 1);
}

#[test]
fn nested_lists_preserve_intermediate_authored_fields() {
    let (npc, mut index) = fixture(false);
    let middle = index.npcs.get_mut(&4).unwrap();
    middle.template_form_id = 5;
    middle.template_flags = TEMPLATE_FLAG_USE_TRAITS;
    index.leveled_npcs.insert(5, list(5, &[(1, 6)]));
    index.npcs.insert(
        6,
        NpcRecord {
            form_id: 6,
            ..Default::default()
        },
    );
    assert_eq!(resolve_inherited_traits(&npc, 1, &index).form_id, 6);
    assert_eq!(
        resolve_inherited_field(&npc, 1, &index, TEMPLATE_FLAG_USE_TRAITS, |n| (n
            .race_form_id
            != 0)
            .then_some(n.race_form_id)),
        Some(0xD53)
    );
}

/// #4415 — an actor's spells: its own SPLO through the "Spell List"
/// template chain (not the shell's own list when the bit is set), then its
/// Use-Traits race's SPLO, every LVSP resolved at the actor's level, the
/// duplicate dropped.
#[test]
fn actor_spells_follow_the_template_chain_add_race_spells_and_level_lists() {
    use crate::esm::records::{RaceRecord, SpelRecord};
    let mut index = EsmIndex::default();
    for form_id in [0x50, 0x51, 0x52, 0x53] {
        index.spells.insert(
            form_id,
            SpelRecord {
                form_id,
                ..Default::default()
            },
        );
    }
    // Level-gated list: 0x52 from level 1, 0x53 from level 10.
    index
        .leveled_spells
        .insert(0x60, list(0x60, &[(1, 0x52), (10, 0x53)]));
    index.races.insert(
        0xD53,
        RaceRecord {
            form_id: 0xD53,
            spells: vec![0x51, 0x50],
            ..Default::default()
        },
    );
    index.npcs.insert(
        2,
        NpcRecord {
            form_id: 2,
            race_form_id: 0xD53,
            level: 5,
            spells: vec![0x50, 0x60],
            ..Default::default()
        },
    );
    let shell = NpcRecord {
        form_id: 1,
        template_form_id: 2,
        template_flags: TEMPLATE_FLAG_USE_SPELL_LIST
            | TEMPLATE_FLAG_USE_TRAITS
            | TEMPLATE_FLAG_USE_STATS,
        spells: vec![0xDEAD],
        ..Default::default()
    };
    let resolved = ResolvedNpc::resolve(&shell, &index);
    assert_eq!(
        resolve_actor_spells(&resolved, &index),
        vec![0x50, 0x52, 0x51],
        "template spells, the level-5 pick of the LVSP, then the race's (0x50 once)"
    );
}

/// #6075 — a model-less spawner shell (`CREA`, no `MODL`, `TPLT` -> `LVLC`,
/// Use Model/Animation) takes its skeleton and `NIFZ` parts from the leveled
/// pick; without the flag the shell keeps its own (empty) model.
#[test]
fn a_model_less_spawner_shell_takes_the_leveled_picks_model() {
    let mut index = EsmIndex::default();
    index.creatures.insert(
        4,
        NpcRecord {
            form_id: 4,
            is_creature: true,
            model_path: r"Creatures\nvgecko\Skeleton.NIF".to_string(),
            body_part_models: vec!["Gecko.NIF".to_string()],
            ..Default::default()
        },
    );
    index.leveled_creatures.insert(2, list(2, &[(1, 4)]));
    let mut shell = NpcRecord {
        form_id: 1,
        is_creature: true,
        template_form_id: 2,
        template_flags: TEMPLATE_FLAG_USE_MODEL_ANIMATION,
        level: 1,
        ..Default::default()
    };
    let resolved = ResolvedNpc::resolve(&shell, &index);
    assert_eq!(resolved.model.form_id, 4);
    assert_eq!(resolved.model.model_path, r"Creatures\nvgecko\Skeleton.NIF");
    assert_eq!(resolved.model.body_part_models, vec!["Gecko.NIF".to_string()]);
    assert_eq!(resolved.shell.form_id, 1, "identity stays the shell's");

    shell.template_flags = TEMPLATE_FLAG_USE_STATS;
    assert_eq!(ResolvedNpc::resolve(&shell, &index).model.form_id, 1);
}

/// #6515 — Skyrim "Use Keywords" (0x1000): a templated shell's `KWDA` is its
/// template's, through an `LVLN` pick as for `LvlHorse`; without the bit the
/// shell keeps its own.
#[test]
fn a_use_keywords_shell_takes_the_leveled_picks_keywords() {
    let mut index = EsmIndex::default();
    index.npcs.insert(
        4,
        NpcRecord {
            form_id: 4,
            keywords: vec![0xAA, 0xBB],
            ..Default::default()
        },
    );
    index.leveled_npcs.insert(2, list(2, &[(1, 4)]));
    let mut shell = NpcRecord {
        form_id: 1,
        template_form_id: 2,
        template_flags: TEMPLATE_FLAG_USE_KEYWORDS,
        level: 1,
        ..Default::default()
    };
    assert_eq!(TEMPLATE_FLAG_USE_KEYWORDS, 0x1000);
    let resolved = ResolvedNpc::resolve(&shell, &index);
    assert_eq!(resolved.keywords.form_id, 4);
    assert_eq!(resolved.keywords.keywords, vec![0xAA, 0xBB]);
    assert_eq!(keywords_terminal(&shell, &index).form_id, 4);
    // Another category's flag does not pull the keywords.
    shell.template_flags = TEMPLATE_FLAG_USE_STATS;
    assert_eq!(ResolvedNpc::resolve(&shell, &index).keywords.form_id, 1);
}

/// #7811 — the pick a placed leveled-creature reference makes: the window below
/// the top eligible entry for an all-levels list, the top level only otherwise,
/// and Chance None.
#[test]
fn a_placed_leveled_actor_pick_follows_the_list_rules() {
    use crate::esm::records::{GameSetting, SettingValue};
    use std::collections::BTreeSet;

    let mut index = EsmIndex::default();
    for id in [10, 11, 12, 13] {
        index.creatures.insert(id, NpcRecord { form_id: id, ..Default::default() });
    }
    let mut all_levels = list(100, &[(1, 10), (8, 11), (11, 12), (18, 13)]);
    all_levels.flags = 0x01;
    index.leveled_creatures.insert(100, all_levels);
    index.leveled_creatures.insert(101, list(101, &[(1, 10), (8, 11), (8, 12), (18, 13)]));
    index.game_settings.insert(
        1,
        GameSetting { form_id: 1, editor_id: "iLevCreaLevelDifferenceMax".into(), value: SettingValue::Int(8) },
    );
    let outcomes = |index: &EsmIndex, list: u32, level: u16| -> BTreeSet<Option<u32>> {
        (0..16)
            .map(|first| {
                let mut next = first;
                pick_leveled_actor(list, level, index, &mut || {
                    next += 1;
                    next
                }, &|_| None)
                .map(|(actor, _)| actor)
            })
            .collect()
    };

    assert_eq!(outcomes(&index, 100, 8), BTreeSet::from([Some(10), Some(11)]));
    // Level 11 puts the level-1 entry more than 8 below the top.
    assert_eq!(outcomes(&index, 100, 11), BTreeSet::from([Some(11), Some(12)]));
    assert_eq!(outcomes(&index, 101, 11), BTreeSet::from([Some(11), Some(12)]));
    assert_eq!(outcomes(&index, 101, 20), BTreeSet::from([Some(13)]));
    // No entry at or below the player's level.
    assert_eq!(outcomes(&index, 100, 0), BTreeSet::from([None]));

    // A nested list rolls its own Chance None.
    let mut rare = list(102, &[(1, 10)]);
    rare.chance_none = 75;
    index.leveled_creatures.insert(102, rare);
    index.leveled_creatures.insert(103, list(103, &[(1, 102)]));
    assert_eq!(pick_leveled_actor(103, 1, &index, &mut || 74, &|_| None), None);
    assert_eq!(pick_leveled_actor(103, 1, &index, &mut || 75, &|_| None), Some((10, 1)));

    // #7935 — counts multiply down the nesting and are capped.
    let mut three = list(104, &[(1, 10)]);
    three.entries[0].count = 3;
    index.leveled_creatures.insert(104, three);
    let mut twice = list(105, &[(1, 104)]);
    twice.entries[0].count = 2;
    index.leveled_creatures.insert(105, twice);
    assert_eq!(pick_leveled_actor(105, 1, &index, &mut || 0, &|_| None), Some((10, 6)));
    index.leveled_creatures.get_mut(&105).unwrap().entries[0].count = u16::MAX;
    assert_eq!(pick_leveled_actor(105, 1, &index, &mut || 0, &|_| None), Some((10, MAX_LEVELED_ACTORS)));

    // #7935 — the outermost authored template on the way to the actor.
    assert_eq!(leveled_actor_template(105, 10, &index), None);
    index.leveled_creatures.get_mut(&104).unwrap().creature_template = Some(11);
    assert_eq!(leveled_actor_template(105, 10, &index), Some(11));
    index.leveled_creatures.get_mut(&105).unwrap().creature_template = Some(12);
    assert_eq!(leveled_actor_template(105, 10, &index), Some(12));
    assert_eq!(leveled_actor_template(105, 13, &index), None, "not an actor of this list");
}

/// #7978 — a placed creature list reads Chance None through its `LVLG` global,
/// the same way the loot walker does, so a perk's override reaches the picker.
/// The global *replaces* the authored `LVLD` in both directions, and an
/// unresolved global keeps the authored chance.
#[test]
fn a_placed_leveled_actor_pick_reads_its_chance_none_global() {
    const GLOBAL: u32 = 0x77;
    let mut index = EsmIndex::default();
    index.creatures.insert(10, NpcRecord { form_id: 10, ..Default::default() });
    let mut creatures = list(200, &[(1, 10)]);
    creatures.chance_none_global = Some(GLOBAL);
    index.leveled_creatures.insert(200, creatures);
    let mut pick = |authored: u8, live: Option<f32>| {
        index.leveled_creatures.get_mut(&200).unwrap().chance_none = authored;
        pick_leveled_actor(200, 1, &index, &mut || 99, &|id| live.filter(|_| id == GLOBAL))
    };

    // Authored 0, global at 100: the perk has not been taken, nothing generates.
    assert_eq!(pick(0, Some(100.0)), None);
    // Authored 100, global at 0: the perk replaces the authored value.
    assert_eq!(pick(100, Some(0.0)), Some((10, 1)));
    // A global the caller cannot resolve falls back to the authored chance.
    assert_eq!(pick(100, None), None);
    assert!(pick(10, None).is_some());
}

/// #8108 — a placement's pick replaces the shell-level choice in every
/// category's walk, and hands a level-0 actor its list's entry level.
#[test]
fn a_placement_pick_replaces_the_shell_level_choice() {
    use crate::esm::records::actor::LeveledPick;

    let mut index = EsmIndex::default();
    for id in [3, 4] {
        index.npcs.insert(id, NpcRecord { form_id: id, ..Default::default() });
    }
    index.leveled_npcs.insert(2, list(2, &[(1, 3), (10, 4)]));
    let shell = NpcRecord { level: 1, ..shell() };

    assert_eq!(ResolvedNpc::resolve(&shell, &index).stats.form_id, 3);
    assert_eq!(template_leveled_list(&shell, &index), Some(2));
    assert_eq!(leveled_entry_level(2, 4, &index), Some(10));
    let picked = NpcRecord { leveled_pick: Some(LeveledPick { list: 2, actor: 4, level: 10 }), ..shell };
    let resolved = ResolvedNpc::resolve(&picked, &index);
    for record in [resolved.stats, resolved.r#traits, resolved.inventory, resolved.factions, resolved.ai_packages] {
        assert_eq!(record.form_id, 4);
    }
    assert_eq!(resolved.level(), 10);
}

/// #8108 — Easy draws any entry at or below the level and the other settings
/// only the closest one, whatever the list's own flag says.
#[test]
fn a_level_rule_overrides_the_list_flag() {
    use std::collections::BTreeSet;

    let mut index = EsmIndex::default();
    for id in [10, 11, 12] {
        index.creatures.insert(id, NpcRecord { form_id: id, ..Default::default() });
    }
    index.leveled_creatures.insert(100, list(100, &[(1, 10), (8, 11), (18, 12)]));
    let outcomes = |index: &EsmIndex, rule| -> BTreeSet<u32> {
        (0..16)
            .filter_map(|first| {
                let mut next = first;
                pick_leveled_actor_by(100, 20, rule, index, &mut || { next += 1; next }, &|_| None).map(|(actor, _)| actor)
            })
            .collect()
    };
    assert_eq!(outcomes(&index, LevelRule::ListFlags), BTreeSet::from([12]));
    assert_eq!(outcomes(&index, LevelRule::AllBelow), BTreeSet::from([10, 11, 12]));
    index.leveled_creatures.get_mut(&100).unwrap().flags = 0x01;
    assert_eq!(outcomes(&index, LevelRule::Closest), BTreeSet::from([12]));
}
