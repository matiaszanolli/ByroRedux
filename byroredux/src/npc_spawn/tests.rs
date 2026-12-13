//! Tests for NPC spawning.
//!
//! Moved out of `npc_spawn.rs` under #2198 alongside the `ai_package`
//! extraction: the dispatcher split alone left the file at 2504 LOC, still
//! over the 2000 threshold, because 656 of those lines were this module.
//! Sibling-file tests are the convention elsewhere in the tree
//! (`asset_provider/tests.rs`, `bsa/archive/tests.rs`,
//! `papyrus_demo/quest_advance/tests.rs`). Bodies are unchanged.

use super::*;
use byroredux_core::ecs::components::{
    collision::CollisionShape, ActorValues, ActorVitals, Children, Dead, EscortBehavior,
    FollowBehavior, GlobalTransform, GuardBehavior, MotionType, Parent, PatrolBehavior,
    RigidBodyData, SandboxBehavior, Transform, TravelBehavior, WanderBehavior,
};

/// OAV-POP-007 (#7010) — on an Oblivion index `build_character_ruleset` returns `Some`, and the TES pool
/// regeneration lanes resolve Fatigue and Magicka (and the Willpower and `StuntedMagicka` inputs) to the
/// installed records. The reference loader installs both beside each other when a cell loads.
#[test]
fn an_oblivion_index_builds_the_ruleset_and_the_fatigue_and_magicka_regen_lanes() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::reader::GlobalSlot;
    let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: CharacterRulesProfile::OBLIVION, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(2)).unwrap();
    assert!(build_character_ruleset(&index).is_some(), "the built Oblivion ruleset resolves on the installed roster");
    let regen = index
        .character_rules
        .build_tes_pool_regen(|name| index.actor_value_form_id(name), |name| index.game_setting_float(name))
        .expect("an Oblivion profile has TES regeneration lanes");
    assert_eq!(regen.fatigue_avif, index.actor_value_form_id("Fatigue"));
    assert_eq!(regen.magicka_avif, index.actor_value_form_id("Magicka"));
    assert_eq!(regen.willpower_avif, index.actor_value_form_id("Willpower"));
    assert_eq!(regen.stunted_magicka_avif, index.actor_value_form_id("StuntedMagicka"));
    assert!(regen.fatigue_avif.is_some() && regen.magicka_avif.is_some());
    assert!(regen.action_points.is_none(), "Action Points are the Fallout lane");
    // #7197 — the lanes carry their rates, and the Fatigue term reads the installed Endurance.
    let rates = regen.tes_rates.expect("the TES lanes carry their rates");
    assert_eq!(rates.endurance_avif, index.actor_value_form_id("Endurance"));
    // The install itself: the reference loader builds both resources behind the same `is_none()` guards, and hands
    // the regen builder the load order's settings (#7197).
    let loader = include_str!("../cell_loader/references/mod.rs");
    assert!(loader.contains("build_character_ruleset(record_index)") && loader.contains("build_tes_pool_regen(|name|"));
    assert!(loader.contains("|name| record_index.game_setting_float(name))"), "the regen rates read the load order's settings");
    // A non-Oblivion profile carries no TES lanes.
    assert!(CharacterRulesProfile::FALLOUT_NEW_VEGAS.build_tes_pool_regen(|_| None, |_| None).is_none());
}

#[test]
fn oblivion_offset_creature_uses_the_live_player_level_for_stats_and_level() {
    use byroredux_core::character::{CharacterLevel, CharacterRulesProfile};
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_plugin::esm::records::actor::{OblivionActorPools, OblivionCreatureStats};
    let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: CharacterRulesProfile::OBLIVION, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(2)).unwrap();
    let creature = NpcRecord { is_creature: true, acbs_flags: 0x80, level: 2, calc_min: 1,
        oblivion_pools: Some(OblivionActorPools { magicka: 8, fatigue: 9, calc_max: 20 }),
        oblivion_creature_stats: Some(OblivionCreatureStats { creature_type: 0, combat: 30, magic: 20, stealth: 10, soul: 0, health: 30, damage: 7, attributes: [40; 8] }),
        ..Default::default() };
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<ActorVitals>();
    world.register::<CharacterLevel>();
    world.register::<byroredux_core::character::Background>();
    let player = world.spawn();
    world.insert(player, CharacterLevel { level: 8, xp: 0 });
    world.insert_resource(crate::components::PlayerEntity(Some(player)));
    let actor = world.spawn();
    let resolved = ResolvedNpc::resolve(&creature, &index);
    stamp_actor_values(&mut world, actor, &resolved, &index);
    stamp_character_components(&mut world, actor, &resolved, &index);
    assert_eq!(world.get::<CharacterLevel>(actor).unwrap().level, 10);
    let values = world.get::<ActorValues>(actor).unwrap();
    assert_eq!(values.current(index.actor_value_form_id("Health").unwrap()), 300.0);
    assert_eq!(values.current(index.actor_value_form_id("Magicka").unwrap()), 80.0);
    assert_eq!(values.current(index.actor_value_form_id("Fatigue").unwrap()), 90.0);
    let marksman = index.actor_value_form_id("Marksman").unwrap();
    let blade = index.actor_value_form_id("Blade").unwrap();
    assert_eq!(values.current(marksman), 30.0);
    assert_eq!(values.get_base(marksman).unwrap().base, 10.0);
    drop(values);
    assert_eq!(byroredux_scripting::condition::actor_value_view(&world, actor, marksman, byroredux_scripting::condition::ActorValueView::Current), 30.0);
    assert_eq!(byroredux_scripting::condition::actor_value_view(&world, actor, marksman, byroredux_scripting::condition::ActorValueView::Base), 10.0);
    world.get_mut::<ActorValues>(actor).unwrap().mod_permanent(blade, 5.0);
    assert_eq!(world.get::<ActorValues>(actor).unwrap().current(marksman), 35.0);
}

/// #7824 — a script that damaged an actor's values while it was still disabled wrote them onto a bare root; the
/// build of the enabled actor stamps the authored values and keeps the script's layers on top.
#[test]
fn a_script_write_made_while_the_actor_was_disabled_survives_its_value_stamp() {
    use byroredux_core::character::{CharacterLevel, CharacterRulesProfile};
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_plugin::esm::records::actor::{OblivionActorPools, OblivionCreatureStats};
    let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: CharacterRulesProfile::OBLIVION, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(2)).unwrap();
    let creature = NpcRecord { is_creature: true, acbs_flags: 0x80, level: 2, calc_min: 1,
        oblivion_pools: Some(OblivionActorPools { magicka: 8, fatigue: 9, calc_max: 20 }),
        oblivion_creature_stats: Some(OblivionCreatureStats { creature_type: 0, combat: 30, magic: 20, stealth: 10, soul: 0, health: 30, damage: 7, attributes: [40; 8] }),
        ..Default::default() };
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<ActorVitals>();
    world.register::<CharacterLevel>();
    let player = world.spawn();
    world.insert(player, CharacterLevel { level: 8, xp: 0 });
    world.insert_resource(crate::components::PlayerEntity(Some(player)));
    let health = index.actor_value_form_id("Health").unwrap();
    let magicka = index.actor_value_form_id("Magicka").unwrap();
    let resolved = ResolvedNpc::resolve(&creature, &index);

    let build = |world: &mut World, scripted: Option<ActorValues>| {
        let actor = world.spawn();
        if let Some(scripted) = scripted {
            world.insert(actor, scripted);
        }
        stamp_actor_values(world, actor, &resolved, &index);
        actor
    };
    // The control: the authored values alone.
    let plain = build(&mut world, None);
    assert_eq!(world.get::<ActorValues>(plain).unwrap().current(health), 300.0);

    let mut scripted = ActorValues::new();
    scripted.apply_damage(health, 40.0);
    scripted.set_base(magicka, 55.0);
    let enabled = build(&mut world, Some(scripted));
    let values = world.get::<ActorValues>(enabled).unwrap();
    assert_eq!(values.get(health).unwrap().base, 300.0, "the authored base is still under the damage");
    assert_eq!(values.current(health), 260.0, "the script's damage");
    assert_eq!(values.current(magicka), 55.0, "a base the script set wins over the authored 80");
}

#[test]
fn oblivion_stamps_every_stored_and_knight_actor_value() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::{reader::GlobalSlot, records::actor::{ClassRecord, GenderedAttributes, OblivionActorPools, OblivionNpcStats, RaceAttributes, RaceRecord}};
    let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: CharacterRulesProfile::OBLIVION, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
    let attrs = GenderedAttributes { strength: 40, intelligence: 40, willpower: 40, agility: 40, speed: 40, endurance: 40, personality: 40, luck: 40 };
    index.races.insert(1, RaceRecord { base_attributes: Some(RaceAttributes { male: attrs.clone(), female: attrs }), ..Default::default() });
    // UESP NPCs §Attributes: Knight gains 3 Strength, 2.2 Endurance,
    // 0.6 in the other variable attributes, and no Personality or Luck.
    index.classes.insert(2, ClassRecord { primary_attributes: Some((0, 6)), specialization: Some(0), major_skills: vec![14, 15, 16, 17, 18, 23, 32], ..Default::default() });
    let mut npc = NpcRecord { form_id: 0x100, race_form_id: 1, class_form_id: 2, level: 1,
        oblivion_npc_stats: Some(OblivionNpcStats { skills: [17; 21], health: 123, attributes: [40; 8] }),
        oblivion_pools: Some(OblivionActorPools { magicka: 55, fatigue: 77, calc_max: 0 }),
        oblivion_ai_values: Some([20, 30, 40, 50]), ..Default::default() };
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<ActorVitals>();
    let check = |world: &mut World, npc: &NpcRecord, expected: &[f32; 33]| {
        let actor = world.spawn();
        let resolved = ResolvedNpc::resolve(npc, &index);
        stamp_actor_values(world, actor, &resolved, &index);
        let values = world.get::<ActorValues>(actor).unwrap();
        for (code, &expected) in expected.iter().enumerate() {
            let key = index.oblivion_actor_value(code as u32, false).unwrap();
            assert_eq!(values.current(key), expected, "value index {code} at level {}", npc.level);
        }
    };
    check(&mut world, &npc, &[
        40., 40., 40., 40., 40., 40., 40., 40., 123., 55., 77., 200.,
        17., 17., 17., 17., 17., 17., 17., 17., 17., 17., 17., 17., 17., 17.,
        17., 17., 17., 17., 17., 17., 17.,
    ]);
    npc.acbs_flags = 0x10;
    check(&mut world, &npc, &[
        45., 40., 40., 40., 40., 40., 40., 40., 16., 100., 165., 225.,
        10., 10., 30., 30., 30., 30., 30., 5., 5., 5., 5., 25., 5., 5.,
        5., 5., 5., 5., 5., 5., 25.,
    ]);
    npc.level = 6;
    check(&mut world, &npc, &[
        60., 43., 43., 43., 43., 51., 40., 40., 80., 107., 197., 300.,
        13., 13., 38., 38., 38., 38., 38., 6., 6., 6., 6., 30., 6., 6.,
        6., 6., 6., 6., 6., 6., 30.,
    ]);
}

#[test]
fn oblivion_ability_changes_getav_on_the_spawned_actor() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_core::ecs::components::FormIdComponent;
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_plugin::esm::{reader::{GlobalSlot, SubRecord}, records::{ActorValueRef, MagicEffectItem, SpelRecord, SpellType, MGEF_FLAG_RECOVER}};
    use byroredux_plugin::esm::records::actor::{OblivionActorPools, OblivionNpcStats};
    use byroredux_scripting::obscript_vm::ObScriptValue;
    let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: CharacterRulesProfile::OBLIVION, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
    let mut effect_data = vec![0u8; 36];
    effect_data[..4].copy_from_slice(&(MGEF_FLAG_RECOVER | (1 << 19)).to_le_bytes());
    let effect = byroredux_plugin::esm::records::parse_mgef_for_game(0x10, &[SubRecord { sub_type: *b"DATA", data: effect_data }], GameKind::Oblivion, &None);
    index.magic_effects.insert(0x10, effect);
    index.magic_effects_by_code.insert(*b"FOSK", 0x10);
    index.spells.insert(0x20, SpelRecord { form_id: 0x20, spell_type: SpellType::Ability,
        effects: vec![MagicEffectItem { effect_form_id: u32::from_le_bytes(*b"FOSK"), actor_value: Some(ActorValueRef::Index(31)), magnitude: 12.0, ..Default::default() }],
        ..Default::default() });
    let npc = NpcRecord { form_id: 0x100, spells: vec![0x20],
        oblivion_npc_stats: Some(OblivionNpcStats { skills: [25; 21], health: 50, attributes: [40; 8] }),
        oblivion_pools: Some(OblivionActorPools { magicka: 50, fatigue: 50, calc_max: 0 }),
        ..Default::default() };
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_scripting::quest_stages::QuestStageState::default());
    let mut pool = FormIdPool::new();
    let form = pool.intern(FormIdPair { plugin: PluginId::from_filename("Oblivion.esm"), local: LocalFormId(0x1234) });
    world.insert_resource(pool);
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    let actor = world.spawn();
    world.insert(actor, FormIdComponent(form));
    let resolved = ResolvedNpc::resolve(&npc, &index);
    stamp_actor_values(&mut world, actor, &resolved, &index);
    stamp_spell_list(&mut world, actor, &resolved, &index);
    let (answer, declined) = byroredux_scripting::obscript_quests::run_console_command_with_text(
        &world, Some(0x1234), 0x100e, None, &[ObScriptValue::Num(31.0)],
    );
    assert_eq!(declined, 0);
    assert!(matches!(answer, Some(ObScriptValue::Num(value)) if value == 37.0), "{answer:?}");
}

#[test]
fn shape_less_skeleton_gets_one_torso_fallback_collider() {
    let mut world = World::new();
    world.register::<Transform>();
    world.register::<GlobalTransform>();
    world.register::<Children>();
    world.register::<Parent>();
    world.register::<CollisionShape>();
    world.register::<RigidBodyData>();
    world.register::<byroredux_physics::ActorBoneCollider>();
    world.register::<byroredux_physics::ActorColliderOwner>();
    world.register::<crate::ragdoll::RagdollTemplate>();

    let actor = world.spawn();
    world.insert(actor, Transform::IDENTITY);
    world.insert(actor, GlobalTransform::IDENTITY);
    let fallback = keyframe_live_ragdoll_bones(&mut world, actor, &Default::default())
        .expect("shape-less skeleton needs a fallback body");

    let owners = world
        .query::<byroredux_physics::ActorColliderOwner>()
        .unwrap();
    let owned_fallback = owners
        .iter()
        .find_map(|(entity, owner)| (owner.0 == actor).then_some(entity))
        .expect("shape-less actor needs a targetable fallback collider");
    drop(owners);
    assert_eq!(owned_fallback, fallback);
    assert_ne!(fallback, actor);
    assert!(world
        .query::<byroredux_physics::ActorBoneCollider>()
        .unwrap()
        .contains(fallback));
    // #7892 — the collision census counts the stand-in as engine fallback, not authored collision.
    assert_eq!(crate::memory_report::collision::CollisionCensus::take(&world).synthesized, 1);
    assert_eq!(
        world.query::<Parent>().unwrap().get(fallback).unwrap().0,
        actor,
        "the collider's local torso offset must compose under the actor root"
    );
    assert_eq!(
        world
            .query::<Transform>()
            .unwrap()
            .get(fallback)
            .unwrap()
            .translation,
        Vec3::new(0.0, 52.0, 0.0),
    );
    assert!(matches!(
        world.query::<CollisionShape>().unwrap().get(fallback),
        Some(CollisionShape::Capsule {
            half_height: 32.0,
            radius: 20.0,
        })
    ));
    assert_eq!(
        world
            .query::<RigidBodyData>()
            .unwrap()
            .get(fallback)
            .unwrap()
            .motion_type,
        MotionType::Keyframed,
    );

    let skeleton = world.spawn();
    world.insert(skeleton, Transform::IDENTITY);
    world.insert(skeleton, GlobalTransform::IDENTITY);
    install_fallback_ragdoll_template(&mut world, skeleton, fallback);
    let templates = world.query::<crate::ragdoll::RagdollTemplate>().unwrap();
    let template = templates.get(skeleton).unwrap();
    assert_eq!(template.bodies.len(), 1);
    assert_eq!(template.bodies[0].bone, fallback);
    assert!(template.constraints.is_empty());
}

#[test]
fn fnv_spawned_actor_gets_derived_health_and_combat_consumes_it() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::records::{AvifRecord, ClassRecord};

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<ActorValues>();
    world.register::<ActorVitals>();
    world.register::<EquippedWeapon>();
    world.register::<Dead>();

    let health = 0x450;
    let mut index = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..EsmIndex::default()
    };
    index.actor_values.insert(
        0x3EA,
        AvifRecord {
            form_id: 0x3EA,
            editor_id: "AVEndurance".to_owned(),
            ..AvifRecord::default()
        },
    );
    index.actor_values.insert(
        health,
        AvifRecord {
            form_id: health,
            editor_id: "AVHealth".to_owned(),
            ..AvifRecord::default()
        },
    );
    index.classes.insert(
        0x2000,
        ClassRecord {
            form_id: 0x2000,
            base_attributes: [5; 7],
            ..ClassRecord::default()
        },
    );
    let npc = NpcRecord {
        class_form_id: 0x2000,
        level: 1,
        ..NpcRecord::default()
    };

    let target = world.spawn();
    stamp_actor_values(&mut world, target, &ResolvedNpc::resolve(&npc, &index), &index);
    assert_eq!(world.get::<ActorVitals>(target).unwrap().health, health);
    // #5238 — the sourced NPC curve with no authored Base Health:
    // 0 + 5·(END 5−1) + 5·(L 1−1) = 20 (was the player curve's 200).
    assert_eq!(
        world.get::<ActorValues>(target).unwrap().current(health),
        20.0
    );

    let aggressor = world.spawn();
    world.insert(
        aggressor,
        EquippedWeapon {
            inventory_index: InventoryIndex(0),
            base_form_id: 0x1CB64,
            damage: 18.0,
            reach: 0.0,
            speed: 0.0,
        },
    );
    world.insert(
        target,
        byroredux_scripting::HitEvent {
            aggressor,
            source: aggressor,
            projectile: 0,
            damage: 18.0,
            power_attack: false,
            sneak_attack: false,
            bash_attack: false,
            blocked: false,
            arrow: false,
            physical: None,
            ignores_resistance: false,
        },
    );

    crate::combat::combat_damage_system(&world, 0.0);
    assert_eq!(
        world.get::<ActorValues>(target).unwrap().current(health),
        2.0,
        "20 derived Health − 18 damage (was 182 under the player curve)"
    );
}

#[test]
fn skyrim_spawn_seeds_morality_from_inherited_aidt_responsibility() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::records::{
        ActorAiData, ActorResponsibility, Aggression, AvifRecord, Confidence,
    };

    let morality = 0x620;
    let mut index = EsmIndex {
        character_rules: CharacterRulesProfile::SKYRIM,
        ..EsmIndex::default()
    };
    index.actor_values.insert(
        morality,
        AvifRecord {
            form_id: morality,
            editor_id: "AVMorality".to_owned(),
            ..AvifRecord::default()
        },
    );
    let template = NpcRecord {
        form_id: 0x1000,
        ai_data: Some(ActorAiData {
            aggression: Aggression::Unaggressive,
            confidence: Confidence::Average,
            responsibility: Some(ActorResponsibility::NoCrime),
            attack_radius: None,
        }),
        ..NpcRecord::default()
    };
    index.npcs.insert(template.form_id, template);
    let npc = NpcRecord {
        form_id: 0x1001,
        template_form_id: 0x1000,
        template_flags: byroredux_plugin::equip::TEMPLATE_FLAG_USE_AI_DATA,
        ..NpcRecord::default()
    };

    let mut world = World::new();
    world.register::<ActorValues>();
    let actor = world.spawn();
    stamp_actor_values(&mut world, actor, &ResolvedNpc::resolve(&npc, &index), &index);

    let values = world
        .get::<ActorValues>(actor)
        .expect("the AIDT Morality value must seed ActorValues");
    assert_eq!(values.current(morality), 3.0);
}

// ── M41.5 Phase A — idle desync + pool selection ──────────────────

/// #3390 — a placed FNV creature must reach the world with `ActorVitals`.
///
/// That component is the gate `combat.rs::resolve_actor_root` filters on
/// (`.filter(|a| world.get::<ActorVitals>(*a).is_some())`), so without it
/// a melee ray landing on a creature's bone collider logs "first
/// obstruction is not an actor" and emits no `HitEvent` — the entire
/// FO3/FNV bestiary was untargetable and unkillable. `stamp_actor_values`
/// inserts it whenever the derived pairs carry the Health AVIF, and
/// creatures now derive one from their own `CREA` `DATA`.
#[test]
fn fnv_spawned_creature_gets_actor_vitals_from_its_own_data() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::records::{AvifRecord, CreatureStats};

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<ActorValues>();
    world.register::<ActorVitals>();

    let health = 0x450;
    let strength = 0x3E8;
    let mut index = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..EsmIndex::default()
    };
    for (fid, edid) in [(health, "AVHealth"), (strength, "AVStrength")] {
        index.actor_values.insert(
            fid,
            AvifRecord {
                form_id: fid,
                editor_id: edid.to_owned(),
                ..AvifRecord::default()
            },
        );
    }

    // The `VCrTier3GiantRadscorpionMedPers` (00167EA7) block, and no class
    // — a creature references none.
    let crea = NpcRecord {
        form_id: 0x0016_7EA7,
        is_creature: true,
        creature_stats: Some(CreatureStats {
            creature_type: 2,
            combat_skill: 65,
            magic_skill: 50,
            stealth_skill: 50,
            health: 150,
            damage: 60,
            attributes: [9, 6, 6, 6, 5, 3, 8],
        }),
        ..NpcRecord::default()
    };

    let target = world.spawn();
    stamp_actor_values(&mut world, target, &ResolvedNpc::resolve(&crea, &index), &index);

    assert_eq!(
        world.get::<ActorVitals>(target).map(|v| v.health),
        Some(health),
        "a creature must carry ActorVitals or combat cannot see it",
    );
    let values = world.get::<ActorValues>(target).expect("ActorValues");
    assert_eq!(values.current(health), 150.0);
    assert_eq!(values.current(strength), 9.0);
}

/// Regression for #4091 (D1-01). A templated `CREA` shell — `Use Stats`
/// set, no `DATA` of its own — must get its attack damage from the
/// resolved template, not from the (empty) shell. Before this fix,
/// `stamp_creature_attack` read `npc.creature_stats` directly and inserted
/// nothing for a shell like this; `derive_creature_actor_values` (via
/// `stamp_actor_values`) already resolved correctly, so the bug was that
/// one entity's SPECIAL/Health and attack damage disagreed on which
/// record they came from.
#[test]
fn templated_creature_gets_attack_damage_from_the_use_stats_template() {
    use byroredux_core::ecs::components::CreatureAttack;
    use byroredux_plugin::equip::TEMPLATE_FLAG_USE_STATS;
    use byroredux_plugin::esm::records::CreatureStats;

    let mut world = World::new();
    byroredux_scripting::register(&mut world);

    let template = NpcRecord {
        form_id: 0x0020_0001,
        is_creature: true,
        creature_stats: Some(CreatureStats {
            creature_type: 2,
            combat_skill: 65,
            magic_skill: 50,
            stealth_skill: 50,
            health: 150,
            damage: 125,
            attributes: [9, 6, 6, 6, 5, 3, 8],
        }),
        ..NpcRecord::default()
    };
    let shell = NpcRecord {
        form_id: 0x0020_0002,
        is_creature: true,
        template_flags: TEMPLATE_FLAG_USE_STATS,
        template_form_id: template.form_id,
        creature_stats: None, // the shell authors no DATA of its own
        ..NpcRecord::default()
    };
    let mut index = EsmIndex::default();
    index.creatures.insert(template.form_id, template);

    let target = world.spawn();
    stamp_creature_attack(&mut world, target, &ResolvedNpc::resolve(&shell, &index));

    assert_eq!(
        world.get::<CreatureAttack>(target).map(|c| c.damage),
        Some(125.0),
        "a templated creature shell with no own DATA must inherit the \
         template's attack damage, exactly as it already inherits SPECIAL/Health"
    );
}

/// Regression for #4093 (D5-02). A templated `NPC_` shell — `Use Factions`
/// set, no `FACT` list of its own — must inherit the template's faction
/// membership, not stay factionless. Before this fix, `stamp_faction_ranks`
/// read `npc.factions` directly and no-op'd on an empty shell list.
#[test]
fn templated_npc_gets_faction_ranks_from_the_use_factions_template() {
    use byroredux_core::ecs::components::FactionRanks;
    use byroredux_plugin::equip::TEMPLATE_FLAG_USE_FACTIONS;
    use byroredux_plugin::esm::records::FactionMembership;

    let mut world = World::new();
    byroredux_scripting::register(&mut world);

    let template = NpcRecord {
        form_id: 0x0030_0001,
        factions: vec![FactionMembership {
            faction_form_id: 0x0012_3456,
            rank: 3,
        }],
        ..NpcRecord::default()
    };
    let shell = NpcRecord {
        form_id: 0x0030_0002,
        template_flags: TEMPLATE_FLAG_USE_FACTIONS,
        template_form_id: template.form_id,
        factions: Vec::new(), // the shell authors no FACT list of its own
        ..NpcRecord::default()
    };
    let mut index = EsmIndex::default();
    index.npcs.insert(template.form_id, template);

    let target = world.spawn();
    stamp_faction_ranks(&mut world, target, &ResolvedNpc::resolve(&shell, &index));

    let ranks = world
        .get::<FactionRanks>(target)
        .expect("a templated shell with Use Factions set must inherit the template's membership");
    assert_eq!(ranks.rank(0x0012_3456), Some(3));
}

#[test]
fn idle_desync_is_deterministic_per_form_id() {
    // Same FormId → identical seed every call (save/reload + cell
    // re-stream must re-derive the same phase).
    let a = idle_desync(0x0010_A2F3, 2.0);
    let b = idle_desync(0x0010_A2F3, 2.0);
    assert_eq!(a, b);
}

#[test]
fn idle_desync_phase_in_range_and_varies() {
    let duration = 2.0_f32;
    // Sequential FormIds (Bethesda hands them out in runs) must not
    // collapse to near-identical phases.
    let (p0, s0) = idle_desync(0x0100_0001, duration);
    let (p1, s1) = idle_desync(0x0100_0002, duration);
    let (p2, s2) = idle_desync(0x0100_0003, duration);
    for p in [p0, p1, p2] {
        assert!(p >= 0.0 && p < duration, "phase {p} out of [0,{duration})");
    }
    for s in [s0, s1, s2] {
        assert!(
            (s - 1.0).abs() <= IDLE_SPEED_JITTER + 1e-6,
            "speed {s} outside ±{IDLE_SPEED_JITTER}",
        );
    }
    // Adjacent ids diverge in phase (avalanche hash, not sequential).
    assert!((p0 - p1).abs() > 1e-4 && (p1 - p2).abs() > 1e-4);
}

#[test]
fn idle_desync_zero_duration_yields_zero_phase() {
    // Empty / released clip slot: no phase, speed still jittered.
    let (phase, speed) = idle_desync(0xDEAD_BEEF, 0.0);
    assert_eq!(phase, 0.0);
    assert!((speed - 1.0).abs() <= IDLE_SPEED_JITTER + 1e-6);
}

#[test]
fn pick_idle_handle_empty_pool_is_none() {
    assert_eq!(pick_idle_handle(&[], 0x1234), None);
}

#[test]
fn pick_idle_handle_size_one_always_resolves() {
    // Today's floor: the size-1 pool always yields the single handle
    // regardless of FormId.
    assert_eq!(pick_idle_handle(&[7], 0x0001), Some(7));
    assert_eq!(pick_idle_handle(&[7], 0xF00D_BABE), Some(7));
}

#[test]
fn pick_idle_handle_is_deterministic_and_in_bounds() {
    // Forward-compatible: a >1 pool selects stably and in-range.
    let pool = [10_u32, 11, 12, 13];
    for id in [0x01_u32, 0x02, 0xABCD, 0x0010_A2F3] {
        let h = pick_idle_handle(&pool, id).unwrap();
        assert!(pool.contains(&h));
        assert_eq!(pick_idle_handle(&pool, id), Some(h), "stable per id");
    }
}

#[test]
fn prebaked_facegen_nif_path_matches_vanilla_layout() {
    // A vanilla SSE `Skyrim.esm` NPC FormID. Path scheme verified by BSA
    // scan 2026-04-28.
    //
    // #3361 — this comment used to name `0x00013BBE` as "Whiterun Mikael".
    // It isn't: Mikael is `0x0001A670` (see `BANNERED_MARE`). The FormID
    // here is arbitrary as far as this test is concerned — it only pins the
    // path *format*, and never opens an ESM — so the value stands; only the
    // false attribution is removed.
    assert_eq!(
        prebaked_facegen_nif_path("Skyrim.esm", 0x00013BBE),
        Some(r"meshes\actors\character\facegendata\facegeom\skyrim.esm\00013bbe.nif".to_string(),),
    );
    // Plugin name is lower-cased; the file name is the PLUGIN-LOCAL id as 8
    // lowercase hex (#6096). Serana (`DLC1Serana`) is global 0x02002B6C in the
    // standard order (Dawnguard = slot 2); the shipped file is
    // `dawnguard.esm\00002b6c.nif`.
    assert_eq!(
        prebaked_facegen_nif_path("Dawnguard.esm", 0x0200_2B6C),
        Some(
            r"meshes\actors\character\facegendata\facegeom\dawnguard.esm\00002b6c.nif".to_string(),
        ),
    );
    // FO4 DLC: `DLCCoast.esm\00002162.NIF`, DLCCoast = slot 1.
    assert_eq!(
        prebaked_facegen_nif_path("DLCCoast.esm", 0x0100_2162),
        Some(
            r"meshes\actors\character\facegendata\facegeom\dlccoast.esm\00002162.nif".to_string(),
        ),
    );
    // Light master (ESL / Creation Club): global `FExxxyyy` -> 12-bit local.
    assert_eq!(
        prebaked_facegen_nif_path("ccBGSSSE001-Fish.esm", 0xFE00_08F6),
        Some(
            r"meshes\actors\character\facegendata\facegeom\ccbgssse001-fish.esm\000008f6.nif"
                .to_string(),
        ),
    );
    // Starfield medium master (`FDxxyyyy`): 16-bit local.
    assert_eq!(
        prebaked_facegen_nif_path("SFBGS003.esm", 0xFD00_0E90),
        Some(
            r"meshes\actors\character\facegendata\facegeom\sfbgs003.esm\00000e90.nif".to_string(),
        ),
    );
}

#[test]
fn prebaked_facegen_tint_path_mirrors_geom_layout() {
    assert_eq!(
        prebaked_facegen_tint_path("Skyrim.esm", 0x00013BBE),
        Some(r"textures\actors\character\facegendata\facetint\skyrim.esm\00013bbe.dds".to_string(),),
    );
    // Plugin-local id for a DLC owner, same as the geom path (#6096).
    assert_eq!(
        prebaked_facegen_tint_path("Dawnguard.esm", 0x0200_2B6C),
        Some(
            r"textures\actors\character\facegendata\facetint\dawnguard.esm\00002b6c.dds"
                .to_string(),
        ),
    );
}

/// #6099 — only Skyrim ships `facegendata\facetint`.
#[test]
fn only_skyrim_probes_a_facetint_path() {
    for game in [GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield] {
        assert_eq!(prebaked_tint_path_for(game, "Fallout4.esm", 0x0001_A00C), None, "{game:?}");
    }
    assert!(prebaked_tint_path_for(GameKind::Skyrim, "Skyrim.esm", 0x0001_A00C).is_some());
}

#[test]
fn prebaked_paths_reject_empty_plugin() {
    assert!(prebaked_facegen_nif_path("", 0x42).is_none());
    assert!(prebaked_facegen_tint_path("", 0x42).is_none());
}

#[test]
fn facegen_sidecar_path_swaps_extension() {
    assert_eq!(
        facegen_sidecar_path(r"meshes\characters\head\headhuman.nif", "egm"),
        Some(r"meshes\characters\head\headhuman.egm".to_string()),
    );
    // Mixed-case suffix still matches.
    assert_eq!(
        facegen_sidecar_path(r"Characters\Head\HeadHuman.NIF", "egt"),
        Some(r"Characters\Head\HeadHuman.egt".to_string()),
    );
    // Wrong extension → None.
    assert!(facegen_sidecar_path(r"foo\bar\baz.dds", "egm").is_none());
}

#[test]
fn gender_decodes_acbs_bit_0() {
    assert_eq!(Gender::from_acbs_flags(0), Gender::Male);
    assert_eq!(Gender::from_acbs_flags(0x0000_0001), Gender::Female);
    // High bits unrelated to gender; bit 0 is the only authority.
    assert_eq!(Gender::from_acbs_flags(0xFFFF_FFFE), Gender::Male);
    assert_eq!(Gender::from_acbs_flags(0xFFFF_FFFF), Gender::Female);
}

#[test]
fn skeleton_path_per_game() {
    assert_eq!(
        humanoid_skeleton_path(GameKind::Fallout3NV),
        Some(r"meshes\characters\_male\skeleton.nif"),
    );
    // Skyrim alone uses the space-separated `character assets`
    // folder. Bethesda compressed it to `characterassets` for
    // FO4 onward; the function's docstring carries the BA2-scan
    // evidence (2026-05-26).
    assert_eq!(
        humanoid_skeleton_path(GameKind::Skyrim),
        Some(r"meshes\actors\character\character assets\skeleton.nif"),
    );
    assert_eq!(
        humanoid_skeleton_path(GameKind::Fallout4),
        Some(r"meshes\actors\character\characterassets\skeleton.nif"),
    );
    assert_eq!(
        humanoid_skeleton_path(GameKind::Fallout76),
        Some(r"meshes\actors\character\characterassets\skeleton.nif"),
    );
    // Starfield humanoids live under `\human\`, not `\character\`. Its
    // runtime rig must be the face-bone variant: the sibling `skeleton.nif`
    // omits every `faceBone_*` joint used by FaceGen pieces.
    assert_eq!(
        humanoid_skeleton_path(GameKind::Starfield),
        Some(r"meshes\actors\human\characterassets\skeleton_facebones.nif"),
    );
}

#[test]
fn race_skeleton_selection_preserves_gender_and_authored_missing_paths() {
    let mut index = EsmIndex::default();
    index.races.insert(
        0xD53,
        RaceRecord {
            skeleton_models: [
                r"Actors\Draugr\Skeleton.nif".into(),
                r"meshes\Actors\Draugr\SkeletonF.nif".into(),
            ],
            ..Default::default()
        },
    );
    let mut npc = NpcRecord {
        race_form_id: 0xD53,
        ..Default::default()
    };
    assert_eq!(
        npc_skeleton_path(GameKind::Skyrim, &npc, &index).as_deref(),
        Some(r"meshes\Actors\Draugr\Skeleton.nif")
    );
    npc.acbs_flags = 1;
    assert_eq!(
        npc_skeleton_path(GameKind::Skyrim, &npc, &index).as_deref(),
        Some(r"meshes\Actors\Draugr\SkeletonF.nif")
    );
    // Do not silently replace an authored but unavailable creature rig with
    // the human rig; the spawn stage reports missing archive assets.
    index.races.get_mut(&0xD53).unwrap().skeleton_models[1] = "missing.nif".into();
    assert_eq!(
        npc_skeleton_path(GameKind::Skyrim, &npc, &index).as_deref(),
        Some(r"meshes\missing.nif")
    );
    index.races.get_mut(&0xD53).unwrap().skeleton_models[1].clear();
    assert_eq!(
        npc_skeleton_path(GameKind::Skyrim, &npc, &index).as_deref(),
        humanoid_skeleton_path(GameKind::Skyrim)
    );
    npc.race_form_id = 0;
    assert_eq!(
        npc_skeleton_path(GameKind::Fallout3NV, &npc, &index).as_deref(),
        humanoid_skeleton_path(GameKind::Fallout3NV)
    );
}

/// #6105 - tagging an actor's meshes terminates on a cyclic `Children` graph
/// and tags each mesh entity once, instead of spinning on an unbounded queue.
#[test]
fn tag_descendants_as_actor_terminates_on_a_cycle_and_tags_meshes_only() {
    use byroredux_core::ecs::components::RenderLayer;
    use byroredux_core::ecs::{Children, MeshHandle};

    let mut world = World::new();
    world.register::<Children>();
    world.register::<MeshHandle>();
    world.register::<RenderLayer>();
    let (root, body, head, stranger) = (world.spawn(), world.spawn(), world.spawn(), world.spawn());
    world.insert(root, Children(vec![body, head]));
    world.insert(head, Children(vec![root, body])); // a cycle and a duplicated edge
    // (Built through a closure: `every_exterior_spawner_inserts_a_boundary_material`
    // source-scans for literal `MeshHandle` inserts, and this is a fixture, not a spawner.)
    let mesh = |n: u32| MeshHandle(n);
    world.insert(body, mesh(1));
    world.insert(head, mesh(2));
    world.insert(stranger, mesh(3));

    tag_descendants_as_actor(&mut world, root);

    assert_eq!(world.get::<RenderLayer>(body).map(|layer| *layer), Some(RenderLayer::Actor));
    assert_eq!(world.get::<RenderLayer>(head).map(|layer| *layer), Some(RenderLayer::Actor));
    assert!(world.get::<RenderLayer>(root).is_none(), "the root carries no mesh");
    assert!(world.get::<RenderLayer>(stranger).is_none(), "outside the subtree");
}

/// #6122 - a Starfield race's authored rig is used (so a non-human actor no
/// longer skins to the human one, and a female takes her own), with the human
/// body-only rig swapped for its `_facebones` sibling.
#[test]
fn starfield_race_skeletons_are_used_and_human_rigs_take_the_face_bones() {
    let mut index = EsmIndex::default();
    index.races.insert(
        1,
        RaceRecord {
            skeleton_models: [
                r"Actors\Human\CharacterAssets\skeleton.nif".into(),
                r"Actors\Human\CharacterAssets\Female\skeleton.nif".into(),
            ],
            ..Default::default()
        },
    );
    index.races.insert(
        2,
        RaceRecord {
            skeleton_models: [r"Actors\ModelA\CharacterAssets\Skeleton.nif".into(), String::new()],
            ..Default::default()
        },
    );
    let mut npc = NpcRecord { race_form_id: 1, ..Default::default() };
    let path = |npc: &NpcRecord| npc_skeleton_path(GameKind::Starfield, npc, &index);
    assert_eq!(path(&npc).as_deref(), Some(r"meshes\Actors\Human\CharacterAssets\skeleton_facebones.nif"));
    npc.acbs_flags = 1;
    assert_eq!(
        path(&npc).as_deref(),
        Some(r"meshes\Actors\Human\CharacterAssets\Female\skeleton_facebones.nif"),
        "a female takes her own rig, not the male one"
    );
    npc.acbs_flags = 0;
    npc.race_form_id = 2;
    assert_eq!(
        path(&npc).as_deref(),
        Some(r"meshes\Actors\ModelA\CharacterAssets\Skeleton.nif"),
        "a non-human rig is left as authored"
    );
    // The swap is Starfield's alone: the same authored path elsewhere is untouched.
    npc.race_form_id = 1;
    assert_eq!(
        npc_skeleton_path(GameKind::Fallout4, &npc, &index).as_deref(),
        Some(r"meshes\Actors\Human\CharacterAssets\skeleton.nif")
    );
}

#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn nested_draugr_template_resolves_traits_on_real_skyrim_data() {
    let Some(data) = skyrim_data_dir() else {
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse Skyrim.esm");
    let shell = index
        .npcs
        .get(&0x4A04E)
        .expect("LvlDraugrAmbushMelee2HMale");
    let traits = byroredux_plugin::equip::resolve_inherited_traits(shell, 1, &index);
    assert_ne!(
        traits.form_id, shell.form_id,
        "nested LVLN must resolve beyond the placeholder"
    );
    assert_eq!(
        traits.race_form_id, 0xD53,
        "DraugrRace, not the shell's placeholder race"
    );
    assert_eq!(
        npc_skeleton_path(GameKind::Skyrim, traits, &index).as_deref(),
        Some(r"meshes\Actors\Draugr\Character Assets\Skeleton.nif")
    );
}

#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn race_skeletons_match_authored_paths_on_real_skyrim_data() {
    let Some(data) = skyrim_data_dir() else {
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse Skyrim.esm");
    let race = index.races.get(&0xD53).expect("DraugrRace");
    assert_eq!(
        race.skeleton_models,
        [
            r"Actors\Draugr\Character Assets\Skeleton.nif",
            r"Actors\Draugr\Character Assets\SkeletonF.nif",
        ]
    );
    let npc = index.npcs.get(&0xE9895).expect("P2 Draugr");
    let traits =
        byroredux_plugin::equip::resolve_inherited_traits(npc, effective_actor_level(npc), &index);
    assert_eq!(
        npc_skeleton_path(GameKind::Skyrim, traits, &index).as_deref(),
        Some(r"meshes\Actors\Draugr\Character Assets\Skeleton.nif")
    );
    let provider = crate::asset_provider::build_texture_provider(&[
        "byroredux".into(),
        "--bsa".into(),
        data.join("Skyrim - Meshes0.bsa")
            .to_string_lossy()
            .into_owned(),
    ]);
    for path in &race.skeleton_models {
        let bytes = provider
            .extract_mesh(path)
            .expect("authored Draugr skeleton in archive");
        assert!(!bytes.is_empty());
    }
}

/// Regression test for #793 / #5487: kf-era humanoids must surface the
/// hand meshes each game's archive actually ships. FO3/FNV split hands
/// into `lefthand.nif` / `righthand.nif`; Oblivion ships one shared
/// `hand.nif` plus `lowerbody.nif` / `foot.nif` (pre-#5487 it shared the
/// Fallout table, so both hand requests missed the archive silently and
/// the lower body and feet were never requested at all).
#[test]
fn body_paths_kf_era_match_each_games_archive() {
    // FO3/FNV: upperbody + the two split hands.
    let paths = humanoid_body_paths(GameKind::Fallout3NV, Gender::Male, false);
    assert_eq!(
        paths.len(),
        3,
        "FO3/FNV should ship upperbody + 2 hands, got {paths:?}",
    );
    assert!(
        paths.iter().any(|p| p.ends_with("upperbody.nif")),
        "FO3/FNV missing upperbody: {paths:?}",
    );
    assert!(
        paths.iter().any(|p| p.ends_with("lefthand.nif")),
        "FO3/FNV missing lefthand: {paths:?}",
    );
    assert!(
        paths.iter().any(|p| p.ends_with("righthand.nif")),
        "FO3/FNV missing righthand: {paths:?}",
    );
    // Oblivion: its own four-part table (verified against
    // `Oblivion - Meshes.bsa`; the archive ships no `*lefthand.nif`).
    assert_eq!(
        humanoid_body_paths(GameKind::Oblivion, Gender::Male, false),
        &[
            r"meshes\characters\_male\upperbody.nif",
            r"meshes\characters\_male\lowerbody.nif",
            r"meshes\characters\_male\hand.nif",
            r"meshes\characters\_male\foot.nif",
        ],
    );
}

#[test]
fn body_paths_kf_era_select_gender_and_child_variants() {
    assert_eq!(
        humanoid_body_paths(GameKind::Fallout3NV, Gender::Female, false),
        &[
            r"meshes\characters\_male\femaleupperbody.nif",
            r"meshes\characters\_male\femalelefthand.nif",
            r"meshes\characters\_male\femalerighthand.nif",
        ],
    );
    assert_eq!(
        humanoid_body_paths(GameKind::Fallout3NV, Gender::Male, true),
        &[
            r"meshes\characters\_male\childupperbody.nif",
            r"meshes\characters\_male\lefthand.nif",
            r"meshes\characters\_male\righthand.nif",
        ],
    );
    assert_eq!(
        humanoid_body_paths(GameKind::Fallout3NV, Gender::Female, true),
        &[
            r"meshes\characters\_male\childfemaleupperbody.nif",
            r"meshes\characters\_male\femalelefthand.nif",
            r"meshes\characters\_male\femalerighthand.nif",
        ],
    );

    // Oblivion shares FO3/FNV's historical `_male` directory and female
    // filename prefix, but DATA bit 2 means BeastRace there, not Child,
    // and its female body is the four `female*` parts (#5487).
    assert_eq!(
        humanoid_body_paths(GameKind::Oblivion, Gender::Female, false),
        &[
            r"meshes\characters\_male\femaleupperbody.nif",
            r"meshes\characters\_male\femalelowerbody.nif",
            r"meshes\characters\_male\femalehand.nif",
            r"meshes\characters\_male\femalefoot.nif",
        ],
    );
}

#[test]
fn kf_body_piece_masks_follow_each_games_hand_layout() {
    assert_eq!(
        humanoid_body_path_biped_mask(GameKind::Fallout3NV, r"x\upperbody.nif"),
        1 << 2
    );
    assert_eq!(
        humanoid_body_path_biped_mask(GameKind::Fallout3NV, r"x\lefthand.nif"),
        1 << 3
    );
    assert_eq!(
        humanoid_body_path_biped_mask(GameKind::Fallout3NV, r"x\righthand.nif"),
        1 << 4
    );
    // #5487 — Oblivion's own table: shared Hand bit, plus Lower Body
    // and Foot, which had no mesh arm at all pre-fix.
    assert_eq!(
        humanoid_body_path_biped_mask(GameKind::Oblivion, r"x\hand.nif"),
        1 << 4
    );
    assert_eq!(
        humanoid_body_path_biped_mask(GameKind::Oblivion, r"x\femalelowerbody.nif"),
        1 << 3
    );
    assert_eq!(
        humanoid_body_path_biped_mask(GameKind::Oblivion, r"x\foot.nif"),
        1 << 5
    );
    // The ICON slot each Oblivion body mesh skins from (0..=4 body
    // vocabulary: UpperBody / Leg / Hand / Foot / Tail).
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Oblivion, r"x\upperbody.nif"),
        Some(0)
    );
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Oblivion, r"x\lowerbody.nif"),
        Some(1)
    );
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Oblivion, r"x\hand.nif"),
        Some(2)
    );
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Oblivion, r"x\foot.nif"),
        Some(3)
    );
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Fallout3NV, r"x\lefthand.nif"),
        Some(1),
        "FO3/FNV author the body-section ICON run under NAM1: 0 upper, 1 left hand, 2 right hand (#6090)"
    );
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Fallout3NV, r"x\childupperbody.nif"),
        Some(0)
    );
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Fallout3NV, r"x\righthand.nif"),
        Some(2)
    );
    assert_eq!(
        crate::npc_spawn::humanoid_body_path_icon_index(GameKind::Fallout3NV, r"x\headhuman.nif"),
        None
    );
}

/// #5487 — real-data pin: every path the Oblivion arm returns must exist
/// in `Oblivion - Meshes.bsa`. The pre-fix table requested
/// `lefthand.nif` / `righthand.nif`, which the archive does not ship
/// (the only `*hand*.nif` files are creature parts), and never requested
/// `lowerbody.nif` / `foot.nif` at all — two unit tests asserted the
/// nonexistent paths, so the gap was pinned rather than guarded.
/// Self-skips without the game installed, like the other corpus sweeps
/// in this tree; set `BYROREDUX_OBLIVION_DATA` to override the path.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn installed_oblivion_body_paths_exist_in_the_meshes_archive() {
    let data = std::env::var("BYROREDUX_OBLIVION_DATA")
        .unwrap_or_else(|_| "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data".to_string());
    let bsa_path = std::path::Path::new(&data).join("Oblivion - Meshes.bsa");
    let Ok(archive) = byroredux_bsa::BsaArchive::open(&bsa_path) else {
        // #5784 — a strict lane (`BYROREDUX_REQUIRE_GAME_DATA=1`) must fail,
        // not report a vacuous ok, when the archive is absent.
        require_game_data("BYROREDUX_OBLIVION_DATA", &bsa_path);
        eprintln!(
            "skipping installed_oblivion_body_paths_exist_in_the_meshes_archive: \
             {bsa_path:?} not available"
        );
        return;
    };
    let names: std::collections::HashSet<String> = archive
        .list_files()
        .into_iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    for gender in [Gender::Male, Gender::Female] {
        for path in humanoid_body_paths(GameKind::Oblivion, gender, false) {
            assert!(
                names.contains(&path.to_ascii_lowercase()),
                "#5487: Oblivion {gender:?} body path {path} is not in the archive"
            );
        }
    }
    // The names the pre-fix shared table asked for must stay absent, so a
    // future regression back to the Fallout table fails the loop above
    // rather than silently missing again.
    for missing in ["lefthand.nif", "righthand.nif"] {
        assert!(
            !names.iter().any(|name| name.ends_with(missing)),
            "fixture premise drifted: {missing} is now shipped?"
        );
    }
}

/// A RACE with the given per-gender tail models (male, female).
fn race_with_tails(male: &str, female: &str) -> RaceRecord {
    RaceRecord {
        tail_models: [male.to_owned(), female.to_owned()],
        ..RaceRecord::default()
    }
}

/// #5753 — an Oblivion race that authors a tail gets it as a body piece for the
/// matching gender, normalised to the archive's `meshes\` form; every other race
/// and every other game gets none.
#[test]
fn oblivion_race_tail_path_follows_the_authored_gender_and_game() {
    use crate::npc_spawn::oblivion_race_tail_path;
    let argonian = race_with_tails(
        r"Characters\Argonian\Tail.NIF",
        r"Characters\Argonian\Tail.NIF",
    );
    // Case is left as authored (the archive lowercases on lookup).
    let male = oblivion_race_tail_path(GameKind::Oblivion, Some(&argonian), Gender::Male)
        .expect("the male tail");
    assert!(
        male.eq_ignore_ascii_case(r"meshes\characters\argonian\tail.nif"),
        "{male}"
    );
    assert!(oblivion_race_tail_path(GameKind::Oblivion, Some(&argonian), Gender::Female).is_some());

    // One gender authoring a tail leaves the other without.
    let male_only = race_with_tails(r"Characters\Khajiit\KhajiitTail.NIF", "");
    assert!(oblivion_race_tail_path(GameKind::Oblivion, Some(&male_only), Gender::Male).is_some());
    assert_eq!(
        oblivion_race_tail_path(GameKind::Oblivion, Some(&male_only), Gender::Female),
        None
    );
    // No race, no tail race, and any other game: nothing.
    assert_eq!(oblivion_race_tail_path(GameKind::Oblivion, None, Gender::Male), None);
    assert_eq!(
        oblivion_race_tail_path(GameKind::Oblivion, Some(&RaceRecord::default()), Gender::Male),
        None
    );
    assert_eq!(
        oblivion_race_tail_path(GameKind::Fallout3NV, Some(&argonian), Gender::Male),
        None
    );
}

/// #5753 — a tail piece is skinned from the body section's ICON 4 and claims the
/// TES4 Tail slot (bit 15) so armor that covers it hides it; both Argonian
/// `tail.nif` and Khajiit `khajiittail.nif` resolve.
#[test]
fn tail_pieces_take_the_icon_4_skin_and_the_tail_biped_bit() {
    use crate::npc_spawn::humanoid_body_path_icon_index;
    for path in [
        r"meshes\characters\argonian\tail.nif",
        r"meshes\characters\khajiit\khajiittail.nif",
    ] {
        assert_eq!(humanoid_body_path_icon_index(GameKind::Oblivion, path), Some(4), "{path}");
        assert_eq!(humanoid_body_path_biped_mask(GameKind::Oblivion, path), 1 << 15, "{path}");
    }
    assert_eq!(
        humanoid_body_path_icon_index(GameKind::Fallout3NV, r"x\tail.nif"),
        None,
        "FO3/FNV body skins ride the head table"
    );
}

/// #5753 — a race that authors a tail binds to the beast rig, which carries the
/// `Bip01 Tail*` bones; every other race keeps the shared humanoid skeleton.
#[test]
fn a_tail_race_selects_the_beast_skeleton() {
    use crate::npc_spawn::{humanoid_actor_skeleton_path, OBLIVION_BEAST_SKELETON_PATH};
    let argonian = race_with_tails("Characters\\Argonian\\Tail.NIF", "Characters\\Argonian\\Tail.NIF");
    for gender in [Gender::Male, Gender::Female] {
        assert_eq!(
            humanoid_actor_skeleton_path(GameKind::Oblivion, Some(&argonian), gender).as_deref(),
            Some(OBLIVION_BEAST_SKELETON_PATH)
        );
    }
    let imperial = RaceRecord::default();
    assert_eq!(
        humanoid_actor_skeleton_path(GameKind::Oblivion, Some(&imperial), Gender::Male).as_deref(),
        Some(r"meshes\characters\_male\skeleton.nif")
    );
    assert_eq!(
        humanoid_actor_skeleton_path(GameKind::Oblivion, None, Gender::Male).as_deref(),
        Some(r"meshes\characters\_male\skeleton.nif"),
        "an unresolved race keeps the humanoid rig"
    );
    // A male-only tail: the female actor stays on the humanoid rig.
    let male_only = race_with_tails("Characters\\Khajiit\\KhajiitTail.NIF", "");
    assert_eq!(
        humanoid_actor_skeleton_path(GameKind::Oblivion, Some(&male_only), Gender::Female).as_deref(),
        Some(r"meshes\characters\_male\skeleton.nif")
    );
    // The other KF-era game is untouched by a stray tail field.
    assert_eq!(
        humanoid_actor_skeleton_path(GameKind::Fallout3NV, Some(&argonian), Gender::Male).as_deref(),
        Some(r"meshes\characters\_male\skeleton.nif")
    );
}

/// #5753 — real-data pin, the archive-presence guard #5487 added for the body
/// table: the tails Oblivion.esm authors, and the beast rig that carries their
/// bones, exist in `Oblivion - Meshes.bsa`; `skeleton.nif` carries no tail bone
/// and `skeletonbeast.nif` all eight; and only Argonian and Khajiit author a tail.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn installed_oblivion_tails_and_beast_rig_exist_and_only_beasts_have_tails() {
    let data = std::env::var("BYROREDUX_OBLIVION_DATA")
        .unwrap_or_else(|_| "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data".to_string());
    let data = std::path::Path::new(&data);
    let bsa_path = data.join("Oblivion - Meshes.bsa");
    let Ok(archive) = byroredux_bsa::BsaArchive::open(&bsa_path) else {
        require_game_data("BYROREDUX_OBLIVION_DATA", &bsa_path);
        eprintln!("skipping #5753 archive pin: {bsa_path:?} not available");
        return;
    };
    let Ok(esm) = std::fs::read(data.join("Oblivion.esm")) else {
        require_game_data("BYROREDUX_OBLIVION_DATA", &data.join("Oblivion.esm"));
        return;
    };
    let index = byroredux_plugin::esm::parse_esm(&esm).expect("parse Oblivion.esm");
    let names: std::collections::HashSet<String> = archive
        .list_files()
        .into_iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();

    let mut tail_races: Vec<String> = Vec::new();
    for race in index.races.values() {
        for gender in [Gender::Male, Gender::Female] {
            if let Some(path) =
                crate::npc_spawn::oblivion_race_tail_path(GameKind::Oblivion, Some(race), gender)
            {
                assert!(
                    names.contains(&path.to_ascii_lowercase()),
                    "#5753: {} {gender:?} tail {path} is not in the archive",
                    race.editor_id
                );
                if !tail_races.contains(&race.editor_id) {
                    tail_races.push(race.editor_id.clone());
                }
            }
        }
    }
    tail_races.sort();
    assert_eq!(
        tail_races,
        ["Argonian", "Khajiit"],
        "only the two beast races author a tail (measured 2026-10-23 over Oblivion.esm)"
    );
    // Both genders of both races, as authored.
    for edid in ["Argonian", "Khajiit"] {
        let race = index.races.values().find(|r| r.editor_id == edid).unwrap();
        assert!(
            race.tail_models.iter().all(|path| !path.is_empty()),
            "{edid} authors a tail for both genders"
        );
    }

    let has_tail_bones = |path: &str| {
        let bytes = archive.extract(path).unwrap_or_else(|e| panic!("extract {path}: {e}"));
        (1..=8).filter(|n| {
            let name = format!("Bip01 Tail0{n}");
            bytes.windows(name.len()).any(|w| w == name.as_bytes())
        })
        .count()
    };
    assert!(names.contains(&crate::npc_spawn::OBLIVION_BEAST_SKELETON_PATH.to_ascii_lowercase()));
    assert_eq!(has_tail_bones(crate::npc_spawn::OBLIVION_BEAST_SKELETON_PATH), 8);
    assert_eq!(has_tail_bones(r"meshes\characters\_male\skeleton.nif"), 0);
}

/// #6100 - the default idle clip of each kf-era game must exist in its meshes
/// archive. The Oblivion arm shared FNV's `locomotion\mtidle.kf`, a file
/// Oblivion does not ship, so every standing Oblivion humanoid had an empty
/// idle pool; `is_some()` passed for a path nothing checked against the
/// archive.
#[test]
#[ignore = "needs Oblivion / FNV game data on disk"]
fn installed_default_idle_clips_exist_in_the_meshes_archive() {
    for (game, env, default_dir, archive) in [
        (
            GameKind::Oblivion,
            "BYROREDUX_OBLIVION_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data",
            "Oblivion - Meshes.bsa",
        ),
        (
            GameKind::Fallout3NV,
            "BYROREDUX_FNV_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            "Fallout - Meshes.bsa",
        ),
    ] {
        let data = std::env::var(env).unwrap_or_else(|_| default_dir.to_string());
        let bsa_path = std::path::Path::new(&data).join(archive);
        let Ok(bsa) = byroredux_bsa::BsaArchive::open(&bsa_path) else {
            require_game_data(env, &bsa_path);
            eprintln!("skipping {game:?}: {bsa_path:?} not available");
            continue;
        };
        let names: std::collections::HashSet<String> =
            bsa.list_files().into_iter().map(|name| name.to_ascii_lowercase()).collect();
        let idle = humanoid_default_idle_kf_path(game).expect("a kf-era game has a default idle");
        assert!(names.contains(&idle.to_ascii_lowercase()), "{game:?} default idle {idle} is not in {archive}");
    }
}

#[test]
fn oblivion_and_fallout_idle_paths_are_not_shared() {
    // Oblivion has no `locomotion\` directory; sharing FNV's path left its idle
    // pool empty (#6100).
    let oblivion = humanoid_default_idle_kf_path(GameKind::Oblivion).unwrap();
    assert_eq!(oblivion, r"meshes\characters\_male\idle.kf");
    assert!(!oblivion.contains("locomotion"));
    assert_eq!(
        humanoid_default_idle_kf_path(GameKind::Fallout3NV),
        Some(r"meshes\characters\_male\locomotion\mtidle.kf")
    );
}

#[test]
#[ignore = "needs FNV game data on disk; parses the whole master (~850 MB resident)"]
fn installed_fnv_sunny_smiles_selects_the_female_body() {
    let data = std::env::var_os("BYROREDUX_FNV_DATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(
                "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            )
        });
    let esm = data.join("FalloutNV.esm");
    let Ok(bytes) = std::fs::read(&esm) else {
        eprintln!(
            "skipping real-data #3037 regression: {} absent",
            esm.display()
        );
        return;
    };
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse FalloutNV.esm");
    let sunny = index.npcs.get(&0x0010_4E84).expect("GSSunnySmiles NPC_");
    let race = index
        .races
        .get(&sunny.race_form_id)
        .expect("Sunny's Hispanic race");
    let gender = Gender::from_acbs_flags(sunny.acbs_flags);
    let is_child = race.race_flags & 0x04 != 0;

    assert_eq!(gender, Gender::Female);
    assert!(!is_child);
    assert_eq!(
        humanoid_body_paths(GameKind::Fallout3NV, gender, is_child)[0],
        r"meshes\characters\_male\femaleupperbody.nif",
    );
    assert_eq!(
        humanoid_skeleton_path(GameKind::Fallout3NV),
        Some(r"meshes\characters\_male\skeleton.nif"),
        "female bodies retain the shared vanilla skeleton",
    );
}

/// Skyrim+/FO4+ stand on the pre-baked-FaceGen track. Their head comes from
/// per-NPC FaceGen while the body comes from the race's default skin armor,
/// so the KF-era loose-body resolver must return an empty slice.
#[test]
fn body_paths_facegen_era_returns_empty_slice() {
    for game in [
        GameKind::Skyrim,
        GameKind::Fallout4,
        GameKind::Fallout76,
        GameKind::Starfield,
    ] {
        let paths = humanoid_body_paths(game, Gender::Male, false);
        assert!(
            paths.is_empty(),
            "{game:?} should defer body to FaceGen path, got {paths:?}",
        );
    }
}

#[test]
fn idle_kf_path_only_for_kf_era_games() {
    // FNV / FO3 ship `.kf` clips.
    assert!(humanoid_default_idle_kf_path(GameKind::Fallout3NV).is_some());
    assert!(humanoid_default_idle_kf_path(GameKind::Oblivion).is_some());

    // Skyrim+ uses Havok `.hkx` — no `.kf` exists in vanilla.
    // Verified by BSA scan 2026-04-28 (Skyrim SE Meshes0 + Meshes1
    // + Animations BSAs all return 0 `.kf` hits).
    assert!(humanoid_default_idle_kf_path(GameKind::Skyrim).is_none());
    assert!(humanoid_default_idle_kf_path(GameKind::Fallout4).is_none());
    assert!(humanoid_default_idle_kf_path(GameKind::Fallout76).is_none());
    assert!(humanoid_default_idle_kf_path(GameKind::Starfield).is_none());
}

/// AIP-SIT-001: Oblivion holds `chair_leftenter.kf` (the counterpart of
/// FO3/FNV's `chairskirt_leftenter.kf`), not a `dynamicidle_sit` loop, which
/// carries no root channel and leaves the body floating (the M42.0 bug).
#[test]
fn sit_enter_kf_path_covers_the_kf_era_games() {
    assert_eq!(
        sandbox_sit_enter_kf_path(GameKind::Oblivion),
        Some(r"meshes\characters\_male\idleanims\chair_leftenter.kf"),
    );
    assert_eq!(
        sandbox_sit_enter_kf_path(GameKind::Fallout3NV),
        Some(r"meshes\characters\_male\idleanims\chairskirt_leftenter.kf"),
    );
    // Havok-era games have no `.kf` sit clip (Skyrim's `.hkx` is AIP-SIT-002).
    for game in [
        GameKind::Skyrim,
        GameKind::Fallout4,
        GameKind::Fallout76,
        GameKind::Starfield,
    ] {
        assert!(sandbox_sit_enter_kf_path(game).is_none(), "{game:?}");
    }
}

// ── #1658 (SKY-D3-02): prebaked equip state routes inventory through
//    the TPLT chain, identical to the kf-era path. ──────────────────

/// Minimal `NpcRecord` for the equip-state tests (mirrors the 21-field
/// shape; callers tweak template / inventory fields).
fn test_npc(form_id: u32, edid: &str) -> NpcRecord {
    NpcRecord {
        form_id,
        editor_id: edid.to_string(),
        full_name: String::new(),
        model_path: String::new(),
        race_form_id: 0,
        class_form_id: 0,
        voice_form_id: 0,
        factions: Vec::new(),
        inventory: Vec::new(),
        default_outfit: None,
        ai_packages: Vec::new(),
        default_package_list: None,
        death_item_form_id: 0,
        level: 1,
        disposition_base: 50,
        acbs_flags: 0,
        has_script: false,
        script_form_id: 0,
        script_instance: None,
        face_morphs: None,
        runtime_facegen: None,
        template_form_id: 0,
        template_flags: 0,
            template_actors: [0; 13],
        ..Default::default()
    }
}

/// A known (non-leveled) MISC item so `expand_leveled_form_id` lands
/// the form in the inventory (it only pushes forms present in
/// `index.items` or expandable as an LVLI).
fn misc_item(form_id: u32) -> byroredux_plugin::esm::records::ItemRecord {
    byroredux_plugin::esm::records::ItemRecord {
        form_id,
        common: byroredux_plugin::esm::records::common::CommonItemFields::default(),
        kind: ItemKind::Misc,
    }
}

fn weapon_item(form_id: u32, damage: u32) -> byroredux_plugin::esm::records::ItemRecord {
    byroredux_plugin::esm::records::ItemRecord {
        form_id,
        common: byroredux_plugin::esm::records::common::CommonItemFields::default(),
        kind: ItemKind::weapon_stub(damage, 0),
    }
}

#[test]
fn prebaked_equip_state_selects_one_highest_damage_weapon() {
    use byroredux_plugin::esm::records::{EqupRecord, NpcInventoryEntry};

    const NPC: u32 = 0x0100_0010;
    const BATTLEAXE: u32 = 0x0001_CB64;
    const GREATSWORD: u32 = 0x0002_36A5;
    let mut npc = test_npc(NPC, "DraugrWeaponFixture");
    // Deliberately duplicate both candidates, matching the frozen P2 fixture's
    // multiple leveled-list outcomes. Inventory can represent each row, but
    // combat must own exactly one deterministic weapon.
    for form_id in [GREATSWORD, BATTLEAXE, GREATSWORD, BATTLEAXE] {
        npc.inventory.push(NpcInventoryEntry {
            item_form_id: form_id,
            count: 1,
            condition: None,
        });
    }
    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.items.insert(BATTLEAXE, weapon_item(BATTLEAXE, 18));
    index.items.insert(GREATSWORD, weapon_item(GREATSWORD, 17));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    let equipped = state.equipped_weapon.expect("one weapon must be equipped");
    assert_eq!(equipped.base_form_id, BATTLEAXE);
    assert_eq!(equipped.damage, 18.0);
    assert_eq!(
        state
            .inventory
            .get(equipped.inventory_index)
            .map(|stack| stack.base_form_id),
        Some(BATTLEAXE),
        "equipped state must point at the winning inventory row"
    );

    let left_slot = 0x13F43;
    let voice_slot = 0x25BEE;
    for (form_id, editor_id) in [(left_slot, "LeftHand"), (voice_slot, "Voice")] {
        index.equip_slots.insert(form_id, EqupRecord { form_id, editor_id: editor_id.into(), ..Default::default() });
    }
    for (weapon, slot) in [(BATTLEAXE, voice_slot), (GREATSWORD, left_slot)] {
        let ItemKind::Weapon { equip_type, .. } = &mut index.items.get_mut(&weapon).unwrap().kind else {
            unreachable!("the fixture is a weapon")
        };
        *equip_type = slot;
    }
    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    let left = state.equipment_slots.left_hand.and_then(|row| state.inventory.get(row));
    assert_eq!(left.map(|item| item.base_form_id), Some(GREATSWORD), "skip the higher-damage non-hand weapon");
    assert!(state.equipment_slots.weapon.is_none() && state.equipped_weapon.is_none());
}

#[test]
fn skyrim_npc_dual_wield_requires_both_flags_and_a_free_left_hand() {
    use byroredux_plugin::equip::{TEMPLATE_FLAG_USE_AI_DATA, TEMPLATE_FLAG_USE_TRAITS};
    use byroredux_plugin::esm::reader::SubRecord;
    use byroredux_plugin::esm::records::{items::parse_armo, parse_csty, parse_npc, parse_race, EqupRecord, NpcInventoryEntry};

    const RACE: u32 = 0x10;
    const STYLE: u32 = 0x20;
    const TEMPLATE: u32 = 0x30;
    const SWORD: u32 = 0x40;
    const DAGGER: u32 = 0x50;
    const GREATSWORD: u32 = 0x60;
    const SHIELD: u32 = 0x70;
    const LEFT: u32 = 0x13F43;
    const RIGHT: u32 = 0x13F42;
    const BOTH: u32 = 0x13F45;
    const SHIELD_MASK: u32 = 1 << 12;

    let mut index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
    for (form_id, editor_id) in [(LEFT, "LeftHand"), (RIGHT, "RightHand")] {
        index.equip_slots.insert(form_id, EqupRecord { form_id, editor_id: editor_id.into(), ..Default::default() });
    }
    index.equip_slots.insert(BOTH, EqupRecord {
        form_id: BOTH, editor_id: "BothHands".into(), parents: vec![LEFT, RIGHT], use_all_parents: true,
    });
    index.items.insert(SWORD, weapon_item(SWORD, 12));
    index.items.insert(DAGGER, weapon_item(DAGGER, 8));
    let mut greatsword = weapon_item(GREATSWORD, 18);
    if let ItemKind::Weapon { equip_type, .. } = &mut greatsword.kind {
        *equip_type = BOTH;
    }
    index.items.insert(GREATSWORD, greatsword);
    let sub = |sub_type, value: u32| SubRecord { sub_type, data: value.to_le_bytes().to_vec() };
    index.items.insert(SHIELD, parse_armo(
        SHIELD, &[sub(*b"ETYP", LEFT), sub(*b"BOD2", SHIELD_MASK)], GameKind::Skyrim, &None,
    ));
    index.npcs.insert(TEMPLATE, parse_npc(
        TEMPLATE, &[sub(*b"RNAM", RACE), sub(*b"ZNAM", STYLE)], GameKind::Skyrim, &None,
    ));

    let mut npc = test_npc(0x80, "DualWieldFixture");
    npc.template_form_id = TEMPLATE;
    npc.template_flags = TEMPLATE_FLAG_USE_TRAITS | TEMPLATE_FLAG_USE_AI_DATA;
    npc.inventory = vec![
        NpcInventoryEntry { item_form_id: SWORD, count: 1, condition: None },
        NpcInventoryEntry { item_form_id: DAGGER, count: 1, condition: None },
    ];
    fn spawn_equip<'a>(npc: &'a NpcRecord, index: &'a EsmIndex) -> NpcEquipState<'a> {
        build_npc_equip_state(&ResolvedNpc::resolve(npc, index), index, GameKind::Skyrim, Gender::Male)
    }
    let left_weapon = |state: &NpcEquipState<'_>| {
        state.equipment_slots.left_hand.and_then(|row| state.inventory.get(row)).map(|stack| stack.base_form_id)
    };
    for (race_allows, style_allows) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut race_data = vec![0; 164];
        let flags: u32 = if race_allows { 0x4000_0000 } else { 0 };
        race_data[32..36].copy_from_slice(&flags.to_le_bytes());
        index.races.insert(RACE, parse_race(RACE, &[SubRecord { sub_type: *b"DATA", data: race_data }], GameKind::Skyrim, &None));
        let style_flags = if style_allows { 0x05 } else { 0x01 };
        index.combat_styles.insert(STYLE, parse_csty(STYLE, &[sub(*b"DATA", style_flags)], GameKind::Skyrim));

        let state = spawn_equip(&npc, &index);
        assert_eq!(state.equipped_weapon.unwrap().base_form_id, SWORD);
        assert_eq!(left_weapon(&state), (race_allows && style_allows).then_some(DAGGER),
            "race allows {race_allows}, style allows {style_allows}");
    }

    npc.inventory.pop();
    assert_eq!(left_weapon(&spawn_equip(&npc, &index)), None, "one copy fills one hand");
    npc.inventory[0].count = 2;
    let state = spawn_equip(&npc, &index);
    assert_eq!(left_weapon(&state), Some(SWORD), "a second copy can share the inventory row");
    assert_eq!(state.equipped_weapon.unwrap().base_form_id, SWORD);

    npc.inventory.push(NpcInventoryEntry { item_form_id: SHIELD, count: 1, condition: None });
    let state = spawn_equip(&npc, &index);
    assert_eq!(left_weapon(&state), None);
    let shield = state.equipment_slots.at(12).and_then(|row| state.inventory.get(row));
    assert_eq!(shield.map(|stack| stack.base_form_id), Some(SHIELD));

    npc.inventory.push(NpcInventoryEntry { item_form_id: GREATSWORD, count: 1, condition: None });
    let state = spawn_equip(&npc, &index);
    assert_eq!(state.equipped_weapon.unwrap().base_form_id, GREATSWORD);
    assert_eq!(left_weapon(&state), None, "the primary two-hander already occupies both hands");
    assert_eq!(state.equipment_slots.at(12), None, "the two-hander displaces the shield");
}

/// A templated Skyrim NPC with an empty own CNTO and
/// `TEMPLATE_FLAG_USE_INVENTORY` set must inherit its base's gear via
/// the TPLT walk — pre-fix `build_npc_equip_state` read `npc.inventory`
/// directly and the actor spawned naked.
#[test]
fn prebaked_equip_state_inherits_templated_inventory() {
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_plugin::equip::TEMPLATE_FLAG_USE_INVENTORY;
    use byroredux_plugin::esm::records::NpcInventoryEntry;

    const TEMPLATE: u32 = 0x0100_0001;
    const BASE: u32 = 0x0100_0002;
    const GEAR: u32 = 0x0000_AAAA;

    let mut base = test_npc(BASE, "BaseTemplatedNpc");
    base.inventory.push(NpcInventoryEntry {
        item_form_id: GEAR,
        count: 1,
        condition: None,
    });

    let mut templated = test_npc(TEMPLATE, "LvlTemplatedNpc");
    templated.template_form_id = BASE;
    templated.template_flags = TEMPLATE_FLAG_USE_INVENTORY;

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.npcs.insert(BASE, base);
    index.items.insert(GEAR, misc_item(GEAR));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&templated, &index), &index, GameKind::Skyrim, Gender::Male);

    assert_eq!(
        state.inventory.len(),
        1,
        "templated NPC must inherit its base's CNTO via TPLT (#1658) — \
         pre-fix the inventory was empty (naked actor)"
    );
    assert_eq!(
        state
            .inventory
            .get(InventoryIndex(0))
            .map(|s| s.base_form_id),
        Some(GEAR),
        "the inherited gear form must be the one that landed in the inventory"
    );
}

/// Control: an NPC with its own CNTO and no template still equips from
/// its own inventory (the named Bannered Mare NPCs the audit flagged as
/// unaffected). `resolve_inherited_inventory` returns the own inventory
/// when no template applies, so this path is unchanged.
#[test]
fn prebaked_equip_state_uses_own_inventory_without_template() {
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_plugin::esm::records::NpcInventoryEntry;

    const NPC: u32 = 0x0100_0003;
    const GEAR: u32 = 0x0000_BBBB;

    let mut npc = test_npc(NPC, "OwnInventoryNpc");
    npc.inventory.push(NpcInventoryEntry {
        item_form_id: GEAR,
        count: 1,
        condition: None,
    });

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.items.insert(GEAR, misc_item(GEAR));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    assert_eq!(
        state
            .inventory
            .get(InventoryIndex(0))
            .map(|s| s.base_form_id),
        Some(GEAR),
        "no-template NPC equips from its own inventory unchanged"
    );
}

/// #2956 — `stamp_character_components` end-to-end: a templated shell with
/// `Use Stats` set must land `CharacterLevel`/`Background.class_form_id`
/// from the template, and (independently, via `Use Traits`)
/// `Background.race_form_id` from the template too — not the shell's own
/// (deliberately wrong / unresolvable) values.
#[test]
fn stamp_character_components_follows_use_stats_and_use_traits_templates() {
    use byroredux_core::character::{Background, CharacterLevel};
    use byroredux_plugin::equip::{TEMPLATE_FLAG_USE_STATS, TEMPLATE_FLAG_USE_TRAITS};

    const SHELL: u32 = 0x0100_0010;
    const TEMPLATE: u32 = 0x0100_0011;
    const TEMPLATE_CLASS: u32 = 0x0000_C1A5;
    const TEMPLATE_RACE: u32 = 0x0000_2ACE;
    const SHELL_CLASS: u32 = 0xBAD_C1A55; // unresolvable — proves it's ignored
    const SHELL_RACE: u32 = 0xBAD_2ACE; // unresolvable — proves it's ignored

    let mut template = test_npc(TEMPLATE, "BaseTemplatedNpc");
    template.class_form_id = TEMPLATE_CLASS;
    template.race_form_id = TEMPLATE_RACE;
    template.level = 20;
    template.death_item_form_id = 0x0000_DEAD;

    let mut shell = test_npc(SHELL, "LvlTemplatedNpc");
    shell.class_form_id = SHELL_CLASS;
    shell.race_form_id = SHELL_RACE;
    shell.level = 1;
    shell.template_form_id = TEMPLATE;
    shell.template_flags = TEMPLATE_FLAG_USE_STATS | TEMPLATE_FLAG_USE_TRAITS;

    let mut index = EsmIndex::default();
    index.npcs.insert(TEMPLATE, template);

    let mut world = World::new();
    world.register::<CharacterLevel>();
    world.register::<Background>();
    let target = world.spawn();
    stamp_character_components(&mut world, target, &ResolvedNpc::resolve(&shell, &index), &index);

    assert_eq!(
        world.get::<CharacterLevel>(target).unwrap().level,
        20,
        "CharacterLevel must come from the Use-Stats template, not the shell"
    );
    let background = world.get::<Background>(target).unwrap();
    assert_eq!(
        background.class_form_id, TEMPLATE_CLASS,
        "Background.class_form_id must come from the Use-Stats template"
    );
    assert_eq!(
        background.race_form_id, TEMPLATE_RACE,
        "Background.race_form_id must come from the Use-Traits template"
    );
    assert_eq!(
        world.get::<crate::combat::PendingDeathItem>(target).map(|item| item.0),
        Some(0x0000_DEAD),
        "#7809 — the death item is a Use-Traits field"
    );
}

/// Control: no `template_flags` set → both `CharacterLevel` and
/// `Background` keep the NPC's own values, matching pre-#2956 behavior for
/// the common (untemplated, unique-named) NPC.
#[test]
fn stamp_character_components_uses_own_values_without_template_flags() {
    use byroredux_core::character::{Background, CharacterLevel};

    const NPC: u32 = 0x0100_0012;
    const TEMPLATE: u32 = 0x0100_0013;

    let mut template = test_npc(TEMPLATE, "IgnoredTemplate");
    template.class_form_id = 0xBAD_C1A55;
    template.race_form_id = 0xBAD_2ACE;
    template.level = 99;

    let mut npc = test_npc(NPC, "UniqueNpc");
    npc.class_form_id = 0x0000_C1A5;
    npc.race_form_id = 0x0000_2ACE;
    npc.level = 7;
    npc.template_form_id = TEMPLATE; // present, but no flags gate it
    npc.template_flags = 0;

    let mut index = EsmIndex::default();
    index.npcs.insert(TEMPLATE, template);

    let mut world = World::new();
    world.register::<CharacterLevel>();
    world.register::<Background>();
    let target = world.spawn();
    stamp_character_components(&mut world, target, &ResolvedNpc::resolve(&npc, &index), &index);

    assert_eq!(world.get::<CharacterLevel>(target).unwrap().level, 7);
    let background = world.get::<Background>(target).unwrap();
    assert_eq!(background.class_form_id, 0x0000_C1A5);
    assert_eq!(background.race_form_id, 0x0000_2ACE);
}

// ── #2093 (SKY-D3-NEW-01) / #2094 (SKY-D3-NEW-02) — RACE.WNAM skin
//    fallback + displaced-mesh exclusion on the prebaked path. ──────

fn skyrim_armor_item(
    form_id: u32,
    biped_flags: u64,
    armatures: Vec<u32>,
) -> byroredux_plugin::esm::records::ItemRecord {
    byroredux_plugin::esm::records::ItemRecord {
        form_id,
        common: byroredux_plugin::esm::records::common::CommonItemFields::default(),
        kind: ItemKind::Armor {
            female_model_path: String::new(),
            biped_flags,
            dt: 0.0,
            dr: 0,
            health: 0,
            armor_rating_x100: 0,
            equip_type: 0,
            armor_type: Some(1),
            armatures,
        },
    }
}

fn arma(form_id: u32, mesh_path: &str) -> byroredux_plugin::esm::records::ArmaRecord {
    byroredux_plugin::esm::records::ArmaRecord {
        form_id,
        editor_id: String::new(),
        biped_flags: 0,
        general_flags: 0,
        dt: 0,
        dr: 0,
        race_form_id: 0,
        male_biped_model: mesh_path.to_string(),
        female_biped_model: mesh_path.to_string(),
        additional_races: Vec::new(),
    }
}

fn legacy_armor_item(
    form_id: u32,
    biped_flags: u64,
    mesh_path: &str,
) -> byroredux_plugin::esm::records::ItemRecord {
    byroredux_plugin::esm::records::ItemRecord {
        form_id,
        common: byroredux_plugin::esm::records::common::CommonItemFields {
            model_path: mesh_path.to_owned(),
            ..Default::default()
        },
        kind: ItemKind::Armor {
            female_model_path: String::new(),
            biped_flags,
            dt: 0.0,
            dr: 0,
            health: 0,
            armor_rating_x100: 0,
            equip_type: 0,
            armor_type: None,
            armatures: Vec::new(),
        },
    }
}

/// Runtime-FaceGen games now consume the same canonical equip result as the
/// Skyrim+ path. This pins the old path's two important semantics at that
/// shared boundary: authored CNTO counts survive and a winning upper-body
/// armor occupies the slot used to suppress the loose naked torso mesh.
#[test]
fn unified_equip_state_covers_fallout_runtime_body_and_preserves_count() {
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_plugin::esm::records::NpcInventoryEntry;

    const ARMOR: u32 = 0x000A_AAAA;
    const UPPER_BODY: u64 = 1 << 2;
    let mut npc = test_npc(0x000B_BBBB, "RuntimeSkinFixture");
    npc.inventory.push(NpcInventoryEntry {
        item_form_id: ARMOR,
        count: 3,
        condition: None,
    });
    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        ..Default::default()
    };
    index.items.insert(
        ARMOR,
        legacy_armor_item(ARMOR, UPPER_BODY, r"armor\vaultsuit.nif"),
    );

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Fallout3NV, Gender::Female);

    assert!(state.main_body_covered(GameKind::Fallout3NV));
    assert_eq!(state.armor_to_spawn.len(), 1);
    assert_eq!(state.armor_to_spawn[0].form_id, ARMOR);
    assert_eq!(state.armor_to_spawn[0].source_form_id, ARMOR);
    assert_eq!(state.armor_to_spawn[0].model_path, r"armor\vaultsuit.nif");
    assert_eq!(
        state
            .inventory
            .get(InventoryIndex(0))
            .map(|stack| stack.count),
        Some(3),
        "the unified builder must retain runtime CNTO stack counts"
    );
}

/// The Hulda/Mikael scenario from the audit: OTFT covers only Feet
/// (`0x80`), so without a `WNAM` skin fallback the NPC has zero mesh
/// source for torso/hands. With the fallback wired, the race skin
/// (covering the non-overlapping Torso+Hands bits) and the feet
/// armor both survive into `armor_to_spawn`.
#[test]
fn prebaked_race_skin_remains_intrinsic_through_equip_and_corpse_loot() {
    const RACE: u32 = 0x0100_0020;
    const SKIN: u32 = 0x0100_0021;
    const SKIN_ARMA: u32 = 0x0100_0022;
    const FEET: u32 = 0x0100_0023;
    const FEET_ARMA: u32 = 0x0100_0024;
    const TORSO_HANDS: u64 = 0x0004 | 0x0010;
    const FEET_BIT: u64 = 0x0080;

    let mut race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RACE,
        editor_id: String::new(),
        full_name: String::new(),
        keywords: Vec::new(),
        description: String::new(),
        skill_bonuses: Vec::new(),
        body_models: Vec::new(),
        skeleton_models: Default::default(),
        head_part_textures: Vec::new(),
        body_part_textures: Vec::new(),
        tail_models: Default::default(),
        head_parts: Vec::new(),
        base_head_parts: Vec::new(),
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        race_flags: 0,
        starting_health: None,
        starting_magicka: None,
        starting_stamina: None,
        base_attributes: None,
        default_hair: None,
        voice_forms: None,
        facegen_main_clamp: None,
        facegen_face_clamp: None,
        race_reactions: Vec::new(),
        default_skin: None,
        body_part_form: None,
        spells: Vec::new(),
        subgraph_template: None,
        subgraph_additive: None,
        subgraph_data: Vec::new(),
        bleedout: None,
    };
    race.default_skin = Some(SKIN);

    let mut npc = test_npc(0x0100_0025, "SkinFallbackNpc");
    npc.race_form_id = RACE;
    npc.inventory
        .push(byroredux_plugin::esm::records::NpcInventoryEntry {
            item_form_id: FEET,
            count: 1,
            condition: None,
        });

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(RACE, race);
    index
        .items
        .insert(SKIN, skyrim_armor_item(SKIN, TORSO_HANDS, vec![SKIN_ARMA]));
    index
        .armor_addons
        .insert(SKIN_ARMA, arma(SKIN_ARMA, r"actors\character\skin.nif"));
    index
        .items
        .insert(FEET, skyrim_armor_item(FEET, FEET_BIT, vec![FEET_ARMA]));
    index
        .armor_addons
        .insert(FEET_ARMA, arma(FEET_ARMA, r"armor\boots\boots.nif"));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);

    assert_eq!(
        state.armor_to_spawn.len(),
        2,
        "non-overlapping skin + feet armor must both queue a mesh, got {:?}",
        state
            .armor_to_spawn
            .iter()
            .map(|a| a.model_path)
            .collect::<Vec<_>>()
    );
    assert!(
        state
            .armor_to_spawn
            .iter()
            .any(|a| a.model_path == r"actors\character\skin.nif" && a.intrinsic_skin),
        "race skin must fall back to cover the torso/hands OTFT/CNTO left uncovered"
    );
    assert!(
        state
            .armor_to_spawn
            .iter()
            .any(|a| a.model_path == r"armor\boots\boots.nif" && !a.intrinsic_skin),
        "the actually-equipped feet armor must still spawn"
    );
    assert_eq!(
        state
            .armor_to_spawn
            .iter()
            .find(|armor| armor.form_id == SKIN)
            .unwrap()
            .hidden_biped_mask,
        0,
        "gear outside the skin's authored slots must not hide skin partitions"
    );
    assert_eq!(state.inventory.len(), 1, "only boots belong in inventory");
    assert_eq!(state.inventory.items[0].base_form_id, FEET);
    assert_eq!(state.equipment_slots.occupants[7], Some(InventoryIndex(0)));
    assert!(state.equipment_slots.occupants[2].is_none());
    assert!(state.equipment_slots.occupants[4].is_none());
    assert!(state.armor_to_spawn.iter().all(|part| {
        if part.intrinsic_skin {
            part.inv_idx.is_none()
        } else {
            part.inv_idx == Some(InventoryIndex(0))
        }
    }));

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    let player = world.spawn();
    let corpse = world.spawn();
    world.insert_resource(crate::systems::PlayerEntity(Some(player)));
    world.insert(player, Inventory::new());
    world.insert(corpse, state.inventory);
    world.insert(corpse, state.equipment_slots);
    world.insert(corpse, Dead);
    world.insert(
        corpse,
        byroredux_scripting::ActivateEvent { activator: player },
    );
    crate::inventory::container_loot_system(&world, 0.0);
    crate::inventory::container_loot_system(&world, 0.0);
    let loot = world.get::<Inventory>(player).unwrap();
    assert_eq!(loot.len(), 1);
    assert_eq!(loot.items[0].base_form_id, FEET);
    assert!(world.get::<Inventory>(corpse).unwrap().is_empty());
    assert_eq!(
        world
            .get::<byroredux_scripting::EquipmentEventBatch>(corpse)
            .unwrap()
            .0,
        vec![byroredux_scripting::EquipmentChange {
            item_form_id: FEET,
            equipped: false,
        }]
    );

    // Do not blacklist the skin FormID: an explicitly authored inventory
    // copy is a real item, independent of the intrinsic RACE.WNAM layer.
    npc.inventory
        .push(byroredux_plugin::esm::records::NpcInventoryEntry {
            item_form_id: SKIN,
            count: 1,
            condition: None,
        });
    let explicit = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    assert_eq!(explicit.inventory.len(), 2);
    assert_eq!(explicit.inventory.items[1].base_form_id, SKIN);
    assert!(explicit.armor_to_spawn.iter().any(|part| {
        part.form_id == SKIN && !part.intrinsic_skin && part.inv_idx == Some(InventoryIndex(1))
    }));

    const WEAPON: u32 = 0x0100_0026;
    npc.inventory.pop();
    npc.inventory
        .push(byroredux_plugin::esm::records::NpcInventoryEntry {
            item_form_id: WEAPON,
            count: 1,
            condition: None,
        });
    index.items.insert(WEAPON, weapon_item(WEAPON, 18));
    let armed = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    let weapon = armed.equipped_weapon.unwrap();
    assert_eq!(weapon.inventory_index, InventoryIndex(1));
    assert_eq!(
        armed
            .inventory
            .get(weapon.inventory_index)
            .unwrap()
            .base_form_id,
        WEAPON
    );
}

/// Regression for #4092 (D5-01). `build_npc_equip_state` must use its
/// `race_form_id` PARAMETER for the default-skin lookup and every
/// `resolve_armor_meshes` race match — not `npc.race_form_id` — because
/// the caller is now responsible for resolving `Use Traits` before calling
/// in (`stamp_character_components`'s `Background` already does the same
/// resolution independently). Construct an NPC whose own `race_form_id`
/// points at a race with NO default skin, and pass a *different*,
/// resolved `race_form_id` that does have one: the skin must come from
/// the resolved race, proving the function honours the parameter over the
/// shell's own field.
#[test]
fn prebaked_equip_state_uses_the_passed_race_form_id_not_the_shells_own() {
    const SHELL_RACE: u32 = 0x0100_0030;
    const RESOLVED_RACE: u32 = 0x0100_0031;
    const SKIN: u32 = 0x0100_0032;
    const SKIN_ARMA: u32 = 0x0100_0033;
    const TORSO_HANDS: u64 = 0x0004 | 0x0010;

    let shell_race = byroredux_plugin::esm::records::RaceRecord {
        form_id: SHELL_RACE,
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        default_skin: None, // the shell's own race has NO skin
        ..Default::default()
    };
    let resolved_race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RESOLVED_RACE,
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        default_skin: Some(SKIN),
        ..Default::default()
    };

    let mut npc = test_npc(0x0100_0034, "WrongRaceOnShellNpc");
    npc.race_form_id = SHELL_RACE; // deliberately the WRONG race
    // #4457 — the equip state takes its race from the resolved record's
    // "Use Traits" terminal, so model the actual mechanism: the shell
    // inherits traits from a base whose race is the resolved one.
    npc.template_form_id = 0x0100_0035;
    npc.template_flags = byroredux_plugin::equip::TEMPLATE_FLAG_USE_TRAITS;
    let mut traits_base = test_npc(0x0100_0035, "TraitsBase");
    traits_base.race_form_id = RESOLVED_RACE;

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(SHELL_RACE, shell_race);
    index.races.insert(RESOLVED_RACE, resolved_race);
    index.npcs.insert(traits_base.form_id, traits_base);
    index
        .items
        .insert(SKIN, skyrim_armor_item(SKIN, TORSO_HANDS, vec![SKIN_ARMA]));
    index.armor_addons.insert(
        SKIN_ARMA,
        arma(SKIN_ARMA, r"actors\character\resolved_skin.nif"),
    );

    // Resolve through the "Use Traits" chain — exactly what the spawn
    // boundary hands the equip state in production.
    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);

    assert!(
        state
            .armor_to_spawn
            .iter()
            .any(|a| a.model_path == r"actors\character\resolved_skin.nif"),
        "the resolved race's skin must spawn even though the shell's own \
         race_form_id points at a different, skin-less race — got {:?}",
        state
            .armor_to_spawn
            .iter()
            .map(|a| a.model_path)
            .collect::<Vec<_>>()
    );
}

/// #5359 — a per-NPC `NPC_.WNAM` skin (the CK Traits-tab "Skin" field)
/// overrides the race's `RACE.WNAM` default as the intrinsic body layer:
/// both are authored here and only the WNAM armor may spawn. The
/// override itself rides the Use-Traits terminal, so a templated shell
/// (Use Traits set, no WNAM of its own) wears its terminal's skin —
/// the Alduin / SkinDraugrMale05 authoring shape.
#[test]
fn prebaked_npc_wnam_skin_overrides_the_race_default_and_follows_the_traits_terminal() {
    const RACE: u32 = 0x0100_0050;
    const RACE_SKIN: u32 = 0x0100_0051;
    const RACE_SKIN_ARMA: u32 = 0x0100_0052;
    const WORN: u32 = 0x0100_0053;
    const WORN_ARMA: u32 = 0x0100_0054;
    const TORSO_HANDS: u64 = 0x0004 | 0x0010;

    let race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RACE,
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        default_skin: Some(RACE_SKIN),
        ..Default::default()
    };

    // Direct authoring: the shell's own WNAM wins over the race default.
    let mut npc = test_npc(0x0100_0055, "AuthoredSkinNpc");
    npc.race_form_id = RACE;
    npc.worn_skin = Some(WORN);

    // Template authoring: the shell carries no WNAM; its Use-Traits
    // terminal does (the flag governs inheriting the Skin field, same
    // as the race itself).
    let mut shell = test_npc(0x0100_0056, "TemplatedSkinNpc");
    shell.race_form_id = RACE;
    shell.template_form_id = 0x0100_0057;
    shell.template_flags = byroredux_plugin::equip::TEMPLATE_FLAG_USE_TRAITS;
    let mut traits_base = test_npc(0x0100_0057, "TraitsBaseWithSkin");
    traits_base.race_form_id = RACE;
    traits_base.worn_skin = Some(WORN);

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(RACE, race);
    index.npcs.insert(traits_base.form_id, traits_base);
    index.items.insert(
        RACE_SKIN,
        skyrim_armor_item(RACE_SKIN, TORSO_HANDS, vec![RACE_SKIN_ARMA]),
    );
    index.armor_addons.insert(
        RACE_SKIN_ARMA,
        arma(RACE_SKIN_ARMA, r"actors\character\race_skin.nif"),
    );
    index
        .items
        .insert(WORN, skyrim_armor_item(WORN, TORSO_HANDS, vec![WORN_ARMA]));
    index.armor_addons.insert(
        WORN_ARMA,
        arma(WORN_ARMA, r"actors\character\worn_skin.nif"),
    );

    for (label, subject) in [("authored", &npc), ("templated", &shell)] {
        let state = build_npc_equip_state(
            &ResolvedNpc::resolve(subject, &index),
            &index,
            GameKind::Skyrim,
            Gender::Male,
        );
        let meshes: Vec<&str> = state.armor_to_spawn.iter().map(|a| a.model_path).collect();
        assert_eq!(
            meshes,
            vec![r"actors\character\worn_skin.nif"],
            "{label}: the WNAM skin must replace the race default as the \
             intrinsic layer"
        );
        assert_eq!(
            state.armor_to_spawn[0].form_id, WORN,
            "{label}: the spawned intrinsic armor is the authored WNAM ARMO"
        );
        assert!(state.armor_to_spawn[0].intrinsic_skin);
    }
}

/// A single race-skin NIF commonly contains several dismember partitions.
/// Torso armor must hide only the torso partition while the same skin mesh
/// remains queued to supply uncovered hands.
#[test]
fn prebaked_equip_state_marks_only_partially_displaced_skin_slots() {
    const RACE: u32 = 0x0100_0040;
    const SKIN: u32 = 0x0100_0041;
    const SKIN_ARMA: u32 = 0x0100_0042;
    const TORSO: u32 = 0x0100_0043;
    const TORSO_ARMA: u32 = 0x0100_0044;
    const TORSO_BIT: u64 = 0x0004;
    const HANDS_BIT: u64 = 0x0010;

    let race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RACE,
        editor_id: String::new(),
        full_name: String::new(),
        keywords: Vec::new(),
        description: String::new(),
        skill_bonuses: Vec::new(),
        body_models: Vec::new(),
        skeleton_models: Default::default(),
        head_part_textures: Vec::new(),
        body_part_textures: Vec::new(),
        tail_models: Default::default(),
        head_parts: Vec::new(),
        base_head_parts: Vec::new(),
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        race_flags: 0,
        starting_health: None,
        starting_magicka: None,
        starting_stamina: None,
        base_attributes: None,
        default_hair: None,
        voice_forms: None,
        facegen_main_clamp: None,
        facegen_face_clamp: None,
        race_reactions: Vec::new(),
        default_skin: Some(SKIN),
        body_part_form: None,
        spells: Vec::new(),
        subgraph_template: None,
        subgraph_additive: None,
        subgraph_data: Vec::new(),
        bleedout: None,
    };
    let mut npc = test_npc(0x0100_0045, "PartialSkinDisplacementNpc");
    npc.race_form_id = RACE;
    npc.inventory
        .push(byroredux_plugin::esm::records::NpcInventoryEntry {
            item_form_id: TORSO,
            count: 1,
            condition: None,
        });

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(RACE, race);
    index.items.insert(
        SKIN,
        skyrim_armor_item(SKIN, TORSO_BIT | HANDS_BIT, vec![SKIN_ARMA]),
    );
    index
        .armor_addons
        .insert(SKIN_ARMA, arma(SKIN_ARMA, r"actors\character\skin.nif"));
    index
        .items
        .insert(TORSO, skyrim_armor_item(TORSO, TORSO_BIT, vec![TORSO_ARMA]));
    index
        .armor_addons
        .insert(TORSO_ARMA, arma(TORSO_ARMA, r"armor\robe\robe.nif"));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    assert_eq!(state.armor_to_spawn.len(), 2);
    let skin = state
        .armor_to_spawn
        .iter()
        .find(|armor| armor.form_id == SKIN)
        .unwrap();
    assert_eq!(u64::from(skin.hidden_biped_mask), TORSO_BIT);
    assert_eq!(u64::from(skin.hidden_biped_mask) & HANDS_BIT, 0);
    assert_eq!(state.restore_skin_paths, vec![r"actors\character\skin.nif"]);
}

/// Fallout 4's naked skin is two addons over one ARMO: `NakedTorso` on the
/// body slot and `NakedHands` on the two hand slots. An outfit on the body
/// slot covers every slot of the torso addon, so the torso mesh is not drawn,
/// rather than only having partitions hidden: the Fallout 4 body tags no
/// segment with a biped slot, so nothing was hidden and the naked body drew
/// inside every outfit. The hands stay, and looting can still restore the
/// torso.
#[test]
fn an_outfit_covering_a_skin_addons_every_slot_drops_that_addon_only() {
    const RACE: u32 = 0x0100_0070;
    const SKIN: u32 = 0x0100_0071;
    const TORSO_ADDON: u32 = 0x0100_0072;
    const HANDS_ADDON: u32 = 0x0100_0073;
    const OUTFIT: u32 = 0x0100_0074;
    const OUTFIT_ADDON: u32 = 0x0100_0075;
    const BODY: u64 = 0x0008;
    const HANDS: u64 = 0x0030;

    let mut npc = test_npc(0x0100_0076, "Fo4OutfitOverNakedSkin");
    npc.race_form_id = RACE;
    npc.inventory.push(byroredux_plugin::esm::records::NpcInventoryEntry {
        item_form_id: OUTFIT,
        count: 1,
        condition: None,
    });
    let mut index = EsmIndex { game: GameKind::Fallout4, ..Default::default() };
    index.races.insert(
        RACE,
        byroredux_plugin::esm::records::RaceRecord { form_id: RACE, default_skin: Some(SKIN), ..Default::default() },
    );
    index.items.insert(SKIN, skyrim_armor_item(SKIN, BODY | HANDS, vec![TORSO_ADDON, HANDS_ADDON]));
    // `NakedTorso` also claims the two dismemberment slots 52 and 53, outside the skin's mask.
    for (form_id, slots, path) in [
        (TORSO_ADDON, BODY | 0x00c0_0000, r"actors\character\characterassets\malebody.nif"),
        (HANDS_ADDON, HANDS, r"actors\character\characterassets\malehands.nif"),
        (OUTFIT_ADDON, BODY | 0x4000_0000, r"clothes\vaulttecscientist\vtscientistoutfit.nif"),
    ] {
        let mut addon = arma(form_id, path);
        addon.biped_flags = slots;
        addon.race_form_id = RACE;
        index.armor_addons.insert(form_id, addon);
    }
    index.items.insert(OUTFIT, skyrim_armor_item(OUTFIT, BODY | 0xf800, vec![OUTFIT_ADDON]));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Fallout4, Gender::Male);

    let mut drawn: Vec<&str> = state.armor_to_spawn.iter().map(|armor| armor.model_path).collect();
    drawn.sort_unstable();
    assert_eq!(
        drawn,
        [r"actors\character\characterassets\malehands.nif", r"clothes\vaulttecscientist\vtscientistoutfit.nif"]
    );
    assert!(
        state.restore_skin_paths.contains(&r"actors\character\characterassets\malebody.nif"),
        "a looted outfit restores the torso: {:?}",
        state.restore_skin_paths
    );
}

/// #7825 (SF-2026-12-07-D4-01) — Starfield's `Skin_Naked` authors only the body bit and
/// `AA_Naked_Hands` claims the hand bit alone, so the hands addon's slots miss the ARMO's mask.
/// It used to inherit the ARMO's mask, and any outfit on the body bit dropped the hands mesh.
/// An outfit on the body bit keeps the hands; one that also covers the hand bit hides them.
#[test]
fn a_skin_addon_outside_the_skin_mask_keeps_its_own_slots() {
    const RACE: u32 = 0x0100_0080;
    const SKIN: u32 = 0x0100_0081;
    const BODY_ADDON: u32 = 0x0100_0082;
    const HANDS_ADDON: u32 = 0x0100_0083;
    const SUIT: u32 = 0x0100_0084;
    const SUIT_ADDON: u32 = 0x0100_0085;
    const GLOVES: u32 = 0x0100_0086;
    const GLOVES_ADDON: u32 = 0x0100_0087;
    const BODY: u64 = 1 << 3;
    const HANDS: u64 = 1 << 6;
    const BODY_MESH: &str = r"actors\human\body.nif";
    const HANDS_MESH: &str = r"actors\human\hands.nif";

    let drawn = |worn: &[u32]| {
        let mut npc = test_npc(0x0100_0088, "StarfieldSkinHands");
        npc.race_form_id = RACE;
        for &item_form_id in worn {
            npc.inventory.push(byroredux_plugin::esm::records::NpcInventoryEntry {
                item_form_id,
                count: 1,
                condition: None,
            });
        }
        let mut index = EsmIndex { game: GameKind::Starfield, ..Default::default() };
        index.races.insert(
            RACE,
            byroredux_plugin::esm::records::RaceRecord { form_id: RACE, default_skin: Some(SKIN), ..Default::default() },
        );
        index.items.insert(SKIN, skyrim_armor_item(SKIN, BODY, vec![BODY_ADDON, HANDS_ADDON]));
        index.items.insert(SUIT, skyrim_armor_item(SUIT, BODY, vec![SUIT_ADDON]));
        index.items.insert(GLOVES, skyrim_armor_item(GLOVES, HANDS, vec![GLOVES_ADDON]));
        for (form_id, slots, path) in [
            (BODY_ADDON, BODY, BODY_MESH),
            (HANDS_ADDON, HANDS, HANDS_MESH),
            (SUIT_ADDON, BODY, r"clothes\suit.nif"),
            (GLOVES_ADDON, HANDS, r"clothes\gloves.nif"),
        ] {
            let mut addon = arma(form_id, path);
            addon.biped_flags = slots;
            addon.race_form_id = RACE;
            index.armor_addons.insert(form_id, addon);
        }
        let state =
            build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Starfield, Gender::Male);
        let mut paths: Vec<&str> = state.armor_to_spawn.iter().map(|armor| armor.model_path).collect();
        paths.sort_unstable();
        paths.into_iter().map(str::to_owned).collect::<Vec<String>>()
    };

    assert_eq!(drawn(&[]), [BODY_MESH, HANDS_MESH].map(str::to_owned), "unclothed: body and hands");
    assert_eq!(drawn(&[SUIT]), [HANDS_MESH, r"clothes\suit.nif"].map(str::to_owned), "a body-slot suit leaves the hands");
    assert_eq!(
        drawn(&[SUIT, GLOVES]),
        [r"clothes\gloves.nif", r"clothes\suit.nif"].map(str::to_owned),
        "gloves on the hand bit hide the naked hands"
    );
}

/// #3408 (SKY-2026-08-27b-D3-01) — a creature race whose default skin
/// authors `BOD2 == 0` must keep its body mesh.
///
/// `EquipmentSlots::equip` iterates the SET bits of the mask, so a zero mask
/// occupies nothing, so the #2094 occupancy retain could never be satisfied
/// and the mesh was discarded unconditionally. On real `Skyrim.esm` this hit
/// 351 of 5,118 NPC_ records — every Draugr, sabrecat, skeever, frostbite
/// spider and slaughterfish — of which 170 ended with no mesh source at all.
#[test]
fn prebaked_equip_state_keeps_zero_mask_race_skin() {
    const RACE: u32 = 0x0100_0060;
    const SKIN: u32 = 0x0100_0061;
    const SKIN_ARMA: u32 = 0x0100_0062;

    let mut race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RACE,
        editor_id: "DraugrRaceFixture".to_string(),
        full_name: String::new(),
        keywords: Vec::new(),
        description: String::new(),
        skill_bonuses: Vec::new(),
        body_models: Vec::new(),
        skeleton_models: Default::default(),
        head_part_textures: Vec::new(),
        body_part_textures: Vec::new(),
        tail_models: Default::default(),
        head_parts: Vec::new(),
        base_head_parts: Vec::new(),
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        race_flags: 0,
        starting_health: None,
        starting_magicka: None,
        starting_stamina: None,
        base_attributes: None,
        default_hair: None,
        voice_forms: None,
        facegen_main_clamp: None,
        facegen_face_clamp: None,
        race_reactions: Vec::new(),
        default_skin: None,
        body_part_form: None,
        spells: Vec::new(),
        subgraph_template: None,
        subgraph_additive: None,
        subgraph_data: Vec::new(),
        bleedout: None,
    };
    race.default_skin = Some(SKIN);

    let mut npc = test_npc(0x0100_0063, "ZeroMaskSkinNpc");
    npc.race_form_id = RACE;

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(RACE, race);
    // `SkinDraugr` (0x00016EE3) ships exactly this shape: BOD2 == 0 with a
    // real ARMA behind it.
    index
        .items
        .insert(SKIN, skyrim_armor_item(SKIN, 0, vec![SKIN_ARMA]));
    index.armor_addons.insert(
        SKIN_ARMA,
        arma(SKIN_ARMA, r"actors\draugr\character assets\draugr.nif"),
    );

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    assert_eq!(
        state.armor_to_spawn.len(),
        1,
        "a BOD2==0 race skin claims no biped bit, so the #2094 occupancy \
         filter has no opinion about it — it must not be dropped (#3408)"
    );
    assert_eq!(state.armor_to_spawn[0].form_id, SKIN);
    assert!(
        state.inventory.is_empty(),
        "zero-mask creature skin is not loot"
    );
    assert_eq!(state.equipment_slots.equipped_indices().count(), 0);
    assert!(state.armor_to_spawn[0].inv_idx.is_none());
    assert_eq!(
        state.armor_to_spawn[0].hidden_biped_mask, 0,
        "nothing can displace a mask that claims no region"
    );
}

/// The #3408 exemption must not disable the #2094 filter for the ordinary
/// case: a skin with a real mask, fully covered by gear, is still dropped.
#[test]
fn zero_mask_exemption_does_not_disable_the_occupancy_filter() {
    const RACE: u32 = 0x0100_0070;
    const SKIN: u32 = 0x0100_0071;
    const SKIN_ARMA: u32 = 0x0100_0072;
    const TORSO: u32 = 0x0100_0073;
    const TORSO_ARMA: u32 = 0x0100_0074;
    const TORSO_BIT: u64 = 0x0004;

    let mut race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RACE,
        editor_id: String::new(),
        full_name: String::new(),
        keywords: Vec::new(),
        description: String::new(),
        skill_bonuses: Vec::new(),
        body_models: Vec::new(),
        skeleton_models: Default::default(),
        head_part_textures: Vec::new(),
        body_part_textures: Vec::new(),
        tail_models: Default::default(),
        head_parts: Vec::new(),
        base_head_parts: Vec::new(),
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        race_flags: 0,
        starting_health: None,
        starting_magicka: None,
        starting_stamina: None,
        base_attributes: None,
        default_hair: None,
        voice_forms: None,
        facegen_main_clamp: None,
        facegen_face_clamp: None,
        race_reactions: Vec::new(),
        default_skin: None,
        body_part_form: None,
        spells: Vec::new(),
        subgraph_template: None,
        subgraph_additive: None,
        subgraph_data: Vec::new(),
        bleedout: None,
    };
    race.default_skin = Some(SKIN);

    let mut npc = test_npc(0x0100_0075, "FullyDisplacedSkinNpc");
    npc.race_form_id = RACE;
    npc.inventory
        .push(byroredux_plugin::esm::records::NpcInventoryEntry {
            item_form_id: TORSO,
            count: 1,
            condition: None,
        });

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(RACE, race);
    index
        .items
        .insert(SKIN, skyrim_armor_item(SKIN, TORSO_BIT, vec![SKIN_ARMA]));
    index
        .armor_addons
        .insert(SKIN_ARMA, arma(SKIN_ARMA, r"actors\character\skin.nif"));
    index
        .items
        .insert(TORSO, skyrim_armor_item(TORSO, TORSO_BIT, vec![TORSO_ARMA]));
    index
        .armor_addons
        .insert(TORSO_ARMA, arma(TORSO_ARMA, r"armor\robe\robe.nif"));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    assert!(
        !state
            .armor_to_spawn
            .iter()
            .any(|armor| armor.form_id == SKIN),
        "a skin with a real mask, fully covered by gear, is still displaced"
    );
    assert_eq!(
        state.restore_skin_paths,
        vec![r"actors\character\skin.nif"],
        "fully suppressed body must still have a restoration recipe"
    );
}

/// #3409 (SKY-2026-08-27b-D3-02) — the pre-baked FaceGen head's own
/// displacement mask. Vanilla `Skyrim.esm` masks, measured:
///   closed helm (Dwarven / Daedric / Nord Plate / Guard FullReach) = bits
///   0,1,12,13; open helm (Iron / Hide / Studded / Steel light) = bits 1,12;
///   circlet = bit 12; `SkinNaked` = bits 0,2,3,7.
fn facegen_mask_fixture(helmet_bits: u64, skin_bits: u64) -> u32 {
    const RACE: u32 = 0x0100_0080;
    const SKIN: u32 = 0x0100_0081;
    const SKIN_ARMA: u32 = 0x0100_0082;
    const HELM: u32 = 0x0100_0083;
    const HELM_ARMA: u32 = 0x0100_0084;

    let mut race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RACE,
        editor_id: String::new(),
        full_name: String::new(),
        keywords: Vec::new(),
        description: String::new(),
        skill_bonuses: Vec::new(),
        body_models: Vec::new(),
        skeleton_models: Default::default(),
        head_part_textures: Vec::new(),
        body_part_textures: Vec::new(),
        tail_models: Default::default(),
        head_parts: Vec::new(),
        base_head_parts: Vec::new(),
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        race_flags: 0,
        starting_health: None,
        starting_magicka: None,
        starting_stamina: None,
        base_attributes: None,
        default_hair: None,
        voice_forms: None,
        facegen_main_clamp: None,
        facegen_face_clamp: None,
        race_reactions: Vec::new(),
        default_skin: None,
        body_part_form: None,
        spells: Vec::new(),
        subgraph_template: None,
        subgraph_additive: None,
        subgraph_data: Vec::new(),
        bleedout: None,
    };
    race.default_skin = Some(SKIN);

    let mut npc = test_npc(0x0100_0085, "FacegenMaskNpc");
    npc.race_form_id = RACE;
    if helmet_bits != 0 {
        npc.inventory
            .push(byroredux_plugin::esm::records::NpcInventoryEntry {
                item_form_id: HELM,
                count: 1,
                condition: None,
            });
    }

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(RACE, race);
    index
        .items
        .insert(SKIN, skyrim_armor_item(SKIN, skin_bits, vec![SKIN_ARMA]));
    index
        .armor_addons
        .insert(SKIN_ARMA, arma(SKIN_ARMA, r"actors\character\skin.nif"));
    index
        .items
        .insert(HELM, skyrim_armor_item(HELM, helmet_bits, vec![HELM_ARMA]));
    index
        .armor_addons
        .insert(HELM_ARMA, arma(HELM_ARMA, r"armor\iron\helmet.nif"));

    build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male)
    .facegen_hidden_mask
}

/// The race skin's OWN bits must never reach the head's mask. `SkinNaked`
/// authors bit 0 (Head) and 47 of Skyrim's 99 races point `WNAM` at a skin
/// that does — folding those in would hide partition 130 and delete the face
/// of most humanoid NPCs.
#[test]
fn facegen_mask_excludes_the_race_skin_own_bits() {
    const SKIN_NAKED: u64 = 0b1000_1101; // bits 0, 2, 3, 7
    assert_eq!(
        facegen_mask_fixture(0, SKIN_NAKED),
        0,
        "an unarmoured NPC must hide nothing on their own head"
    );
}

/// An OPEN helm (bits 1 + 12) hides the hair partition and leaves the face:
/// bit 0 stays with the skin because the helmet never claimed it.
#[test]
fn facegen_mask_open_helm_hides_hair_but_not_the_face() {
    const OPEN_HELM: u64 = 0b0001_0000_0000_0010; // bits 1, 12
    const SKIN_NAKED: u64 = 0b1000_1101;
    let mask = facegen_mask_fixture(OPEN_HELM, SKIN_NAKED);
    assert_eq!(
        mask & (1 << 1),
        1 << 1,
        "hair (partition 131) must be hidden"
    );
    assert_eq!(
        mask & 1,
        0,
        "the face (partition 130) must survive an open helm — bit 0 is still \
         the skin's, so nothing displaced it"
    );
}

/// A CLOSED helm (bits 0,1,12,13) displaces bit 0 from the skin, so the head
/// and beard partitions go too — which is correct: those helms ship their own
/// partition-30 geometry (Dwarven: 1514 triangles) to replace them.
#[test]
fn facegen_mask_closed_helm_displaces_the_head_bit() {
    const CLOSED_HELM: u64 = 0b0011_0000_0000_0011; // bits 0, 1, 12, 13
    const SKIN_NAKED: u64 = 0b1000_1101;
    let mask = facegen_mask_fixture(CLOSED_HELM, SKIN_NAKED);
    assert_eq!(
        mask & 1,
        1,
        "a closed helm claims bit 0 and replaces the head"
    );
    assert_eq!(mask & (1 << 1), 1 << 1, "hair too");
    assert_eq!(mask & (1 << 13), 1 << 13, "ears too");
}

/// #2094 (SKY-D3-NEW-02) — when the equipped gear fully overlaps the
/// race skin's biped bit, the skin is displaced and must NOT spawn a
/// second (z-fighting) mesh alongside the winner.
#[test]
fn prebaked_equip_state_drops_skin_mesh_fully_displaced_by_gear() {
    const RACE: u32 = 0x0100_0030;
    const SKIN: u32 = 0x0100_0031;
    const SKIN_ARMA: u32 = 0x0100_0032;
    const TORSO: u32 = 0x0100_0033;
    const TORSO_ARMA: u32 = 0x0100_0034;
    const TORSO_BIT: u64 = 0x0004;

    let mut race = byroredux_plugin::esm::records::RaceRecord {
        form_id: RACE,
        editor_id: String::new(),
        full_name: String::new(),
        keywords: Vec::new(),
        description: String::new(),
        skill_bonuses: Vec::new(),
        body_models: Vec::new(),
        skeleton_models: Default::default(),
        head_part_textures: Vec::new(),
        body_part_textures: Vec::new(),
        tail_models: Default::default(),
        head_parts: Vec::new(),
        base_head_parts: Vec::new(),
        base_height: (1.0, 1.0),
        base_weight: (1.0, 1.0),
        race_flags: 0,
        starting_health: None,
        starting_magicka: None,
        starting_stamina: None,
        base_attributes: None,
        default_hair: None,
        voice_forms: None,
        facegen_main_clamp: None,
        facegen_face_clamp: None,
        race_reactions: Vec::new(),
        default_skin: None,
        body_part_form: None,
        spells: Vec::new(),
        subgraph_template: None,
        subgraph_additive: None,
        subgraph_data: Vec::new(),
        bleedout: None,
    };
    race.default_skin = Some(SKIN);

    let mut npc = test_npc(0x0100_0035, "SkinDisplacedNpc");
    npc.race_form_id = RACE;
    npc.inventory
        .push(byroredux_plugin::esm::records::NpcInventoryEntry {
            item_form_id: TORSO,
            count: 1,
            condition: None,
        });

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.races.insert(RACE, race);
    index
        .items
        .insert(SKIN, skyrim_armor_item(SKIN, TORSO_BIT, vec![SKIN_ARMA]));
    index
        .armor_addons
        .insert(SKIN_ARMA, arma(SKIN_ARMA, r"actors\character\skin.nif"));
    index
        .items
        .insert(TORSO, skyrim_armor_item(TORSO, TORSO_BIT, vec![TORSO_ARMA]));
    index
        .armor_addons
        .insert(TORSO_ARMA, arma(TORSO_ARMA, r"armor\robe\robe.nif"));

    let state = build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);

    assert_eq!(
        state.armor_to_spawn.len(),
        1,
        "the skin's fully-overlapping bit must be displaced, leaving only the winner, got {:?}",
        state
            .armor_to_spawn
            .iter()
            .map(|a| a.model_path)
            .collect::<Vec<_>>()
    );
    assert_eq!(state.armor_to_spawn[0].model_path, r"armor\robe\robe.nif");
}

// ── #2052 / TD1-003 — `apply_ai_package_behavior` shared helper ───
//
// Extracted out of the old synchronous `spawn_npc_entity` wrapper
// (removed under #3747 — the logic now lives in `NpcSpawnJob`'s runtime
// recipe) and now also called by the prebaked recipe (which previously
// had no AI-package gating at all — the SIBLING gap the issue flagged).
// Needs only a `World` + `NpcRecord` + `EsmIndex`, no Vulkan device, so
// it's testable in isolation unlike the spawn job itself.

fn pack_with_procedure(
    form_id: u32,
    procedure_type: u32,
) -> byroredux_plugin::esm::records::PackRecord {
    byroredux_plugin::esm::records::PackRecord {
        form_id,
        procedure_type,
        ..Default::default()
    }
}

#[test]
fn apply_ai_package_behavior_tags_sandbox_from_active_package() {
    let mut world = World::new();
    let placement_root = world.spawn();
    let npc = NpcRecord {
        ai_packages: vec![0xAAAA],
        ..Default::default()
    };
    let mut index = EsmIndex::default();
    index.packages.insert(
        0xAAAA,
        pack_with_procedure(
            0xAAAA,
            byroredux_plugin::esm::records::misc::pack::PROCEDURE_SANDBOX,
        ),
    );

    apply_ai_package_behavior(
        &mut world,
        placement_root,
        &ResolvedNpc::resolve(&npc, &index),
        &index,
    );

    assert!(
        world.get::<SandboxBehavior>(placement_root).is_some(),
        "active Sandbox package must tag SandboxBehavior"
    );
    assert!(world.get::<WanderBehavior>(placement_root).is_none());
    assert!(world.get::<TravelBehavior>(placement_root).is_none());
}

#[test]
fn apply_ai_package_behavior_tags_travel_with_location_from_active_package() {
    let mut world = World::new();
    let placement_root = world.spawn();
    let npc = NpcRecord {
        form_id: 0x1234,
        ai_packages: vec![0xBBBB],
        ..Default::default()
    };
    let mut pk = pack_with_procedure(
        0xBBBB,
        byroredux_plugin::esm::records::misc::pack::PROCEDURE_TRAVEL,
    );
    pk.location = Some(byroredux_plugin::esm::records::PackLocation {
        location_type: 0,
        target: byroredux_plugin::esm::records::PackLocationTarget::NearReference(0xC0FF_EE00),
        radius: 256,
    });
    let mut index = EsmIndex::default();
    index.packages.insert(0xBBBB, pk);

    apply_ai_package_behavior(
        &mut world,
        placement_root,
        &ResolvedNpc::resolve(&npc, &index),
        &index,
    );

    let travel = world
        .get::<TravelBehavior>(placement_root)
        .expect("active Travel package must tag TravelBehavior");
    assert_eq!(travel.radius, Some(256.0));
    assert_eq!(travel.target_form_id, Some(0xC0FF_EE00));
    assert_eq!(travel.form_id, 0x1234);
    assert!(world.get::<SandboxBehavior>(placement_root).is_none());
}

/// INC7-1 — a Skyrim+ tree whose leaf has conditions of its own is left for the first tick: spawn
/// cannot answer the leaf's conditions (no overlays or restored clock yet), and stamping the package
/// running here made the first tick see "no change" and never install the right leaf. A tree with no
/// conditional leaf still installs at spawn.
#[test]
fn apply_ai_package_behavior_defers_a_tree_whose_leaf_has_conditions() {
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    use byroredux_plugin::esm::records::{PackDataInput, PackDataValue, PackLocation, PackLocationTarget, PackProcedure, PackRecord};
    let tree = |form_id: u32, conditions: Vec<Condition>| PackRecord {
        form_id,
        procedures: vec![PackProcedure { procedure_type: "Sandbox".into(), data_input_indexes: vec![0], conditions, ..Default::default() }],
        data_inputs: vec![PackDataInput {
            index: 0,
            value_type: "Location".into(),
            value: PackDataValue::Location(PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 512 }),
        }],
        ..Default::default()
    };
    let alive = Condition { function_index: 46, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(0.0), ..Default::default() };
    for (conditions, deferred) in [(vec![alive], true), (Vec::new(), false)] {
        let mut world = World::new();
        let placement_root = world.spawn();
        let npc = NpcRecord { ai_packages: vec![0xCCCC], ..Default::default() };
        let mut index = EsmIndex::default();
        index.packages.insert(0xCCCC, tree(0xCCCC, conditions));
        apply_ai_package_behavior(&mut world, placement_root, &ResolvedNpc::resolve(&npc, &index), &index);
        let active = world.get::<crate::components::AmbientPackageRuntime>(placement_root).and_then(|runtime| runtime.active_package_form_id);
        if deferred {
            assert_eq!(active, None, "a conditional-leaf tree waits for the first tick");
            assert!(world.get::<SandboxBehavior>(placement_root).is_none());
        } else {
            assert_eq!(active, Some(0xCCCC), "an unconditional tree installs at spawn");
            assert!(world.get::<SandboxBehavior>(placement_root).is_some());
        }
    }
}

/// #7697 — a Once Per Day package whose tree the spawn defers (a leaf with its own conditions) is not noted
/// at spawn: the actor never started it, and a block dated then turned it away at the first tick. One the
/// spawn installs is noted, as before.
#[test]
fn a_deferred_once_per_day_tree_is_not_blocked_by_the_spawn() {
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    use byroredux_plugin::esm::records::{PackDataInput, PackDataValue, PackLocation, PackLocationTarget, PackProcedure, PackRecord};
    let alive = Condition { function_index: 46, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(0.0), ..Default::default() };
    for (conditions, deferred) in [(vec![alive], true), (Vec::new(), false)] {
        let mut world = World::new();
        world.insert_resource(crate::npc_spawn::package_flags::PackageDayBlocks::default());
        let placement_root = world.spawn();
        let package = PackRecord {
            form_id: 0xCCCC,
            package_flags: crate::npc_spawn::package_flags::PKDT_ONCE_PER_DAY,
            procedures: vec![PackProcedure { procedure_type: "Sandbox".into(), data_input_indexes: vec![0], conditions, ..Default::default() }],
            data_inputs: vec![PackDataInput {
                index: 0,
                value_type: "Location".into(),
                value: PackDataValue::Location(PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 512 }),
            }],
            ..Default::default()
        };
        let npc = NpcRecord { ai_packages: vec![0xCCCC], ..Default::default() };
        let mut index = EsmIndex::default();
        index.packages.insert(0xCCCC, package);
        apply_ai_package_behavior(&mut world, placement_root, &ResolvedNpc::resolve(&npc, &index), &index);
        let blocks = world.resource::<crate::npc_spawn::package_flags::PackageDayBlocks>();
        assert_eq!(blocks.holds(placement_root, 0xCCCC), !deferred, "deferred: {deferred}");
    }
}

/// No `ai_packages` at all → no active package → no Behavior
/// component of any kind gets tagged. Mirrors the pre-#2052 pre-baked
/// path's behavior for NPCs with no packages, and confirms the
/// shared helper doesn't tag anything speculatively.
#[test]
fn apply_ai_package_behavior_tags_nothing_without_ai_packages() {
    let mut world = World::new();
    let placement_root = world.spawn();
    let npc = NpcRecord::default(); // ai_packages: vec![]
    let index = EsmIndex::default();

    apply_ai_package_behavior(
        &mut world,
        placement_root,
        &ResolvedNpc::resolve(&npc, &index),
        &index,
    );

    assert!(world.get::<SandboxBehavior>(placement_root).is_none());
    assert!(world.get::<WanderBehavior>(placement_root).is_none());
    assert!(world.get::<TravelBehavior>(placement_root).is_none());
    assert!(world.get::<FollowBehavior>(placement_root).is_none());
    assert!(world.get::<EscortBehavior>(placement_root).is_none());
    assert!(world.get::<GuardBehavior>(placement_root).is_none());
    assert!(world.get::<PatrolBehavior>(placement_root).is_none());
}

// ── #2567 (OBL-D3-01) — creature asset-path derivation ────────────

/// The creature path rules, on the exact shape `Oblivion.esm` authors:
/// `MODL` is the skeleton, `NIFZ` entries are bare filenames beside it.
#[test]
fn creature_paths_derive_from_the_modl_directory() {
    let (skeleton, dir) = creature_skeleton_and_dir(r"Creatures\Rat\Skeleton.NIF")
        .expect("a MODL with a directory resolves");
    assert_eq!(skeleton, r"meshes\Creatures\Rat\Skeleton.NIF");
    assert_eq!(dir, r"meshes\Creatures\Rat\");

    let parts = creature_body_paths(
        &dir,
        &[
            "Rat.NIF".to_string(),
            "Head.NIF".to_string(),
            "Whiskers.NIF".to_string(),
        ],
    );
    assert_eq!(
        parts,
        vec![
            r"meshes\Creatures\Rat\Rat.NIF".to_string(),
            r"meshes\Creatures\Rat\Head.NIF".to_string(),
            r"meshes\Creatures\Rat\Whiskers.NIF".to_string(),
        ],
        "NIFZ entries are authored bare and resolve against the MODL directory"
    );
    assert_eq!(
        creature_idle_kf_paths(GameKind::Oblivion, &dir),
        vec![r"meshes\Creatures\Rat\idle.kf".to_string()]
    );
}

/// #6078 — the creature clip names are per game. FO3/FNV directories ship
/// `mtidle.kf` and a `locomotion\mtforward.kf` walk (no `idle.kf` /
/// `forward.kf` in all but one), and the Shivering Isles walkers ship
/// `forwardwalk.kf` / `walkforward.kf`. The ladders are in census order.
#[test]
fn creature_clip_candidates_are_per_game() {
    let dir = r"meshes\creatures\nvgecko\";
    assert_eq!(
        creature_idle_kf_paths(GameKind::Fallout3NV, dir),
        vec![
            r"meshes\creatures\nvgecko\mtidle.kf".to_string(),
            r"meshes\creatures\nvgecko\idle.kf".to_string(),
        ]
    );
    assert_eq!(
        creature_walk_kf_paths(GameKind::Fallout3NV, dir),
        vec![
            r"meshes\creatures\nvgecko\locomotion\mtforward.kf".to_string(),
            r"meshes\creatures\nvgecko\mtforward.kf".to_string(),
            r"meshes\creatures\nvgecko\locomotion\mtfoward.kf".to_string(),
        ]
    );
    assert_eq!(
        creature_walk_kf_paths(GameKind::Oblivion, r"meshes\creatures\grummite\")[1],
        r"meshes\creatures\grummite\forwardwalk.kf"
    );
    assert!(creature_idle_kf_paths(GameKind::Skyrim, dir).is_empty());
    assert!(creature_walk_kf_paths(GameKind::Fallout4, dir).is_empty());
}

/// A creature whose MODL is already archive-prefixed must not gain a second
/// `meshes\`, and one with no MODL at all must decline rather than derive
/// paths from an empty prefix (which would produce `meshes\` + filename and
/// silently look up the wrong files).
#[test]
fn creature_path_derivation_is_idempotent_and_declines_without_a_modl() {
    let (skeleton, dir) = creature_skeleton_and_dir(r"meshes\Creatures\Rat\Skeleton.NIF").unwrap();
    assert_eq!(skeleton, r"meshes\Creatures\Rat\Skeleton.NIF");
    assert_eq!(dir, r"meshes\Creatures\Rat\");

    assert!(creature_skeleton_and_dir("").is_none());
    // Forward slashes (mod tooling) split on the same rule.
    let (_, dir) = creature_skeleton_and_dir("Creatures/Rat/Skeleton.NIF").unwrap();
    assert_eq!(dir, r"meshes\Creatures/Rat/");
}

/// #2567 corpus check: every path this module derives for a real Oblivion
/// creature must actually exist in the shipped archive. This is what
/// separates "routes through the actor pipeline" from "routes there and
/// loads nothing" — the audit's suggested fix (check both maps, reuse the
/// humanoid recipe) would have passed a routing test while spawning a human
/// torso for a rat.
///
/// Self-skips without the game installed, like the other corpus sweeps in
/// this tree; set `BYROREDUX_OBLIVION_DATA` to override the path.
#[test]
#[ignore = "needs Oblivion game data on disk; parses the whole master (~1.4 GB resident)"]
fn installed_oblivion_creature_assets_resolve_from_their_records() {
    let data = std::env::var("BYROREDUX_OBLIVION_DATA")
        .unwrap_or_else(|_| "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data".to_string());
    let esm_path = std::path::Path::new(&data).join("Oblivion.esm");
    let Ok(esm_bytes) = std::fs::read(&esm_path) else {
        eprintln!(
            "skipping installed_oblivion_creature_assets_resolve_from_their_records: \
             {esm_path:?} not available"
        );
        return;
    };
    // EVERY mesh archive, not just the base one: Shivering Isles creatures
    // (Grummite / Elytra / Hunger) live in `DLCShiveringIsles - Meshes.bsa`,
    // and the engine has them all open per load order. Checking one archive
    // would report a two-thirds hit rate for a derivation that is correct.
    let archives: Vec<byroredux_bsa::BsaArchive> = std::fs::read_dir(&data)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("meshes.bsa")
        })
        .filter_map(|path| byroredux_bsa::BsaArchive::open(&path).ok())
        .collect();
    if archives.is_empty() {
        eprintln!(
            "skipping installed_oblivion_creature_assets_resolve_from_their_records: \
             no mesh archives under {data:?}"
        );
        return;
    }
    let archive = |path: &str| archives.iter().any(|a| a.contains(path));
    let index = byroredux_plugin::esm::parse_esm(&esm_bytes).expect("parse Oblivion.esm");
    assert!(
        !index.creatures.is_empty(),
        "Oblivion.esm must yield CREA records"
    );

    let mut skeletons = (0usize, 0usize);
    let mut parts = (0usize, 0usize);
    let mut idles = (0usize, 0usize);
    let mut misses = Vec::new();
    for record in index.creatures.values() {
        assert!(
            record.is_creature,
            "{:08X} came from the CREA group and must be flagged",
            record.form_id
        );
        let Some((skeleton, dir)) = creature_skeleton_and_dir(&record.model_path) else {
            continue;
        };
        if archive(&skeleton) {
            skeletons.0 += 1;
        } else {
            skeletons.1 += 1;
            if misses.len() < 8 {
                misses.push(format!("skeleton {skeleton}"));
            }
        }
        for path in creature_body_paths(&dir, &record.body_part_models) {
            if archive(&path) {
                parts.0 += 1;
            } else {
                parts.1 += 1;
                if misses.len() < 8 {
                    misses.push(format!("part {path}"));
                }
            }
        }
        if creature_idle_kf_paths(GameKind::Oblivion, &dir)
            .iter()
            .any(|path| archive(path))
        {
            idles.0 += 1;
        } else {
            idles.1 += 1;
        }
    }

    eprintln!(
        "Oblivion creatures: skeletons {}/{} found, NIFZ parts {}/{} found, idle.kf {}/{} found",
        skeletons.0,
        skeletons.0 + skeletons.1,
        parts.0,
        parts.0 + parts.1,
        idles.0,
        idles.0 + idles.1,
    );
    // The derivation is the thing under test, so with every mesh archive open
    // it has to be right for essentially all of them. A residual few point at
    // meshes shipped only with a DLC plugin the base install may not have.
    let skeleton_total = skeletons.0 + skeletons.1;
    let part_total = parts.0 + parts.1;
    assert!(
        skeletons.0 * 100 >= skeleton_total * 90,
        "only {}/{skeleton_total} creature skeletons resolved: {misses:?}",
        skeletons.0
    );
    assert!(
        parts.0 * 100 >= part_total * 90,
        "only {}/{part_total} creature NIFZ parts resolved: {misses:?}",
        parts.0
    );
}

/// #6078 corpus check: the FO3/FNV creature clip ladders find a clip in the
/// shipped mesh archives (base + DLC) for the modelled `CREA` records. The
/// pre-#6078 `idle.kf` / `forward.kf` names found 1 of 42 FNV directories
/// for the idle and none for the walk.
///
/// Self-skips without the game installed; `BYROREDUX_FNV_DATA` /
/// `BYROREDUX_FO3_DATA` override the paths.
#[test]
#[ignore = "needs FO3 / FNV game data on disk; parses each master"]
fn installed_fallout_creature_clips_resolve_from_their_records() {
    for (var, default, esm) in [
        (
            "BYROREDUX_FNV_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            "FalloutNV.esm",
        ),
        (
            "BYROREDUX_FO3_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
            "Fallout3.esm",
        ),
    ] {
        let data = std::env::var(var).unwrap_or_else(|_| default.to_string());
        let esm_path = std::path::Path::new(&data).join(esm);
        let Ok(esm_bytes) = std::fs::read(&esm_path) else {
            eprintln!("skipping {esm}: {esm_path:?} not available");
            continue;
        };
        // Every BSA: FNV's creature clips are in `Fallout - Meshes.bsa`, the
        // DLC creatures in each `* - Main.bsa`, a few fixes in `Update.bsa`.
        let archives: Vec<byroredux_bsa::BsaArchive> = std::fs::read_dir(&data)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("bsa")))
            .filter_map(|path| byroredux_bsa::BsaArchive::open(&path).ok())
            .collect();
        let archive = |path: &str| archives.iter().any(|a| a.contains(path));
        let index = byroredux_plugin::esm::parse_esm(&esm_bytes).expect("parse master");
        let mut dirs = std::collections::BTreeMap::<String, (bool, bool)>::new();
        for record in index.creatures.values() {
            let Some((_, dir)) = creature_skeleton_and_dir(&record.model_path) else {
                continue;
            };
            let key = dir.to_ascii_lowercase();
            if dirs.contains_key(&key) {
                continue;
            }
            let any = |paths: Vec<String>| paths.iter().any(|path| archive(path));
            let idle = any(creature_idle_kf_paths(GameKind::Fallout3NV, &dir));
            let walk = any(creature_walk_kf_paths(GameKind::Fallout3NV, &dir));
            dirs.insert(key, (idle, walk));
        }
        let idles = dirs.values().filter(|(idle, _)| *idle).count();
        let walks = dirs.values().filter(|(_, walk)| *walk).count();
        let no_idle: Vec<_> = dirs.iter().filter(|(_, (idle, _))| !idle).map(|(d, _)| d).collect();
        eprintln!(
            "{esm}: {} creature directories, idle {idles}, walk {walks}; no idle: {no_idle:?}",
            dirs.len()
        );
        // The directories without an idle are the humanoid-skeleton ones
        // (they animate off the humanoid clips) and one or two one-offs.
        assert!(
            idles * 100 >= dirs.len() * 85,
            "{esm}: only {idles}/{} creature directories resolved an idle clip: {no_idle:?}",
            dirs.len()
        );
        assert!(walks > 0, "{esm}: no creature directory resolved a walk clip");
    }
}

// ── #2955 — the ACBS level field is overloaded ────────────────────────────

/// `NpcRecord::level` is not a level when the ACBS `PC Level Mult` bit is set:
/// it is a fixed-point multiplier on the *player's* level. Vanilla FNV has 268
/// such records (the bit and `level > 100` select exactly the same set), with
/// values that are round steps — `1000` alone covers 184 of them.
///
/// Two consumers read the value as a number: `expand_leveled_form_id` filters
/// `entry.level <= actor_level` and then takes the **highest** eligible tier,
/// so a multiplier of 1000 made every entry eligible and always drew the top
/// one; and `xp_to_next` asked for 150 050 XP instead of ~200.
#[test]
fn pc_level_mult_actors_resolve_to_calc_min_not_the_raw_multiplier() {
    // #3171 — imported explicitly from `byroredux_plugin`, not from this
    // crate's re-export: the rule now lives beside the `NPC_` record, and
    // this pin has to exercise *that* function so a fresh binary-side copy
    // (the #3081 / #3171 failure mode, twice over) has something to fail
    // against.
    use byroredux_plugin::esm::records::{effective_actor_level, ACBS_PC_LEVEL_MULT};

    // A plain actor: the flag is clear, so the field IS the level.
    let mut plain = test_npc(0x0100, "PlainRaider");
    plain.level = 12;
    plain.calc_min = 0;
    plain.acbs_flags = 0;
    assert_eq!(effective_actor_level(&plain), 12);

    // A PC-level-scaled actor, shaped like vanilla FNV: level carries the
    // multiplier, calc_min carries the real floor.
    let mut scaled = test_npc(0x0101, "ScaledTrooper");
    scaled.level = 1000;
    scaled.calc_min = 6;
    scaled.acbs_flags = ACBS_PC_LEVEL_MULT;
    assert_eq!(
        effective_actor_level(&scaled),
        6,
        "a PC-level-mult actor must resolve to its ACBS calcMin, never the \
         raw multiplier — 1000 makes every leveled-list entry eligible and \
         always draws the top tier (#2955)"
    );

    // calc_min == 0 (record carries none) floors at 1, not 0: level 0 would
    // make a leveled list resolve to nothing, trading over-levelled gear for
    // no gear at all.
    let mut no_floor = test_npc(0x0102, "ScaledNoFloor");
    no_floor.level = 500;
    no_floor.calc_min = 0;
    no_floor.acbs_flags = ACBS_PC_LEVEL_MULT;
    assert_eq!(effective_actor_level(&no_floor), 1);

    // The gate keys on the multiplier bit specifically, not on "level looks
    // too big" — a hand-authored level of 120 with the bit clear is a real
    // level and must survive.
    let mut high_but_real = test_npc(0x0103, "Deathclaw");
    high_but_real.level = 120;
    high_but_real.calc_min = 0;
    high_but_real.acbs_flags = 0x0010; // auto-calc stats, NOT the mult bit
    assert_eq!(effective_actor_level(&high_but_real), 120);

    // Negative levels still clamp to 0 on the non-mult path (pre-existing
    // behaviour, preserved).
    let mut negative = test_npc(0x0104, "Odd");
    negative.level = -5;
    negative.acbs_flags = 0;
    assert_eq!(effective_actor_level(&negative), 0);
}

/// #3158 — the end-to-end pin the issue asks for: a *Skyrim-parsed* NPC must
/// make `HasPerk` return non-zero.
///
/// This is deliberately the whole chain, not `stamp_character_components` in
/// isolation, because the bug lived at the seam between its three links and
/// each link looked correct on its own:
///
///   1. `parse_npc` reads `PRKR` into `NpcRecord::perks` — but only under
///      `uses_npc_perk_entries`, which before #3158 was
///      `uses_actor_value_properties` and excluded Skyrim;
///   2. `stamp_character_components` inserts `Perks` — but skips the
///      component entirely when the list is empty, so link 1's silence
///      became an absent component rather than an empty one;
///   3. `HasPerk` returns `0.0` for an absent `Perks` — which is the correct
///      Bethesda default for "actor lacks the perk", and therefore
///      indistinguishable from "no Skyrim actor can hold one".
///
/// A test on link 1 or 2 alone would have stayed green through the bug.
#[test]
fn skyrim_parsed_npc_perk_reaches_the_hasperk_condition() {
    use byroredux_core::character::Perks;
    use byroredux_plugin::esm::reader::{GameKind, SubRecord};
    use byroredux_plugin::esm::records::parse_npc;
    use byroredux_scripting::condition::{evaluate_function, ConditionFunction};

    const PERK: u32 = 0x0005_820C;
    const OTHER_PERK: u32 = 0x000C_44B7;

    // Skyrim `PRKR`: u32 PERK FormID + u8 rank + three unused bytes.
    let mut prkr = PERK.to_le_bytes().to_vec();
    prkr.extend_from_slice(&[2, 0, 0, 0]);
    let subs = vec![
        SubRecord {
            sub_type: *b"EDID",
            data: b"SkyrimPerkNpc\0".to_vec(),
        },
        SubRecord {
            sub_type: *b"PRKR",
            data: prkr,
        },
    ];
    let npc = parse_npc(0x0100_0020, &subs, GameKind::Skyrim, &None);
    assert_eq!(
        npc.perks,
        vec![(PERK, 2)],
        "link 1: Skyrim PRKR must survive the parse gate"
    );

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<Perks>();
    let index = EsmIndex::default();
    let actor = world.spawn();
    stamp_character_components(&mut world, actor, &ResolvedNpc::resolve(&npc, &index), &index);
    assert!(
        world.get::<Perks>(actor).is_some(),
        "link 2: a Skyrim NPC with perks must receive the Perks component"
    );

    let has = |perk: u32| {
        let condition = byroredux_plugin::esm::records::condition::Condition {
            function_index: 448, // HasPerk (Skyrim); 449 on FO3/FNV
            param_1: perk,
            ..Default::default()
        };
        evaluate_function(ConditionFunction::HasPerk, &condition, actor, &world)
    };
    assert_eq!(has(PERK), 1.0, "link 3: HasPerk must see the owned perk");
    assert_eq!(
        has(OTHER_PERK),
        0.0,
        "an unowned perk still reads 0.0 — the fix must not make HasPerk always true"
    );
}

// ── #3361 — the real-ESM equip-chain guard ────────────────────────────────
//
// Every other `build_npc_equip_state` test in this file builds a synthetic
// `EsmIndex`, and none of them gives a skin ARMO more than one ARMA — which
// is exactly why #3356 (OTFT INAM array truncation) and #3357 (single-ARMA
// skin resolution) both shipped and survived a prior audit pass. Nothing in
// the tree drove the equip chain against real game data on any game.
//
// `#[ignore]`-gated because it needs a Skyrim SE install, matching the
// `crates/plugin/tests/parse_real_esm.rs` convention. Opt in with:
//
//   cargo test -p byroredux --bin byroredux bannered_mare -- --ignored

/// The six named NPCs of `WhiterunBanneredMare`, the bench-of-record cell.
/// FormIDs read from `Skyrim.esm`.
const BANNERED_MARE: &[(&str, u32, Gender)] = &[
    ("Saadia", 0x0001_3BA2, Gender::Female),
    ("Hulda", 0x0001_3BA3, Gender::Female),
    ("Brenuin", 0x0001_3BA7, Gender::Male),
    ("Mikael", 0x0001_A670, Gender::Male),
    ("Sinmir", 0x0008_13B5, Gender::Male),
    ("AmaundMotierreEnd", 0x0004_E64F, Gender::Male),
];

/// #3850 — the strict lane for real-data tests.
///
/// `BYROREDUX_REQUIRE_GAME_DATA=1` turns an absent corpus into a hard
/// failure instead of a silent libtest `ok`. Without it the `--ignored`
/// lane — the only lane these `#[ignore]`d tests ever execute in —
/// records a pass for a test that never touched a byte of game data, so
/// a green run is not evidence of anything. This is the Rust-side
/// counterpart of the shell gates' "explicit SKIP with exit code 77,
/// never a pass" rule (`docs/smoke-tests/README.md`, #3003).
#[track_caller]
fn require_game_data(env_var: &str, tried: &std::path::Path) {
    if std::env::var("BYROREDUX_REQUIRE_GAME_DATA").is_ok_and(|v| v != "0") {
        panic!(
            "BYROREDUX_REQUIRE_GAME_DATA is set, but no game data was found: \
             {env_var} is unset (or names a non-directory) and the default \
             {tried:?} is not a directory"
        );
    }
}

fn skyrim_data_dir() -> Option<std::path::PathBuf> {
    if let Some(v) = std::env::var("BYROREDUX_SKYRIMSE_DATA")
        .ok()
        .filter(|s| !s.is_empty())
    {
        let p = std::path::PathBuf::from(&v);
        if p.is_dir() {
            return Some(p);
        }
        // #3850: an explicitly-set override is BINDING — never silently
        // substitute the hardcoded dev-machine path.
        panic!("BYROREDUX_SKYRIMSE_DATA points to {v:?}, which is not a directory");
    }
    let p = std::path::PathBuf::from(
        "/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data",
    );
    if p.is_dir() {
        return Some(p);
    }
    require_game_data("BYROREDUX_SKYRIMSE_DATA", &p);
    None
}

/// Fallout 4's naked body (`NakedTorso`) is not drawn under equipment that
/// takes the body slot, on every vanilla NPC: the body mesh tags no segment
/// with a biped slot, so hiding partitions left the whole body inside every
/// outfit. The torso stays restorable, and the hands still resolve.
#[test]
#[ignore = "needs Fallout 4 game data on disk"]
fn fallout4_naked_body_is_not_drawn_under_body_slot_equipment_on_real_data() {
    let data = byroredux_plugin::esm::test_paths::fo4_data_dir();
    let master = data.join("Fallout4.esm");
    if !master.is_file() {
        byroredux_plugin::esm::test_paths::require_or_skip(&format!("Fallout4.esm in {data:?}"));
        return;
    }
    let index = byroredux_plugin::esm::records::parse_esm(&std::fs::read(&master).unwrap()).unwrap();
    let is_naked_body = |path: &str| {
        let path = path.to_ascii_lowercase();
        path.ends_with("characterassets\\malebody.nif") || path.ends_with("characterassets\\femalebody.nif")
    };
    let (mut covered, mut bare) = (0, 0);
    for npc in index.npcs.values() {
        let resolved = ResolvedNpc::resolve(npc, &index);
        let gender = Gender::from_acbs_flags(resolved.r#traits.acbs_flags);
        let state = build_npc_equip_state(&resolved, &index, GameKind::Fallout4, gender);
        let drawn_body = state.armor_to_spawn.iter().any(|armor| armor.intrinsic_skin && is_naked_body(armor.model_path));
        if state.equipment_slots.occupants.get(3).is_some_and(Option::is_some) {
            if !state.restore_skin_paths.iter().any(|path| is_naked_body(path)) {
                continue; // a race whose skin is not the human naked body
            }
            covered += 1;
            assert!(!drawn_body, "{}: the naked body is drawn under body-slot equipment", npc.editor_id);
        } else if drawn_body {
            bare += 1;
        }
    }
    eprintln!("Fallout4.esm: {covered} clothed NPCs drop the naked body; {bare} unclothed NPCs keep it");
    assert!(covered > 100, "too few clothed human NPCs measured: {covered}");
}

/// #3361 — pin the whole equip chain on real data: every Bannered Mare NPC
/// must reach Inventory + EquipmentSlots, and their race skin must supply a
/// TORSO mesh, not just the feet.
///
/// This is the guard that would have caught #3357: pre-fix every one of
/// these six resolved their skin to a `*Feet_1.nif` because `SkinNaked`'s
/// `NakedFeet` ARMA sorts ahead of `NakedTorso` and the resolver stopped at
/// the first race match.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn bannered_mare_npcs_resolve_a_full_equip_state_on_real_skyrim_data() {
    let Some(data) = skyrim_data_dir() else {
        eprintln!("[#3361] skipping: Skyrim SE data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse Skyrim.esm");

    for &(name, form_id, gender) in BANNERED_MARE {
        let npc = index
            .npcs
            .get(&form_id)
            .unwrap_or_else(|| panic!("{name} ({form_id:08X}) must be present in Skyrim.esm"));

        let state = build_npc_equip_state(&ResolvedNpc::resolve(npc, &index), &index, GameKind::Skyrim, gender);

        assert!(
            !state.inventory.is_empty(),
            "{name} must end up with a non-empty inventory"
        );
        assert!(
            state.equipment_slots.occupants.iter().any(Option::is_some),
            "{name} must occupy at least one biped slot"
        );

        // #3357 — the race skin must contribute a torso mesh. Pre-fix every
        // one of these resolved to a Feet nif and nothing else. A torso an
        // outfit covers is not drawn (Hulda's dress), but is kept to restore
        // on loot, so it is looked for in both lists.
        let has_torso = state
            .armor_to_spawn
            .iter()
            .map(|a| a.model_path)
            .chain(state.restore_skin_paths.iter().copied())
            .any(|path| {
                let p = path.to_ascii_lowercase();
                p.contains("body") || p.contains("torso")
            });
        assert!(
            has_torso,
            "{name}: no torso mesh among {:?} — the race skin resolved to the \
             first race-matching ARMA only (#3357)",
            state
                .armor_to_spawn
                .iter()
                .map(|a| a.model_path)
                .collect::<Vec<_>>()
        );
    }
}

/// #3408/#5358 — the creature-race guard. #3361's Bannered Mare sweep walks
/// six humans, all on `NordRace` (`SkinNaked`, mask != 0), so it could not
/// see the creature-skin defect at all. The #3408 census ("every Draugr,
/// sabrecat, skeever, frostbite spider and slaughterfish in vanilla Skyrim
/// spawned bodyless") turned out to be a `BODT` decode gap, not a zero-mask
/// authoring pattern: their skins author real masks that the parser dropped.
///
/// One NPC per affected race, FormIDs read from `Skyrim.esm`.
const CREATURE_RACE_NPCS: &[(&str, u32)] = &[
    ("EncDraugr02MissileHeadM01", 0x0002_2401),
    ("EncDraugr03AmbushMelee2HHeadM07", 0x000E_A50E),
    ("dunFellglow_WarlockPet", 0x0007_3989),
];

/// #3408/#5358 — the creature NPCs must resolve at least one mesh, and the
/// zero-mask population those skins were miscounted into must be EMPTY on
/// vanilla `Skyrim.esm` now that `BODT` decodes: pre-#5358 the #2094
/// occupancy retain dropped all 351 of them (their real `BODT` masks read
/// as 0); with the masks decoding, the only records left in that bucket
/// would be genuinely mask-less authoring, which vanilla Skyrim has none
/// of.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn creature_race_npcs_keep_their_skin_mesh_on_real_skyrim_data() {
    let Some(data) = skyrim_data_dir() else {
        eprintln!("[#3408] skipping: Skyrim SE data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse Skyrim.esm");

    for &(name, form_id) in CREATURE_RACE_NPCS {
        let npc = index
            .npcs
            .get(&form_id)
            .unwrap_or_else(|| panic!("{name} ({form_id:08X}) must be present in Skyrim.esm"));
        let state = build_npc_equip_state(&ResolvedNpc::resolve(npc, &index), &index, GameKind::Skyrim, Gender::Male);
        assert!(
            !state.armor_to_spawn.is_empty(),
            "{name} ({form_id:08X}) resolved no mesh at all — its race skin's \
             BODT mask must decode and survive the #2094 filter (#3408/#5358)"
        );
    }

    // Corpus-level census (#5358): with BODT decoded, no vanilla Skyrim
    // race points WNAM at a zero-mask skin. Pre-#5358 this population was
    // 351 (all dropped); a non-zero count now means either a mask regressed
    // to unread or vanilla authoring changed under us.
    let mut zero_mask_race_npcs = 0usize;
    for npc in index.npcs.values() {
        let Some(race) = index.races.get(&npc.race_form_id) else {
            continue;
        };
        let Some(skin_fid) = race.default_skin else {
            continue;
        };
        let Some(skin) = index.items.get(&skin_fid) else {
            continue;
        };
        if matches!(&skin.kind, ItemKind::Armor { biped_flags: 0, .. }) {
            zero_mask_race_npcs += 1;
        }
    }
    eprintln!("[#5358] zero-mask-skin race NPCs: {zero_mask_race_npcs}");
    assert_eq!(
        zero_mask_race_npcs, 0,
        "every vanilla Skyrim race skin must decode a non-zero BODT/BOD2 \
         mask (#5358) — the pre-fix 351-strong census was the BODT misread"
    );
}

/// #3409 — the real-data guard. Sweeps every NPC_ in `Skyrim.esm` and pins
/// the population the fix produces, rather than restating the fold that
/// produces it: how many actors end up hiding head partitions at all, and
/// that BOTH helm classes are represented — closed helms displacing bit 0
/// (face + beard replaced by the helm's own partition-30 geometry) and open
/// helms leaving it with the race skin (face visible under the helm).
///
/// Pre-fix every one of these was 0: the FaceGen phase passed `None` for its
/// pre-spawn hook, so no head partition was ever hidden.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn helmeted_npcs_get_a_facegen_hide_mask_on_real_skyrim_data() {
    let Some(data) = skyrim_data_dir() else {
        eprintln!("[#3409] skipping: Skyrim SE data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse Skyrim.esm");

    // Head-family bits: 0 Head, 1 Hair, 12 Circlet, 13 Ears. Bit 11
    // (LongHair) is claimed by exactly 1 of Skyrim's 2,762 ARMOs, which is
    // why partition 141 is a documented residual, not covered here.
    const HEAD_FAMILY: u32 = (1 << 0) | (1 << 1) | (1 << 12) | (1 << 13);

    let mut with_mask = 0usize;
    let mut closed_helm = 0usize;
    let mut open_helm = 0usize;
    for npc in index.npcs.values() {
        let mask = build_npc_equip_state(&ResolvedNpc::resolve(npc, &index), &index, GameKind::Skyrim, Gender::Male)
        .facegen_hidden_mask;
        if mask & HEAD_FAMILY == 0 {
            continue;
        }
        with_mask += 1;
        if mask & 1 != 0 {
            closed_helm += 1;
        } else {
            open_helm += 1;
        }
    }
    eprintln!(
        "[#3409] NPCs hiding head partitions: {with_mask} \
         (closed-helm/face-replaced {closed_helm}, open-helm/face-kept {open_helm})"
    );
    assert!(
        with_mask >= 1_500,
        "expected >= 1500 Skyrim NPCs to hide head partitions, got {with_mask} \
         — pre-#3409 this was 0 because the FaceGen phase passed no pre-spawn hook"
    );
    assert!(
        open_helm > 0,
        "open helms (bits 1+12, no bit 0) must leave the face: a run where \
         EVERY masked NPC also loses partition 130 means the race skin's own \
         bit 0 leaked into the mask — `SkinNaked` claims it on 47 of 99 races"
    );
    // Vanilla authors 587 hair-slot (bit 1) ARMOs against 175 head-slot
    // (bit 0) ones, so open helms must dominate by a wide margin. This is the
    // assertion that catches the specific way this fix can be broken: drop
    // the race-skin exclusion from the fold and the split inverts to
    // 3826 closed / 165 open — i.e. 3826 NPCs rendering faceless, because
    // `SkinNaked`'s own bit 0 leaked in.
    assert!(
        open_helm > closed_helm,
        "open helms must outnumber closed ones ({open_helm} vs {closed_helm}); \
         an inverted split means the race skin's bit 0 is being treated as a \
         displacement of the head it actually supplies"
    );
    assert!(
        closed_helm > 0,
        "closed helms (bits 0,1,12,13) must displace the head bit — 175 of \
         Skyrim's 2,762 ARMOs are authored that way and ship their own \
         partition-30 geometry to replace it"
    );
}

/// #3356 — the OTFT `INAM` array. Every one of these five Bannered Mare
/// outfits authors more than one item in a single `INAM`; pre-fix each
/// yielded exactly one, so 765 of Skyrim.esm's 1,246 outfit items (61%)
/// never reached an NPC.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn bannered_mare_outfits_keep_every_inam_entry_on_real_skyrim_data() {
    let Some(data) = skyrim_data_dir() else {
        eprintln!("[#3356] skipping: Skyrim SE data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse Skyrim.esm");

    for (edid, form_id, expected) in [
        ("FarmClothesOutfit02", 0x0002_D75E_u32, 2usize),
        ("BarkeepClothes01", 0x0005_FB81, 2),
        ("BeggarWithHatOutfit", 0x0002_8B61, 3),
        ("ArmorBandedIronAllOutfit", 0x000B_1FAE, 4),
        ("FineClothesOutfit02", 0x000E_40DD, 2),
    ] {
        let outfit = index
            .outfits
            .get(&form_id)
            .unwrap_or_else(|| panic!("{edid} ({form_id:08X}) must be present"));
        assert_eq!(
            outfit.items.len(),
            expected,
            "{edid} must keep all {expected} INAM entries, got {:?} (#3356)",
            outfit.items
        );
    }

    // Corpus-level floor: 481 outfits carrying 1,246 items. Pre-fix this was
    // exactly 481.
    let total: usize = index.outfits.values().map(|o| o.items.len()).sum();
    assert!(
        total >= 1_246,
        "Skyrim.esm OTFT items: expected >= 1246, got {total} — INAM arrays \
         are being truncated again (#3356)"
    );
}

/// #4133 — the prior `AUDIT_CHARACTER_2026-09-11.md` follow-up asked for
/// every independent `resolve_inherited_{stats,traits,factions,ai_packages}`
/// call site on the spawn path to be hoisted into a single resolve-once at
/// `spawn_placement_root`. That hoist was deliberately NOT done: each
/// dimension resolves to a genuinely different record depending on its own,
/// independently-set `TEMPLATE_FLAG_USE_*` bit, so a single hoisted
/// "resolved NPC" would silently be wrong for any actor where the flags
/// disagree — doing the hoist correctly means threading four separate
/// resolved records through call sites that already span a crate boundary
/// (`byroredux` binary → `byroredux-plugin`), a far larger and riskier
/// change than this ticket's actual impact (zero live bug; a latent,
/// prospective one) justifies.
///
/// What this test pins instead: the CURRENT, reviewed count of independent
/// call sites, source-scanned per file. The type system gives a future
/// contributor no signal to route a new population-boundary read through
/// `resolve_inherited_*` (that's the actual defect class, recurred seven
/// times per #4133's own count) — this is the source-scan substitute,
/// following the project's convention for pinning invariants that can't be
/// unit-tested directly. A new site (an eleventh) — or a legitimate
/// reduction via the hoist above — must update this enumerated list
/// deliberately rather than drift past it unnoticed.
#[test]
fn resolve_inherited_call_sites_are_enumerated_and_pinned() {
    const NPC_SPAWN_RS: &str = super::SOURCES;
    const RESUMABLE_RS: &str = include_str!("resumable/mod.rs");
    const RESUMABLE_RUNTIME_RS: &str = include_str!("resumable/runtime.rs");
    const RESUMABLE_PREBAKED_RS: &str = include_str!("resumable/prebaked.rs");
    const AI_PACKAGE_RS: &str = include_str!("ai_package.rs");
    const REFERENCES_MOD_RS: &str = include_str!("../cell_loader/references/mod.rs");
    // #5047 — the pre-spawn player-body race boundary: attach_player_body
    // resolves traits for the body's race before NpcSpawnJob exists, the
    // same "boundary that cannot host the resolution yet" shape as
    // cell_loader/references/mod.rs. The audit found this production call
    // invisible to the guard (expected count stayed put while the real
    // count moved 1→2).
    const PLAYER_BODY_RS: &str = include_str!("../player_body.rs");
    const ACTOR_VALUE_DERIVE_RS: &str =
        include_str!("../../../crates/plugin/src/esm/records/actor_value_derive.rs");

    let call_names = [
        "resolve_inherited_stats(",
        "resolve_inherited_traits(",
        "resolve_inherited_factions(",
        "resolve_inherited_ai_packages(",
    ];

    // Strips `//`/`///` comment lines so a doc-comment mentioning one of
    // these functions in prose (npc_spawn.rs's `build_npc_equip_state` doc
    // does exactly this) can't be mistaken for a real call site.
    fn count_calls(source: &str, names: &[&str]) -> usize {
        let code_only: String = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        names.iter().map(|n| code_only.matches(n).count()).sum()
    }

    // actor_value_derive.rs's test module (its own `resolve_inherited_traits`
    // fixture, unrelated to the production call sites below) must not
    // inflate the count — split it off the way the other four files don't
    // need to, since they have no test-module call of these functions.
    let actor_value_derive_production = byroredux_core::source_scan::production_text(ACTOR_VALUE_DERIVE_RS);

    // #6113 — a field read straight off the shell (`npc.form_id`,
    // `npc.face_morphs`) is invisible to the call counts above: the pre-baked
    // arm took its FaceGen ids and PNAM list from the shell while the terminal
    // sat resolved in the same function. Those reads belong to `traits`.
    {
        let prebaked_code: String = RESUMABLE_PREBAKED_RS
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let prepare = prebaked_code
            .split_once("fn prepare_prebaked_state(")
            .and_then(|(_, rest)| rest.split_once("\n}\n"))
            .map(|(body, _)| body)
            .expect("prepare_prebaked_state must still exist");
        for forbidden in ["npc.form_id", "npc.face_morphs", "prebaked_head_fallback_paths(npc"] {
            assert!(
                !prepare.contains(forbidden),
                "prepare_prebaked_state reads `{forbidden}` off the shell; the face is a \
                 Use-Traits field - read it from `traits` (#6113)"
            );
        }
    }

    // #6228 — the Use-Traits readers that hold a base FormID rather than a
    // spawn's resolution (the dialogue voice key, the actor traits behind
    // GetIsSex / GetVoiceType / GetLeveledActorBase, the gendered animation
    // subgraph, the HasKeyword base table) must read sex, voice and race off the terminal, not the shell.
    for (file, source) in [
        ("systems/dialogue_voice.rs", include_str!("../systems/dialogue_voice.rs")),
        ("scripting/actor_base_traits.rs", include_str!("../../../crates/scripting/src/actor_base_traits.rs")),
        ("scripting/anim_subgraph.rs", include_str!("../../../crates/scripting/src/anim_subgraph.rs")),
        // #6434 — the `HasKeyword` base table's race is a Use-Traits field too.
        ("scripting/keywords.rs", include_str!("../../../crates/scripting/src/keywords.rs")),
        // #6435 — the player body's race and walk-clip gender share one terminal.
        ("player_body.rs", include_str!("../player_body.rs")),
    ] {
        let code = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            code.contains("traits_terminal("),
            "{file} reads Use-Traits fields without resolving the terminal (#6228)"
        );
    }

    const INVENTORY_RS: &str = crate::inventory::SOURCES;
    let counts = [
        ("npc_spawn.rs", count_calls(NPC_SPAWN_RS, &call_names)),
        (
            "npc_spawn/resumable/mod.rs",
            count_calls(RESUMABLE_RS, &call_names),
        ),
        (
            "npc_spawn/resumable/runtime.rs",
            count_calls(RESUMABLE_RUNTIME_RS, &call_names),
        ),
        (
            "npc_spawn/resumable/prebaked.rs",
            count_calls(RESUMABLE_PREBAKED_RS, &call_names),
        ),
        (
            "npc_spawn/ai_package.rs",
            count_calls(AI_PACKAGE_RS, &call_names),
        ),
        (
            "cell_loader/references/mod.rs",
            count_calls(REFERENCES_MOD_RS, &call_names),
        ),
        ("player_body.rs", count_calls(PLAYER_BODY_RS, &call_names)),
        (
            "esm/records/actor_value_derive.rs",
            count_calls(actor_value_derive_production, &call_names),
        ),
        ("inventory.rs", count_calls(INVENTORY_RS, &call_names)),
    ];

    // #4457 landed the D5-06 hoist: the population boundary
    // (`spawn_placement_root`) resolves every category once through
    // `ResolvedNpc::resolve`, and every consumer — the four stamps,
    // build_npc_equip_state, apply_ai_package_behavior, the three prepare
    // paths, the plugin-side derivation (now
    // `derive_resolved_actor_values`) and the player inventory templates —
    // reads through the resolved type. A production `resolve_inherited_*`
    // call is therefore only legitimate where a spawn boundary genuinely
    // does not exist yet:
    // cell_loader/references/mod.rs: load_references_budgeted resolves
    //   traits for race BEFORE the async spawn job starts = 1.
    let expected: [(&str, usize); 9] = [
        ("npc_spawn.rs", 0),
        ("npc_spawn/resumable/mod.rs", 0),
        ("npc_spawn/resumable/runtime.rs", 0),
        ("npc_spawn/resumable/prebaked.rs", 0),
        ("npc_spawn/ai_package.rs", 0),
        ("cell_loader/references/mod.rs", 1),
        // #6435 — the player body reads its Use-Traits terminal through
        // `traits_terminal` (race and walk-clip gender both), no raw call.
        ("player_body.rs", 0),
        ("esm/records/actor_value_derive.rs", 0),
        ("inventory.rs", 0),
    ];

    assert_eq!(
        counts, expected,
        "resolve_inherited_* call-site count drifted from the #4457-hoisted \
         baseline — a new independent site must go through ResolvedNpc at a \
         spawn boundary instead, or update this test's enumerated list with \
         the boundary that genuinely cannot host the resolution: {counts:?}"
    );
}

/// #4812 — a TPLT shell with no `DOFT` of its own must dress from the
/// "Use Inventory" terminal's outfit (xEdit places DOFT in the Inventory
/// group; TPLT 0x100 covers it), and its leveled gear must expand at the
/// **Use Stats** terminal's level, not the shell's. Pre-fix both reads hit
/// `resolved.shell`, so a shell at level 1 over a level-20 terminal
/// spawned with no outfit at all — 775 Skyrim shells in exactly that
/// shape (2,716 placed ACHRs through LVLN resolution).
#[test]
fn prebaked_equip_state_reads_outfit_and_level_from_tplt_terminals() {
    use byroredux_plugin::equip::{TEMPLATE_FLAG_USE_INVENTORY, TEMPLATE_FLAG_USE_STATS};
    use byroredux_plugin::esm::records::container::{LeveledEntry, LeveledList};
    use byroredux_plugin::esm::records::outfit::OtftRecord;

    const SHELL: u32 = 0x0100_0020;
    const TERMINAL: u32 = 0x0100_0021;
    const OTFT: u32 = 0x0002_0001;
    const LVL_GEAR: u32 = 0x0003_0001;
    const GEAR: u32 = 0x0000_C0DE;

    // The terminal's outfit references a leveled list whose only entry is
    // level-gated at 10: with the terminal's level (20) it expands; with
    // the shell's own level (1) it would not — one fixture covering both
    // wrong reads.
    let mut terminal = test_npc(TERMINAL, "LvlDraugrAmbushTemplate");
    terminal.default_outfit = Some(OTFT);
    terminal.level = 20;

    let mut shell = test_npc(SHELL, "LvlTemplatedNpc");
    shell.level = 1;
    shell.template_form_id = TERMINAL;
    shell.template_flags = TEMPLATE_FLAG_USE_INVENTORY | TEMPLATE_FLAG_USE_STATS;

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.npcs.insert(TERMINAL, terminal);
    index.outfits.insert(
        OTFT,
        OtftRecord {
            form_id: OTFT,
            editor_id: String::new(),
            items: vec![LVL_GEAR],
        },
    );
    index.leveled_items.insert(
        LVL_GEAR,
        LeveledList {
            creature_template: None,
            marker_script: None,
            form_id: LVL_GEAR,
            editor_id: String::new(),
            chance_none: 0,
            chance_none_global: None,
            flags: 0,
            entries: vec![LeveledEntry {
                level: 10,
                form_id: GEAR,
                count: 1,
                condition: None,
            }],
        },
    );
    index.items.insert(GEAR, misc_item(GEAR));

    let state =
        build_npc_equip_state(&ResolvedNpc::resolve(&shell, &index), &index, GameKind::Skyrim, Gender::Male);

    let rows: Vec<(u32, u32)> = (0..state.inventory.len() as u32)
        .filter_map(|i| state.inventory.get(byroredux_core::ecs::components::InventoryIndex(i)))
        .map(|s| (s.base_form_id, s.count))
        .collect();
    assert_eq!(
        rows,
        vec![(GEAR, 1)],
        "the shell must wear the terminal's outfit expanded at the \
         terminal's level — pre-fix the shell's missing DOFT and level 1 \
         produced an empty inventory (naked draugr/bandit/guard)"
    );
}

/// #4696 — the same LVLI reached through an NPC's CNTO and through a
/// container's CONT must yield identical `(form_id, count)` stacks. The
/// carry-list path used to run the flat expander, which dropped the nested
/// LVLO counts: a corpse held ~1/4 of what the same list yields in a
/// container (FNV WithAmmo10mmPistolNPC: ×2 vs ×16 10mm).
#[test]
fn cnto_leveled_counts_match_the_container_path() {
    use byroredux_plugin::esm::records::container::{LeveledEntry, LeveledList};
    use byroredux_plugin::esm::records::NpcInventoryEntry;

    const NPC: u32 = 0x0100_0030;
    const LVL_A: u32 = 0x0004_0001;
    const LVL_B: u32 = 0x0004_0002;
    const ITEM: u32 = 0x0000_D0D0;

    let mut npc = test_npc(NPC, "LootCarrierNpc");
    npc.inventory.push(NpcInventoryEntry {
        item_form_id: LVL_A,
        count: 2,
        condition: None,
    });

    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    // Two nested single-pick lists, each multiplying the caller's count.
    index.leveled_items.insert(
        LVL_A,
        LeveledList {
            creature_template: None,
            marker_script: None,
            form_id: LVL_A,
            editor_id: String::new(),
            chance_none: 0,
            chance_none_global: None,
            flags: 0,
            entries: vec![LeveledEntry {
                level: 1,
                form_id: LVL_B,
                count: 3,
                condition: None,
            }],
        },
    );
    index.leveled_items.insert(
        LVL_B,
        LeveledList {
            creature_template: None,
            marker_script: None,
            form_id: LVL_B,
            editor_id: String::new(),
            chance_none: 0,
            chance_none_global: None,
            flags: 0,
            entries: vec![LeveledEntry {
                level: 1,
                form_id: ITEM,
                count: 5,
                condition: None,
            }],
        },
    );
    index.items.insert(ITEM, misc_item(ITEM));

    // NPC side: `build_npc_equip_state`'s inventory rows.
    let state =
        build_npc_equip_state(&ResolvedNpc::resolve(&npc, &index), &index, GameKind::Skyrim, Gender::Male);
    let mut npc_rows: Vec<(u32, u32)> = (0..state.inventory.len() as u32)
        .filter_map(|i| state.inventory.get(byroredux_core::ecs::components::InventoryIndex(i)))
        .map(|s| (s.base_form_id, s.count))
        .collect();
    npc_rows.sort_unstable();

    // Container side: the exact expansion `attach_container_inventory`
    // runs for a CONT whose contents carry the same (LVL_A, 2) entry.
    let mut container_rows: Vec<(u32, u32)> = Vec::new();
    byroredux_plugin::equip::expand_leveled_loot(LVL_A, 2, 10, &index, &|_| None, &mut container_rows);
    container_rows.sort_unstable();

    assert_eq!(
        npc_rows,
        vec![(ITEM, 30)],
        "nested LVLO counts must multiply on the corpse path too — \
         pre-fix this was (ITEM, 2), the container's 30 / the corpse's 2 \
         is the divergence the issue measured corpus-wide"
    );
    assert_eq!(npc_rows, container_rows, "corpse loot must equal container loot for the same list");
}

/// #5079 — the FO3/FNV Child translation is one shared helper, not a
/// per-consumer copy. The game gate is load-bearing: Oblivion reuses RACE
/// DATA bit 2 for BeastRace, so the same bit must not read as Child there.
/// TES5 does author bit 2 as `Child` (xEdit `wbDefinitionsTES5.pas`; set on
/// NordRaceChild / ImperialRaceChild / RedguardRaceChild / BretonRaceChild /
/// BretonRaceChildVampire), so the Skyrim/FO4 `false` below pins "this
/// KF-era helper has no Skyrim+ consumer" (#5462), not "the bit is
/// meaningless there".
#[test]
fn is_child_race_keeps_oblivion_beast_race_distinct_from_fo3_fnv_child() {
    assert!(
        is_child_race(GameKind::Fallout3NV, Some(0x04)),
        "FO3/FNV bit 2 is the authored Child flag"
    );
    assert!(
        !is_child_race(GameKind::Oblivion, Some(0x04)),
        "the same bit is BeastRace on Oblivion — the game gate is the translation"
    );
    // No Skyrim+ consumer of this KF-era helper today (#5462): admit the
    // game in `is_child_race` and flip these when one lands.
    assert!(!is_child_race(GameKind::Skyrim, Some(0x04)));
    assert!(!is_child_race(GameKind::Fallout4, Some(0x04)));
    assert!(!is_child_race(GameKind::Fallout3NV, Some(0x00)));
    assert!(
        !is_child_race(GameKind::Fallout3NV, None),
        "no resolved RACE record is never child"
    );
}

/// #6075 corpus check: the FO3/FNV model-less templated `CREA` spawner
/// shells (`VSpawn*`, `Lvl*`: no `MODL`, `TPLT` -> `LVLC`, Use
/// Model/Animation) find a skeleton through the model terminal. Pre-#6075
/// every one spawned nothing.
#[test]
#[ignore = "needs FO3 / FNV game data on disk; parses each master"]
fn installed_fallout_spawner_shells_resolve_a_model() {
    for (var, default, esm) in [
        (
            "BYROREDUX_FNV_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            "FalloutNV.esm",
        ),
        (
            "BYROREDUX_FO3_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
            "Fallout3.esm",
        ),
    ] {
        let data = std::env::var(var).unwrap_or_else(|_| default.to_string());
        let esm_path = std::path::Path::new(&data).join(esm);
        let Ok(esm_bytes) = std::fs::read(&esm_path) else {
            eprintln!("skipping {esm}: {esm_path:?} not available");
            continue;
        };
        let index = byroredux_plugin::esm::parse_esm(&esm_bytes).expect("parse master");
        let shells: Vec<_> = index
            .creatures
            .values()
            .filter(|record| record.model_path.is_empty() && record.template_form_id != 0)
            .collect();
        let mut resolved = 0;
        let mut unresolved = Vec::new();
        for shell in &shells {
            let model = byroredux_plugin::equip::ResolvedNpc::resolve(shell, &index).model;
            if creature_skeleton_and_dir(&model.model_path).is_some() {
                resolved += 1;
            } else if unresolved.len() < 12 {
                unresolved.push(format!("{:08X} {} (level {})", shell.form_id, shell.editor_id, shell.level));
            }
        }
        eprintln!(
            "{esm} spawner shells: {resolved}/{} resolve a model; unresolved sample: {unresolved:?}",
            shells.len()
        );
        assert!(
            resolved * 100 >= shells.len() * 90,
            "{esm}: only {resolved}/{} spawner shells resolved a model: {unresolved:?}",
            shells.len()
        );
    }
}

/// #6350 — the VATS wiring: an FNV-shaped load order gets the
/// FALLOUT_NV model with load-order GMST overrides applied and the AP
/// regen lane resolved against the ActionPoints AVIF; a non-Fallout
/// index gets nothing; a Fallout index without the AVIF gets the model
/// but an inert regen lane (the degraded rule, not a panic).
#[test]
fn build_vats_model_prices_from_the_load_order() {
    use byroredux_core::character::regen::PoolRegenConfig;
    use byroredux_core::character::{CharacterRulesProfile, VatsModel};
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{GameSetting, SettingValue};

    let mut index = byroredux_plugin::esm::records::EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    index.actor_values.insert(
        0x40AA,
        byroredux_plugin::esm::records::AvifRecord {
            form_id: 0x40AA,
            editor_id: "ActionPoints".to_string(),
            ..Default::default()
        },
    );
    // A modded-style override: the default 65 % cap lowered to 50.
    index.insert_game_setting(GameSetting {
        form_id: 0x0001,
        editor_id: "fVATSMaxChance".to_string(),
        value: SettingValue::Float(50.0),
    });

    let (model, regen) = crate::npc_spawn::build_vats_model(&index)
        .expect("Fallout3NV index builds the VATS resources");
    assert_eq!(model.max_chance, 50.0, "load-order override applies");
    // FNV dialect: 0.06 per frame normalized at install time.
    assert!((regen.action_points.expect("AV resolved").per_second - 3.6).abs() < 1e-4);
    assert_eq!(regen.action_points.unwrap().avif, 0x40AA);
    assert!((model.ap_regen_per_second() - 3.6).abs() < 1e-4);

    // Degraded: no ActionPoints AVIF -> model present, regen lane None.
    index.actor_values.clear();
    let (_, regen) = crate::npc_spawn::build_vats_model(&index).unwrap();
    assert!(regen.action_points.is_none());
    let _ = std::mem::size_of::<PoolRegenConfig>();
    let _ = std::mem::size_of::<VatsModel>();

    // #6423 — the FO3 dialect is the FO3 *profile's* row: 4 AP/s as
    // authored (`fActionPointsRestoreRate` 4 per second), not FNV's
    // 0.06-per-frame conversion.
    let mut fo3 = byroredux_plugin::esm::records::EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: CharacterRulesProfile::FALLOUT3,
        ..Default::default()
    };
    fo3.actor_values.insert(
        0x40AA,
        byroredux_plugin::esm::records::AvifRecord {
            form_id: 0x40AA,
            editor_id: "ActionPoints".to_string(),
            ..Default::default()
        },
    );
    let (fo3_model, fo3_regen) = crate::npc_spawn::build_vats_model(&fo3).unwrap();
    assert!((fo3_model.ap_regen_per_second() - 4.0).abs() < 1e-4);
    assert!((fo3_regen.action_points.unwrap().per_second - 4.0).abs() < 1e-4);
    assert_eq!(fo3_model.player_damage_mult, 0.1, "FO3's own fVATS row");
    assert_eq!(model.player_damage_mult, 0.75, "FNV's own fVATS row (#6424)");

    // A Fallout3NV index whose profile carries no VATS row gets none: the
    // gate is the row, not the game kind.
    let unprofiled = byroredux_plugin::esm::records::EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: CharacterRulesProfile::NONE,
        ..Default::default()
    };
    assert!(crate::npc_spawn::build_vats_model(&unprofiled).is_none());

    // Non-Fallout: nothing at all.
    let skyrim = byroredux_plugin::esm::records::EsmIndex {
        game: GameKind::Skyrim,
        character_rules: CharacterRulesProfile::SKYRIM,
        ..Default::default()
    };
    assert!(crate::npc_spawn::build_vats_model(&skyrim).is_none());
}

/// #6090 — the FO3/FNV body-section ICON mapping: the three-slot
/// vocabulary (0 upper body, 1 left hand, 2 right hand) across the
/// gender/child file variants, and Oblivion's five-slot table intact.
#[test]
fn body_icon_index_maps_the_fo3_body_vocabulary() {
    use crate::npc_spawn::humanoid_body_path_icon_index;
    use byroredux_plugin::esm::reader::GameKind;
    let fo3 = GameKind::Fallout3NV;
    for path in [
        r"meshes\characters\_male\upperbody.nif",
        r"meshes\characters\_male\femaleupperbody.nif",
        r"meshes\characters\_male\childupperbody.nif",
        r"meshes\characters\_male\childfemaleupperbody.nif",
    ] {
        assert_eq!(humanoid_body_path_icon_index(fo3, path), Some(0), "{path}");
    }
    assert_eq!(
        humanoid_body_path_icon_index(fo3, r"meshes\characters\_male\lefthand.nif"),
        Some(1)
    );
    assert_eq!(
        humanoid_body_path_icon_index(fo3, r"meshes\characters\_male\femalelefthand.nif"),
        Some(1)
    );
    assert_eq!(
        humanoid_body_path_icon_index(fo3, r"meshes\characters\_male\righthand.nif"),
        Some(2)
    );
    assert_eq!(
        humanoid_body_path_icon_index(fo3, r"meshes\characters\_male\femalerighthand.nif"),
        Some(2)
    );
    assert_eq!(humanoid_body_path_icon_index(fo3, r"meshes\characters\_male\hand.nif"), None);
    // Oblivion's own table is unchanged.
    let ob = GameKind::Oblivion;
    assert_eq!(humanoid_body_path_icon_index(ob, r"...\upperbody.nif"), Some(0));
    assert_eq!(humanoid_body_path_icon_index(ob, r"...\lowerbody.nif"), Some(1));
    assert_eq!(humanoid_body_path_icon_index(ob, r"...\hand.nif"), Some(2));
    assert_eq!(humanoid_body_path_icon_index(ob, r"...\foot.nif"), Some(3));
    assert_eq!(humanoid_body_path_icon_index(ob, r"...\tail.nif"), Some(4));
}
