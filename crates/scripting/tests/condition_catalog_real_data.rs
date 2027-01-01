//! #6251 — how much of FalloutNV.esm's dialogue the fail-closed condition
//! gates decline: an INFO, or a quest's dialogue conditions, naming a function
//! [`is_modeled`] rejects is never offered, and an objective target's marker
//! never shows. The counts are pinned exactly, so a
//! catalog that grows moves them down on purpose and one that narrows shows up.
//!
//! **Opt-in / `#[ignore]`d** — needs FalloutNV.esm (and Fallout3.esm, Oblivion.esm,
//! Skyrim.esm for their legs) on disk:
//! ```bash
//! cargo test -p byroredux-scripting --test condition_catalog_real_data -- --ignored
//! ```
//! Skips gracefully (passing) when the game data isn't present.

use std::path::PathBuf;

use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::condition::Condition;
use byroredux_plugin::esm::records::EsmIndex;
use byroredux_plugin::esm::test_paths;
use byroredux_scripting::condition::is_modeled;

mod common;

fn fnv_index() -> Option<EsmIndex> {
    let dir = std::env::var(test_paths::FNV_ENV).unwrap_or_else(|_| test_paths::FNV_DEFAULT.into());
    let bytes = std::fs::read(PathBuf::from(dir).join("FalloutNV.esm")).ok()?;
    byroredux_plugin::esm::parse_esm(&bytes).ok()
}

#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn fnv_dialogue_declined_by_unmodeled_conditions() {
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        eprintln!("SKIP: FalloutNV.esm not found");
        return;
    };
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    let declines = |conditions: &[Condition]| conditions.iter().any(|c| !is_modeled(&world, c));

    let infos: Vec<_> = index.dialogues.values().flat_map(|dial| dial.infos.iter()).collect();
    let declined_infos = infos.iter().filter(|info| declines(&info.conditions)).count();
    let declined_quests = index.quests.values().filter(|quest| declines(&quest.dialogue_conditions)).count();
    let targets: Vec<_> = index
        .quests
        .values()
        .flat_map(|quest| quest.objectives.iter().flat_map(|objective| objective.targets.iter()))
        .filter(|target| !target.conditions.is_empty())
        .collect();
    let declined_targets = targets.iter().filter(|target| declines(&target.conditions)).count();
    eprintln!(
        "declined INFOs {declined_infos} of {}, quests {declined_quests}, objective targets {declined_targets} of {} conditioned",
        infos.len(),
        targets.len()
    );

    // Before #6251: 5,968 INFOs, 2,305 of them only by functions the ObScript
    // VM already answered (GetItemCount, GetObjectiveCompleted/Displayed,
    // GetQuestCompleted, GetDeadCount, GetPCIsSex, IsInCombat,
    // GetHealthPercentage, GetIsCreature), leaving 3,662 — mostly GetIsVoiceType
    // (427) and GetScriptVariable (53). #5750 catalogued GetIsVoiceType (FO3/FNV
    // 427, Skyrim/FO4 426), which took 2,673 of those with it: what is left is
    // GetScriptVariable (53) and the like.
    //
    // #6460 then catalogued the ten script getters still missing (IsChild 365,
    // GetTalkedToPC 50, GetHasNote 382, IsInList 372, GetLocked 5, GetCurrentTime 18,
    // GetInSameCell 32, GetBaseActorValue 277, GetDestructionStage 471,
    // GetMapMarkerVisible 492), bridged to the VM's own bodies: 989 -> 650. #6558 bridged nine
    // more (GetIsCurrentPackage 161, IsInInterior 300, HasMagicEffect 214, GetSitting 159,
    // GetDetected 45, IsKiller 409, IsWeaponOut 101, GetRestrained 244, IsSneaking 286): 650 -> 641.
    // #6545 bridged four more (GetCurrentAIPackage 110, GetIsReference 136, IsOwner 278,
    // GetHitLocation 391): 641 -> 613. GetFriendHit 288 (9) and GetFactionRelation 450 (6) stay
    // declined: all their authored conditions carry a zero target the bodies cannot read.
    // b73899734 (Refs #6657) bridged three more (GetSleeping 49, GetUnconscious 242,
    // GetIsCreatureType 438): 613 -> 609 (#7357). #8139 catalogued IsWeaponInList (399): 609 -> 605.
    // #8130 needs a loaded reference for GetScriptVariable. This census spawns none.
    assert_eq!(declined_infos, 605, "declined FNV INFOs moved");
    // Four quests were declined whole by IsChild (GenericAdultCombat, GenericKids),
    // IsInList (Followers) and GetTalkedToPC (DialogueCrimeKarma) until #6460.
    assert_eq!(declined_quests, 0, "declined FNV quest dialogue gates moved");
    // Objective targets (`QSTA`): 284 of the 772 conditioned ones were declined,
    // 198 only by catalogued-since getters (GetDisabled ×94 among them). What
    // is left is PlayerInRegion (612), GetInCellParam (230) and the like (#6460 took
    // GetDestructionStage 471 and GetMapMarkerVisible 492: 86 -> 70; #6558's nine: 70 -> 69;
    // b73899734's three: 69 -> 68, #7357).
    assert_eq!(targets.len(), 772, "conditioned FNV objective targets moved");
    assert_eq!(declined_targets, 68, "declined FNV objective targets moved");
}

#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn fnv_target_practice_checks_the_triggers_being_used_local() {
    use byroredux_core::ecs::components::FormIdComponent;
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_scripting::condition::{evaluate_condition, ConditionContext};
    use byroredux_scripting::obscript_objects::{attach_object_script, install_object_scripts};
    use byroredux_scripting::ScriptVariables;

    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        return;
    };
    let conditions = &index.packages[&0x000D_76E3].conditions; // HVInitiateTargetPractice
    let gate = conditions.iter().find(|c| c.function_index == 53).unwrap();
    assert_eq!((gate.param_1, gate.param_2), (0x000E_2FB8, 3));
    let (_, placed) = index.cells.locate_refr(gate.param_1).unwrap();
    let script_id = index.activators[&placed.base_form_id].script_form_id;
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
    install_object_scripts(&mut world, &index.scripts);
    let mut pool = FormIdPool::new();
    let id = pool.intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(gate.param_1) });
    world.insert_resource(pool);
    let trigger = world.spawn();
    world.insert(trigger, FormIdComponent(id));
    assert!(attach_object_script(&mut world, trigger, script_id));
    assert!(conditions.iter().all(|c| is_modeled(&world, c)));
    // The other condition rolls GetRandomPercent. Check the variable gate independently.
    let ctx = ConditionContext::for_subject(world.spawn());
    assert!(evaluate_condition(gate, &world, &ctx));
    world.query_mut::<ScriptVariables>().unwrap().get_mut(trigger).unwrap().set_by_name("BeingUsed", 1.0);
    assert!(!evaluate_condition(gate, &world, &ctx));
}

fn fo3_index() -> Option<EsmIndex> {
    let dir = std::env::var(test_paths::FO3_ENV).unwrap_or_else(|_| test_paths::FO3_DEFAULT.into());
    let bytes = std::fs::read(PathBuf::from(dir).join("Fallout3.esm")).ok()?;
    byroredux_plugin::esm::parse_esm(&bytes).ok()
}

/// #6460 — the FO3 leg: before the script getters were catalogued, `IsInList` (372) and
/// `GetTalkedToPC` (50) alone declined 21 FO3 quests whole — 5,377 of 22,327 INFOs (24 %). Now no quest
/// is declined whole and 1,777 INFOs (8 %) were, by the functions still uncatalogued. #6558 bridged
/// nine more getters the VM answers — `GetIsCurrentPackage` (161), the gate on package-context barks,
/// led them — and 1,202 (5 %) were left, led by `GetScriptVariable` (53). The rows catalogued
/// after that fire on FO3 too (a row's `Games` decides, not the commit that added it): #6545's
/// `GetCurrentAIPackage` (110), `GetIsReference` (136), `IsOwner` (278) and `GetHitLocation` (391),
/// then b73899734's `GetSleeping` (49), `GetUnconscious` (242) and `GetIsCreatureType` (438).
/// Neither commit re-pinned this leg, so it sat red at 1,152 (#7357). `955e9676e` then catalogued
/// `GetOffersServicesNow` (255), which 145 `Fallout3.esm` INFOs carry and `FalloutNV.esm` none, and did
/// not re-pin it either: 1,009 (#7879). #8139 catalogued `IsWeaponInList` (399): 1,009 -> 1,002.
/// A new catalog row moves this number whenever its `Games` include FO3; re-run this leg with the change.
#[test]
#[ignore = "needs Fallout3.esm on disk"]
fn fo3_dialogue_declined_by_unmodeled_conditions() {
    let Some(index) = fo3_index() else {
        common::require_or_skip("Fallout3.esm", &"fo3_index()");
        eprintln!("SKIP: Fallout3.esm not found");
        return;
    };
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    let declines = |conditions: &[Condition]| conditions.iter().any(|c| !is_modeled(&world, c));
    let infos: Vec<_> = index.dialogues.values().flat_map(|dial| dial.infos.iter()).collect();
    let declined_infos = infos.iter().filter(|info| declines(&info.conditions)).count();
    let declined_quests = index.quests.values().filter(|quest| declines(&quest.dialogue_conditions)).count();
    eprintln!("FO3 declined INFOs {declined_infos} of {}, quests {declined_quests}", infos.len());
    assert_eq!(declined_infos, 1002, "declined FO3 INFOs moved");
    assert_eq!(declined_quests, 0, "declined FO3 quest dialogue gates moved");
}

fn oblivion_index() -> Option<EsmIndex> {
    let dir = std::env::var(test_paths::OBLIVION_ENV).unwrap_or_else(|_| test_paths::OBLIVION_DEFAULT.into());
    let bytes = std::fs::read(PathBuf::from(dir).join("Oblivion.esm")).ok()?;
    byroredux_plugin::esm::parse_esm(&bytes).ok()
}

/// #6554 — the Oblivion leg: four of the #6460 getters (`GetTalkedToPC` 50, `GetCurrentTime` 18,
/// `GetInSameCell` 32, `GetLocked` 5) are the same function at the same index on Oblivion, but were
/// bridged for FO3 / FNV only, so INFOs gated on them alone — the first-meeting `GREETING` lines
/// (`GetTalkedToPC == 0`) above all — were never selectable.
#[test]
#[ignore = "needs Oblivion.esm on disk"]
fn oblivion_dialogue_declined_by_unmodeled_conditions() {
    let Some(index) = oblivion_index() else {
        common::require_or_skip("Oblivion.esm", &"oblivion_index()");
        eprintln!("SKIP: Oblivion.esm not found");
        return;
    };
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Oblivion));
    let declines = |conditions: &[Condition]| conditions.iter().any(|c| !is_modeled(&world, c));
    let infos: Vec<_> = index.dialogues.values().flat_map(|dial| dial.infos.iter()).collect();
    let declined_infos = infos.iter().filter(|info| declines(&info.conditions)).count();
    let greetings: Vec<_> = index
        .dialogues
        .values()
        .filter(|dial| dial.editor_id.eq_ignore_ascii_case("GREETING"))
        .flat_map(|dial| dial.infos.iter())
        .collect();
    let declined_greetings = greetings.iter().filter(|info| declines(&info.conditions)).count();
    eprintln!(
        "Oblivion declined INFOs {declined_infos} of {}, GREETING {declined_greetings} of {}",
        infos.len(),
        greetings.len()
    );
    assert_eq!(infos.len(), 19_278, "Oblivion's INFO count moved");
    // 3,172 before #6554; 533 of those were declined only by the four getters. What is left is led
    // by GetDisposition (76) and GetScriptVariable (53). Bridging IsSneaking (286) there: 2,639 -> 2,637.
    assert_eq!(declined_infos, 2_637, "declined Oblivion INFOs moved");
    // Every Oblivion activation opens through GREETING (#5367): 941 of its INFOs were declined.
    assert_eq!(greetings.len(), 3_743, "Oblivion's GREETING INFO count moved");
    assert_eq!(declined_greetings, 449, "declined Oblivion GREETING INFOs moved");
}

/// Oblivion `HasMagicEffect` (214), which xEdit authors with an `MGEF` FormID parameter
/// (`wbFormIDCkNoReach('Magic Effect', [MGEF])`) while a spell names its effects by 4-character code. No vanilla
/// Oblivion record tests 214 (the master and its DLC plugins were scanned), so this follows a real spell's effect
/// through `cast_effect` to the condition: the active effect stores the resolved `MGEF` FormID, the form a 214
/// condition names, and the condition reads true while the actor carries it.
#[test]
#[ignore = "needs Oblivion.esm on disk"]
fn oblivion_has_magic_effect_condition_sees_a_spells_effect() {
    use byroredux_plugin::esm::records::condition::{ComparisonOp, ConditionValue};
    use byroredux_scripting::condition::{evaluate_condition, ConditionContext};
    use byroredux_scripting::magic_effects::{cast_effect, ActiveEffect, ActiveMagicEffects};
    let Some(index) = oblivion_index() else {
        common::require_or_skip("Oblivion.esm", &"oblivion_index()");
        eprintln!("SKIP: Oblivion.esm not found");
        return;
    };
    let item = index
        .spells
        .values()
        .flat_map(|spell| spell.effects.iter())
        .find(|item| index.resolve_magic_effect(item.effect_form_id).is_some())
        .expect("a vanilla spell has an effect whose code resolves");
    let mgef = cast_effect(&index, item).mgef;
    assert!(
        index.magic_effects.contains_key(&mgef),
        "the active effect stores the MGEF FormID, not the 4-character code {:?}",
        item.effect_form_id.to_le_bytes()
    );

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Oblivion));
    let actor = world.spawn();
    let condition = Condition {
        function_index: 214,
        comparator: ComparisonOp::Eq,
        comparand: ConditionValue::Literal(1.0),
        param_1: mgef,
        ..Condition::default()
    };
    let ctx = ConditionContext::for_subject(actor);
    assert!(is_modeled(&world, &condition), "214 is answered on Oblivion");
    assert!(!evaluate_condition(&condition, &world, &ctx), "no effect on the actor");
    world.insert(
        actor,
        ActiveMagicEffects(vec![ActiveEffect {
            source: 0,
            mgef,
            caster: 0,
            script: 0,
            duration: 60.0,
            indefinite: false,
            elapsed: 0.0,
            started: true,
            ending: false,
            value: None,
            ticks: 0,
            locals: Vec::new(),
            ref_locals: Vec::new(),
            suspended: false,
            effect_index: 0,
        }]),
    );
    assert!(evaluate_condition(&condition, &world, &ctx), "the spell's effect is on the actor");
}

fn skyrim_index() -> Option<EsmIndex> {
    let dir = std::env::var(test_paths::SKYRIM_SE_ENV)
        .unwrap_or_else(|_| test_paths::SKYRIM_SE_DEFAULT.into());
    let bytes = std::fs::read(PathBuf::from(dir).join("Skyrim.esm")).ok()?;
    byroredux_plugin::esm::parse_esm(&bytes).ok()
}

/// #5750 — Skyrim's generic Hello greeting (`DialogueGenericHello`, 60 INFOs,
/// 57 gated on `GetIsVoiceType`) must select by the speaker's voice type.
/// Before `GetIsVoiceType` (426) and `IsCommandedActor` (700) were catalogued
/// every gated INFO read 0.0, so all 5,118 non-creature bases shared the three
/// unconditioned lines — and the quest-level gate (`DialogueGeneric`: voice type
/// and `IsCommandedActor`) was unmodeled, which the fail-closed rule turns into
/// declining the whole quest.
///
/// Compares the *eligible sets* of two speakers with different voice types, not
/// one winner: the Hello INFOs are Random-flagged, so a pick is a draw from the
/// set.
#[test]
#[ignore = "needs Skyrim.esm on disk"]
fn skyrim_hello_greeting_selects_by_voice_type() {
    use byroredux_core::ecs::EntityId;
    use byroredux_scripting::condition::{evaluate, ConditionContext};

    let Some(index) = skyrim_index() else {
        common::require_or_skip("Skyrim.esm", &"skyrim_index()");
        eprintln!("SKIP: Skyrim.esm not found");
        return;
    };
    let hello = index.dialogues.get(&0x0001_42B5).expect("DialogueGenericHello");
    assert_eq!(hello.infos.len(), 60, "the Hello topic's INFO count moved");
    let quest = index.quests.get(&hello.quest_refs[0]).expect("owner quest DialogueGeneric");

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Skyrim));
    byroredux_scripting::install_actor_base_traits(&mut world, &index);
    byroredux_scripting::install_form_lists(&mut world, &index);

    // One base per voice type, taken from the data: the first non-creature NPC_
    // (lowest FormID) authoring each of two voice types the topic gates on.
    let voice_of = |edid: &str| {
        index
            .voice_types
            .iter()
            .find(|(_, record)| record.editor_id == edid)
            .map(|(&form, _)| form)
            .unwrap_or_else(|| panic!("VTYP {edid} missing"))
    };
    let base_with_voice = |voice: u32| {
        index
            .npcs
            .iter()
            .filter(|(_, npc)| npc.voice_form_id == voice && npc.creature_stats.is_none())
            .map(|(&form, _)| form)
            .min()
            .unwrap_or_else(|| panic!("no NPC_ authors voice {voice:08X}"))
    };
    let (nord_f, orc_m) = (voice_of("FemaleNord"), voice_of("MaleOrc"));
    let speaker = |world: &mut World, base_form_id: u32| -> EntityId {
        let entity = world.spawn();
        world.insert(
            entity,
            byroredux_scripting::scene::SceneAliasCandidate { base_form_id, ..Default::default() },
        );
        entity
    };
    let nord = speaker(&mut world, base_with_voice(nord_f));
    let orc = speaker(&mut world, base_with_voice(orc_m));

    let eligible = |who: EntityId| -> std::collections::BTreeSet<u32> {
        let ctx = ConditionContext::for_subject(who);
        // The quest-level gate first, fail-closed exactly as `select_info` reads it.
        assert!(
            quest.dialogue_conditions.iter().all(|c| is_modeled(&world, c)),
            "DialogueGeneric's quest gate has an unmodeled term: {:?}",
            quest
                .dialogue_conditions
                .iter()
                .filter(|c| !is_modeled(&world, c))
                .map(|c| c.function_index)
                .collect::<Vec<_>>()
        );
        assert!(
            evaluate(&quest.dialogue_conditions, &world, &ctx),
            "the generic quest's gate must pass for a plain NPC speaker"
        );
        hello
            .infos
            .iter()
            .filter(|info| {
                info.conditions.iter().all(|c| is_modeled(&world, c))
                    && evaluate(&info.conditions, &world, &ctx)
            })
            .map(|info| info.form_id)
            .collect()
    };
    let (nord_set, orc_set) = (eligible(nord), eligible(orc));
    eprintln!("Hello eligible: FemaleNord {nord_set:08x?} MaleOrc {orc_set:08x?}");

    let unconditioned: std::collections::BTreeSet<u32> = hello
        .infos
        .iter()
        .filter(|info| info.conditions.is_empty())
        .map(|info| info.form_id)
        .collect();
    assert_eq!(unconditioned.len(), 3, "the three voice-agnostic lines moved");
    assert_ne!(nord_set, orc_set, "two voice types must not share one Hello pool");
    for (name, set) in [("FemaleNord", &nord_set), ("MaleOrc", &orc_set)] {
        assert!(
            set.difference(&unconditioned).next().is_some(),
            "{name}: every eligible Hello line is one of the three voice-agnostic INFOs — \
             the voice-gated lines are still unreachable"
        );
    }
}
