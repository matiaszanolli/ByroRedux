use super::*;
use byroredux_core::ecs::components::{
    ActorVitals, ActorValues, Dead, EquippedWeapon, FactionRanks, FormIdComponent, Inventory,
};
use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_sdk::virtual_legacy_index::{GlobalSlot, VirtualLegacyIndex};

use crate::obscript_ledger::FactionFlag;

const ACTOR: u32 = 0x0001_4D8A;
const OTHER: u32 = 0x0001_4D8B;
const FACTION: u32 = 0x0004_0001;
const ITEM: u32 = 0x0002_0001;

/// A world of `game` with two placed actors, `ACTOR` and `OTHER`, and the player.
fn world(game: GameKind) -> (World, EntityId, EntityId, EntityId) {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(crate::ScriptGame(game));
    world.register::<Inventory>();
    world.register::<ActorValues>();
    world.insert_resource(crate::quest_stages::QuestStageState::default());
    world.insert_resource(crate::quest_stages::QuestObjectiveState::default());
    let mut pool = FormIdPool::new();
    let mut spawn = |world: &mut World, local: u32| {
        let id = pool.intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(local) });
        let entity = world.spawn();
        world.insert(entity, FormIdComponent(id));
        entity
    };
    let actor = spawn(&mut world, ACTOR);
    let other = spawn(&mut world, OTHER);
    world.insert_resource(pool);
    let player = world.spawn();
    world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
    (world, actor, other, player)
}

fn ctx(caller: Option<u32>) -> Context {
    Context { caller, known: None, action_ref: None, owner: 0x00AA_0001, elapsed: 0.5 }
}

fn nums(values: &[f32]) -> Vec<ObScriptValue> {
    values.iter().map(|&v| ObScriptValue::Num(v)).collect()
}

fn refs(forms: &[u32]) -> Vec<ObScriptValue> {
    forms.iter().map(|&f| ObScriptValue::Ref(f)).collect()
}

fn value(action: Action) -> f32 {
    match action {
        Action::Done { value: Some(v), .. } => v.as_num(),
        other => panic!("expected an answer, got {other:?}"),
    }
}

/// The Fallout 3 / New Vegas command ids this module ran when its commands moved into the command table
/// (#6139): an independent census, which `the_table_holds_exactly_the_listed_ids` checks the rows against.
const FALLOUT: &[u16] = &[
    0x101b, 0x1024, 0x1031, 0x1032, 0x103e, 0x1042, 0x1046, 0x1055, 0x1058, 0x1062, 0x1063, 0x1068, 0x106c, 0x106e,
    0x1070, 0x107f, 0x1083, 0x108d, 0x108f, 0x10a0, 0x10a2, 0x10a8, 0x10b1, 0x10bb, 0x10bd, 0x10c5, 0x10c6, 0x10d2,
    0x10d3, 0x10db, 0x10df, 0x10f5, 0x110d, 0x1111, 0x1116, 0x111c, 0x1129, 0x1137, 0x1138, 0x1151, 0x1155, 0x1159,
    0x115a, 0x115b, 0x115c, 0x115d, 0x1162, 0x1166, 0x116c, 0x1171, 0x1174, 0x1188, 0x1189, 0x118a, 0x118b, 0x118e,
    0x118f, 0x1196, 0x11ad, 0x11b6, 0x11b7, 0x11ba, 0x11c2, 0x11c4, 0x11c8, 0x11c9, 0x11cc, 0x11d0, 0x11d5, 0x11d6,
    0x11db, 0x11e2, 0x11e4, 0x11e6, 0x11e7, 0x11eb, 0x11ec, 0x11ef, 0x11f0, 0x11f4, 0x11f6, 0x1200, 0x1203, 0x120b,
    0x1212, 0x1213, 0x1224, 0x1225, 0x1226, 0x122e, 0x1230, 0x1248, 0x1270, 0x127a, 0x11d1, 0x11bc,
    0x11ed, 0x1238, 0x1250, 0x1260, 0x10aa, 0x119c, 0x11ff, 0x124e, 0x1254, 0x1256, 0x1252, 0x125c, 0x125e, 0x1266,
    0x126c, 0x1211, 0x1263, 0x1269, 0x122f, 0x1152,
    0x1135, 0x120c, 0x126f, 0x11fb, 0x11b5, 0x1114, 0x11a7, 0x1201, 0x124b, 0x124d, 0x1163, 0x1186, 0x121f, 0x1221, 0x121e, 0x1218, 0x121a, 0x1219, 0x121b, 0x11f8, 0x1245, 0x11ee, 0x10da, 0x10e7, 0x126d, 0x11cd, 0x11ce, 0x106b, 0x1187, 0x116d, 0x1120, 0x1133, 0x1148, 0x1184, 0x1214, 0x11f5, 0x11e5, 0x11df, 0x1228, 0x11fc, 0x11d8, 0x125b, 0x123b, 0x11e1, 0x1268, 0x120a, 0x1119, 0x111b, 0x1127, 0x11ea, 0x11be, 0x11bf, 0x11dd, 0x1227, 0x1170, 0x10bc, 0x10ae, 0x10af, 0x110c, 0x1122, 0x1082,
    0x14ae, 0x14af, 0x14b0,
];

/// Oblivion command ids this module runs.
const OBLIVION: &[u16] = &[
    0x10d4, 0x10d5, 0x10bd, 0x110f, 0x104e, 0x1617, 0x19e5, 0x101b, 0x1024, 0x1031, 0x1032, 0x103e, 0x1040, 0x1045, 0x1053, 0x1055, 0x1058, 0x1063, 0x106e, 0x1070, 0x1074,
    0x1075, 0x1076, 0x1077, 0x1082, 0x108f, 0x10a8, 0x10ae, 0x10af, 0x10b1, 0x10b5, 0x10bb, 0x10be, 0x10c1, 0x10c2,
    0x10c3, 0x10c4, 0x10c5, 0x10c6, 0x10c7, 0x10d1, 0x10d8, 0x10df, 0x10f8, 0x10f9, 0x10fb, 0x1109, 0x110d, 0x1116,
    0x111c, 0x1122, 0x1132, 0x1134, 0x1137, 0x1145, 0x1147, 0x114e, 0x1151, 0x1156, 0x1159, 0x115a, 0x115b, 0x115c,
    0x115d, 0x1161, 0x1162, 0x1164, 0x1165, 0x116b, 0x116c, 0x116d, 0x116e, 0x116f, 0x1170, 0x10aa, 0x112a, 0x112b, 0x1129, 0x10db, 0x114d, 0x105b, 0x1167, 0x110c,
    0x1030, 0x1057, 0x1062, 0x106b, 0x107b, 0x107c, 0x107d, 0x107e, 0x1083, 0x108d, 0x10a9, 0x10b0, 0x10b7, 0x10c8, 0x10d2, 0x10d3, 0x10d9, 0x10da, 0x10e0, 0x10ea, 0x10eb, 0x10f0, 0x10fc, 0x10fd, 0x1111, 0x1135, 0x1138, 0x114c, 0x1154, 0x1155, 0x1168, 0x1141, 0x106c, 0x10ab, 0x1114,
    0x1651, 0x165e,
];


/// Run `cmd` as the host does: through the command table, under the loaded game.
fn run(world: &World, cmd: u16, args: &[ObScriptValue], ctx: &Context) -> Action {
    crate::obscript_cmd::run(world, cmd, args, ctx)
}

/// The rows of this module's five families hold exactly the ids of the census above, per game: the move
/// into the table lost no command and invented none (#6139).
#[test]
fn the_table_holds_exactly_the_listed_ids() {
    use crate::obscript_cmd::Games;
    let rows = [HEAD_COMMANDS, STATE_COMMANDS, ACTIONS_COMMANDS, EXTRAS_COMMANDS, TAIL_COMMANDS];
    for (fallout, list) in [(true, FALLOUT), (false, OBLIVION)] {
        let mut from_rows: Vec<u16> = rows
            .iter()
            .flat_map(|rows| rows.iter())
            .filter(|row| match row.games {
                Games::Both | Games::Any => true,
                Games::Fallout => fallout,
                Games::Oblivion => !fallout,
            })
            .map(|row| row.id)
            .collect();
        from_rows.sort_unstable();
        let mut listed: Vec<u16> = list.to_vec();
        listed.sort_unstable();
        listed.dedup();
        assert_eq!(from_rows, listed, "{}", if fallout { "Fallout" } else { "Oblivion" });
    }
}

fn is_done(action: &Action) -> bool {
    matches!(action, Action::Done { .. })
}

/// Every id the module claims for a game has an arm: nothing falls to `Unhandled` (which the host would
/// decline as an unknown command, hiding a listed-but-unwritten command).
#[test]
fn every_listed_id_has_an_arm_in_its_game() {
    for (game, list) in [(GameKind::Fallout3NV, FALLOUT), (GameKind::Oblivion, OBLIVION)] {
        let (world, _, _, _) = world(game);
        let mut unhandled = Vec::new();
        for &cmd in list {
            let args = [ObScriptValue::Ref(ITEM), ObScriptValue::Num(1.0), ObScriptValue::Num(1.0)];
            if matches!(run(&world, cmd, &args, &ctx(Some(ACTOR))), Action::Unhandled) {
                unhandled.push(format!("{cmd:#06x}"));
            }
        }
        assert!(unhandled.is_empty(), "{game:?}: listed but not run: {unhandled:?}");
    }
}

/// #8144 — `GetIsLockBroken` reads the broken state, and the GECK page's exception holds: with
/// Infiltrator's *Ignore Broken Lock* (hook 32) non-zero the first break still has its second chance,
/// so it reports 0 until that chance is spent.
#[test]
fn get_is_lock_broken_reads_the_broken_state_and_the_infiltrators_second_chance() {
    use byroredux_core::character::{CharacterRulesProfile, Perks};
    use byroredux_plugin::esm::records::{PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
    let (mut world, .., player) = world(GameKind::Fallout3NV);
    world.insert_resource(crate::ReferenceLockState::default());
    let get = |w: &World| value(run(w, 0x120a, &[], &ctx(Some(ACTOR))));
    assert_eq!(get(&world), 0.0, "no break recorded");
    world.resource_mut::<crate::ReferenceLockState>().set_broken(ACTOR, 50, None);
    assert_eq!(get(&world), 1.0, "broken with no Ignore Broken Lock perk");
    world.resource_mut::<crate::ReferenceLockState>().spend_retry(ACTOR);
    assert_eq!(get(&world), 1.0, "a spent second chance reports broken");

    let mut index = byroredux_plugin::esm::records::EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    index.perks.insert(
        0x44CB0,
        PerkRecord {
            form_id: 0x44CB0,
            editor_id: "Infiltrator".into(),
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: 32,
                    function: 1,
                    tab_count: 1,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(1.0),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        },
    );
    crate::perk_entry_points::install_perk_entry_points(&mut world, &index);
    world.register::<Perks>();
    let mut perks = Perks::default();
    perks.set_rank(0x44CB0, 1);
    world.insert(player, perks);
    world.resource_mut::<crate::ReferenceLockState>().set_broken(ACTOR, 50, None);
    assert_eq!(
        get(&world),
        0.0,
        "Infiltrator still holds the second chance, so GetIsLockBroken returns 0"
    );
    world.resource_mut::<crate::ReferenceLockState>().spend_retry(ACTOR);
    assert_eq!(get(&world), 1.0, "once the second chance is spent, the lock reports broken");
}

/// #7292 — CS *SetPackDuration* sets the running package's duration; nothing reads a per-package
/// duration, so it declines. It must not request an explicit EvaluatePackage (which ends a Must
/// Complete package) nor store a value no one reads.
#[test]
fn set_pack_duration_declines_and_leaves_the_package_alone() {
    let (world, actor, _, _) = world(GameKind::Oblivion);
    assert_eq!(run(&world, 0x1122, &nums(&[2.0]), &ctx(Some(ACTOR))), Action::Declined);
    assert!(!world.has::<crate::package::EvaluatePackageRequest>(actor), "no re-evaluation requested");
    assert!(!world.has::<crate::package::ReleasePackageHold>(actor), "no Must Complete hold released");
}

/// A game other than the two families runs none of the ids.
#[test]
fn other_games_run_none_of_the_ids() {
    let (world, _, _, _) = world(GameKind::Skyrim);
    for &cmd in FALLOUT.iter().chain(OBLIVION) {
        assert!(matches!(run(&world, cmd, &[], &ctx(Some(ACTOR))), Action::Unhandled), "{cmd:#06x}");
    }
}

#[test]
fn oblivion_fame_infamy_and_bounty_are_read_and_changed() {
    let (world, ..) = world(GameKind::Oblivion);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x10f9, &[], &c)), 0.0);
    assert!(is_done(&run(&world, 0x10f8, &nums(&[7.0]), &c)));
    assert_eq!(value(run(&world, 0x10f9, &[], &c)), 7.0);
    assert_eq!(value(run(&world, 0x10fb, &[], &c)), 0.0);
    run(&world, 0x1075, &nums(&[40.0]), &c);
    run(&world, 0x1076, &nums(&[10.0]), &c);
    assert_eq!(value(run(&world, 0x1074, &[], &c)), 50.0);
}

/// #6510 — the crime-gold trio and `GetGold` are `[ActorID.]` commands. `GlarthirRef.ModCrimeGold 5000` (MS38
/// "Paranoia") used to add 5000 to the PLAYER's bounty, which `rush_wanted_player` then turned into every guard
/// force-greeting the player; `martinref.SetCrimeGold 0` wiped the player's real bounty.
#[test]
fn caller_scoped_crime_gold_never_touches_the_players_bounty() {
    let (world, ..) = world(GameKind::Oblivion);
    let player_scope = ctx(None);
    run(&world, 0x1075, &nums(&[40.0]), &player_scope);
    // A named actor, placed (ACTOR) or not loaded at all (an unresolvable form): all three decline.
    for caller in [ACTOR, 0x0007_FFFF] {
        let c = ctx(Some(caller));
        assert_eq!(run(&world, 0x1076, &nums(&[5000.0]), &c), Action::Declined, "ModCrimeGold on {caller:#x}");
        assert_eq!(run(&world, 0x1075, &nums(&[0.0]), &c), Action::Declined, "SetCrimeGold on {caller:#x}");
        assert_eq!(run(&world, 0x1074, &[], &c), Action::Declined, "GetCrimeGold on {caller:#x}");
    }
    assert_eq!(world.try_resource::<ObScriptLedger>().unwrap().crime_gold, 40, "the player's bounty is untouched");
    // The player addressed by reference (`Player.ModCrimeGold`) and by default scope both still act on it.
    let player_ref = ctx(Some(crate::PLAYER_REFERENCE));
    assert!(is_done(&run(&world, 0x1076, &nums(&[10.0]), &player_ref)));
    assert_eq!(value(run(&world, 0x1074, &[], &player_ref)), 50.0);
    assert_eq!(value(run(&world, 0x1074, &[], &player_scope)), 50.0);
}

#[test]
fn oblivion_faction_crime_flags_are_set_and_read_per_faction() {
    let (world, ..) = world(GameKind::Oblivion);
    let c = ctx(None);
    // (getter, setter, flag): Expelled, Murder, Steal, Attack.
    for (get, set, kind) in [
        (0x10c1, 0x10c2, FactionFlag::Expelled),
        (0x10c3, 0x10c4, FactionFlag::Murder),
        (0x10c5, 0x10c6, FactionFlag::Steal),
        (0x10c7, 0x10c7, FactionFlag::Attack),
    ] {
        if get == set {
            continue;
        }
        assert_eq!(value(run(&world, get, &refs(&[FACTION]), &c)), 0.0);
        run(&world, set, &[ObScriptValue::Ref(FACTION), ObScriptValue::Num(1.0)], &c);
        assert_eq!(value(run(&world, get, &refs(&[FACTION]), &c)), 1.0, "{kind:?}");
        assert!(world.try_resource::<ObScriptLedger>().unwrap().flag(kind, FACTION));
    }
}

#[test]
fn fallout_enemy_of_faction_flag_and_its_clear() {
    let (mut world, actor, ..) = world(GameKind::Fallout3NV);
    world.register::<FactionRanks>();
    world.insert(actor, FactionRanks(vec![(FACTION, 0)]));
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x11cc, &[], &c)), 0.0);
    run(&world, 0x10c6, &[ObScriptValue::Ref(FACTION), ObScriptValue::Num(1.0)], &c);
    assert_eq!(value(run(&world, 0x10c5, &refs(&[FACTION]), &c)), 1.0);
    assert_eq!(value(run(&world, 0x11cc, &[], &c)), 1.0, "the actor's faction is flagged");
    run(&world, 0x11c9, &refs(&[FACTION]), &c);
    assert_eq!(value(run(&world, 0x11cc, &[], &c)), 0.0);
}

#[test]
fn state_nothing_reads_back_declines_instead_of_reporting_done() {
    // ModDisposition / SetQuestObject / SetItemValue have no consumer in the engine; the
    // decline-on-unmodeled rule keeps them from reporting a stored no-op as handled.
    let (fnv_world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    let (oblivion_world, ..) = world(GameKind::Oblivion);
    // #7844 — AddTopic runs on Oblivion: it fills the known-topics list Oblivion's dialogue menu
    // reads. Fallout 3 / New Vegas list from the DIAL Top-level bit, so the set has no reader
    // there and the command keeps declining.
    assert_eq!(run(&fnv_world, 0x1058, &refs(&[0x0005_0001]), &c), Action::Declined, "AddTopic on Fallout");
    let added = run(&oblivion_world, 0x1058, &refs(&[0x0005_0001]), &c);
    assert!(is_done(&added), "AddTopic on Oblivion: {added:?}");
    assert!(
        oblivion_world.try_resource::<ObScriptLedger>().unwrap().knows_topic(0x0005_0001),
        "the topic joins the known-topics list"
    );
    assert_eq!(run(&oblivion_world, 0x1058, &[], &c), Action::Declined, "AddTopic with no topic");
    assert_eq!(run(&oblivion_world, 0x1053, &nums(&[5.0]), &c), Action::Declined, "ModDisposition");
    assert_eq!(
        run(&fnv_world, 0x110d, &[ObScriptValue::Ref(ITEM), ObScriptValue::Num(1.0)], &c),
        Action::Declined,
        "SetQuestObject"
    );
    assert_eq!(run(&fnv_world, 0x1155, &nums(&[100.0]), &c), Action::Declined, "SetItemValue");
    // #6511 — a trespass alarm nothing records (six FalloutNV.esm calls: Gomorrah, Ultra-Luxe, Wrangler).
    assert_eq!(run(&fnv_world, 0x115c, &refs(&[crate::PLAYER_REFERENCE]), &c), Action::Declined, "SendTrespassAlarm");
}

#[test]
fn crime_gold_saturates_instead_of_overflowing() {
    let (world, ..) = world(GameKind::Oblivion);
    let c = ctx(Some(crate::PLAYER_REFERENCE));
    for _ in 0..2 {
        run(&world, 0x1076, &nums(&[i32::MAX as f32]), &c);
    }
    assert_eq!(world.try_resource::<ObScriptLedger>().unwrap().crime_gold, i32::MAX);
}

#[test]
fn the_talked_to_player_flag_reads_the_ledger() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x1032, &[], &c)), 0.0);
    world.try_resource_mut::<ObScriptLedger>().unwrap().note_talked_to_player(ACTOR);
    assert_eq!(value(run(&world, 0x1032, &[], &c)), 1.0);
}

#[test]
fn sleep_hours_are_queued_and_wake_up_cancels_them() {
    // `SetPCSleepHours` is a GECK command; `IsPCSleeping` and `WakeUpPC` are Oblivion's.
    let (world, ..) = world(GameKind::Fallout3NV);
    run(&world, 0x10bd, &nums(&[8.0]), &ctx(None));
    assert_eq!(world.try_resource::<PendingSleep>().unwrap().0, 8.0);
    let (world, ..) = world_oblivion_sleeping(8.0);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x10af, &[], &c)), 1.0);
    assert_eq!(value(run(&world, 0x1109, &[], &c)), 1.0);
    run(&world, 0x10ae, &[], &c);
    assert_eq!(value(run(&world, 0x10af, &[], &c)), 0.0);
}

/// #7834 — Fallout 3's Oasis quest wakes a player it forbids to rest with `SetPCSleepHours 0` from its `MenuMode` block, after
/// `GetPCSleepHours > 0`: the hours the player confirmed are what both getters answer, and a zero empties them.
#[test]
fn set_pc_sleep_hours_zero_wakes_the_player() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    // IsPCSleeping 0x10af, GetPCSleepHours 0x10bc (a rest the player confirmed queues its hours in `PendingSleep`).
    assert_eq!((value(run(&world, 0x10af, &[], &c)), value(run(&world, 0x10bc, &[], &c))), (0.0, 0.0), "no rest");
    world.try_resource_mut::<PendingSleep>().unwrap().0 = 8.0;
    assert_eq!((value(run(&world, 0x10af, &[], &c)), value(run(&world, 0x10bc, &[], &c))), (1.0, 8.0), "a confirmed sleep");
    run(&world, 0x10bd, &nums(&[0.0]), &c);
    assert_eq!(world.try_resource::<PendingSleep>().unwrap().0, 0.0);
    assert_eq!((value(run(&world, 0x10af, &[], &c)), value(run(&world, 0x10bc, &[], &c))), (0.0, 0.0), "woken");
    run(&world, 0x10bd, &nums(&[3.0]), &c);
    run(&world, 0x10bd, &nums(&[2.0]), &c);
    assert_eq!(world.try_resource::<PendingSleep>().unwrap().0, 5.0, "other hours still queue and add");
}

fn world_oblivion_sleeping(hours: f32) -> (World, EntityId, EntityId, EntityId) {
    let built = world(GameKind::Oblivion);
    built.0.try_resource_mut::<PendingSleep>().unwrap().0 = hours;
    built
}

#[test]
fn ignore_friendly_hits_is_read_back_by_its_getter() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x1152, &[], &c)), 0.0);
    run(&world, 0x1151, &nums(&[1.0]), &c);
    assert_eq!(value(run(&world, 0x1152, &[], &c)), 1.0);
    assert_eq!(value(run(&world, 0x1152, &[], &ctx(Some(OTHER)))), 0.0, "per actor");
}

#[test]
fn force_sneak_is_stored_and_read_back_for_the_actor() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x10d2, &[], &c)), 0.0);
    run(&world, 0x10d3, &nums(&[1.0]), &c);
    assert_eq!(value(run(&world, 0x10d2, &[], &c)), 1.0);
    assert_eq!(value(run(&world, 0x10d2, &[], &ctx(Some(OTHER)))), 0.0, "another actor is unaffected");
}

#[test]
fn push_flee_and_reset_inventory_hand_the_app_a_request() {
    let (world, actor, other, _) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert!(is_done(&run(&world, 0x118a, &[ObScriptValue::Ref(OTHER), ObScriptValue::Num(3.0)], &c)));
    assert_eq!(world.get::<PushActorRequest>(other).map(|r| (r.from, r.force)), Some((actor, 3.0)));
    run(&world, 0x10f5, &[], &c);
    assert_eq!(world.get::<FleeRequest>(actor).map(|r| r.destination), Some(None), "the bare form flees from a threat");
    run(&world, 0x11ed, &[], &c);
    assert!(world.has::<ResetInventoryRequest>(actor));
    assert_eq!(run(&world, 0x118a, &refs(&[0x00FF_FFFF]), &c), Action::Declined, "an unloaded target");
}

/// #7704 — `ForceFlee <cell>, <marker>` carries its marker to the flight; a form whose marker is not
/// resident (a bare cell, or a marker in a cell that is not loaded) declines instead of running as the
/// bare command.
#[test]
fn force_flee_carries_its_marker_and_declines_a_destination_it_cannot_reach() {
    let (world, actor, other, _) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    const CELL: u32 = 0x0001_0000;
    assert!(is_done(&run(&world, 0x10f5, &refs(&[CELL, OTHER]), &c)));
    assert_eq!(world.get::<FleeRequest>(actor).map(|r| r.destination), Some(Some(other)));
    world.query_mut::<FleeRequest>().unwrap().remove(actor);
    assert_eq!(run(&world, 0x10f5, &refs(&[CELL]), &c), Action::Declined, "a cell with no marker");
    assert_eq!(run(&world, 0x10f5, &refs(&[CELL, 0x00FF_FFFF]), &c), Action::Declined, "a marker that is not loaded");
    assert!(!world.has::<FleeRequest>(actor), "a declined form raises nothing");
}

#[test]
fn the_weapon_condition_percent_is_changed_for_the_equipped_weapon_only() {
    let (mut world, actor, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert_eq!(run(&world, 0x11f4, &[], &c), Action::Declined, "no weapon equipped");
    world.insert(actor, EquippedWeapon { inventory_index: byroredux_core::ecs::components::InventoryIndex(0), base_form_id: ITEM, damage: 1.0, reach: 0.0, speed: 1.0 });
    assert_eq!(value(run(&world, 0x11f4, &[], &c)), 100.0);
    run(&world, 0x11f6, &nums(&[-30.0]), &c);
    assert_eq!(value(run(&world, 0x11f4, &[], &c)), 70.0);
}

#[test]
fn container_inventory_count_sums_the_stacks() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x127a, &[], &c)), 0.0);
    crate::obscript_cmd::run(&world, 0x1002, &[ObScriptValue::Ref(ITEM), ObScriptValue::Num(6.0)], &c);
    // AddItem's id is not assumed here: whichever the effects table uses, the count follows the inventory.
    let held = world.get::<Inventory>(live(&world, ACTOR).unwrap()).map_or(0, |i| i.items.iter().map(|s| s.count).sum::<u32>());
    assert_eq!(value(run(&world, 0x127a, &[], &c)), held as f32);
}

#[test]
fn quests_reset_and_complete_all_objectives() {
    use crate::quest_stages::{QuestFormId, QuestObjectiveState, QuestStageState};
    let (mut world, ..) = world(GameKind::Fallout3NV);
    world.insert_resource(QuestStageState::default());
    world.insert_resource(QuestObjectiveState::default());
    let quest = QuestFormId(0x0006_0001);
    world.try_resource_mut::<QuestStageState>().unwrap().set_stage(quest, 40);
    assert!(is_done(&run(&world, 0x11db, &refs(&[quest.0]), &ctx(None))));
    assert_eq!(world.try_resource::<QuestStageState>().unwrap().get_stage(quest), 0);
    assert!(is_done(&run(&world, 0x11ad, &refs(&[quest.0]), &ctx(None))));
}

#[test]
fn the_engine_queries_the_app_installs_answer_los_menu_and_first_person() {
    let (mut world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert_eq!(run(&world, 0x101b, &refs(&[OTHER]), &c), Action::Declined, "no sight query installed");
    assert_eq!(run(&world, 0x1024, &[], &c), Action::Declined, "no menu registry published");
    world.insert_resource(EngineQueries {
        line_of_sight: Some(|_, _, _| true),
        first_person: Some(|_| true),
        ..Default::default()
    });
    // `MenuMode` reads the menu registry the app publishes (GUI-REG-002).
    let mut menus = byroredux_core::ecs::resources::MenuRegistry::default();
    menus.open("DialogMenu", byroredux_core::ecs::resources::menu_registry::MenuSurface::Native { page: "Dialogue".into() });
    world.insert_resource(menus);
    assert_eq!(value(run(&world, 0x101b, &refs(&[OTHER]), &c)), 1.0);
    assert_eq!(value(run(&world, 0x1024, &nums(&[1009.0]), &c)), 1.0);
    assert_eq!(value(run(&world, 0x1024, &nums(&[1002.0]), &c)), 0.0);
    assert_eq!(value(run(&world, 0x1188, &[], &c)), 1.0);
}

#[test]
fn oblivion_shivering_isles_flag_is_kept() {
    let (world, ..) = world(GameKind::Oblivion);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x116d, &[], &c)), 0.0);
    run(&world, 0x116c, &nums(&[1.0]), &c);
    assert_eq!(value(run(&world, 0x116d, &[], &c)), 1.0);
}

#[test]
fn creature_questions_follow_the_actor_state() {
    let (mut world, actor, ..) = world(GameKind::Oblivion);
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x1040, &[], &c)), 0.0);
    world.insert(actor, byroredux_core::ecs::components::CreatureActor);
    assert_eq!(value(run(&world, 0x1040, &[], &c)), 1.0);
    // IsActor needs vitals; the killing-blow limb of a living actor is -1.
    assert_eq!(value(run(&world, 0x1161, &[], &c)), 0.0);
    world.insert(actor, ActorVitals { health: 10 });
    assert_eq!(value(run(&world, 0x1161, &[], &c)), 1.0);
    let (mut fo, fo_actor, ..) = world_fo();
    assert_eq!(value(run(&fo, 0x11f0, &[], &ctx(Some(ACTOR)))), -1.0);
    fo.insert(fo_actor, Dead);
    assert_eq!(run(&fo, 0x11f0, &[], &ctx(Some(ACTOR))), Action::Declined);
}

fn world_fo() -> (World, EntityId, EntityId, EntityId) {
    world(GameKind::Fallout3NV)
}

/// The pure-polygon and heading maths the commands lean on.
#[test]
fn heading_angle_is_zero_straight_ahead_and_positive_to_the_right() {
    use byroredux_core::ecs::components::GlobalTransform;
    use byroredux_core::math::Vec3;
    let (mut world, actor, other, _) = world(GameKind::Fallout3NV);
    world.insert(actor, GlobalTransform::new(Vec3::ZERO, byroredux_core::math::Quat::IDENTITY, 1.0));
    // Straight ahead is local -Z.
    world.insert(other, GlobalTransform::new(Vec3::new(0.0, 0.0, -10.0), byroredux_core::math::Quat::IDENTITY, 1.0));
    let ahead = value(run(&world, 0x1063, &refs(&[OTHER]), &ctx(Some(ACTOR))));
    assert!(ahead.abs() < 1e-3, "{ahead}");
    world.insert(other, GlobalTransform::new(Vec3::new(10.0, 0.0, 0.0), byroredux_core::math::Quat::IDENTITY, 1.0));
    let right = value(run(&world, 0x1063, &refs(&[OTHER]), &ctx(Some(ACTOR))));
    assert!((right - 90.0).abs() < 1e-3, "{right}");
}

// ── the last slice (extras) ─────────────────────────────────────────────────────────────────────

fn with_challenge(world: &mut World, form: u32, kind: u32, threshold: u32, flags: u32, stat: u16) {
    use byroredux_plugin::esm::records::{ChalRecord, EsmIndex};
    let mut index = EsmIndex::default();
    index.challenges.insert(form, ChalRecord { form_id: form, editor_id: "NVChallengeTest".into(), challenge_type: kind, threshold, flags, value1: stat, ..Default::default() });
    world.insert_resource(crate::challenges::ChallengeDefs::from_index(&index));
}

#[test]
fn the_challenge_commands_unlock_read_and_remove_the_recurring_flag() {
    const CHAL: u32 = 0x0016_5777;
    let (mut world, ..) = world(GameKind::Fallout3NV);
    with_challenge(&mut world, CHAL, byroredux_plugin::esm::records::challenge_kind::MISC_STAT, 1, byroredux_plugin::esm::records::CHALLENGE_FLAG_START_DISABLED, 37);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x1266, &refs(&[CHAL]), &c)), 0.0);
    assert!(is_done(&run(&world, 0x125e, &refs(&[CHAL]), &c)));
    mod_misc_stat(&world, "Caravan Games Won", 1);
    crate::challenges::challenge_system(&world, 0.0);
    assert_eq!(value(run(&world, 0x1266, &refs(&[CHAL]), &c)), 1.0);
    assert!(is_done(&run(&world, 0x126c, &refs(&[CHAL]), &c)));
    assert_eq!(run(&world, 0x125e, &refs(&[0xdead]), &c), Action::Declined, "an unknown challenge");
    assert_eq!(run(&world, 0x1266, &[], &c), Action::Declined, "no challenge named");
}

#[test]
fn the_casino_commands_answer_zero_winnings_and_queue_the_screens() {
    const CASINO: u32 = 0x0014_4c3e;
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x125c, &refs(&[CASINO]), &c)), 0.0);
    for (cmd, menu) in [(0x1254, "blackjack"), (0x1256, "roulette"), (0x1252, "slot machine")] {
        run(&world, cmd, &refs(&[CASINO]), &c);
        assert_eq!(world.try_resource::<PendingMenus>().unwrap().0.last().map(|m| (m.menu, m.form)), Some((menu, CASINO)));
    }
}

#[test]
fn the_day_of_week_follows_the_days_run_from_each_games_start() {
    use crate::globals::{install_calendar_origin, GameCalendar};
    use byroredux_plugin::esm::records::calendar::weekday_origin;
    // `GetDayOfWeek` reads the origin the loader resolved onto the calendar, whichever game it is
    // (AIP-SCHED-004); the origin per game and edition is `weekday_origin`'s.
    let install = |world: &mut World, game, hedr, date| {
        let index = byroredux_plugin::esm::EsmIndex { weekday_origin: weekday_origin(game, hedr, date), ..Default::default() };
        install_calendar_origin(world, &index);
    };
    let c = ctx(None);
    let (mut world, ..) = world(GameKind::Oblivion);
    install(&mut world, GameKind::Oblivion, 0.8, None);
    assert_eq!(value(run(&world, 0x10aa, &[], &c)), 1.0, "Oblivion starts on Morndas");
    world.try_resource_mut::<GameCalendar>().unwrap().days_elapsed = 6;
    assert_eq!(value(run(&world, 0x10aa, &[], &c)), 0.0, "six days on is Sundas");
    // Fallout: the date the globals author — 2281-10-18, a Tuesday (2) — plus the days run.
    let (mut world, ..) = world_fo();
    install(&mut world, GameKind::Fallout3NV, 1.34, Some((2281.0, 9.0, 18.0)));
    assert_eq!(value(run(&world, 0x10aa, &[], &c)), 2.0);
    world.try_resource_mut::<GameCalendar>().unwrap().days_elapsed = 3;
    assert_eq!(value(run(&world, 0x10aa, &[], &c)), 5.0);
}

#[test]
fn the_limb_commands_answer_from_the_dismember_record() {
    use byroredux_core::character::DismemberRecord;
    use byroredux_core::ecs::components::Dead;
    let (mut world, actor, ..) = world(GameKind::Fallout3NV);
    world.register::<DismemberRecord>();
    world.register::<Dead>();
    let c = ctx(Some(ACTOR));
    let nums = |n: f32| [ObScriptValue::Num(n)];
    // IsLimbGone: nothing recorded -> nothing gone, for any limb including out-of-range ones.
    assert_eq!(value(run(&world, 0x118e, &nums(5.0), &c)), 0.0);
    assert_eq!(value(run(&world, 0x118e, &nums(99.0), &c)), 0.0);
    assert_eq!(value(run(&world, 0x118e, &nums(-1.0), &c)), 0.0);
    let mut record = DismemberRecord::default();
    record.mark_gone(5);
    record.mark_gone(13);
    world.insert(actor, record);
    assert_eq!(value(run(&world, 0x118e, &nums(5.0), &c)), 1.0);
    assert_eq!(value(run(&world, 0x118e, &nums(13.0), &c)), 1.0);
    assert_eq!(value(run(&world, 0x118e, &nums(3.0), &c)), 0.0, "another limb is still on");
    assert_eq!(value(run(&world, 0x118e, &nums(14.0), &c)), 0.0, "past the body locations");
    // SCR-2026-11-15-03: an actor that is not live (its record may be parked) declines, as GetKillingBlowLimb does.
    assert_eq!(run(&world, 0x118e, &nums(5.0), &ctx(Some(0x00FF_FFFF))), Action::Declined);
    // GetKillingBlowLimb: -1 alive; a corpse reports the recorded location; a corpse with none declines.
    assert_eq!(value(run(&world, 0x11f0, &[], &c)), -1.0);
    world.insert(actor, Dead);
    assert_eq!(run(&world, 0x11f0, &[], &c), Action::Declined, "a corpse with no recorded blow");
    record.killing_blow = Some(1);
    world.insert(actor, record);
    assert_eq!(value(run(&world, 0x11f0, &[], &c)), 1.0);
}

#[test]
fn the_owner_last_target_is_the_last_actor_the_caller_struck() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    let last = |world: &World| match run(world, 0x124e, &[], &c) {
        Action::Done { value: Some(ObScriptValue::Ref(form)), .. } => form,
        other => panic!("{other:?}"),
    };
    assert_eq!(last(&world), 0);
    world.try_resource_mut::<ObScriptLedger>().unwrap().note_hit(ACTOR, OTHER);
    assert_eq!(last(&world), OTHER);
}

#[test]
fn use_weapon_hands_the_actor_a_request_for_its_target() {
    let (world, actor, ..) = world(GameKind::Fallout3NV);
    let args = [ObScriptValue::Ref(ITEM), ObScriptValue::Ref(ACTOR), ObScriptValue::Ref(OTHER), ObScriptValue::Num(3.0)];
    assert!(is_done(&run(&world, 0x119c, &args, &ctx(Some(ACTOR)))));
    assert_eq!(world.get::<UseWeaponRequest>(actor).map(|r| (r.weapon, r.target, r.shots)), Some((ITEM, OTHER, 3)));
    assert_eq!(run(&world, 0x119c, &[ObScriptValue::Ref(ITEM)], &ctx(Some(ACTOR))), Action::Declined, "no target");
}

#[test]
fn play_music_queues_the_named_track_and_declines_an_unknown_one() {
    use byroredux_plugin::esm::records::{EsmIndex, MuscRecord};
    let (mut world, ..) = world(GameKind::Fallout3NV);
    let mut index = EsmIndex::default();
    index.music_types.insert(0x171b4a, MuscRecord { form_id: 0x171b4a, editor_id: "musDocMitchellHouse".into(), file: "loc\\a.mp3".into(), decibels: 6.0, ..Default::default() });
    world.insert_resource(MusicTracks::from_index(&index));
    assert_eq!(world.try_resource::<MusicTracks>().unwrap().by_editor_id("MUSDOCMITCHELLHOUSE").map(|t| t.form_id), Some(0x171b4a));
    let c = ctx(None);
    assert!(is_done(&run(&world, 0x11ff, &refs(&[0x171b4a]), &c)));
    assert_eq!(world.try_resource::<PendingMusic>().unwrap().0.iter().map(|t| (t.file.as_str(), t.looping)).collect::<Vec<_>>(), [("loc\\a.mp3", true)]);
    assert_eq!(run(&world, 0x11ff, &refs(&[0x999]), &c), Action::Declined);
    assert_eq!(run(&world, 0x11ff, &[ObScriptValue::Ref(0)], &c), Action::Declined, "the editor ID named nothing");
}

/// MUS-SRC-004 — a music type with no file is still a type `PlayMusic` can name: `PlayMusic 1NoMusic`
/// silences the scripted layer (New Vegas's `VCG00`, `VVault11ExterminationChairSCRIPT`).
#[test]
fn play_music_names_a_silent_music_type_too() {
    use byroredux_plugin::esm::records::{EsmIndex, MuscRecord};
    let (mut world, ..) = world(GameKind::Fallout3NV);
    let mut index = EsmIndex::default();
    index.music_types.insert(0x10, MuscRecord { form_id: 0x10, editor_id: "1NoMusic".into(), ..Default::default() });
    world.insert_resource(MusicTracks::from_index(&index));
    assert!(is_done(&run(&world, 0x11ff, &refs(&[0x10]), &ctx(None))));
    assert_eq!(world.try_resource::<PendingMusic>().unwrap().0[0].file, "");
}

/// MUS-SCR-004 — OBSE `SetCellMusicType <cell> <0..2>` records an override and `GetCellMusicType`
/// answers the player's cell's category the music system publishes.
#[test]
fn obse_cell_music_type_reads_and_writes_the_category() {
    use crate::obscript_more::CellMusicTypes;
    let (world, ..) = world(GameKind::Oblivion);
    world.resource_mut::<CellMusicTypes>().current = 2;
    assert_eq!(value(run(&world, 0x1617, &[], &ctx(None))), 2.0);
    assert!(is_done(&run(&world, 0x19e5, &[ObScriptValue::Ref(0x1234), ObScriptValue::Num(1.0)], &ctx(None))));
    let types = world.resource::<CellMusicTypes>();
    assert_eq!((types.overrides.get(&0x1234), types.changes), (Some(&1), 1));
    drop(types);
    // AUD-6: setting the same category again is no change (no music re-translation); a new one is.
    assert!(is_done(&run(&world, 0x19e5, &[ObScriptValue::Ref(0x1234), ObScriptValue::Num(1.0)], &ctx(None))));
    assert_eq!(world.resource::<CellMusicTypes>().changes, 1);
    assert!(is_done(&run(&world, 0x19e5, &[ObScriptValue::Ref(0x1234), ObScriptValue::Num(2.0)], &ctx(None))));
    assert_eq!(world.resource::<CellMusicTypes>().changes, 2);
    assert_eq!(run(&world, 0x19e5, &[ObScriptValue::Ref(0x1234), ObScriptValue::Num(3.0)], &ctx(None)), Action::Declined, "not a category");
}

/// MUS-SCR-003 — Oblivion's `StreamMusic` (0x104e, string form) queues its text for the music system.
#[test]
fn stream_music_queues_its_text_from_the_console() {
    let (world, ..) = world(GameKind::Oblivion);
    crate::obscript_quests::run_console_command_with_text(&world, None, 0x104e, Some("Random"), &[]);
    assert_eq!(world.try_resource::<crate::obscript_more::PendingStreamMusic>().unwrap().0, ["Random"]);
    assert!(crate::obscript_vm::is_string_form_command(0x104e));
}

#[test]
fn swap_texture_queues_the_swap_with_its_two_strings() {
    let (world, actor, ..) = world(GameKind::Fallout3NV);
    world.try_resource_mut::<TextArguments>().unwrap().0 = vec!["##GS01:0".into(), "interface\\endgame\\a.dds".into()];
    assert!(is_done(&run(&world, 0x1269, &refs(&[ACTOR]), &ctx(None))));
    assert_eq!(
        world.try_resource::<PendingTextureSwaps>().unwrap().0,
        vec![TextureSwap { target: actor, slot: "##GS01:0".into(), texture: "interface\\endgame\\a.dds".into() }]
    );
    assert_eq!(run(&world, 0x1269, &refs(&[ACTOR]), &ctx(None)), Action::Declined, "the strings were consumed");
}

#[test]
fn essential_death_reload_raises_the_reload_with_its_message() {
    let (world, ..) = world(GameKind::Oblivion);
    world.try_resource_mut::<TextArguments>().unwrap().0 = vec!["Martin has been slain.".into()];
    assert!(is_done(&run(&world, 0x114d, &[], &ctx(None))));
    assert_eq!(world.try_resource::<ReloadRequest>().unwrap().0.as_deref(), Some("Martin has been slain."));
}

#[test]
fn ash_piles_are_placed_at_the_caller_by_type() {
    let (mut world, ..) = world(GameKind::Fallout3NV);
    world.insert_resource(AshPiles { normal: 0x1b, goo: 0x22 });
    let c = ctx(Some(ACTOR));
    let made = |action: Action| match action {
        Action::Done { value: Some(ObScriptValue::Ref(form)), .. } => form,
        other => panic!("{other:?}"),
    };
    let ash = made(run(&world, 0x1211, &[], &c));
    let goo = made(run(&world, 0x1211, &nums(&[2.0]), &c));
    let created = world.try_resource::<crate::CreatedReferences>().unwrap();
    let base_of = |form: u32| created.iter().find(|r| r.form_id == form).map(|r| (r.base, r.at_reference));
    assert_eq!((base_of(ash), base_of(goo)), (Some((0x1b, ACTOR)), Some((0x22, ACTOR))));
}

#[test]
fn place_at_reticle_needs_the_apps_reticle_and_places_where_it_points() {
    use crate::created_references::{CreatedCell, CreatedPlacement};
    let (mut world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(0x14));
    assert_eq!(run(&world, 0x1263, &refs(&[ITEM]), &c), Action::Declined, "no reticle installed");
    world.insert_resource(EngineQueries {
        reticle_point: Some(|_, distance| Some([1.0, 2.0, distance])),
        placement_at: Some(|_, point| Some(CreatedPlacement { cell: CreatedCell::Interior { editor_id: "Test".into() }, position_zup: point, rotation_zup: [0.0; 3] })),
        ..Default::default()
    });
    let args = [ObScriptValue::Ref(ITEM), ObScriptValue::Num(1.0), ObScriptValue::Num(0.0), ObScriptValue::Num(20000.0)];
    let form = match run(&world, 0x1263, &args, &c) {
        Action::Done { value: Some(ObScriptValue::Ref(form)), .. } => form,
        other => panic!("{other:?}"),
    };
    let created = world.try_resource::<crate::CreatedReferences>().unwrap();
    let placement = created.iter().find(|r| r.form_id == form).and_then(|r| r.placement.clone()).expect("placed");
    assert_eq!(placement.position_zup, [1.0, 2.0, 20000.0]);
}

#[test]
fn trap_update_hurts_an_actor_on_first_contact_or_every_call_when_continuous() {
    const TRAP: u32 = 0x00AA_0099;
    let (mut world, actor, ..) = world(GameKind::Oblivion);
    world.insert_resource(EngineQueries {
        // ACTOR touches the trap at 30 units/s relative speed, OTHER at 5.
        trap_contacts: Some(|world, _| {
            let entity = |form| live(world, form).unwrap();
            vec![TrapContact { actor: entity(ACTOR), relative_speed: 30.0 }, TrapContact { actor: entity(OTHER), relative_speed: 5.0 }]
        }),
        ..Default::default()
    });
    let trap_entity = world.spawn();
    let id = {
        let mut pool = world.resource_mut::<FormIdPool>();
        pool.intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(TRAP) })
    };
    world.insert(trap_entity, FormIdComponent(id));
    let c = ctx(Some(TRAP));
    let hits = |world: &World| world.try_resource::<crate::PendingTrapHits>().unwrap().0.iter().map(|h| (h.target, h.damage)).collect::<Vec<_>>();
    // damage 3, push 0, death push 0, min velocity 20, continuous 0, levelled 0
    let first_contact = nums(&[3.0, 0.0, 0.0, 20.0, 0.0, 0.0]);
    assert!(is_done(&run(&world, 0x110c, &first_contact, &c)));
    assert_eq!(hits(&world), vec![(actor, 3.0)], "only the actor moving fast enough relative to the trap is hurt");
    run(&world, 0x110c, &first_contact, &c);
    assert_eq!(hits(&world).len(), 1, "a first-contact trap hurts once");
    let continuous = nums(&[3.0, 0.0, 0.0, 20.0, 1.0, 0.0]);
    run(&world, 0x110c, &continuous, &c);
    run(&world, 0x110c, &continuous, &c);
    assert_eq!(hits(&world).len(), 3, "a continuous trap hurts on every call");
}

// ── the long tail ───────────────────────────────────────────────────────────────────────────────

#[test]
fn the_platform_and_math_commands_answer_from_what_they_name() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x1135, &[], &c)), 0.0, "IsXbox: this is a PC");
    assert_eq!(value(run(&world, 0x120c, &[], &c)), 1.0, "IsWin32");
    assert_eq!(value(run(&world, 0x121f, &nums(&[9.0]), &c)), 3.0, "Sqrt");
    assert_eq!(value(run(&world, 0x121f, &nums(&[-4.0]), &c)), 0.0, "Sqrt of a negative is not a NaN");
    assert_eq!(value(run(&world, 0x1221, &nums(&[-7.5]), &c)), 7.5, "Abs");
    assert!((value(run(&world, 0x121e, &nums(&[std::f32::consts::FRAC_PI_4]), &c)) - 1.0).abs() < 1e-5, "Tan");
}

/// The load order registers its plugins under their case-folded basenames (`honesthearts.esm`), and the GECK's DLC table
/// names them as shipped (`HonestHearts.esm`): one identity either way (LMC-ID-001; before the fold no DLC ever read as
/// installed in a live session).
#[test]
fn is_dlc_installed_reads_the_load_order() {
    use byroredux_core::form_id::PluginId;
    let (mut world, ..) = world(GameKind::Fallout3NV);
    assert_eq!(run(&world, 0x126f, &nums(&[0.0]), &ctx(None)), Action::Declined, "no load order installed");
    world.insert_resource(crate::LoadOrderIdentity::new(vec![(byroredux_plugin::esm::reader::GlobalSlot::Regular(0), PluginId::from_filename("falloutnv.esm")), (byroredux_plugin::esm::reader::GlobalSlot::Regular(1), PluginId::from_filename("honesthearts.esm"))]));
    assert_eq!(value(run(&world, 0x126f, &nums(&[0.0]), &ctx(None))), 0.0, "Dead Money is not loaded");
    assert_eq!(value(run(&world, 0x126f, &nums(&[1.0]), &ctx(None))), 1.0, "Honest Hearts is");
    assert_eq!(run(&world, 0x126f, &nums(&[9.0]), &ctx(None)), Action::Declined, "no such DLC");
}

/// `ShowMap` adds the marker (travelable only when asked) and opens no menu: the GECK and CS pages
/// describe a map-marker change, not a menu (#6823).
#[test]
fn show_map_adds_the_marker_and_opens_no_menu() {
    let (world, ..) = world(GameKind::Fallout3NV);
    assert!(is_done(&run(&world, 0x1055, &refs(&[0x0001_2345]), &ctx(None))));
    let mut args = refs(&[0x0001_2346]);
    args.push(ObScriptValue::Num(1.0));
    assert!(is_done(&run(&world, 0x1055, &args, &ctx(None))));
    let markers = world.try_resource::<crate::MapMarkers>().unwrap();
    assert!(markers.is_visible(0x0001_2345) && !markers.is_fast_travel(0x0001_2345));
    assert!(markers.is_visible(0x0001_2346) && markers.is_fast_travel(0x0001_2346));
    drop(markers);
    assert!(world.try_resource::<PendingMenus>().is_none_or(|menus| menus.0.is_empty()), "no menu request");
}

/// `ShowRecipeMenu <category>` queues the recipe menu for that category and records the script owner that asked,
/// so the crafting page opens at the bench whose script ran (CRFT-GATE-001).
#[test]
fn show_recipe_menu_names_its_category_and_the_asking_script_owner() {
    const CATEGORY: u32 = 0x0001_5361;
    const BENCH_REF: u32 = 0x0017_1B9A;
    let (world, ..) = world(GameKind::Fallout3NV);
    let asking = Context { owner: BENCH_REF, ..ctx(None) };
    assert!(is_done(&run(&world, 0x1250, &refs(&[CATEGORY]), &asking)));
    let request = world.try_resource::<PendingMenus>().unwrap().0.last().cloned().unwrap();
    assert_eq!((request.menu, request.code, request.form, request.source), ("recipes", Some(1077), CATEGORY, BENCH_REF));
}

#[test]
fn the_character_creation_commands_queue_their_screens_with_their_points() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    for (cmd, menu, points) in [(0x1218u16, "special points", 40u32), (0x121a, "tag skills", 3), (0x1245, "vigor tester", 25), (0x11ee, "special book", 40)] {
        assert!(is_done(&run(&world, cmd, &nums(&[points as f32]), &c)));
        let last = world.try_resource::<PendingMenus>().unwrap().0.last().cloned().unwrap();
        assert_eq!((last.menu, last.form), (menu, points), "{cmd:#06x}");
    }
    // #7831 — the Add forms name how many more, not the total.
    for (cmd, menu) in [(0x1219u16, "add special points"), (0x121b, "add tag skills")] {
        assert!(is_done(&run(&world, cmd, &nums(&[1.0]), &c)));
        let last = world.try_resource::<PendingMenus>().unwrap().0.last().cloned().unwrap();
        assert_eq!((last.menu, last.form), (menu, 1), "{cmd:#06x}");
    }
    for (cmd, menu) in [(0x1268u16, "traits"), (0x11e1, "name entry"), (0x10da, "race")] {
        run(&world, cmd, &[], &c);
        assert_eq!(world.try_resource::<PendingMenus>().unwrap().0.last().map(|m| m.menu), Some(menu));
    }
}

#[test]
fn level_and_xp_commands_change_the_players_progress() {
    use byroredux_core::character::CharacterLevel;
    let (mut world, _, _, player) = world(GameKind::Fallout3NV);
    world.register::<CharacterLevel>();
    world.insert(player, CharacterLevel { level: 12, xp: 340 });
    let c = ctx(None);
    run(&world, 0x1133, &nums(&[1.0, 0.0]), &c);
    assert_eq!(world.get::<CharacterLevel>(player).map(|l| l.level), Some(1), "SetLevel 1 on the player (no caller: the player)");
    assert!(is_done(&run(&world, 0x126d, &[], &c)));
    assert_eq!(world.get::<CharacterLevel>(player).map(|l| l.xp), Some(0), "ResetXP");
    // On an NPC: relative to the player's level, clamped to [min, max].
    world.insert(player, CharacterLevel { level: 10, xp: 0 });
    run(&world, 0x1133, &nums(&[3.0, 1.0, 1.0, 12.0]), &ctx(Some(ACTOR)));
    let actor = live(&world, ACTOR).unwrap();
    assert_eq!(world.get::<CharacterLevel>(actor).map(|l| l.level), Some(12), "10 + 3, capped at 12");
}

/// #7831 — `ShowAllMapMarkers 1 0 0` is what the Explorer perk runs: it reaches the markers, and the form that
/// would turn them off declines.
#[test]
fn show_all_map_markers_runs_the_explorer_form_and_declines_hiding() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    assert!(is_done(&run(&world, 0x11f8, &nums(&[1.0, 0.0, 0.0]), &c)));
    assert!(is_done(&run(&world, 0x11f8, &[], &c)), "every argument defaults on");
    assert_eq!(run(&world, 0x11f8, &nums(&[0.0]), &c), Action::Declined);
}

#[test]
fn tag_skills_are_kept_and_asked_back() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x11ce, &nums(&[38.0]), &c)), 0.0);
    assert!(is_done(&run(&world, 0x11cd, &nums(&[38.0, 0.0]), &c)));
    assert_eq!(value(run(&world, 0x11ce, &nums(&[38.0]), &c)), 1.0);
    run(&world, 0x11cd, &nums(&[41.0, 0.0]), &c);
    assert_eq!(value(run(&world, 0x11ce, &nums(&[38.0]), &c)), 0.0, "replaced in its slot");
    assert_eq!(run(&world, 0x11cd, &nums(&[38.0, 5.0]), &c), Action::Declined, "only slots 0-2");
    assert_eq!(run(&world, 0x11cd, &nums(&[38.0, 3.0]), &c), Action::Declined, "the command's slots stay 0-2");
    // The tag-skills screen fills the slot the Tag! perk adds (#7831).
    assert!(crate::obscript_more::set_player_tag_skill(&world, 40, 3));
    assert_eq!(crate::obscript_more::player_tag_skills(&world), vec![41, 40]);
}

#[test]
fn faction_commands_change_the_reputation_and_the_actors_factions() {
    use byroredux_core::character::FactionReputation;
    let (mut world, actor, _, player) = world(GameKind::Fallout3NV);
    world.register::<FactionReputation>();
    world.register::<FactionRanks>();
    world.insert(actor, FactionRanks(vec![(FACTION, 1), (FACTION + 1, 0)]));
    assert!(is_done(&run(&world, 0x1214, &[], &ctx(Some(ACTOR)))));
    assert!(world.get::<FactionRanks>(actor).unwrap().0.is_empty(), "RemoveFromAllFactions");
    // #6758 -- the departure is on the ledger too, so a respawn or save-load does not bring the factions back.
    let ledger = world.resource::<crate::ScriptedFactionChanges>();
    assert_eq!(ledger.changes_for(ACTOR), &[(FACTION, None), (FACTION + 1, None)], "RemoveFromAllFactions is recorded");
    // AddReputationExact <repu> <fame 1> <amount>
    run(&world, 0x123b, &[ObScriptValue::Ref(0x77), ObScriptValue::Num(1.0), ObScriptValue::Num(10.0)], &ctx(None));
    run(&world, 0x123b, &[ObScriptValue::Ref(0x77), ObScriptValue::Num(0.0), ObScriptValue::Num(4.0)], &ctx(None));
    let standing = world.get::<FactionReputation>(player).unwrap();
    assert_eq!((standing.fame(0x77), standing.infamy(0x77)), (10, 4));
}

#[test]
fn oblivion_stat_commands_read_and_set_the_players_standing() {
    let (world, ..) = world(GameKind::Oblivion);
    let c = ctx(None);
    run(&world, 0x10fc, &nums(&[52.0]), &c);
    run(&world, 0x10fd, &nums(&[9.0]), &c);
    assert_eq!((value(run(&world, 0x10f9, &[], &c)), value(run(&world, 0x10fb, &[], &c))), (52.0, 9.0));
    // GetPCMiscStat 7 is "Places Discovered".
    mod_misc_stat(&world, "Places Discovered", 4);
    assert_eq!(value(run(&world, 0x1138, &nums(&[7.0]), &c)), 4.0);
    assert_eq!(run(&world, 0x1138, &nums(&[99.0]), &c), Action::Declined, "out of the page's list");
    // IsPCAMurderer only after a murder flag.
    assert_eq!(value(run(&world, 0x10b0, &[], &c)), 0.0);
    run(&world, 0x10c4, &[ObScriptValue::Ref(FACTION), ObScriptValue::Num(1.0)], &c);
    assert_eq!(value(run(&world, 0x10b0, &[], &c)), 1.0);
    // SetPCFactionAttack / GetPCFactionAttack pair (0x10c8 / 0x10c7).
    run(&world, 0x10c8, &[ObScriptValue::Ref(FACTION), ObScriptValue::Num(1.0)], &c);
    assert_eq!(value(run(&world, 0x10c7, &refs(&[FACTION]), &c)), 1.0);
}

/// CS *IsPlayerInJail*: 0 until a sentence is being served, 1 while it is, 0 again once it ends.
#[test]
fn is_player_in_jail_follows_the_sentence() {
    let (world, ..) = world(GameKind::Oblivion);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x10ab, &[], &c)), 0.0);
    world.resource_mut::<crate::obscript_ledger::ObScriptLedger>().jail =
        Some(crate::obscript_ledger::JailSentence { exit_marker: 0, days: 3.0 });
    assert_eq!(value(run(&world, 0x10ab, &[], &c)), 1.0);
    world.resource_mut::<crate::obscript_ledger::ObScriptLedger>().jail = None;
    assert_eq!(value(run(&world, 0x10ab, &[], &c)), 0.0);
}

/// CS *GetWeaponAnimType* on Oblivion: the equipped weapon's `DATA` type grouped into 0 hand-to-hand
/// (no weapon, or a staff), 1 one-handed, 2 two-handed, 3 bow.
#[test]
fn oblivion_weapon_anim_type_groups_the_data_type() {
    use byroredux_plugin::esm::records::{EsmIndex, ItemKind, ItemRecord};
    let (mut world, actor, ..) = world(GameKind::Oblivion);
    let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
    // Blade1H, Blade2H, Blunt1H, Blunt2H, Staff, Bow.
    for (form, weapon_type) in (0x100u32..).zip(0u8..6) {
        let mut kind = ItemKind::weapon_stub(10, 0);
        if let ItemKind::Weapon { oblivion_type, .. } = &mut kind {
            *oblivion_type = weapon_type;
        }
        index.items.insert(form, ItemRecord { form_id: form, common: Default::default(), kind });
    }
    world.insert_resource(crate::obscript_state::WeaponAnimTypes::from_index(&index));
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x106c, &[], &c)), 0.0, "no weapon: hand-to-hand");
    let equip = |world: &mut World, base_form_id| {
        world.insert(actor, EquippedWeapon { inventory_index: byroredux_core::ecs::components::InventoryIndex(0), base_form_id, damage: 1.0, reach: 0.0, speed: 1.0 });
    };
    for (form, expected) in [(0x100, 1.0), (0x101, 2.0), (0x102, 1.0), (0x103, 2.0), (0x104, 0.0), (0x105, 3.0)] {
        equip(&mut world, form);
        assert_eq!(value(run(&world, 0x106c, &[], &c)), expected, "weapon {form:#x}");
    }
}

/// Fallout compiles `GetPCMiscStat "Times Addicted"` to stat code 10 (CGTutorial's addiction
/// check): the command answers that stat's count, never the code itself, and `ModPCMiscStat` adds to
/// the named stat.
#[test]
fn fallout_misc_stat_commands_read_the_stat_their_code_names() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    assert_eq!(value(run(&world, 0x1138, &nums(&[10.0]), &c)), 0.0, "no addiction yet");
    run(&world, 0x1137, &nums(&[16.0, 2.0]), &c);
    assert_eq!(value(run(&world, 0x1138, &nums(&[16.0]), &c)), 2.0, "Bobbleheads Found");
    assert_eq!(misc_stat(&world, "Bobbleheads Found"), 2);
    assert_eq!(run(&world, 0x1138, &nums(&[99.0]), &c), Action::Declined, "past wbMiscStatEnum");
}

#[test]
fn mod_faction_reaction_builds_on_what_scripts_set() {
    let (mut world, ..) = world(GameKind::Oblivion);
    world.insert_resource(crate::LoadOrderIdentity::new(Vec::new()));
    // Without the faction identity the engine cannot hold a reaction: declined, nothing recorded as done.
    assert_eq!(run(&world, 0x10a9, &[ObScriptValue::Ref(FACTION), ObScriptValue::Ref(FACTION + 1), ObScriptValue::Num(-20.0)], &ctx(None)), Action::Declined);
}

#[test]
fn get_gold_counts_gold001_in_the_players_inventory() {
    use byroredux_core::ecs::components::ItemStack;
    let (mut world, _, _, player) = world(GameKind::Oblivion);
    let mut inventory = Inventory::new();
    inventory.push(ItemStack::new(0x0F, 120));
    inventory.push(ItemStack::new(0x1234, 3));
    world.insert(player, inventory);
    assert_eq!(value(run(&world, 0x1030, &[], &ctx(None))), 120.0);
}

/// #6510 — `OrumGangCourier1Ref.GetGold` is that actor's purse, not the player's.
#[test]
fn get_gold_on_a_named_actor_counts_that_actors_gold() {
    use byroredux_core::ecs::components::ItemStack;
    let (mut world, actor, _, player) = world(GameKind::Oblivion);
    let mut purse = Inventory::new();
    purse.push(ItemStack::new(0x0F, 120));
    world.insert(player, purse);
    let mut courier = Inventory::new();
    courier.push(ItemStack::new(0x0F, 7));
    world.insert(actor, courier);
    assert_eq!(value(run(&world, 0x1030, &[], &ctx(Some(ACTOR)))), 7.0, "the named actor's gold");
    assert_eq!(value(run(&world, 0x1030, &[], &ctx(Some(crate::PLAYER_REFERENCE)))), 120.0, "Player.GetGold");
    assert_eq!(value(run(&world, 0x1030, &[], &ctx(None))), 120.0, "no caller: the player");
    assert_eq!(run(&world, 0x1030, &[], &ctx(Some(0x0007_FFFF))), Action::Declined, "an unloaded actor");
}

#[test]
fn a_knocked_out_actor_reports_state_one_and_one_pushed_away_reports_zero() {
    let (world, actor, ..) = world(GameKind::Fallout3NV);
    let c = ctx(Some(ACTOR));
    assert_eq!(value(run(&world, 0x106b, &[], &c)), 0.0);
    crate::update_actor_control(&world, actor, |state| state.set_unconscious(true));
    assert_eq!(value(run(&world, 0x106b, &[], &c)), 1.0);
    assert_eq!(value(run(&world, 0x1187, &[], &c)), -1.0, "no hit location is recorded");
}

/// #7309: a `Set...` command whose value nothing in the engine reads back declines and stores nothing
/// (#6190's ledger rule), with a caller and arguments present, so only the missing reader can be why.
#[test]
fn a_set_command_with_no_reader_declines_and_stores_nothing() {
    const FALLOUT_UNREAD: &[u16] = &[
        0x111c, 0x1171, 0x10b1, 0x11b7, 0x10bb, 0x11eb, 0x1111, 0x1200, 0x1224, 0x1225, 0x1270, 0x11e6, 0x11e4,
        0x11e7, 0x1196, 0x1230, 0x11c4, 0x11d5, 0x11d6, 0x1248, 0x11fb, 0x11a7, 0x124b, 0x1186, 0x1184, 0x11df,
        0x1228, 0x11fc, 0x1119, 0x111b, 0x11ea, 0x11bf, 0x11dd, 0x1227,
    ];
    const OBLIVION_UNREAD: &[u16] = &[
        0x114e, 0x10d1, 0x10bb, 0x10d8, 0x111c, 0x10b1, 0x1165, 0x1156, 0x112a, 0x112b, 0x10b7, 0x1111, 0x1141,
    ];
    for (game, ids) in [(GameKind::Fallout3NV, FALLOUT_UNREAD), (GameKind::Oblivion, OBLIVION_UNREAD)] {
        let (world, ..) = world(game);
        let mut args = refs(&[OTHER, FACTION]);
        args.extend(nums(&[1.0, 1.0]));
        for &id in ids {
            assert_eq!(run(&world, id, &args, &ctx(Some(ACTOR))), Action::Declined, "{game:?} {id:#06x}");
        }
        assert_eq!(*world.try_resource::<ObScriptLedger>().unwrap(), ObScriptLedger::default(), "{game:?}: nothing stored");
    }
}

/// The performance hints (*SetSceneIsComplex* and its kin) change what a frame costs, never what it
/// computes: they run, and store nothing (#7309).
#[test]
fn the_performance_hints_run_and_store_nothing() {
    let (world, ..) = world(GameKind::Fallout3NV);
    for id in [0x1159, 0x115a, 0x115b, 0x115d] {
        assert!(is_done(&run(&world, id, &nums(&[1.0]), &ctx(None))), "{id:#06x}");
    }
    assert_eq!(*world.try_resource::<ObScriptLedger>().unwrap(), ObScriptLedger::default());
}

#[test]
fn reset_interior_expires_the_visit() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    assert!(is_done(&run(&world, 0x1127, &refs(&[0xAA]), &c)));
    let mut visits = world.try_resource_mut::<crate::obscript_state::CellVisits>().unwrap();
    assert!(visits.enter(0xAA, 1.0, 72.0), "the next entry finds the expired cell reset");
}

#[test]
fn video_and_exit_requests_are_raised_for_the_app() {
    let (world, ..) = world(GameKind::Fallout3NV);
    world.try_resource_mut::<TextArguments>().unwrap().0 = vec!["credits.bik".into()];
    // The VM's argument list leads with the string's own value (`decode_string_form`).
    run(&world, 0x1114, &nums(&[0.0]), &ctx(None));
    let request = |file: &str, interruptable, mute_audio, pause_music, letterbox| VideoRequest {
        file: file.into(),
        interruptable,
        mute_audio,
        pause_music,
        letterbox,
        new_game: false,
    };
    // No flags: the GECK's defaults (not interruptable; muted, music paused, letterboxed).
    assert_eq!(world.try_resource::<PendingVideos>().unwrap().0, vec![request("credits.bik", false, true, true, true)]);
    // VCG00's `PlayBink "FNVIntro.bik" 1 1 0 1`: interruptable, muted, the music left playing.
    world.try_resource_mut::<TextArguments>().unwrap().0 = vec!["FNVIntro.bik".into()];
    run(&world, 0x1114, &nums(&[0.0, 1.0, 1.0, 0.0, 1.0]), &ctx(None));
    assert_eq!(world.try_resource::<PendingVideos>().unwrap().0[1], request("FNVIntro.bik", true, true, false, true));
    run(&world, 0x11b5, &[], &ctx(None));
    assert!(world.try_resource::<ExitGameRequest>().unwrap().0);
}

#[test]
fn drop_removes_the_item_and_leaves_a_reference_at_the_actors_feet() {
    let (mut world, actor, ..) = world(GameKind::Oblivion);
    world.insert_resource(crate::quest_stages::QuestStageState::default());
    let c = ctx(Some(ACTOR));
    crate::obscript_cmd::run(&world, 0x1002, &[ObScriptValue::Ref(ITEM), ObScriptValue::Num(5.0)], &c);
    assert!(is_done(&run(&world, 0x1057, &[ObScriptValue::Ref(ITEM), ObScriptValue::Num(2.0)], &c)));
    let held = world.get::<Inventory>(actor).map_or(0, |i| i.count_of(ITEM));
    assert_eq!(held, 3, "two dropped of five");
    let created = world.try_resource::<crate::CreatedReferences>().unwrap();
    assert!(created.iter().any(|r| r.base == ITEM && r.at_reference == ACTOR));
}

/// `PayFine` / `PayFineThief` / `GoToJail` (0x107b / 0x107c / 0x107e) through the host: the player pays or
/// goes to jail, and a refusal is a decline that changes nothing.
#[test]
fn the_fine_and_jail_commands_run_through_the_host() {
    use byroredux_core::character::CrimeModel;
    use byroredux_core::ecs::components::{GlobalTransform, ItemStack};
    use crate::jail::{Jail, JailTable};
    use crate::PlayerMoveRequest;

    let (mut world, ..) = world(GameKind::Oblivion);
    let player = crate::papyrus_demo::PapyrusPlayerEntity::get(&world).unwrap();
    world.register::<GlobalTransform>();
    world.insert(player, GlobalTransform::new(Default::default(), Default::default(), 1.0));
    world.insert(player, Inventory { items: vec![ItemStack::new(crate::guards::CURRENCY_FORM, 100)] });
    world.insert_resource(CrimeModel::OBLIVION);
    world.insert_resource(PlayerMoveRequest::default());
    world.insert_resource(PendingSleep::default());
    world.insert_resource(crate::cell_kind::PlayerCellKind(Some(crate::cell_kind::CellKind::Exterior { worldspace: 7 })));
    world.insert_resource(JailTable::for_test(vec![Jail { cell_marker: 0xC1, exit_marker: 0xE1, exit_worldspace: 7, exit_position: [0.0; 3], evidence_chest: None }]));
    let c = ctx(None);
    run(&world, 0x1075, &nums(&[40.0]), &c);

    // Cannot pay 400: declined, nothing taken.
    run(&world, 0x1075, &nums(&[400.0]), &c);
    let refused = run(&world, 0x107c, &[], &c);
    assert!(matches!(refused, Action::Declined), "{refused:?}");
    assert_eq!(value(run(&world, 0x1074, &[], &c)), 400.0);
    run(&world, 0x1075, &nums(&[40.0]), &c);

    assert!(is_done(&run(&world, 0x107c, &[], &c)), "PayFineThief");
    assert_eq!(value(run(&world, 0x1074, &[], &c)), 0.0);
    assert_eq!(world.get::<Inventory>(player).unwrap().items[0].count, 60);

    run(&world, 0x1075, &nums(&[200.0]), &c);
    assert!(is_done(&run(&world, 0x107e, &[], &c)), "GoToJail");
    assert_eq!(world.resource::<PlayerMoveRequest>().0, Some(0xC1));
    assert_eq!(world.get::<Inventory>(player).unwrap().items[0].count, 60, "no gold for a sentence");
    assert!(matches!(run(&world, 0x107e, &[], &c), Action::Declined), "already serving");
}

/// The same opcodes are other commands on Fallout: the Oblivion arms must not take them.
#[test]
fn the_fine_and_jail_ids_belong_to_oblivion_alone() {
    let (world, ..) = world(GameKind::Fallout3NV);
    let c = ctx(None);
    for id in [0x107b, 0x107c, 0x107e] {
        assert!(
            !matches!(run(&world, id, &[], &c), Action::Done { .. }),
            "{id:#06x} must not run Oblivion's fine on Fallout"
        );
    }
}

/// `GetCrimeKnown <type> <criminal> <victim>` answers from the crime record: the caller knows of that
/// crime by that criminal against that victim, or does not.
#[test]
fn get_crime_known_reads_what_the_caller_knows() {
    use crate::crime_knowledge::{CrimeEntry, CrimeKnowledge};
    use byroredux_core::character::CrimeKind;
    let (mut world, ..) = world(GameKind::Oblivion);
    world.insert_resource(CrimeKnowledge::default());
    let c = ctx(Some(ACTOR));
    let ask = |world: &World, kind: f32| {
        run(world, 0x1077, &[ObScriptValue::Num(kind), ObScriptValue::Ref(0x14), ObScriptValue::Ref(OTHER)], &c)
    };
    assert_eq!(value(ask(&world, 4.0)), 0.0);
    world.resource_mut::<CrimeKnowledge>().record(CrimeEntry { knower: ACTOR, criminal: 0x14, kind: CrimeKind::Murder, victim: OTHER });
    assert_eq!(value(ask(&world, 4.0)), 1.0, "murder, as recorded");
    assert_eq!(value(ask(&world, 0.0)), 0.0, "not theft");
    assert!(matches!(ask(&world, 9.0), Action::Declined), "a crime type the engine does not carry");
    let stranger = ctx(Some(OTHER));
    assert_eq!(
        value(run(&world, 0x1077, &[ObScriptValue::Num(4.0), ObScriptValue::Ref(0x14), ObScriptValue::Ref(OTHER)], &stranger)),
        0.0,
        "someone else does not know it"
    );
}

/// #6287 — `is_incapacitated` (an activation path's question) and `collect_unconscious` (a per-frame
/// scan's) are one set seen two ways. Every engine- and script-side way to take an actor out of play,
/// and the states that must not, give the same answer from both.
#[test]
fn incapacity_scalar_and_bulk_forms_agree() {
    use crate::bleedout::Bleedout;
    use crate::player_control::{update_actor_control, AiSuspended};

    type Apply = fn(&mut World, EntityId);
    let cases: [(&str, Apply, bool); 8] = [
        ("conscious and free", |_, _| {}, false),
        ("unconscious", |w, a| assert!(update_actor_control(w, a, |s| s.unconscious = true)), true),
        ("bleeding out", |w, a| w.insert(a, Bleedout { remaining_secs: Some(20.0) }), true),
        ("knocked down or fleeing (AiSuspended)", |w, a| w.insert(a, AiSuspended), true),
        ("SetActorsAI 0", |w, _| w.resource_mut::<crate::obscript_ledger::ObScriptLedger>().set_value(0x118b, ACTOR, 0.0), true),
        ("SetActorsAI 1", |w, _| w.resource_mut::<crate::obscript_ledger::ObScriptLedger>().set_value(0x118b, ACTOR, 1.0), false),
        ("a ghost, which can still talk", |w, a| assert!(update_actor_control(w, a, |s| s.ghost = true)), false),
        ("restrained only", |w, a| assert!(update_actor_control(w, a, |s| s.restrained = true)), false),
    ];
    for (name, apply, incapacitated) in cases {
        let (mut world, actor, other, _) = world(GameKind::Fallout3NV);
        world.register::<crate::player_control::ActorControlState>();
        world.register::<crate::bleedout::Bleedout>();
        world.register::<AiSuspended>();
        world.init_resource::<crate::obscript_ledger::ObScriptLedger>();
        apply(&mut world, actor);
        let mut bulk = Vec::new();
        crate::collect_unconscious(&world, &mut bulk);
        assert_eq!(crate::is_incapacitated(&world, actor), incapacitated, "{name}: scalar");
        assert_eq!(bulk.contains(&actor), incapacitated, "{name}: bulk");
        assert!(!crate::is_incapacitated(&world, other) && !bulk.contains(&other), "{name}: the bystander is unaffected");
    }
}

/// #6221 — state the engine does not track declines (so the `unknown_commands` census counts it) instead of
/// answering a constant: no birthsign, no swing in progress, no tracked player action other than jumping.
#[test]
fn untracked_state_declines_instead_of_answering_a_constant() {
    let (oblivion, ..) = world(GameKind::Oblivion);
    let c = ctx(Some(ACTOR));
    assert_eq!(run(&oblivion, 0x10e0, &refs(&[0x0005_0001]), &c), Action::Declined, "GetIsPlayerBirthsign");
    let (mut fo, fo_actor, ..) = world_fo();
    // An armed actor: the old arm answered ATTACK (2) for every armed combatant.
    fo.insert(fo_actor, EquippedWeapon { inventory_index: byroredux_core::ecs::components::InventoryIndex(0), base_form_id: ITEM, damage: 1.0, reach: 0.0, speed: 1.0 });
    assert_eq!(run(&fo, 0x10db, &[], &c), Action::Declined, "GetAnimAction");
    for index in [1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 8.0, 9.0, 10.0] {
        assert_eq!(run(&fo, 0x1170, &nums(&[index]), &c), Action::Declined, "IsPlayerActionActive {index}");
    }
}

/// BIK-REQ-001 / PRD scenario 3 — a string-form command run from the console
/// (`obscript.cmd none 1114 t:FNVIntro.bik 1 1 0 1`) gets its text's value first,
/// as a script's does, so its flags land in their own slots.
#[test]
fn a_console_play_bink_keeps_its_flags_in_their_slots() {
    let (world, ..) = world(GameKind::Fallout3NV);
    crate::obscript_quests::run_console_command_with_text(
        &world,
        None,
        0x1114,
        Some("FNVIntro.bik"),
        &[ObScriptValue::Num(1.0), ObScriptValue::Num(1.0), ObScriptValue::Num(0.0), ObScriptValue::Num(1.0)],
    );
    crate::obscript_quests::run_console_command_with_text(&world, None, 0x1114, Some("Other.bik"), &[ObScriptValue::Num(0.0)]);
    let queued = world.resource::<PendingVideos>().0.clone();
    let flags: Vec<(&str, bool, bool, bool, bool)> =
        queued.iter().map(|r| (r.file.as_str(), r.interruptable, r.mute_audio, r.pause_music, r.letterbox)).collect();
    assert_eq!(flags, vec![("FNVIntro.bik", true, true, false, true), ("Other.bik", false, true, true, true)]);
}

/// #7050 — `AdvancePCSkill` / `ModPCSkill` (Oblivion, `0x10d4` / `0x110f`):
/// declined on a ruleset that does not level by skill use, and on a reference that is not the player; on
/// Oblivion's they raise the player's base skill by `Amount` ranks.
#[test]
fn the_pc_skill_commands_raise_the_players_skill_by_ranks() {
    use byroredux_core::character::{CharacterRuleset, LevelingModel};
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_plugin::esm::records::EsmIndex;

    let (mut world, _, _, player) = world(GameKind::Oblivion);
    let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(0)).unwrap();
    crate::install_actor_value_names(&mut world, &index);
    let blade = index.oblivion_actor_value(14, true).unwrap();
    world.insert(player, ActorValues::from_pairs([(blade, 5.0)]));
    world.insert_resource(crate::skills::SkillProgress::default());
    world.register::<byroredux_core::character::SkillUseLevel>();
    let c = ctx(None);
    let base = |world: &World| world.get::<ActorValues>(player).unwrap().get_base(blade).unwrap().base;

    // No skill-use ruleset: declined, nothing changed.
    assert!(matches!(run(&world, 0x110f, &nums(&[14.0, 2.0]), &c), Action::Declined));
    world.insert_resource(CharacterRuleset::new(LevelingModel::OBLIVION));
    assert!(matches!(run(&world, 0x110f, &nums(&[14.0, 2.0]), &ctx(Some(ACTOR))), Action::Declined));
    assert_eq!(base(&world), 5.0);

    assert!(is_done(&run(&world, 0x110f, &nums(&[14.0, 2.0]), &c)));
    assert_eq!(base(&world), 7.0, "Amount is ranks (V14)");
    assert!(is_done(&run(&world, 0x10d4, &nums(&[14.0, 1.0]), &c)));
    assert_eq!(base(&world), 8.0);
    // Not a number of ranks, or not an actor-value code.
    assert!(matches!(run(&world, 0x10d4, &nums(&[14.0, f32::NAN]), &c), Action::Declined));
    assert!(matches!(run(&world, 0x10d4, &nums(&[14.5, 1.0]), &c), Action::Declined));
    assert_eq!(base(&world), 8.0);

    // `AdvancePCLevel` (#7052) freezes the tallies as a pending level; `SetPCSleepHours` queues its hours on Oblivion too.
    assert!(is_done(&run(&world, 0x10d5, &[], &c)));
    assert_eq!(world.get::<byroredux_core::character::SkillUseLevel>(player).unwrap().pending.len(), 1);
    assert!(matches!(run(&world, 0x10d5, &[], &ctx(Some(ACTOR))), Action::Declined));
    world.insert_resource(PendingSleep::default());
    assert!(is_done(&run(&world, 0x10bd, &nums(&[8.0]), &c)));
    assert_eq!(world.resource::<PendingSleep>().0, 8.0);
}

/// #7348 — `SetClass` on the player also goes into the saved `CharacterIdentity` (`Background`, where the class is
/// read, is re-created with the actor and not saved): into the identity the player has, leaving its name, sex and race
/// alone; or a made one that overrides nothing (the sex already in effect, race 0 = no choice). Another actor's class
/// changes on its `Background` only.
#[test]
fn set_class_on_the_player_is_kept_in_the_saved_identity() {
    use byroredux_core::character::{Background, CharacterIdentity};
    let (mut world, actor, _other, player) = world(GameKind::Oblivion);
    world.register::<Background>();
    world.register::<CharacterIdentity>();
    world.insert(player, Background { race_form_id: 0x19, class_form_id: 0x11 });
    world.insert(actor, Background { race_form_id: 0x19, class_form_id: 0x11 });
    let class = |world: &World, entity| world.get::<Background>(entity).map(|background| background.class_form_id);

    // No identity yet: one is made, and it overrides nothing.
    assert!(is_done(&run(&world, 0x10f0, &[ObScriptValue::Ref(0x22)], &ctx(None))));
    assert_eq!(class(&world, player), Some(0x22), "the class readers see it now");
    let made = world.get::<CharacterIdentity>(player).map(|identity| identity.clone()).expect("the class is kept");
    assert_eq!(made, CharacterIdentity { name: String::new(), female: false, race_form_id: 0, class_form_id: 0x22 });

    // An identity the player has keeps what it chose.
    world.insert(player, CharacterIdentity { name: "A".into(), female: true, race_form_id: 0x42, class_form_id: 0 });
    assert!(is_done(&run(&world, 0x10f0, &[ObScriptValue::Ref(0x33)], &ctx(None))));
    let kept = world.get::<CharacterIdentity>(player).map(|identity| identity.clone()).unwrap();
    assert_eq!(kept, CharacterIdentity { name: "A".into(), female: true, race_form_id: 0x42, class_form_id: 0x33 });

    // Another actor's class is its own Background's business; it has no saved identity to keep it in.
    assert!(is_done(&run(&world, 0x10f0, &[ObScriptValue::Ref(0x44)], &ctx(Some(ACTOR)))));
    assert_eq!(class(&world, actor), Some(0x44));
    assert!(world.get::<CharacterIdentity>(actor).is_none());
    assert_eq!(class(&world, player), Some(0x33), "and the player's is untouched");
}


/// #7621 — the xNVSE and OBSE load-order queries compiled into a script are answered by the VM from the active
/// load order, each only under its own extender.
#[test]
fn the_vm_runs_the_extenders_load_order_queries() {
    use crate::obscript::{ObscriptDialect, ScriptExtender};
    use crate::obscript_quests::ObScriptCommandHost;
    use crate::obscript_vm::{ObScriptProgram, VmState};
    use byroredux_plugin::esm::records::ScriptRecord;
    use byroredux_sdk::content::{ContentCatalog, PluginInfo, PluginKind};

    let framed = |opcode: u16, payload: &[u8]| {
        let mut bytes = opcode.to_le_bytes().to_vec();
        bytes.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        bytes.extend_from_slice(payload);
        bytes
    };
    // `set <local> to <cmd> ["<plugin>"]` in a GameMode block, run once; the local's value and the declines.
    let ask = |game: GameKind, dialect: Option<ObscriptDialect>, cmd: u16, plugin: Option<&str>| {
        let mut arguments = Vec::new();
        if let Some(plugin) = plugin {
            arguments.extend_from_slice(&1u16.to_le_bytes());
            arguments.extend_from_slice(&(plugin.len() as u16).to_le_bytes());
            arguments.extend_from_slice(plugin.as_bytes());
        }
        let mut expression = vec![b' ', b'X'];
        expression.extend_from_slice(&cmd.to_le_bytes());
        expression.extend_from_slice(&(arguments.len() as u16).to_le_bytes());
        expression.extend_from_slice(&arguments);
        let mut assignment = vec![b's', 1, 0];
        assignment.extend_from_slice(&(expression.len() as u16).to_le_bytes());
        assignment.extend_from_slice(&expression);
        let mut compiled = framed(crate::obscript::opcode::BEGIN, &[0; 6]);
        compiled.extend(framed(crate::obscript::opcode::SET_TO, &assignment));
        compiled.extend(framed(crate::obscript::opcode::END, &[]));
        let script = ScriptRecord { compiled, ..Default::default() };

        let mut world = World::new();
        crate::register(&mut world);
        world.insert_resource(crate::ScriptGame(game));
        world.insert_resource(ScriptExtender(dialect));
        let plugins = [("Base.esm", 1), ("Companion Pack.esp", 2)]
            .map(|(name, source)| PluginInfo::new(name, [source; 16], PluginKind::Regular).unwrap());
        let catalog = std::sync::Arc::new(ContentCatalog::new(plugins.to_vec()).unwrap());
        crate::set_legacy_obscript_content_catalog(&world, catalog.clone());
        // Build virtual legacy index for the test (LMC-ID-005).
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        crate::set_legacy_obscript_virtual_legacy_index(&world, virtual_index);

        let program = ObScriptProgram::new(&script);
        let block = program.blocks().unwrap()[0];
        let mut state = VmState::default();
        state.locals.insert(1, -1.0);
        let mut host = ObScriptCommandHost::new(&world, 0x14, None, 0.0, &script);
        program.run_at(&block, &mut state, &mut host);
        (state.locals[&1], host.declined.get())
    };
    let nv = |cmd, plugin| ask(GameKind::Fallout3NV, Some(ObscriptDialect::Xnvse), cmd, plugin);
    let obse = |cmd, plugin| ask(GameKind::Oblivion, Some(ObscriptDialect::Obse), cmd, plugin);

    assert_eq!(nv(0x14ae, Some("companion pack.ESP")), (1.0, 0));
    assert_eq!(nv(0x14ae, Some("Missing.esp")), (0.0, 0));
    assert_eq!(nv(0x14af, Some("Companion Pack.esp")), (1.0, 0));
    assert_eq!(nv(0x14af, Some("Missing.esp")), (255.0, 0));
    assert_eq!(nv(0x14b0, None), (2.0, 0));
    assert_eq!(obse(0x1651, Some("Companion Pack.esp")), (1.0, 0));
    assert_eq!(obse(0x165e, Some("Companion Pack.esp")), (1.0, 0));
    // Fallout 3 shares the game kind and has no xNVSE; `GetNthModName` answers text, which the VM cannot hold.
    assert!(ask(GameKind::Fallout3NV, None, 0x14ae, Some("Base.esm")).1 > 0);
    assert!(ask(GameKind::Fallout3NV, None, 0x14b0, None).1 > 0);
    assert!(nv(0x1586, None).1 > 0);
}
