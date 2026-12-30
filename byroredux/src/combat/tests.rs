use super::*;
use byroredux_core::animation::AnimationPlayer;
use byroredux_core::character::{
    CharacterLevel, CharacterRuleset, MeleeDamageConfig,
};
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, CreatureAttack, Dead, EquippedWeapon,
};
use byroredux_core::ecs::storage::EntityId;
use std::collections::HashMap;
use byroredux_core::ecs::World;

use crate::components::AnimationTarget;
use crate::interaction::{ActionState, InputAction};
use crate::systems::{PlayerEntity, PlayerMode};
use crate::components::AmbientPackageRuntime;
use byroredux_core::ecs::components::InventoryIndex;
use byroredux_core::ecs::components::{FollowBehavior, FollowState};
use byroredux_scripting::EvaluatePackageRequest;
use std::sync::Arc;

/// #4452 — the melee-damage helper honours DerivedScope's consumer
/// contract (same both-fields check as `GetActorValue`): only an
/// ActorGeneral + Absolute row may contribute weapon damage for an
/// arbitrary aggressor. PlayerOnly rows must not leak their player
/// formula, and a Multiplier row's raw ratio is not a damage addend.
#[test]
fn melee_charal_bonus_honors_scope_and_output_contracts() {
    use byroredux_core::character::{DerivedInput, DerivedStatFormula, LevelingModel};
    const STR: u32 = 0x05;
    const MELEE: u32 = 0x2E0;
    let world_with = |formula: DerivedStatFormula| {
        let mut world = World::new();
        world.insert_resource(MeleeDamageConfig {
            melee_damage_avif: MELEE,
        });
        world.insert_resource(
            CharacterRuleset::new(LevelingModel::FO4).with_derived(MELEE, formula),
        );
        let actor = world.spawn();
        world.insert(actor, ActorValues::from_pairs([(STR, 6.0)]));
        world.insert(actor, CharacterLevel { level: 3, xp: 0 });
        (world, actor)
    };
    let affine = || DerivedStatFormula::affine(DerivedInput::actor_value(STR), 0.5, 2.0);

    let (world, actor) = world_with(affine());
    assert_eq!(melee_damage_charal_bonus(&world, actor), 5.0);

    let (world, actor) = world_with(affine().player_only());
    assert_eq!(
        melee_damage_charal_bonus(&world, actor),
        0.0,
        "PlayerOnly MeleeDamage row must not apply to an arbitrary aggressor"
    );

    let (world, actor) = world_with(affine().as_multiplier());
    assert_eq!(
        melee_damage_charal_bonus(&world, actor),
        0.0,
        "a Multiplier row's raw ratio is not a damage addend"
    );

    // #5042 — FNV `MotorRunnerBuff` shape: a constant MeleeDamage +10 on
    // an actor whose derivation carries no MeleeDamage adds to the
    // formula instead of being dropped.
    let (mut world, actor) = world_with(affine());
    world
        .get_mut::<ActorValues>(actor)
        .unwrap()
        .mod_permanent(MELEE, 10.0);
    assert_eq!(melee_damage_charal_bonus(&world, actor), 15.0);
}

fn damage_fixture(
    health: f32,
    weapon_damage: Option<f32>,
    blocked: bool,
) -> (World, EntityId, EntityId) {
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<ActorValues>();
    world.register::<ActorVitals>();
    world.register::<EquippedWeapon>();
    world.register::<Dead>();
    world.insert_resource(CombatState::default());

    let aggressor = world.spawn();
    if let Some(damage) = weapon_damage {
        world.insert(
            aggressor,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: 0x1CB64,
                damage,
                reach: 0.0,
                speed: 0.0,
            },
        );
    }
    let target = world.spawn();
    world.insert(target, ActorValues::from_pairs([(0x2D4, health)]));
    world.insert(target, ActorVitals { health: 0x2D4 });
    // Mirror the live producer: resolve damage once, at production
    // time, and put it on the event (#2980).
    world.insert(
        target,
        byroredux_scripting::HitEvent {
            aggressor,
            source: aggressor,
            projectile: 0,
            damage: attack_damage(&world, aggressor),
            power_attack: false,
            sneak_attack: false,
            bash_attack: false,
            blocked,
            arrow: false,
            physical: None,
            ignores_resistance: false,
        },
    );
    (world, aggressor, target)
}

/// #7054 — Oblivion's Block, from the defender's side: a defender holding Block stops the documented share of an actor's
/// hit (a shield 1% a level to 75%, a weapon 0.5%, bare hands 0.25% of an unarmed attacker and nothing of an armed one),
/// the blocking player earns Block once at 1.25 per blocked hit, and a defender not holding Block, or a hit that is not an
/// actor's strike, takes it all and earns nothing.
#[test]
fn a_blocking_defender_stops_a_share_of_the_hit_and_earns_block() {
    use byroredux_core::character::{BlockModel, CharacterRuleset, LevelingModel};
    use byroredux_core::ecs::components::EquipmentSlots;
    use byroredux_plugin::esm::records::{AvifRecord, EsmIndex};
    use byroredux_scripting::oblivion_skill_use::PendingSkillUse;
    const BLOCK_AV: u32 = 0x3F;
    // (blocking, shield worn, weapon wielded, attacker armed, attacker is an actor) -> (health left, Block uses queued)
    let run = |blocking: bool, shield: bool, weapon: bool, armed: bool, actor: bool, skill: f32| {
        let (mut world, aggressor, target) = damage_fixture(100.0, armed.then_some(20.0), false);
        if !armed {
            world.get_mut::<byroredux_scripting::HitEvent>(target).unwrap().damage = 20.0;
        }
        if actor {
            world.insert(aggressor, ActorVitals { health: 0x2D4 });
        }
        let mut index = EsmIndex::default();
        index.actor_values.insert(BLOCK_AV, AvifRecord { form_id: BLOCK_AV, editor_id: "AVBlock".into(), ..Default::default() });
        world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
        world.insert_resource(BlockModel::OBLIVION);
        world.insert_resource(CharacterRuleset::new(LevelingModel::OBLIVION));
        world.insert_resource(PendingSkillUse::default());
        world.insert_resource(PlayerEntity(Some(target)));
        world.register::<MeleeState>();
        world.register::<EquipmentSlots>();
        world.insert(target, MeleeState { cooldown_remaining: 0.0, blocking, ..Default::default() });
        world.get_mut::<ActorValues>(target).unwrap().set_base(BLOCK_AV, skill);
        if weapon {
            world.insert(target, EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1, damage: 5.0, reach: 0.0, speed: 0.0 });
        }
        if shield {
            let mut slots = EquipmentSlots::new();
            slots.occupants[13] = Some(InventoryIndex(1));
            world.insert(target, slots);
        }
        combat_damage_system(&world, 0.0);
        let health = world.get::<ActorValues>(target).unwrap().current(0x2D4);
        let uses: Vec<f32> = world.resource::<PendingSkillUse>().0.iter().filter(|record| record.skill == 15).map(|record| record.amount).collect();
        (health, uses)
    };
    let near = |(health, uses): (f32, Vec<f32>), want_health: f32, want_uses: &[f32]| {
        assert!((health - want_health).abs() < 1e-3, "health {health} vs {want_health}");
        assert_eq!(uses, want_uses);
    };
    near(run(false, false, true, true, true, 40.0), 80.0, &[]);
    near(run(true, false, true, true, true, 40.0), 84.0, &[1.25]); // a weapon: 0.5% x 40 = 20% of 20
    near(run(true, true, true, true, true, 100.0), 95.0, &[1.25]); // a shield: 75% of 20 stopped
    near(run(true, true, false, true, true, 40.0), 88.0, &[1.25]); // a shield, 40%
    near(run(true, false, false, true, true, 40.0), 80.0, &[]); // bare hands against a weapon: no effect
    near(run(true, false, false, false, true, 40.0), 82.0, &[1.25]); // bare hands against an unarmed attacker: 10% of 20
    near(run(true, false, true, true, false, 40.0), 80.0, &[]); // a trap's or script's hit is not blocked
}

#[test]
fn skyrim_block_guard_uses_canonical_hands() {
    use byroredux_core::character::{BlockGuard, BlockModel};
    use byroredux_core::ecs::components::{EquipmentSlots, GlobalTransform, Inventory, ItemStack};
    use byroredux_core::math::{Quat, Vec3};
    use byroredux_plugin::esm::records::{AvifRecord, EsmIndex, ItemKind, ItemRecord, SlotHands};
    use byroredux_scripting::hands::{HandCatalog, HandWeapon};

    const SHIELD: u32 = 0x300;
    const TORCH: u32 = 0x301;
    const SWORD: u32 = 0x302;
    const ARMOR: u32 = 0x303;
    const BLOCK_AV: u32 = 0x304;

    let (mut world, attacker, actor) = damage_fixture(100.0, Some(20.0), false);
    world.register::<GlobalTransform>();
    world.register::<MeleeState>();
    world.register::<Inventory>();
    world.register::<EquipmentSlots>();
    world.insert(attacker, ActorVitals { health: 0x2D4 });
    world.insert(attacker, GlobalTransform::new(Vec3::NEG_Z, Quat::IDENTITY, 1.0));
    world.insert(actor, GlobalTransform::IDENTITY);
    world.insert(actor, MeleeState { blocking: true, ..Default::default() });
    world.insert_resource(BlockModel::SKYRIM);
    world.insert_resource(PlayerEntity(Some(actor)));
    world.insert_resource(crate::components::InputState::default());
    let mut index = EsmIndex::default();
    index.actor_values.insert(BLOCK_AV, AvifRecord { form_id: BLOCK_AV, editor_id: "AVBlock".into(), ..Default::default() });
    index.items.insert(SHIELD, ItemRecord {
        form_id: SHIELD,
        common: Default::default(),
        kind: ItemKind::Armor {
            biped_flags: 1 << 12, dt: 0.0, dr: 0, health: 0, armor_rating_x100: 1500,
            equip_type: 0, armor_type: None, female_model_path: String::new(), armatures: Vec::new(),
        },
    });
    world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
    world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
    world.get_mut::<byroredux_scripting::HitEvent>(actor).unwrap().physical =
        Some(byroredux_scripting::events::PhysicalHit::from_attacker(17.0));
    let mut catalog = HandCatalog::default();
    catalog.insert_shield(SHIELD);
    catalog.insert_torch(TORCH);
    catalog.insert_weapon(SWORD, HandWeapon { anim_type: 1, hands: SlotHands::Right });
    world.insert_resource(catalog);

    let mut inventory = Inventory::new();
    let shield = inventory.push(ItemStack::new(SHIELD, 1));
    let torch = inventory.push(ItemStack::new(TORCH, 1));
    let sword = inventory.push(ItemStack::new(SWORD, 1));
    let armor = inventory.push(ItemStack::new(ARMOR, 1));
    world.insert(actor, inventory);

    let fallback = BlockModel::OBLIVION;
    let mut shield_and_sword = EquipmentSlots { weapon: Some(sword), ..Default::default() };
    shield_and_sword.equip(1 << 12, shield);
    // An ordinary armor item in the fallback shield bit must not hide the right-hand guard.
    let mut right_sword = EquipmentSlots { weapon: Some(sword), ..Default::default() };
    right_sword.equip(1 << fallback.legacy_shield_bit().unwrap(), armor);
    let left_torch = EquipmentSlots { left_hand: Some(torch), ..Default::default() };
    let left_sword = EquipmentSlots { left_hand: Some(sword), ..Default::default() };

    for (case, slots, expected, health) in [
        ("shield takes priority over right-hand sword", shield_and_sword, BlockGuard::Shield, 90.5),
        ("left torch", left_torch.clone(), BlockGuard::Weapon, 87.7),
        ("right sword", right_sword, BlockGuard::Weapon, 87.7),
        ("left sword", left_sword, BlockGuard::Weapon, 87.7),
        ("empty hands", EquipmentSlots::new(), BlockGuard::Hands, 80.0),
    ] {
        world.insert(actor, slots);
        world.insert(actor, ActorValues::from_pairs([(0x2D4, 100.0), (BLOCK_AV, 100.0)]));
        assert_eq!(block_guard(&world, BlockModel::SKYRIM, actor).0, expected, "{case}");
        combat_damage_system(&world, 0.0);
        let actual = world.get::<ActorValues>(actor).unwrap().current(0x2D4);
        assert!((actual - health).abs() < 1e-4, "{case}: {actual} vs {health}");
    }

    world.insert(actor, left_torch);
    let event = *world.get::<byroredux_scripting::HitEvent>(actor).unwrap();
    world.resource_mut::<crate::components::InputState>().yaw = std::f32::consts::PI;
    assert_eq!(target_block(&world, &event, actor), None, "the attacker is behind the player's view");
    world.resource_mut::<crate::components::InputState>().yaw = 0.0;
    let trap = byroredux_scripting::HitEvent { physical: None, ..event };
    assert_eq!(target_block(&world, &trap, actor), None, "an event lacking physical attack provenance bypasses the guard");
    let arrow = byroredux_scripting::HitEvent {
        physical: Some(byroredux_scripting::events::PhysicalHit { weapon_base_damage: 17.0, toward_source: Some(Vec3::Z) }),
        ..event
    };
    assert_eq!(target_block(&world, &arrow, actor), None, "a shot's impact direction overrides the shooter's current position");
}

/// Oblivion's armor rating and Resist Normal Weapons, from the defender's side (UESP *The Complete Damage Formula*): the
/// pieces worn add up at the wearer's Heavy or Light Armor and cap at 85, a piece covering two slots counts once, a
/// Master Sneak attack ignores the armor, Resist Normal Weapons scales the hit unless the weapon ignores it, and a hit that
/// is not an actor's (a trap's or a script's) is not reduced.
#[test]
fn worn_armor_and_resistance_stop_a_share_of_a_weapon_hit() {
    use byroredux_core::character::ArmorRatingModel;
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
    use byroredux_plugin::esm::records::{common::CommonItemFields, AvifRecord, EsmIndex, ItemKind, ItemRecord};
    const HEAVY: u32 = 0x41;
    const SNEAK: u32 = 0x42;
    const RESIST: u32 = 0x43;
    const CUIRASS: u32 = 0x900;
    const GREAVES: u32 = 0x901;
    let armor = |form_id: u32, stored: u32| ItemRecord {
        form_id,
        common: CommonItemFields::default(),
        kind: ItemKind::Armor {
            biped_flags: 0,
            dt: 0.0,
            dr: 0,
            health: 300,
            armor_rating_x100: stored,
            equip_type: 0,
            armor_type: Some(1),
            female_model_path: String::new(),
            armatures: Vec::new(),
        },
    };
    // (pieces worn, Heavy Armor, resist, ignores resistance, sneak attack at Sneak, actor attacker) -> health left of 100
    let run = |worn: &[u32], heavy: f32, resist: f32, ignores: bool, sneak: Option<f32>, actor: bool| {
        let (mut world, aggressor, target) = damage_fixture(100.0, None, false);
        if actor {
            world.insert(aggressor, ActorVitals { health: 0x2D4 });
        }
        {
            let mut events = world.query_mut::<byroredux_scripting::HitEvent>().unwrap();
            let event = events.get_mut(target).unwrap();
            event.damage = 20.0;
            event.ignores_resistance = ignores;
            event.sneak_attack = sneak.is_some();
        }
        let mut index = EsmIndex::default();
        for (form, name) in [(HEAVY, "HeavyArmor"), (SNEAK, "Sneak"), (RESIST, "ResistNormalWeapons")] {
            index.actor_values.insert(form, AvifRecord { form_id: form, editor_id: format!("AV{name}"), ..Default::default() });
        }
        index.items.insert(CUIRASS, armor(CUIRASS, 1000));
        index.items.insert(GREAVES, armor(GREAVES, 550));
        world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        world.insert_resource(ArmorRatingModel::OBLIVION);
        world.register::<EquipmentSlots>();
        world.register::<Inventory>();
        let mut inventory = Inventory::new();
        let mut slots = EquipmentSlots::new();
        for (row, form) in worn.iter().enumerate() {
            inventory.push(ItemStack::new(*form, 1));
            slots.occupants[2 + row] = Some(InventoryIndex(row as u32));
            if *form == CUIRASS {
                slots.occupants[3] = Some(InventoryIndex(row as u32)); // upper and lower body: one piece
            }
        }
        world.insert(target, inventory);
        world.insert(target, slots);
        world.get_mut::<ActorValues>(target).unwrap().set_base(HEAVY, heavy);
        world.get_mut::<ActorValues>(target).unwrap().set_base(RESIST, resist);
        if let Some(skill) = sneak {
            world.insert(aggressor, ActorValues::from_pairs([(SNEAK, skill)]));
        }
        combat_damage_system(&world, 0.0);
        world.get::<ActorValues>(target).unwrap().current(0x2D4)
    };
    let near = |got: f32, want: f32| assert!((got - want).abs() < 1e-2, "{got} vs {want}");
    near(run(&[], 50.0, 0.0, false, None, true), 80.0); // no armor: the whole hit
    // The cuirass at Heavy Armor 50 is 6.75, so 6.75% stopped of 20: 100 - 18.65. It covers two slots and counts once.
    near(run(&[CUIRASS], 50.0, 0.0, false, None, true), 100.0 - 20.0 * 0.9325);
    // Cuirass 6.75 + greaves 5.5 * 0.675 = 3.7125: 10.4625% stopped.
    near(run(&[CUIRASS, GREAVES], 50.0, 0.0, false, None, true), 100.0 - 20.0 * (1.0 - 0.104625));
    near(run(&[CUIRASS], 50.0, 0.0, false, None, false), 80.0); // a hit that is not an actor's
    near(run(&[CUIRASS], 50.0, 0.0, false, Some(100.0), true), 80.0); // Master Sneak ignores armor
    near(run(&[CUIRASS], 50.0, 0.0, false, Some(60.0), true), 100.0 - 20.0 * 0.9325); // a lesser sneaker does not
    near(run(&[], 50.0, 100.0, false, None, true), 100.0); // a ghost takes nothing from a normal weapon
    near(run(&[], 50.0, 100.0, true, None, true), 80.0); // but a silver, daedric or enchanted one hurts it
    near(run(&[], 50.0, 25.0, false, None, true), 85.0); // Resist Normal Weapons 25%
    near(run(&[], 50.0, -50.0, false, None, true), 70.0); // #7195: 50% Weakness to Normal Weapons, 20 becomes 30
}

/// #7195 — which unweaponed blows Resist Normal Weapons stops (UESP *Oblivion:Resist Normal Weapons*): a creature's
/// natural attack is unaffected, a fist is a normal weapon only below Journeyman Hand to Hand (50), and an armed
/// attacker's blow is its weapon's.
#[test]
fn creature_attacks_and_journeyman_fists_are_outside_resist_normal_weapons() {
    use byroredux_core::character::ArmorRatingModel;
    use byroredux_core::ecs::components::CreatureActor;
    use byroredux_plugin::esm::records::{AvifRecord, EsmIndex};
    const RESIST: u32 = 0x43;
    const HAND_TO_HAND: u32 = 0x44;
    // (armed, creature, Hand to Hand) against a 50% resistance -> health left of 100 after a 20-point blow
    let run = |armed: bool, creature: bool, hand_to_hand: f32| {
        let (mut world, aggressor, target) = damage_fixture(100.0, armed.then_some(20.0), false);
        world.insert(aggressor, ActorVitals { health: 0x2D4 });
        world.register::<CreatureActor>();
        if creature {
            world.insert(aggressor, CreatureActor);
        }
        world.query_mut::<byroredux_scripting::HitEvent>().unwrap().get_mut(target).unwrap().damage = 20.0;
        let mut index = EsmIndex::default();
        for (form, name) in [(RESIST, "ResistNormalWeapons"), (HAND_TO_HAND, "HandToHand")] {
            index.actor_values.insert(form, AvifRecord { form_id: form, editor_id: format!("AV{name}"), ..Default::default() });
        }
        world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        world.insert_resource(ArmorRatingModel::OBLIVION);
        world.get_mut::<ActorValues>(target).unwrap().set_base(RESIST, 50.0);
        world.insert(aggressor, ActorValues::from_pairs([(HAND_TO_HAND, hand_to_hand)]));
        combat_damage_system(&world, 0.0);
        world.get::<ActorValues>(target).unwrap().current(0x2D4)
    };
    let near = |got: f32, want: f32| assert!((got - want).abs() < 1e-2, "{got} vs {want}");
    near(run(false, true, 0.0), 80.0); // a creature's natural attack: unaffected
    near(run(false, false, 49.0), 90.0); // an Apprentice's fist is a normal weapon
    near(run(false, false, 50.0), 80.0); // a Journeyman's is not
    near(run(true, false, 100.0), 90.0); // an armed blow is its (normal) weapon's, whatever the fists could do
}

/// A player strike on a bystander NPC in an Oblivion-ruled world with one
/// onlooker in sight: `(world, player, victim)`.
fn crime_strike_fixture(health: f32, weapon_damage: f32) -> (World, EntityId, EntityId) {
    use byroredux_core::ecs::components::{FactionRanks, GlobalTransform};
    use byroredux_core::math::Vec3;
    use byroredux_plugin::esm::records::{ActorAiData, Aggression, Confidence};
    let (mut world, player, victim) = damage_fixture(health, Some(weapon_damage), false);
    world.register::<GlobalTransform>();
    world.register::<FactionRanks>();
    world.register::<crate::systems::faction_hostility::CombatDisposition>();
    world.register::<crate::crime::AssaultedByPlayer>();
    world.insert_resource(crate::systems::PlayerEntity(Some(player)));
    world.insert_resource(byroredux_core::character::CrimeModel::OBLIVION);
    world.insert_resource(byroredux_scripting::obscript_ledger::ObScriptLedger::default());
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.insert_resource(crate::detection::DetectionConfig { max_distance: 1000.0, exterior_mult: 1.0 });
    world.insert(player, GlobalTransform::new(Vec3::ZERO, Default::default(), 1.0));
    world.insert(player, FactionRanks::from_pairs([(0xAAA, 1)]));
    world.insert(victim, GlobalTransform::new(Vec3::new(0.0, 0.0, 100.0), Default::default(), 1.0));
    world.insert(victim, FactionRanks::from_pairs([(0xAAA, 0), (0xBBB, 0)]));
    let calm = ActorAiData {
        aggression: Aggression::Unaggressive,
        confidence: Confidence::Average,
        responsibility: None,
        attack_radius: None,
    };
    world.insert(victim, crate::systems::faction_hostility::CombatDisposition(calm));
    let witness = world.spawn();
    world.insert(witness, GlobalTransform::new(Vec3::new(0.0, 0.0, 300.0), Default::default(), 1.0));
    world.insert(witness, crate::systems::faction_hostility::CombatDisposition(calm));
    (world, player, victim)
}

fn strike_again(world: &World, player: EntityId, victim: EntityId, damage: f32) {
    world.query_mut::<byroredux_scripting::HitEvent>().unwrap().insert(
        victim,
        byroredux_scripting::HitEvent {
            aggressor: player,
            source: player,
            projectile: 0,
            damage,
            power_attack: false,
            sneak_attack: false,
            bash_attack: false,
            blocked: false,
            arrow: false,
            physical: None,
            ignores_resistance: false,
        },
    );
    combat_damage_system(world, 0.0);
}

/// Oblivion assault (CS *Crime Overview*): striking a non-hostile NPC adds
/// `iCrimeGoldAttack` once, flags the victim's factions the player belongs
/// to, and a later blow while the victim is still calm is not charged again.
#[test]
fn striking_a_bystander_is_an_assault_charged_once() {
    use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
    let (world, player, victim) = crime_strike_fixture(100.0, 10.0);
    combat_damage_system(&world, 0.0);
    {
        let ledger = world.resource::<ObScriptLedger>();
        assert_eq!(ledger.crime_gold, 40);
        assert_eq!(ledger.infamy, 0.0);
        assert!(ledger.flag(FactionFlag::Attack, 0xAAA), "the player belongs to 0xAAA");
        assert!(!ledger.flag(FactionFlag::Attack, 0xBBB), "but not to 0xBBB");
    }
    strike_again(&world, player, victim, 10.0);
    assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 40, "the same victim is charged once");
}

/// A kill in one blow is only a murder (UESP *Oblivion:Crime*): 1000 gold,
/// one infamy, and the Murder flag on every faction of the victim.
#[test]
fn killing_a_bystander_in_one_blow_is_a_murder_only() {
    use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
    let (world, _player, _victim) = crime_strike_fixture(5.0, 10.0);
    combat_damage_system(&world, 0.0);
    let ledger = world.resource::<ObScriptLedger>();
    assert_eq!(ledger.crime_gold, 1000, "no assault fine on top");
    assert_eq!(ledger.infamy, 1.0);
    assert!(ledger.flag(FactionFlag::Murder, 0xAAA) && ledger.flag(FactionFlag::Murder, 0xBBB));
}

/// An unseen murder still flags the factions but costs no bounty.
#[test]
fn an_unwitnessed_murder_flags_the_faction_but_costs_nothing() {
    use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
    let (mut world, _player, victim) = crime_strike_fixture(5.0, 10.0);
    world.insert(victim, byroredux_core::ecs::components::GlobalTransform::new(
        byroredux_core::math::Vec3::new(0.0, 0.0, 100.0), Default::default(), 1.0));
    // The onlooker is the only other NPC: move it out of detection range.
    let far = byroredux_core::math::Vec3::new(0.0, 0.0, 9000.0);
    let onlooker = world
        .query::<crate::systems::faction_hostility::CombatDisposition>()
        .unwrap()
        .iter()
        .map(|(entity, _)| entity)
        .find(|entity| *entity != victim)
        .unwrap();
    world.insert(onlooker, byroredux_core::ecs::components::GlobalTransform::new(far, Default::default(), 1.0));
    combat_damage_system(&world, 0.0);
    let ledger = world.resource::<ObScriptLedger>();
    assert_eq!(ledger.crime_gold, 0);
    assert!(ledger.flag(FactionFlag::Murder, 0xAAA));
}

/// Self-defence is not a crime: a victim already fighting the player, a
/// creature, and a strike by anyone but the player cost nothing.
#[test]
fn self_defence_creatures_and_npc_strikes_are_not_crimes() {
    use byroredux_scripting::obscript_ledger::ObScriptLedger;
    let (mut world, player, victim) = crime_strike_fixture(100.0, 10.0);
    world.insert(victim, byroredux_scripting::AiCombatState { target: player, attack_cooldown_remaining: 0.0 });
    combat_damage_system(&world, 0.0);
    assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0, "the victim was already fighting");

    let (mut world, _player, victim) = crime_strike_fixture(100.0, 10.0);
    world.register::<byroredux_core::ecs::components::CreatureActor>();
    world.insert(victim, byroredux_core::ecs::components::CreatureActor);
    combat_damage_system(&world, 0.0);
    assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0, "a creature");

    let (mut world, _player, victim) = crime_strike_fixture(100.0, 10.0);
    let guard = world.spawn();
    world.insert(victim, byroredux_scripting::HitEvent {
        aggressor: guard, source: guard, projectile: 0, damage: 10.0,
        power_attack: false, sneak_attack: false, bash_attack: false, blocked: false,
        arrow: false,
        physical: None,
        ignores_resistance: false,
    });
    combat_damage_system(&world, 0.0);
    assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0, "an NPC's strike");
}

/// #7678 — the player strikes a bystander. The first blow is judged a crime *before* the victim is
/// fighting back (`provocation_system` runs after the damage pass), so it is charged as assault; the
/// victim then turns on the player. #7803 — the fight is the player's, so the blow that kills it is still
/// a murder (self-defence is legal only against an *unprovoked* assault), with the Murder faction flag.
/// A victim that never answers keeps the same outcome: assault, then murder.
#[test]
fn a_struck_bystander_fights_back_after_the_first_blow_is_charged() {
    use crate::systems::faction_hostility::provocation_system;
    use byroredux_core::character::CrimeModel;
    use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
    let model = CrimeModel::OBLIVION;
    let gold = |world: &World| world.resource::<ObScriptLedger>().crime_gold;

    // Health 25, blows of 10: the third one kills.
    let (world, player, victim) = crime_strike_fixture(25.0, 10.0);
    combat_damage_system(&world, 0.0);
    assert_eq!(gold(&world), model.attack_gold, "the first blow is an assault, judged before the victim reacts");
    assert!(world.get::<byroredux_scripting::AiCombatState>(victim).is_none(), "the damage pass arms nothing itself");
    provocation_system(&world, 0.0);
    assert_eq!(
        world.get::<byroredux_scripting::AiCombatState>(victim).map(|state| state.target),
        Some(player),
        "the struck bystander turns on the player"
    );
    combat_damage_system(&world, 0.0);
    assert!(!world.has::<Dead>(victim));
    assert_eq!(gold(&world), model.attack_gold, "a later blow in the fight is not charged again");
    combat_damage_system(&world, 0.0);
    assert!(world.has::<Dead>(victim), "the third blow kills");
    assert_eq!(gold(&world), model.attack_gold + model.murder_gold, "a kill in the player's fight is murder");
    assert!(world.resource::<ObScriptLedger>().flag(FactionFlag::Murder, 0xBBB));

    // The contrast: with no answer from the victim the same blows are an assault and a murder.
    let (world, _player, victim) = crime_strike_fixture(15.0, 10.0);
    combat_damage_system(&world, 0.0);
    combat_damage_system(&world, 0.0);
    assert!(world.has::<Dead>(victim));
    assert_eq!(gold(&world), model.attack_gold + model.murder_gold);
}

/// #7803 — the assault's mark lasts as long as the fight it started. Once the victim is out of it (lost
/// contact, a stopped combat), a fight the NPC starts itself is self-defence: killing it is no murder.
#[test]
fn a_kill_in_a_fight_the_npc_started_after_the_assault_ended_is_self_defence() {
    use crate::systems::faction_hostility::provocation_system;
    use byroredux_core::character::CrimeModel;
    use byroredux_scripting::obscript_ledger::ObScriptLedger;
    use byroredux_scripting::AiCombatState;
    let model = CrimeModel::OBLIVION;
    let gold = |world: &World| world.resource::<ObScriptLedger>().crime_gold;

    let (world, player, victim) = crime_strike_fixture(15.0, 10.0);
    combat_damage_system(&world, 0.0);
    provocation_system(&world, 0.0);
    assert!(world.has::<crate::crime::AssaultedByPlayer>(victim), "the fight is under way");
    world.query_mut::<AiCombatState>().unwrap().remove(victim);
    world.query_mut::<byroredux_scripting::HitEvent>().unwrap().remove(victim);
    provocation_system(&world, 0.0);
    assert!(!world.has::<crate::crime::AssaultedByPlayer>(victim), "the fight ended, and its mark with it");

    // The NPC starts a fight of its own, and the player kills it.
    world.query_mut::<AiCombatState>().unwrap().insert(
        victim,
        AiCombatState { target: player, attack_cooldown_remaining: 0.0 },
    );
    strike_again(&world, player, victim, 10.0);
    combat_damage_system(&world, 0.0);
    assert!(world.has::<Dead>(victim));
    assert_eq!(gold(&world), model.attack_gold, "self-defence against an unprovoked fight is no crime");
}

/// #7803 — a game with no bounty model still marks the fight the player started, so its kill reaches
/// `report_strike` as a murder (recorded in the witnesses' crime knowledge).
#[test]
fn the_players_fight_is_marked_without_a_bounty_model() {
    use crate::systems::faction_hostility::provocation_system;
    let (mut world, player, victim) = crime_strike_fixture(25.0, 10.0);
    world.remove_resource::<byroredux_core::character::CrimeModel>();
    combat_damage_system(&world, 0.0);
    provocation_system(&world, 0.0);
    assert!(crate::crime::player_started_fight(&world, player, victim));
    combat_damage_system(&world, 0.0);
    assert!(crate::crime::player_started_fight(&world, player, victim), "a blow that does not kill keeps the fight");
}

/// M47.2 — a strike carries the damage the aggressor's perks compose:
/// vanilla FalloutNV `BloodyMess` (hook 0, ×1.05) at rank 1 turns an
/// 18-damage weapon into 18.9, and an actor without the perk is
/// unchanged.
#[test]
fn attack_damage_against_composes_the_aggressors_perk_entry_points() {
    use byroredux_core::character::Perks;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{
        EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
    };

    const BLOODY_MESS: u32 = 0x94EBA;
    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    index.perks.insert(
        BLOODY_MESS,
        PerkRecord {
            form_id: BLOODY_MESS,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: 0,
                    function: 3,
                    tab_count: 3,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(1.05),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        },
    );
    let (mut world, aggressor, target) = damage_fixture(50.0, Some(18.0), false);
    world.register::<Perks>();
    byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);

    // No perk yet: the authored weapon damage.
    assert_eq!(attack_damage_against(&world, aggressor, target), 18.0);
    let mut perks = Perks::default();
    perks.set_rank(BLOODY_MESS, 1);
    world.insert(aggressor, perks);
    let composed = attack_damage_against(&world, aggressor, target);
    assert!((composed - 18.9).abs() < 1e-4, "{composed}");
    // The unperked target hits for the baseline.
    assert_eq!(attack_damage_against(&world, target, aggressor), UNARMED_DAMAGE);
}

/// PERK-HOOK-006 — a kill by a holder of an *Add Leveled List On Death* perk puts the entry's list in the victim's
/// inventory, and a victim of an unperked killer gets nothing.
#[test]
fn a_kill_adds_the_death_perks_leveled_list_to_the_victims_inventory() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::Inventory;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
    const PERK: u32 = 0x0004_0001;
    const LOOT: u32 = 0x0004_0002;
    let (mut world, killer, victim) = damage_fixture(50.0, Some(20.0), false);
    world.register::<Perks>();
    world.register::<Inventory>();
    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    index.perks.insert(
        PERK,
        PerkRecord {
            form_id: PERK,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: byroredux_scripting::perk_entry_points::fnv::ADD_LEVELED_LIST_ON_DEATH,
                    function: 8,
                    tab_count: 2,
                    param_type: 3,
                    function_data: PerkFunctionData::FormId(LOOT),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        },
    );
    byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);
    world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
    world.insert(victim, Inventory::new());

    add_death_leveled_lists(&world, killer, victim);
    assert!(world.get::<Inventory>(victim).unwrap().items.is_empty(), "the killer holds no such perk");

    let mut perks = Perks::default();
    perks.set_rank(PERK, 1);
    world.insert(killer, perks);
    add_death_leveled_lists(&world, killer, victim);
    let held: Vec<u32> = world.get::<Inventory>(victim).unwrap().items.iter().map(|stack| stack.base_form_id).collect();
    assert_eq!(held, vec![LOOT], "the list (here a plain item form) is in the victim's inventory");
}

/// #7809 — a death adds the actor's death item once; a corpse the save-load sweep rebuilds, or a parked one
/// `restore` brings back, never gets another.
#[test]
fn a_death_adds_the_death_item_once() {
    use byroredux_core::ecs::components::Inventory;
    const MEAT: u32 = 0x0010_0002;
    let mut world = World::new();
    world.register::<Inventory>();
    world.insert_resource(crate::components::LoadedCellIndex::from_arc(Arc::new(Default::default())));
    let (killed, rebuilt) = (world.spawn(), world.spawn());
    for actor in [killed, rebuilt] {
        world.insert(actor, PendingDeathItem(MEAT));
        world.insert(actor, Dead);
    }
    let held = |world: &World, actor| {
        world.get::<Inventory>(actor).map_or_else(Vec::new, |inventory| {
            inventory.items.iter().map(|stack| (stack.base_form_id, stack.count)).collect()
        })
    };

    reconcile_new_death(&world, killed);
    reconcile_new_death(&world, killed);
    assert_eq!(held(&world, killed), vec![(MEAT, 1)]);

    reconcile_dead_actor(&world, rebuilt);
    reconcile_new_death(&world, rebuilt);
    assert_eq!(held(&world, rebuilt), vec![]);
}

/// M47.2 — New Vegas Damage Threshold: the target's armor DT absorbs a
/// hit, a `Modify Damage Threshold (defender)` perk (vanilla `Toughness`,
/// hook 56, Add 3) raises it, and `fMinDamMultiplier` floors what DT can
/// negate.
#[test]
fn damage_threshold_absorbs_hits_down_to_the_floor() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{
        EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
    };
    const LEGATE_ARMOR: u32 = 0x0010_0001;
    const TOUGHNESS: u32 = 0x0003_1DB9;
    let (mut world, aggressor, target) = damage_fixture(50.0, Some(20.0), false);
    world.register::<Perks>();
    world.register::<Inventory>();
    world.register::<EquipmentSlots>();
    world.insert_resource(DamageThresholdRules {
        actor_value: 0x5FA,
        min_damage_mult: 0.2,
        armor_dt: HashMap::from([(LEGATE_ARMOR, 15.0)]),
    });
    assert_eq!(apply_damage_threshold(&world, aggressor, target, 20.0), 20.0, "no armor");

    let mut inventory = Inventory::new();
    inventory.push(ItemStack::new(LEGATE_ARMOR, 1));
    world.insert(target, inventory);
    let mut slots = EquipmentSlots::new();
    slots.equip(0x4, InventoryIndex(0));
    world.insert(target, slots);
    assert_eq!(apply_damage_threshold(&world, aggressor, target, 20.0), 5.0, "20 − DT 15");

    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    index.perks.insert(
        TOUGHNESS,
        PerkRecord {
            form_id: TOUGHNESS,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: 56,
                    function: 2,
                    tab_count: 3,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(3.0),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        },
    );
    byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);
    let mut perks = Perks::default();
    perks.set_rank(TOUGHNESS, 1);
    world.insert(target, perks);
    // DT 18 would leave 2; the floor keeps 20 × 0.2 = 4.
    assert_eq!(apply_damage_threshold(&world, aggressor, target, 20.0), 4.0);
    // Where the hit lands: the trace keeps the incoming 20 and applies 4.
    combat_damage_system(&world, 0.0);
    let last = world.resource::<CombatState>().last.clone().unwrap();
    assert_eq!((last.incoming, last.damage), (20.0, 4.0));
}

/// #6440 — Damage Threshold is a per-shot defence: a folded volley of
/// three 10-damage shots at DT 15 (`fMinDamMultiplier` 0.2) is
/// 3 × max(10 − 15, 10 × 0.2) = 6, where applying DT once to the summed 30
/// would leave max(30 − 15, 6) = 15. A lone hit (no `HitShots`) is one shot.
#[test]
fn damage_threshold_applies_once_per_folded_shot() {
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
    const LEGATE_ARMOR: u32 = 0x0010_0001;
    let build = |shots: Option<u32>| {
        let (mut world, _aggressor, target) = damage_fixture(500.0, Some(30.0), false);
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.insert_resource(DamageThresholdRules {
            actor_value: 0x5FA,
            min_damage_mult: 0.2,
            armor_dt: HashMap::from([(LEGATE_ARMOR, 15.0)]),
        });
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(LEGATE_ARMOR, 1));
        world.insert(target, inventory);
        let mut slots = EquipmentSlots::new();
        slots.equip(0x4, InventoryIndex(0));
        world.insert(target, slots);
        if let Some(shots) = shots {
            world.insert(target, byroredux_scripting::HitShots(shots));
        }
        combat_damage_system(&world, 0.0);
        let last = world.resource::<CombatState>().last.clone().unwrap();
        (last.incoming, last.damage)
    };
    let (incoming, damage) = build(Some(3));
    assert_eq!(incoming, 30.0, "the trace keeps the summed incoming damage");
    assert!((damage - 6.0).abs() < 1e-4, "3 shots of 10 at DT 15 land for 6, got {damage}");
    let (_, single) = build(None);
    assert!((single - 15.0).abs() < 1e-4, "one 30-damage shot at DT 15 lands for 15, got {single}");
}

/// VATS-LIMB-002 / -003 - a volley that carries its per-shot part strikes meets Damage Threshold at each shot's
/// own (part-adjusted) damage: a 5-damage body shot and a 25-damage head shot (a x5 part) at DT 15 and
/// `fMinDamMultiplier` 0.2 land for max(5 - 15, 1) + (25 - 15) = 11, where the equal-shot fold of the same 30
/// total would land 2 x max(15 - 15, 3) = 6. A hit without `HitParts` keeps the equal-shot reading.
#[test]
fn damage_threshold_applies_to_each_shot_at_its_own_part_damage() {
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
    use byroredux_scripting::{HitParts, HitShots, PartStrike};
    const LEGATE_ARMOR: u32 = 0x0010_0001;
    let strike = |body_location, damage| PartStrike { body_location: Some(body_location), limb_actor_value: 255, damage };
    let build = |parts: Option<Vec<PartStrike>>| {
        let (mut world, _aggressor, target) = damage_fixture(500.0, Some(30.0), false);
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.register::<HitParts>();
        world.insert_resource(DamageThresholdRules {
            actor_value: 0x5FA,
            min_damage_mult: 0.2,
            armor_dt: HashMap::from([(LEGATE_ARMOR, 15.0)]),
        });
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(LEGATE_ARMOR, 1));
        world.insert(target, inventory);
        let mut slots = EquipmentSlots::new();
        slots.equip(0x4, InventoryIndex(0));
        world.insert(target, slots);
        world.insert(target, HitShots(2));
        if let Some(parts) = parts {
            world.insert(target, HitParts(parts));
        }
        combat_damage_system(&world, 0.0);
        world.resource::<CombatState>().last.clone().unwrap().damage
    };
    let per_part = build(Some(vec![strike(0, 5.0), strike(1, 25.0)]));
    assert!((per_part - 11.0).abs() < 1e-4, "5 -> 1 (floor) and 25 -> 10, got {per_part}");
    let equal_fold = build(None);
    assert!((equal_fold - 6.0).abs() < 1e-4, "the same 30 folded as two equal 15s lands 6, got {equal_fold}");
}

/// VATS-LIMB-008 — a lethal volley records the first strike that reaches the target's health.
#[test]
fn a_killing_volley_records_the_first_lethal_strike() {
    use byroredux_core::character::DismemberRecord;
    use byroredux_scripting::{HitParts, PartStrike};
    let strike = |location, damage| PartStrike { body_location: Some(location), limb_actor_value: 255, damage };
    let run = |health: f32, parts: Option<Vec<PartStrike>>| {
        let (mut world, _aggressor, target) = damage_fixture(health, Some(30.0), false);
        world.register::<DismemberRecord>();
        world.register::<HitParts>();
        world.insert_resource(PendingDeathReconciliations::default());
        world.register::<byroredux_scripting::story_manager::StoryEvent>();
        if let Some(parts) = parts {
            world.insert(target, HitParts(parts));
        }
        combat_damage_system(&world, 0.0);
        let killed = world.has::<Dead>(target);
        let record = world.get::<DismemberRecord>(target).map(|record| *record);
        (killed, record)
    };
    let two = || Some(vec![strike(0, 10.0), strike(1, 20.0)]);
    // 30 damage against 25 health: dead, and the head (the last shot) struck the killing blow.
    let (killed, record) = run(25.0, two());
    assert!(killed);
    assert_eq!(record.and_then(|r| r.killing_blow), Some(1));
    assert_eq!(record.map(|r| r.gone), Some(0), "nothing is recorded gone");
    let (killed, record) = run(8.0, two());
    assert!(killed);
    assert_eq!(record.and_then(|r| r.killing_blow), Some(0));
    // 30 damage against 500 health: alive, no record.
    let (killed, record) = run(500.0, two());
    assert!(!killed && record.is_none());
    // A kill by a hit that names no part leaves no location to report.
    let (killed, record) = run(25.0, None);
    assert!(killed && record.is_none());
}

/// M47.2 — a script `Kill` takes a plain actor through the death path
/// (Dead, the KILL story event, the queued teardown) and puts an
/// essential one into bleedout without touching Health.
#[test]
fn a_scripted_kill_takes_the_death_path_or_bleeds_out() {
    let (mut world, killer, target) = damage_fixture(50.0, None, false);
    world.insert_resource(PendingDeathReconciliations::default());
    world.register::<byroredux_scripting::story_manager::StoryEvent>();
    let essential = world.spawn();
    world.insert(essential, ActorValues::from_pairs([(0x2D4, 50.0)]));
    world.insert(essential, ActorVitals { health: 0x2D4 });
    world.insert(
        essential,
        byroredux_scripting::ActorProtection {
            essential: true,
            ..Default::default()
        },
    );
    world
        .resource_mut::<byroredux_scripting::story_manager::PendingScriptKills>()
        .0
        .extend([(target, Some(killer), false), (essential, None, false)]);

    scripted_kill_system(&world, 0.0);
    assert!(world.get::<Dead>(target).is_some());
    assert_eq!(world.resource::<PendingDeathReconciliations>().queued(), &[target]);
    assert!(world.get::<Dead>(essential).is_none());
    assert!(byroredux_scripting::is_bleeding_out(&world, essential));
    assert_eq!(world.get::<ActorValues>(essential).unwrap().current(0x2D4), 50.0);
    assert!(world
        .resource::<byroredux_scripting::story_manager::PendingScriptKills>()
        .0
        .is_empty());
}

/// M47.2 — `KillSilent` is the same death "without a kill event" (CK
/// *KillSilent - Actor*): Dead and the queued teardown, the victim's own
/// `OnDeath`, but no KILL story event.
#[test]
fn a_silent_scripted_kill_raises_no_kill_story_event() {
    let (mut world, killer, target) = damage_fixture(50.0, None, false);
    world.insert_resource(PendingDeathReconciliations::default());
    world.register::<byroredux_scripting::story_manager::StoryEvent>();
    world.register::<byroredux_scripting::OnDeathEvent>();
    world
        .resource_mut::<byroredux_scripting::story_manager::PendingScriptKills>()
        .0
        .push((target, Some(killer), true));
    scripted_kill_system(&world, 0.0);
    assert!(world.get::<Dead>(target).is_some());
    assert_eq!(world.resource::<PendingDeathReconciliations>().queued(), &[target]);
    assert!(world.get::<byroredux_scripting::story_manager::StoryEvent>(target).is_none());
    assert!(world.get::<byroredux_scripting::OnDeathEvent>(target).is_some());
}

/// M47.2 — a lethal hit on an essential actor leaves it in bleedout, not
/// dead: no `Dead`, no KILL, no kill counted.
#[test]
fn a_lethal_hit_on_an_essential_actor_starts_bleedout() {
    let (mut world, _aggressor, target) = damage_fixture(10.0, Some(25.0), false);
    world.insert(
        target,
        byroredux_scripting::ActorProtection {
            essential: true,
            ..Default::default()
        },
    );
    combat_damage_system(&world, 0.0);
    assert!(world.get::<Dead>(target).is_none());
    assert!(byroredux_scripting::is_bleeding_out(&world, target));
    let state = world.resource::<CombatState>();
    let last = state.last.clone().unwrap();
    assert!(!last.killed);
    assert!(last.outcome.ends_with("; bleedout"), "{}", last.outcome);
    assert_eq!(state.kills, 0);
}

/// #7203 — the five player rule-row installers (spell cast, bow, armor rating, fall, block) follow the profile's
/// row, not the game: an Oblivion profile under a Skyrim index installs Oblivion's rows, a Skyrim profile under an
/// Oblivion index installs Skyrim's bow and clears the four rows Skyrim does not have, and a Fallout profile under
/// an Oblivion index clears every one a previous load left behind.
#[test]
fn the_player_rule_row_installers_follow_the_profile_not_the_game() {
    use byroredux_core::character::{
        ArmorRatingModel, BlockModel, BowModel, CharacterRulesProfile, FallModel, SpellCastModel,
    };
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::EsmIndex;
    let install_all = |world: &mut World, game: GameKind, profile: CharacterRulesProfile| {
        let index = EsmIndex { game, character_rules: profile, ..Default::default() };
        crate::player_cast::install_spell_cast_model(world, &index);
        crate::bow::install_bow_model(world, &index);
        install_armor_rating_model(world, &index);
        install_fall_model(world, &index);
        install_block_model(world, &index);
    };
    let mut world = World::new();
    install_all(&mut world, GameKind::Skyrim, CharacterRulesProfile::OBLIVION);
    assert_eq!(*world.resource::<SpellCastModel>(), SpellCastModel::OBLIVION);
    assert_eq!(*world.resource::<BowModel>(), BowModel::OBLIVION);
    assert_eq!(*world.resource::<ArmorRatingModel>(), ArmorRatingModel::OBLIVION);
    assert_eq!(*world.resource::<FallModel>(), FallModel::OBLIVION);
    assert_eq!(*world.resource::<BlockModel>(), BlockModel::OBLIVION);

    install_all(&mut world, GameKind::Oblivion, CharacterRulesProfile::SKYRIM);
    assert_eq!(*world.resource::<BowModel>(), BowModel::SKYRIM, "Skyrim's bow, under an Oblivion index");
    assert!(world.try_resource::<SpellCastModel>().is_none());
    assert!(world.try_resource::<ArmorRatingModel>().is_none());
    assert!(world.try_resource::<FallModel>().is_none());
    assert_eq!(*world.resource::<BlockModel>(), BlockModel::SKYRIM);

    install_all(&mut world, GameKind::Skyrim, CharacterRulesProfile::OBLIVION);
    install_all(&mut world, GameKind::Oblivion, CharacterRulesProfile::FALLOUT_NEW_VEGAS);
    assert!(world.try_resource::<SpellCastModel>().is_none());
    assert!(world.try_resource::<BowModel>().is_none());
    assert!(world.try_resource::<ArmorRatingModel>().is_none());
    assert!(world.try_resource::<FallModel>().is_none());
    assert!(world.try_resource::<BlockModel>().is_none());
}

/// #6760 -- `install_experience_rules` follows the profile's kill-experience
/// row, not the game: FO3/FNV profiles install the bands (here under a Skyrim
/// game), and a profile without kill experience removes a prior install (here
/// under an FNV game).
#[test]
fn experience_rules_follow_the_profile_not_the_game() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{EsmIndex, GameSetting, SettingValue};
    let mut fnv_profile = EsmIndex {
        game: GameKind::Skyrim,
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    let mut form_id = 0x10;
    let mut author = |index: &mut EsmIndex, name: String, value: f32| {
        index.game_settings.insert(
            form_id,
            GameSetting { form_id, editor_id: name, value: SettingValue::Float(value) },
        );
        form_id += 1;
    };
    for band in ["VeryEasy", "Easy", "Average", "Hard", "VeryHard"] {
        author(&mut fnv_profile, format!("iXPLevelKillNPC{band}"), 5.0);
        author(&mut fnv_profile, format!("iXPLevelKillCreature{band}"), 5.0);
        author(&mut fnv_profile, format!("iXPRewardKillOpponent{band}"), 7.0);
    }
    author(&mut fnv_profile, "iXPDeathRewardHealthThreshold".into(), 40.0);

    let mut world = World::new();
    assert!(install_experience_rules(&mut world, &fnv_profile));
    assert!(world.try_resource::<ExperienceRules>().is_some());

    let mut skyrim_profile = EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: CharacterRulesProfile::SKYRIM,
        ..Default::default()
    };
    skyrim_profile.game_settings = fnv_profile.game_settings.clone();
    assert!(!install_experience_rules(&mut world, &skyrim_profile));
    assert!(world.try_resource::<ExperienceRules>().is_none(), "the prior install is removed");
}

/// M47.2 — Fallout kill experience: a kill the player made (≥ the health
/// share) pays the victim's difficulty band, and a level's worth rolls over.
#[test]
fn a_player_kill_pays_its_band_and_rolls_levels() {
    use byroredux_core::character::{CharacterLevel, LevelingModel};
    let rules = ExperienceRules {
        npc_bands: vec![(0.0, 0.0), (1.0, 10.0), (7.0, 20.0), (10.0, 30.0), (13.0, 50.0)],
        creature_bands: vec![(1.0, 1.0), (3.0, 5.0), (6.0, 10.0), (9.0, 25.0), (12.0, 50.0)],
        health_share: 0.4,
        creature_bases: std::collections::HashSet::from([0xC0]),
    };
    let kill = |victim_level: u16, damage: f32, player_xp: u32| {
        let (mut world, aggressor, target) = damage_fixture(50.0, Some(damage), false);
        world.register::<CharacterLevel>();
        world.insert_resource(crate::systems::PlayerEntity(Some(aggressor)));
        world.insert_resource(rules.clone());
        world.insert_resource(PlayerDamageDealt::default());
        world.insert_resource(CharacterRuleset::new(LevelingModel::FNV));
        world.insert(aggressor, CharacterLevel { level: 1, xp: player_xp });
        world.insert(target, CharacterLevel { level: victim_level, xp: 0 });
        combat_damage_system(&world, 0.0);
        let level = *world.get::<CharacterLevel>(aggressor).unwrap();
        (level.level, level.xp)
    };
    assert_eq!(kill(8, 60.0, 0), (1, 30), "level 8 is the Hard band");
    assert_eq!(kill(20, 60.0, 0), (1, 50), "above the last band pays Very Hard");
    assert_eq!(kill(8, 10.0, 0), (1, 0), "no kill, no experience");
    let to_next = LevelingModel::FNV.xp_to_next(1) as u32;
    assert_eq!(kill(8, 60.0, to_next - 10), (2, 20), "rolls over into level 2");
}

#[test]
fn experience_roll_stops_at_the_fallout_new_vegas_level_cap() {
    use byroredux_core::character::{CharacterLevel, LevelingModel};

    let advance = |level| {
        let mut world = World::new();
        world.register::<CharacterLevel>();
        world.insert_resource(CharacterRuleset::new(LevelingModel::FNV));
        let player = world.spawn();
        world.insert(player, CharacterLevel { level, xp: 0 });
        grant_experience(&world, player, 10_000);
        *world
            .get::<CharacterLevel>(player)
            .expect("level remains present")
    };

    assert_eq!(
        advance(29),
        CharacterLevel {
            level: 30,
            xp: 5_600,
        },
        "level 29 crosses once and stops at the cap, retaining unused XP"
    );
    assert_eq!(
        advance(30),
        CharacterLevel {
            level: 30,
            xp: 10_000,
        },
        "a capped character may accumulate XP but cannot advance beyond 30"
    );
}

/// The rules install only where the load order authors both the
/// `AVDamageThreshold` actor value and `fMinDamMultiplier`.
#[test]
fn damage_threshold_rules_install_only_with_their_records() {
    use byroredux_plugin::esm::records::{AvifRecord, EsmIndex, GameSetting, SettingValue};
    let mut world = World::new();
    let mut index = EsmIndex::default();
    index.actor_values.insert(
        0x5FA,
        AvifRecord {
            form_id: 0x5FA,
            editor_id: "AVDamageThreshold".into(),
            ..Default::default()
        },
    );
    assert!(!install_damage_threshold_rules(&mut world, &index), "no GMST");
    index.game_settings.insert(
        0x10,
        GameSetting {
            form_id: 0x10,
            editor_id: "fMinDamMultiplier".into(),
            value: SettingValue::Float(0.2),
        },
    );
    assert!(install_damage_threshold_rules(&mut world, &index));
    assert_eq!(world.resource::<DamageThresholdRules>().actor_value, 0x5FA);
    assert!(!install_damage_threshold_rules(&mut world, &EsmIndex::default()));
    assert!(world.try_resource::<DamageThresholdRules>().is_none());
}

#[test]
fn equipped_weapon_hit_applies_authored_damage() {
    let (world, _aggressor, target) = damage_fixture(50.0, Some(18.0), false);
    combat_damage_system(&world, 0.0);

    assert_eq!(
        world.get::<ActorValues>(target).unwrap().current(0x2D4),
        32.0
    );
    assert!(world.get::<Dead>(target).is_none());
    let state = world.resource::<CombatState>();
    assert_eq!(state.hits_landed, 1);
    assert_eq!(state.kills, 0);
}

#[test]
fn vats_scales_damage_taken_by_the_player_only_while_active() {
    use crate::components::{VatsMode, VatsState};
    use byroredux_core::character::VatsModel;

    for (model, mode, player_is_target, expected) in [
        (VatsModel::FALLOUT3, VatsMode::TargetSelect, true, 98.0),
        (VatsModel::FALLOUT_NV, VatsMode::Playback, true, 85.0),
        (VatsModel::FALLOUT_NV, VatsMode::None, true, 80.0),
        (VatsModel::FALLOUT_NV, VatsMode::TargetSelect, false, 80.0),
    ] {
        let (mut world, attacker, target) = damage_fixture(100.0, Some(20.0), false);
        world.insert_resource(PlayerEntity(Some(if player_is_target { target } else { attacker })));
        world.insert_resource(VatsState { mode, ..Default::default() });
        world.insert_resource(model);
        combat_damage_system(&world, 0.0);
        assert_eq!(world.get::<ActorValues>(target).unwrap().current(0x2D4), expected);
    }
}

#[test]
fn lethal_hit_marks_dead_and_persists_trace() {
    let (mut world, aggressor, target) = damage_fixture(10.0, Some(18.0), false);
    world.register::<byroredux_scripting::story_manager::StoryEvent>();
    combat_damage_system(&world, 0.0);

    assert!(world.get::<Dead>(target).is_some());
    // #5434 — the combat producer routes through the shared KILL
    // helper: R1 = victim, R2 = the aggressor.
    let kill = world
        .query::<byroredux_scripting::story_manager::StoryEvent>()
        .and_then(|events| events.get(target).copied())
        .expect("a lethal hit raises KILL on the victim");
    assert_eq!(kill.reference_1, target);
    assert_eq!(kill.reference_2, Some(aggressor));
    let state = world.resource::<CombatState>();
    assert_eq!(state.kills, 1);
    let last = state.last.as_ref().unwrap();
    assert_eq!(last.health_before, Some(10.0));
    assert_eq!(last.health_after, Some(-8.0));
    assert!(last.killed);
}

/// #7801 — an NPC's strike takes over the session-wide trace and leaves
/// the player's own swing readable.
#[test]
fn an_npc_hit_does_not_overwrite_the_players_last_swing() {
    let (mut world, player, npc) = damage_fixture(50.0, Some(18.0), false);
    world.insert_resource(PlayerEntity(Some(player)));
    combat_damage_system(&world, 0.0);

    let mut answer = *world.get::<byroredux_scripting::HitEvent>(npc).unwrap();
    answer.aggressor = npc;
    answer.source = npc;
    world.remove::<byroredux_scripting::HitEvent>(npc);
    world.insert(player, ActorValues::from_pairs([(0x2D4, 10.0)]));
    world.insert(player, ActorVitals { health: 0x2D4 });
    world.insert(player, answer);
    combat_damage_system(&world, 0.0);

    let state = world.resource::<CombatState>();
    assert_eq!((state.hits_landed, state.kills), (2, 1));
    assert_eq!(state.last.as_ref().unwrap().target, Some(player));
    assert_eq!((state.player_hits, state.player_kills), (1, 0));
    assert_eq!(state.player_last.as_ref().unwrap().target, Some(npc));
}

#[test]
fn unarmed_hit_uses_explicit_fallback_damage() {
    let (world, _aggressor, target) = damage_fixture(20.0, None, false);
    combat_damage_system(&world, 0.0);
    assert_eq!(
        world.get::<ActorValues>(target).unwrap().current(0x2D4),
        12.0
    );
}

/// Regression for #3092. `attack_damage` bypassed CHARAL entirely —
/// Strength contributed nothing to melee damage on any game. Wire a
/// minimal FO3/FNV-shaped ruleset (`MeleeDamage = STR × 0.5`) and confirm
/// it lands as a bonus ON TOP of the flat weapon/unarmed baseline, per
/// the capture document's "additive bonus" wording — not a replacement.
#[test]
fn attack_damage_adds_the_charal_melee_damage_bonus() {
    use byroredux_core::character::{
        CharacterRuleset, DerivedInput, DerivedStatFormula, LevelingModel,
    };

    const STRENGTH: u32 = 0x05;
    const MELEE_DAMAGE: u32 = 0x2D2;

    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();

    let mut rs = CharacterRuleset::new(LevelingModel::FNV);
    rs.push_derived(
        MELEE_DAMAGE,
        DerivedStatFormula::affine(DerivedInput::actor_value(STRENGTH), 0.5, 0.0),
    );
    world.insert_resource(rs);
    world.insert_resource(MeleeDamageConfig {
        melee_damage_avif: MELEE_DAMAGE,
    });

    let aggressor = world.spawn();
    world.insert(
        aggressor,
        EquippedWeapon {
            inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
            base_form_id: 0x1CB64,
            damage: 18.0,
            reach: 0.0,
            speed: 0.0,
        },
    );
    world.insert(aggressor, ActorValues::from_pairs([(STRENGTH, 10.0)]));

    // 18.0 weapon damage + (10.0 STR × 0.5) = 23.0, not 18.0.
    assert_eq!(attack_damage(&world, aggressor), 23.0);
}

/// GAME-2 — GECK *Weapon Damage Formula*: `MeleeDamageActorValue` is a term of Melee Damage only.
/// A gun (Gun Damage) and a hand-to-hand weapon (Unarmed Damage, which takes the Unarmed actor
/// value instead) get no Strength bonus; a melee weapon still does. A VATS pistol volley used to
/// add Strength x 0.5 to every shot.
#[test]
fn the_melee_damage_bonus_is_for_melee_weapons_only() {
    use byroredux_core::character::{DerivedInput, DerivedStatFormula, LevelingModel};
    use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemKind, ItemRecord};
    const STRENGTH: u32 = 0x2C2;
    const MELEE_DAMAGE: u32 = 0x2CA;
    const PISTOL: u32 = 0xB1;
    const MACHETE: u32 = 0xB2;
    const KNUCKLES: u32 = 0xB3;
    let mut index = EsmIndex::default();
    for (form_id, anim_type) in [(PISTOL, 3u8), (MACHETE, 1), (KNUCKLES, 0)] {
        let mut kind = ItemKind::weapon_stub(18, 0);
        if let ItemKind::Weapon { anim_type: slot, .. } = &mut kind {
            *slot = anim_type;
        }
        index.items.insert(form_id, ItemRecord { form_id, common: CommonItemFields::default(), kind });
    }
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();
    world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
    let mut rs = CharacterRuleset::new(LevelingModel::FNV);
    rs.push_derived(MELEE_DAMAGE, DerivedStatFormula::affine(DerivedInput::actor_value(STRENGTH), 0.5, 0.0));
    world.insert_resource(rs);
    world.insert_resource(MeleeDamageConfig { melee_damage_avif: MELEE_DAMAGE });
    let attack = |world: &mut World, weapon: u32| {
        let actor = world.spawn();
        world.insert(actor, ActorValues::from_pairs([(STRENGTH, 10.0)]));
        world.insert(
            actor,
            EquippedWeapon {
                inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
                base_form_id: weapon,
                damage: 18.0,
                reach: 0.0,
                speed: 0.0,
            },
        );
        attack_damage(world, actor)
    };
    assert_eq!(attack(&mut world, PISTOL), 18.0, "a gun: no Melee Damage term");
    assert_eq!(attack(&mut world, KNUCKLES), 18.0, "hand to hand takes the Unarmed actor value, not this one");
    assert_eq!(attack(&mut world, MACHETE), 23.0, "a melee weapon: 18 + 10 STR x 0.5");
}

/// Regression for #3762. A `CREA` actor with an authored
/// `DATA.Damage` and no weapon must attack for that damage, not the
/// flat `UNARMED_DAMAGE` baseline.
///
/// #3390 gave creatures SPECIAL + Health, which made them melee
/// participants; nothing read the one number defining their attack, so
/// all 692 FNV / 186 FO3 weaponless damage-authoring creatures hit for
/// 8 — a Deathclaw's authored 125 included, a 15.6x shortfall.
#[test]
fn creature_attack_damage_beats_the_unarmed_baseline() {
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();
    world.register::<CreatureAttack>();

    let deathclaw = world.spawn();
    world.insert(deathclaw, CreatureAttack { damage: 125.0 });

    assert_eq!(attack_damage(&world, deathclaw), 125.0);
    assert_ne!(attack_damage(&world, deathclaw), UNARMED_DAMAGE);
}

/// An actor with no `CreatureAttack` keeps the pre-#3762 baseline
/// exactly — the new arm fills a gap, it does not move the floor.
#[test]
fn actors_without_a_creature_attack_keep_the_unarmed_baseline() {
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();
    world.register::<CreatureAttack>();

    let human = world.spawn();
    assert_eq!(attack_damage(&world, human), UNARMED_DAMAGE);
}

/// An equipped weapon is the more specific statement about what the
/// actor is swinging, so it still wins — and still takes the CHARAL
/// bonus, which a natural attack does not (a creature's authored damage
/// is its whole attack, not a weapon base to modify).
#[test]
fn an_equipped_weapon_still_outranks_a_natural_attack() {
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();
    world.register::<CreatureAttack>();

    let actor = world.spawn();
    world.insert(actor, CreatureAttack { damage: 125.0 });
    world.insert(
        actor,
        EquippedWeapon {
            inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
            base_form_id: 0x1CB64,
            damage: 18.0,
            reach: 0.0,
            speed: 0.0,
        },
    );

    // No MeleeDamageConfig resource here, so the CHARAL bonus is 0.0.
    assert_eq!(attack_damage(&world, actor), 18.0);
}

/// A non-finite or non-positive authored damage must not reach the
/// damage pipeline. The spawn stamp already drops those, so this pins
/// the second gate rather than a reachable state — cheap, and it keeps
/// a future non-ESM producer of this component honest.
#[test]
fn a_degenerate_creature_attack_falls_back_to_the_baseline() {
    for damage in [0.0, -5.0, f32::NAN, f32::INFINITY] {
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();
        world.register::<CreatureAttack>();
        let actor = world.spawn();
        world.insert(actor, CreatureAttack { damage });
        assert_eq!(
            attack_damage(&world, actor),
            UNARMED_DAMAGE,
            "damage {damage} must not reach the pipeline"
        );
    }
}

/// Companion to the above: no `MeleeDamageConfig` resource at all (FO4,
/// TES, or simply not yet loaded) must fall back to the exact pre-#3092
/// flat baseline, not panic or silently zero the weapon's own damage.
#[test]
fn attack_damage_falls_back_to_flat_baseline_without_a_melee_damage_config() {
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();
    let aggressor = world.spawn();
    world.insert(
        aggressor,
        EquippedWeapon {
            inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
            base_form_id: 0x1CB64,
            damage: 18.0,
            reach: 0.0,
            speed: 0.0,
        },
    );
    assert_eq!(attack_damage(&world, aggressor), 18.0);

    let unarmed = world.spawn();
    assert_eq!(attack_damage(&world, unarmed), UNARMED_DAMAGE);
}

/// Regression for #3092's gating. The capture document is explicit that
/// Melee Damage is a bonus to *Melee Weapon* damage and that "Unarmed
/// has its own stat" — a fully-wired CHARAL bonus must still NOT apply
/// to a swing with no equipped weapon, even when the aggressor's own
/// Strength would make it nonzero if it did.
#[test]
fn attack_damage_does_not_apply_the_melee_bonus_to_unarmed_swings() {
    use byroredux_core::character::{
        CharacterRuleset, DerivedInput, DerivedStatFormula, LevelingModel,
    };

    const STRENGTH: u32 = 0x05;
    const MELEE_DAMAGE: u32 = 0x2D2;

    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();

    let mut rs = CharacterRuleset::new(LevelingModel::FNV);
    rs.push_derived(
        MELEE_DAMAGE,
        DerivedStatFormula::affine(DerivedInput::actor_value(STRENGTH), 0.5, 0.0),
    );
    world.insert_resource(rs);
    world.insert_resource(MeleeDamageConfig {
        melee_damage_avif: MELEE_DAMAGE,
    });

    let unarmed = world.spawn();
    world.insert(unarmed, ActorValues::from_pairs([(STRENGTH, 10.0)]));

    assert_eq!(
        attack_damage(&world, unarmed),
        UNARMED_DAMAGE,
        "no equipped weapon means no Melee Damage bonus, regardless of Strength"
    );
}

/// VATS-LIMB-011 - a crippled arm reduces a melee swing's damage by `MeleeArmConditionPenalty`; healthy arms,
/// a gun and a load order without limb effects leave it alone, and the handedness of the weapon decides which
/// arm counts.
#[test]
fn a_crippled_arm_reduces_the_melee_swing() {
    use byroredux_core::character::LimbEffectModel;
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemKind, ItemRecord};

    const LEFT_ARM: u32 = 0x5D7;
    const RIGHT_ARM: u32 = 0x5D8;
    const ONE_HANDED_MELEE: u32 = 0xA1;
    const TWO_HANDED_MELEE: u32 = 0xA2;
    const PISTOL: u32 = 0xA3;
    const POWER_FIST: u32 = 0xA4;

    let mut index = EsmIndex::default();
    for (form_id, anim_type) in [(ONE_HANDED_MELEE, 1u8), (TWO_HANDED_MELEE, 2), (PISTOL, 3), (POWER_FIST, 0)] {
        let mut kind = ItemKind::weapon_stub(30, 0);
        if let ItemKind::Weapon { anim_type: slot, .. } = &mut kind {
            *slot = anim_type;
        }
        index.items.insert(form_id, ItemRecord { form_id, common: CommonItemFields::default(), kind });
    }
    let mut world = World::new();
    world.register::<ActorValues>();
    world.register::<EquippedWeapon>();
    world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
    let swing = |world: &mut World, weapon: u32, left: f32, right: f32| {
        let actor = world.spawn();
        world.insert(actor, ActorValues::from_pairs([(LEFT_ARM, left), (RIGHT_ARM, right)]));
        world.insert(
            actor,
            EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: weapon, damage: 30.0, reach: 100.0, speed: 1.0 },
        );
        attack_damage(world, actor)
    };

    // No limb effects in the load order: the swing is the weapon's damage.
    assert_eq!(swing(&mut world, ONE_HANDED_MELEE, 100.0, 0.0), 30.0);
    world.insert_resource(crate::limbs::LimbEffects::for_tests(LimbEffectModel::FALLOUT, LEFT_ARM, RIGHT_ARM));
    assert_eq!(swing(&mut world, ONE_HANDED_MELEE, 100.0, 100.0), 30.0, "healthy arms");
    // The right arm: 30 * (0.2 - 1) / 2 = -12.
    assert!((swing(&mut world, ONE_HANDED_MELEE, 100.0, 0.0) - 18.0).abs() < 1e-4);
    assert_eq!(swing(&mut world, ONE_HANDED_MELEE, 0.0, 100.0), 30.0, "a one-handed weapon ignores the left arm");
    // Two-handed: one crippled arm is half the penalty, whichever arm it is.
    assert!((swing(&mut world, TWO_HANDED_MELEE, 0.0, 100.0) - 24.0).abs() < 1e-4);
    assert!((swing(&mut world, TWO_HANDED_MELEE, 100.0, 0.0) - 24.0).abs() < 1e-4);
    assert!((swing(&mut world, TWO_HANDED_MELEE, 0.0, 0.0) - 18.0).abs() < 1e-4);
    // Hand to hand counts both arms (#6943).
    assert_eq!(swing(&mut world, POWER_FIST, 100.0, 100.0), 30.0);
    assert!((swing(&mut world, POWER_FIST, 0.0, 100.0) - 24.0).abs() < 1e-4);
    assert!((swing(&mut world, POWER_FIST, 100.0, 0.0) - 24.0).abs() < 1e-4);
    assert!((swing(&mut world, POWER_FIST, 0.0, 0.0) - 18.0).abs() < 1e-4);
    // A gun is not a melee swing.
    assert_eq!(swing(&mut world, PISTOL, 0.0, 0.0), 30.0);
}

/// Regression for #2980. The producer resolved `damage` and the consumer
/// threw it away, calling `attack_damage` a second time — two derivations
/// of one number, indistinguishable while both ran same-frame against an
/// unchanged `EquippedWeapon`. Pin the event as the single source: an
/// aggressor with no `EquippedWeapon` at all (what a scripted producer
/// looks like) must still land the damage the event carries, not the
/// `UNARMED_DAMAGE` baseline a recompute would return.
#[test]
fn consumer_applies_the_producers_damage_rather_than_recomputing_it() {
    let (world, aggressor, target) = damage_fixture(100.0, None, false);
    assert_eq!(
        attack_damage(&world, aggressor),
        UNARMED_DAMAGE,
        "fixture precondition: a recompute would return the unarmed baseline"
    );
    if let Some(mut events) = world.query_mut::<byroredux_scripting::HitEvent>() {
        events.get_mut(target).unwrap().damage = 25.0;
    }

    combat_damage_system(&world, 0.0);

    assert_eq!(
        world.get::<ActorValues>(target).unwrap().current(0x2D4),
        75.0,
        "the consumer must apply HitEvent::damage, not re-derive it"
    );
    assert_eq!(
        world
            .resource::<CombatState>()
            .last
            .as_ref()
            .unwrap()
            .damage,
        25.0
    );
}

/// Companion: the live producer is what fills that field, so the
/// end-to-end value must still be the weapon's own authored damage plus
/// any CHARAL bonus — `attack_damage` moved, it did not disappear.
#[test]
fn producer_snapshots_attack_damage_onto_the_event() {
    let (world, aggressor, target) = damage_fixture(100.0, Some(18.0), false);
    let event = *world.get::<byroredux_scripting::HitEvent>(target).unwrap();
    assert_eq!(event.damage, attack_damage(&world, aggressor));
    assert_eq!(event.damage, 18.0);
}

/// Regression for #2976. `HitEvent::blocked` was hardcoded `false` at the
/// sole producer, so this arm of `combat_damage_system` was unreachable
/// from any live path. A blocked hit must apply zero damage while still
/// landing (counted, traced, no death check skipped).
#[test]
fn blocked_hit_applies_zero_damage_but_still_lands() {
    let (world, _aggressor, target) = damage_fixture(50.0, Some(18.0), true);
    combat_damage_system(&world, 0.0);

    assert_eq!(
        world.get::<ActorValues>(target).unwrap().current(0x2D4),
        50.0,
        "a blocked hit must not reduce Health"
    );
    assert!(world.get::<Dead>(target).is_none());
    let state = world.resource::<CombatState>();
    assert_eq!(state.hits_landed, 1, "a blocked hit still counts as a hit");
    assert_eq!(state.kills, 0);
    let last = state.last.as_ref().unwrap();
    assert_eq!(last.damage, 0.0);
    assert_eq!(last.health_before, Some(50.0));
    assert_eq!(last.health_after, Some(50.0));
}

/// M47.2 — a ghost "cannot be harmed by a weapon or spell in any way"
/// (CS / GECK *SetGhost*): the lethal hit lands for nothing.
#[test]
fn a_ghost_takes_no_weapon_damage() {
    let (mut world, _aggressor, target) = damage_fixture(10.0, Some(18.0), false);
    world.register::<byroredux_scripting::ActorControlState>();
    assert!(byroredux_scripting::update_actor_control(&world, target, |state| {
        state.ghost = true
    }));
    combat_damage_system(&world, 0.0);
    assert_eq!(world.get::<ActorValues>(target).unwrap().current(0x2D4), 10.0);
    assert!(world.get::<Dead>(target).is_none());
}

/// LMC-SET-002 — the melee reach baseline is the load order's `fCombatDistance`, else the profile's default for it
/// (New Vegas 128, GECK wiki), and a weapon's authored Reach multiplies it. Starfield's setting is not this reach,
/// so its baseline stays the engine's.
#[test]
fn melee_reach_is_the_load_orders_combat_distance() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::records::{EsmIndex, GameSetting, SettingValue};
    let world_with = |index: EsmIndex| {
        let mut world = World::new();
        world.register::<EquippedWeapon>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        let unarmed = world.spawn();
        let armed = world.spawn();
        world.insert(
            armed,
            EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1234, damage: 10.0, reach: 0.7, speed: 1.0 },
        );
        (world, unarmed, armed)
    };
    let fnv = || EsmIndex { character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS, ..Default::default() };

    let (world, unarmed, armed) = world_with(fnv());
    assert_eq!(attack_reach_bu(&world, unarmed), 128.0, "the profile's default where the load order authors none");
    assert!((attack_reach_bu(&world, armed) - 128.0 * 0.7).abs() < 1e-4);

    let mut retuned = fnv();
    retuned.insert_game_setting(GameSetting { form_id: 0x0000_0456, editor_id: "fCombatDistance".into(), value: SettingValue::Float(200.0) });
    let (world, unarmed, armed) = world_with(retuned);
    assert_eq!(attack_reach_bu(&world, unarmed), 200.0, "a mod's fCombatDistance is the reach");
    assert!((attack_reach_bu(&world, armed) - 200.0 * 0.7).abs() < 1e-4);

    let mut starfield = EsmIndex { character_rules: CharacterRulesProfile::STARFIELD, ..Default::default() };
    starfield.insert_game_setting(GameSetting { form_id: 0x0000_0457, editor_id: "fCombatDistance".into(), value: SettingValue::Float(2.0) });
    let (world, unarmed, _) = world_with(starfield);
    assert_eq!(attack_reach_bu(&world, unarmed), MELEE_REACH_BU, "Starfield's fCombatDistance is not a reach");
}

#[test]
fn unarmed_or_undecoded_weapon_falls_back_to_flat_reach_and_cooldown() {
    let mut world = World::new();
    world.register::<EquippedWeapon>();
    let unarmed = world.spawn();
    assert_eq!(attack_reach_bu(&world, unarmed), MELEE_REACH_BU);
    assert_eq!(
        attack_cooldown_seconds(&world, unarmed),
        MELEE_COOLDOWN_SECONDS
    );

    // A weapon whose game's DNAM layout isn't decoded yet (reach/speed
    // still 0.0 — e.g. Skyrim) gets the same unarmed-style fallback,
    // not a zero-length / zero-cooldown swing.
    let undecoded = world.spawn();
    world.insert(
        undecoded,
        EquippedWeapon {
            inventory_index: InventoryIndex(0),
            base_form_id: 0x1234,
            damage: 10.0,
            reach: 0.0,
            speed: 0.0,
        },
    );
    assert_eq!(attack_reach_bu(&world, undecoded), MELEE_REACH_BU);
    assert_eq!(
        attack_cooldown_seconds(&world, undecoded),
        MELEE_COOLDOWN_SECONDS
    );
}

#[test]
fn authored_reach_and_speed_scale_the_flat_baseline() {
    let mut world = World::new();
    world.register::<EquippedWeapon>();

    // A dagger: short reach (0.7x), fast cadence (1.5x) — shorter
    // cooldown, shorter effective range than a longsword.
    let dagger = world.spawn();
    world.insert(
        dagger,
        EquippedWeapon {
            inventory_index: InventoryIndex(0),
            base_form_id: 0xAAAA,
            damage: 6.0,
            reach: 0.7,
            speed: 1.5,
        },
    );
    // A warhammer: long reach (1.4x), slow cadence (0.5x).
    let warhammer = world.spawn();
    world.insert(
        warhammer,
        EquippedWeapon {
            inventory_index: InventoryIndex(0),
            base_form_id: 0xBBBB,
            damage: 40.0,
            reach: 1.4,
            speed: 0.5,
        },
    );

    let dagger_reach = attack_reach_bu(&world, dagger);
    let hammer_reach = attack_reach_bu(&world, warhammer);
    assert!(
        dagger_reach < hammer_reach,
        "dagger ({dagger_reach}) should reach less than a warhammer ({hammer_reach})"
    );
    assert!((dagger_reach - MELEE_REACH_BU * 0.7).abs() < 1e-6);
    assert!((hammer_reach - MELEE_REACH_BU * 1.4).abs() < 1e-6);

    let dagger_cooldown = attack_cooldown_seconds(&world, dagger);
    let hammer_cooldown = attack_cooldown_seconds(&world, warhammer);
    assert!(
        dagger_cooldown < hammer_cooldown,
        "dagger ({dagger_cooldown}) should swing faster than a warhammer ({hammer_cooldown})"
    );
}

#[test]
fn dead_reconciliation_clears_respawned_equipment_only_for_empty_inventory() {
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
    for looted in [false, true] {
        let (mut world, _, actor) = damage_fixture(10.0, None, false);
        world.insert(actor, Dead);
        let mut slots = EquipmentSlots::new();
        slots.equip_weapon(InventoryIndex(0));
        world.insert(actor, slots);
        world.insert(
            actor,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: 0x1234,
                damage: 12.0,
                reach: 1.0,
                speed: 1.0,
            },
        );
        world.insert(
            actor,
            Inventory {
                items: if looted {
                    vec![]
                } else {
                    vec![ItemStack::new(0x1234, 1)]
                },
            },
        );
        reconcile_dead_actor_runtime_state(&world);
        assert_eq!(world.get::<EquippedWeapon>(actor).is_none(), looted);
        assert_eq!(
            world.get::<EquipmentSlots>(actor).unwrap().weapon.is_none(),
            looted
        );
    }
}

fn running_effect() -> byroredux_scripting::magic_effects::ActiveEffect {
    byroredux_scripting::magic_effects::ActiveEffect {
        source: 0x500,
        mgef: 0x77,
        caster: 0,
        script: 0,
        duration: 0.0,
        indefinite: true,
        elapsed: 3.0,
        started: true,
        ending: false,
        value: None,
        ticks: 0,
        locals: Vec::new(),
        ref_locals: Vec::new(),
        suspended: false,
        effect_index: 0,
    }
}

/// #6288 — a death ends the actor's magic effects (Finish runs at the next effect pass); the
/// save-load sweep over an existing corpse does not touch them, so it cannot run effect
/// scripts during a load.
#[test]
fn a_new_death_ends_the_actors_magic_effects_but_the_load_sweep_does_not() {
    use byroredux_scripting::magic_effects::ActiveMagicEffects;
    let effects_ending = |world: &World, actor| {
        world.get::<ActiveMagicEffects>(actor).unwrap().0.iter().map(|e| e.ending).collect::<Vec<_>>()
    };
    let mut world = World::new();
    world.register::<Dead>();
    let live = world.spawn();
    let corpse = world.spawn();
    for actor in [live, corpse] {
        world.insert(actor, Dead);
        world.insert(actor, ActiveMagicEffects(vec![running_effect(), running_effect()]));
    }
    reconcile_new_death(&world, live);
    assert_eq!(effects_ending(&world, live), [true, true], "an indefinite effect now ends with its host");
    reconcile_dead_actor(&world, corpse);
    assert_eq!(effects_ending(&world, corpse), [false, false], "the load sweep leaves a saved corpse's effects");
}

/// #6289 — a corpse stops head-tracking: `Look`'s `HeadLook` goes with the actor's other
/// per-actor runtime, on both the live and the load path.
#[test]
fn death_removes_a_forced_head_look() {
    use byroredux_scripting::obscript_anim::HeadLook;
    let mut world = World::new();
    world.register::<Dead>();
    world.register::<HeadLook>();
    let actor = world.spawn();
    let target = world.spawn();
    world.insert(actor, Dead);
    world.insert(actor, HeadLook { target, yaw: 0.3, pitch: 0.1, head: None });
    reconcile_dead_actor(&world, actor);
    assert!(world.get::<HeadLook>(actor).is_none());
}

#[test]
fn dead_state_reconciliation_removes_respawned_ai() {
    let mut world = World::new();
    world.register::<Dead>();
    world.register::<FollowBehavior>();
    world.register::<FollowState>();
    world.register::<AmbientPackageRuntime>();
    world.register::<EvaluatePackageRequest>();
    world.register::<AnimationPlayer>();
    let actor = world.spawn();
    world.insert(actor, Dead);
    world.insert(
        actor,
        FollowBehavior {
            target_form_id: Some(0x14),
            follow_distance: Some(64.0),
        },
    );
    world.insert(
        actor,
        FollowState {
            target_entity: Some(0),
        },
    );
    // #3708 — the corpse's ambient-package runtime state. Pre-fix this
    // survived death forever, keeping the actor in
    // `ambient_ai_package_system`'s pass-1 query and paying a real
    // `package_candidates` clone every frame its frozen minute marker
    // disagreed with the current one.
    world.insert(
        actor,
        AmbientPackageRuntime {
            package_candidates: vec![0x1000, 0x2000],
            active_package_form_id: Some(0x1000),
            actor_form_id: 0x14,
            last_evaluated_game_minute: Some(42),
            suspended_package: None,
        },
    );
    world.insert(actor, EvaluatePackageRequest);
    world.insert(actor, AnimationPlayer::new(0));

    assert_eq!(reconcile_dead_actor_runtime_state(&world), 1);
    assert!(world.get::<FollowBehavior>(actor).is_none());
    assert!(world.get::<FollowState>(actor).is_none());
    assert!(
        world.get::<AmbientPackageRuntime>(actor).is_none(),
        "a corpse must not retain its ambient-package runtime — it has \
         no package to select, and keeping it forever costs a \
         package_candidates clone every frame the minute marker \
         disagrees with the current one (#3708)"
    );
    assert!(
        world.get::<EvaluatePackageRequest>(actor).is_none(),
        "a corpse must not retain a pending package re-evaluation request"
    );
    assert!(world.get::<Dead>(actor).is_some());
    assert!(world.get::<AnimationPlayer>(actor).is_none());
}

#[test]
fn restored_corpse_seeds_physics_from_saved_placement_not_stale_globals() {
    use crate::ragdoll::{RagdollActive, RagdollTemplate, RagdollTemplateBody};
    use byroredux_core::ecs::{Children, GlobalTransform, Parent, Transform};
    use byroredux_core::math::{Quat, Vec3};
    use byroredux_physics::{PhysicsWorld, Ragdoll};

    let mut world = World::new();
    world.register::<Dead>();
    world.register::<Transform>();
    world.register::<GlobalTransform>();
    world.register::<Parent>();
    world.register::<Children>();
    world.register::<AnimationTarget>();
    world.register::<RagdollTemplate>();
    world.register::<Ragdoll>();
    world.register::<RagdollActive>();
    world.insert_resource(PhysicsWorld::new());
    world.register::<AnimationPlayer>();
    world.register::<byroredux_core::animation::AnimationStack>();
    let actor = world.spawn();
    let skeleton = world.spawn();
    for owner in [actor, skeleton] {
        let mut player = AnimationPlayer::new(0);
        player.root_entity = Some(skeleton);
        world.insert(owner, player);
        let mut stack = byroredux_core::animation::AnimationStack::new();
        stack.root_entity = Some(skeleton);
        stack.play(0, 0.0);
        world.insert(owner, stack);
    }
    let placement = Transform::new(
        Vec3::new(1200.0, 300.0, -700.0),
        Quat::from_rotation_y(0.7),
        1.5,
    );
    let local = Vec3::new(10.0, 50.0, 0.0);
    world.insert(actor, placement);
    world.insert(actor, Dead);
    world.insert(actor, Children(vec![skeleton]));
    world.insert(
        actor,
        AnimationTarget {
            skeleton_root: skeleton,
            consumed_idle_serial: 0,
        },
    );
    world.insert(skeleton, Parent(actor));
    world.insert(skeleton, Transform::new(local, Quat::IDENTITY, 1.0));
    // A freshly rebuilt hierarchy / just-applied save delta has not
    // reached PostUpdate propagation yet.
    world.insert(actor, GlobalTransform::IDENTITY);
    world.insert(skeleton, GlobalTransform::IDENTITY);
    world.insert(
        skeleton,
        RagdollTemplate {
            bodies: vec![RagdollTemplateBody {
                inertia: None,
                bone: skeleton,
                local_translation: Vec3::ZERO,
                local_rotation: Quat::IDENTITY,
                shape: byroredux_core::ecs::components::CollisionShape::Ball { radius: 5.0 },
                mass: 1.0,
                linear_damping: 0.05,
                angular_damping: 0.05,
                friction: 0.5,
                restitution: 0.0,
                pose_bone_id: None,
            }],
            constraints: vec![],
        },
    );
    assert_eq!(reconcile_dead_actor_runtime_state(&world), 1);
    let handle = world.get::<Ragdoll>(skeleton).unwrap().bodies[0].1;
    for owner in [actor, skeleton] {
        assert!(world.get::<AnimationPlayer>(owner).is_none());
        assert!(world
            .get::<byroredux_core::animation::AnimationStack>(owner)
            .is_none());
    }
    let physics = world.resource::<PhysicsWorld>();
    let (position, rotation) = byroredux_physics::ragdoll::body_pose(&physics, handle).unwrap();
    let expected = placement.translation + placement.rotation * (local * placement.scale);
    assert!(
        (position - expected).length() < 0.001,
        "{position:?} != {expected:?}"
    );
    assert!(rotation.abs_diff_eq(placement.rotation, 0.0001));
}

// ── attack edge is gated on PlayerMode::Character (#3033) ───────────

/// Drive the real input pipeline so the attack edge is produced the
/// way the engine produces it, then run one `combat_input_system` tick.
/// #3709 — spawns a real aggressor entity and installs it as
/// `PlayerEntity`, rather than the pre-split fixture's `PlayerEntity
/// (None)`. `MeleeState` (cooldown/blocking) now lives on that entity,
/// so a fixture with no aggressor could no longer exercise arming at
/// all — there is nowhere to attach the per-combatant state. Returns
/// the aggressor's `EntityId` so callers can read its `MeleeState`.
fn attack_edge_fixture(mode: PlayerMode) -> (World, EntityId) {
    use crate::components::InputState;
    use crate::interaction::{ActionBindings, InjectedKeyHold, InjectedKeyPulse};

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<EquippedWeapon>();
    world.register::<Dead>();
    world.register::<MeleeState>();
    world.insert_resource(CombatState::default());
    world.insert_resource(InputState::default());
    world.insert_resource(ActionBindings::default());
    world.insert_resource(ActionState::default());
    world.insert_resource(InjectedKeyPulse::default());
    world.insert_resource(InjectedKeyHold::default());
    world.insert_resource(mode);
    let aggressor = world.spawn();
    world.insert_resource(PlayerEntity(Some(aggressor)));
    (world, aggressor)
}

fn melee_state_of(world: &World, entity: EntityId) -> MeleeState {
    world
        .query::<MeleeState>()
        .and_then(|q| q.get(entity).copied())
        .unwrap_or_default()
}

fn press_attack(world: &World) {
    use crate::components::InputState;
    use winit::keyboard::KeyCode;

    world
        .resource_mut::<InputState>()
        .keys_held
        .insert(KeyCode::KeyR);
    crate::interaction::refresh_action_state(world);
    assert!(world
        .resource::<ActionState>()
        .was_pressed(InputAction::Attack));
}

fn tap_ready_weapon(world: &World) {
    use crate::components::InputState;
    use winit::keyboard::KeyCode;

    world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyG);
    crate::interaction::refresh_action_state(world);
    assert!(world.resource::<ActionState>().was_pressed(InputAction::ReadyWeapon));
    combat_input_system(world, 1.0 / 60.0);
    world.resource_mut::<InputState>().keys_held.remove(&KeyCode::KeyG);
    crate::interaction::refresh_action_state(world);
}

/// #6942 — the first attack drew the player's weapon and nothing put it away, so `IsWeaponOut`
/// read 1 for the rest of the save. The Ready Weapon key draws the equipped weapon and puts it
/// away again; with nothing equipped, or in fly-cam, it draws nothing, but a drawn weapon is
/// always put away.
#[test]
fn the_ready_weapon_key_draws_and_puts_away_the_equipped_weapon() {
    use byroredux_scripting::obscript_state::is_weapon_out;

    let (mut world, player) = attack_edge_fixture(PlayerMode::Character);
    tap_ready_weapon(&world);
    assert!(!is_weapon_out(&world, player), "nothing equipped, nothing to draw");

    world.insert(
        player,
        EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1234, damage: 10.0, reach: 0.0, speed: 0.0 },
    );
    tap_ready_weapon(&world);
    assert!(is_weapon_out(&world, player), "drawn");
    tap_ready_weapon(&world);
    assert!(!is_weapon_out(&world, player), "put away");

    // Drawn as a swing leaves it (`draw_weapon`); the key puts it away, in fly-cam too.
    world.insert(player, byroredux_scripting::obscript_state::WeaponDrawn);
    *world.resource_mut::<PlayerMode>() = PlayerMode::FlyCam;
    tap_ready_weapon(&world);
    assert!(!is_weapon_out(&world, player), "putting it away is never refused");
    tap_ready_weapon(&world);
    assert!(!is_weapon_out(&world, player), "drawing waits for the character mode");
}

/// Player-archery BOW-DRW-001 (`a_bow_does_not_melee`): with a bow in hand the attack edge arms no swing and no
/// cooldown (the bow system owns the draw and the release), and the same press with a sword swings.
#[test]
fn a_bow_does_not_melee() {
    use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemKind, ItemRecord};
    const WEAPON: u32 = 0x1234;
    let weapon_of = |oblivion_type: u8| {
        let mut kind = ItemKind::weapon_stub(8, 0);
        if let ItemKind::Weapon { oblivion_type: slot, .. } = &mut kind {
            *slot = oblivion_type;
        }
        let mut index = EsmIndex::default();
        index.items.insert(WEAPON, ItemRecord { form_id: WEAPON, common: CommonItemFields::default(), kind });
        index
    };
    for (oblivion_type, swings) in [(5u8, 0u64), (3, 1)] {
        let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
        world.insert_resource(byroredux_core::character::BowModel::OBLIVION);
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(weapon_of(oblivion_type))));
        world.insert(
            aggressor,
            EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: WEAPON, damage: 8.0, reach: 0.0, speed: 0.0 },
        );
        press_attack(&world);
        combat_input_system(&world, 1.0 / 60.0);
        assert_eq!(world.resource::<CombatState>().attacks_started, swings, "weapon type {oblivion_type}");
        assert_eq!(melee_state_of(&world, aggressor).cooldown_remaining > 0.0, swings == 1, "weapon type {oblivion_type}");
    }
}

/// #7337 — a script's `DisablePlayerControls` that selects fighting (CK `abFighting`, "the player's combat
/// controls") stops the swing and the guard: the attack edge arms nothing, a held Block raises no guard, and the
/// same press swings once the script gives the controls back.
#[test]
fn a_script_lock_on_fighting_stops_the_swing_and_the_guard() {
    use crate::components::InputState;
    use winit::keyboard::KeyCode;
    let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
    world.insert_resource(byroredux_scripting::PlayerControlState { fighting_enabled: false, ..Default::default() });
    world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyX);
    press_attack(&world);
    combat_input_system(&world, 1.0 / 60.0);
    assert_eq!(world.resource::<CombatState>().attacks_started, 0, "a locked-out press is no swing");
    assert!(!melee_state_of(&world, aggressor).blocking, "a locked-out player holds no guard");

    world.resource_mut::<byroredux_scripting::PlayerControlState>().fighting_enabled = true;
    world.resource_mut::<InputState>().keys_held.clear();
    crate::interaction::refresh_action_state(&world);
    world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyX);
    press_attack(&world);
    combat_input_system(&world, 1.0 / 60.0);
    assert_eq!(world.resource::<CombatState>().attacks_started, 1, "the controls are back");
    assert!(melee_state_of(&world, aggressor).blocking);
}

#[test]
fn fly_cam_attack_press_does_not_burn_the_edge_or_arm_the_cooldown() {
    // #3033 — pre-fix the `CombatState` mutation ran *before* the
    // `PlayerMode::Character` gate, so a fly-cam press inflated
    // `attacks_started` and armed a cooldown the player never incurred,
    // corrupting the telemetry `combat.status` reports.
    let (world, aggressor) = attack_edge_fixture(PlayerMode::FlyCam);
    press_attack(&world);

    combat_input_system(&world, 1.0 / 60.0);

    let state = world.resource::<CombatState>();
    assert_eq!(
        state.attacks_started, 0,
        "a fly-cam press is not a swing and must not move the counter"
    );
    assert_eq!(
        melee_state_of(&world, aggressor).cooldown_remaining,
        0.0,
        "a fly-cam press must not arm the melee cooldown"
    );
    assert!(
        state.last.is_none(),
        "the mode bail deliberately leaves `last` untouched — it is not a miss"
    );
}

/// #4701 — a `Dead` player's attack edge is refused exactly like a
/// fly-cam press: no swing counted, no cooldown armed, no `HitEvent`.
#[test]
fn dead_player_attack_press_is_not_a_swing() {
    let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
    world.insert(aggressor, Dead);
    press_attack(&world);

    combat_input_system(&world, 1.0 / 60.0);

    let state = world.resource::<CombatState>();
    assert_eq!(state.attacks_started, 0);
    assert!(state.last.is_none());
    drop(state);
    assert_eq!(melee_state_of(&world, aggressor).cooldown_remaining, 0.0);
    assert!(world
        .query::<byroredux_scripting::HitEvent>()
        .is_none_or(|events| events.iter().next().is_none()));
}

#[test]
fn character_mode_attack_press_consumes_the_edge_and_arms_the_cooldown() {
    // Companion to the above: the gate must not have broken the real
    // path. In character mode the same press still counts and arms.
    let (world, aggressor) = attack_edge_fixture(PlayerMode::Character);
    press_attack(&world);

    combat_input_system(&world, 1.0 / 60.0);

    let state = world.resource::<CombatState>();
    assert_eq!(state.attacks_started, 1);
    assert_eq!(
        melee_state_of(&world, aggressor).cooldown_remaining,
        MELEE_COOLDOWN_SECONDS
    );
}

#[test]
fn cooldown_keeps_ticking_down_in_fly_cam() {
    // The decay and the block flag are continuous state, not an edge:
    // entering fly-cam mid-cooldown must not freeze the clock, or the
    // player returns to character mode still locked out.
    let (world, aggressor) = attack_edge_fixture(PlayerMode::Character);
    press_attack(&world);
    combat_input_system(&world, 0.0);
    assert_eq!(
        melee_state_of(&world, aggressor).cooldown_remaining,
        MELEE_COOLDOWN_SECONDS
    );

    *world.resource_mut::<PlayerMode>() = PlayerMode::FlyCam;
    combat_input_system(&world, 0.2);
    let remaining = melee_state_of(&world, aggressor).cooldown_remaining;
    assert!(
        (remaining - (MELEE_COOLDOWN_SECONDS - 0.2)).abs() < 1e-5,
        "cooldown must keep decaying in fly-cam, got {remaining}"
    );
}

/// #3709 (ECS-P2-06) — the actual regression: `MeleeState` is a
/// per-entity `SparseSet` component, not a shared `Resource` field, so
/// two combatants' cooldown/block state cannot collide. There is no
/// NPC melee producer yet (`combat_input_system` only ever arms its
/// `PlayerEntity` aggressor), so this drives the real system for the
/// player and confirms a second, independently-seeded combatant's
/// `MeleeState` is completely untouched by it — the structural
/// guarantee the pre-split resource could never make, since a single
/// `cooldown_remaining` field can only ever represent one combatant.
#[test]
fn two_combatants_have_independent_cooldowns() {
    let (mut world, player) = attack_edge_fixture(PlayerMode::Character);
    let other = world.spawn();
    world.insert(
        other,
        MeleeState {
            cooldown_remaining: 0.2,
            blocking: true,
            ..Default::default()
        },
    );
    press_attack(&world);

    combat_input_system(&world, 1.0 / 60.0);

    assert_eq!(
        melee_state_of(&world, player).cooldown_remaining,
        MELEE_COOLDOWN_SECONDS,
        "the player's cooldown must arm"
    );
    let other_state = melee_state_of(&world, other);
    assert_eq!(
        other_state.cooldown_remaining, 0.2,
        "a second combatant's cooldown must be untouched by the player's swing"
    );
    assert!(
        other_state.blocking,
        "a second combatant's block flag must be untouched by the player's swing"
    );
}

/// #3697 (ECS-P2-01) — `combat_input_system`'s cooldown-arming branch
/// must resolve `attack_cooldown_seconds` (which reads `EquippedWeapon`)
/// *before* opening `CombatState`'s write guard, not from a nested call
/// while the guard is still live — otherwise it records a
/// `CombatState(write) -> EquippedWeapon(read)` edge in the global
/// lock-order graph.
///
/// Establishes the canonical reverse edge (`EquippedWeapon` read, then
/// `CombatState` write — the order every OTHER `CombatState` writer in
/// this file already uses, since none of them read a component while
/// holding the guard) before driving the real system. Pre-fix, this
/// would have closed the cycle and panicked here; post-fix the weapon
/// read and the `CombatState` write never nest.
#[test]
fn combat_input_system_does_not_close_combat_state_equipped_weapon_lock_cycle() {
    if std::env::var_os("BYRO_LOCK_ORDER_CHECK").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }

    let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
    world.insert(
        aggressor,
        EquippedWeapon {
            inventory_index: InventoryIndex(0),
            base_form_id: 0x1CB64,
            damage: 10.0,
            reach: 0.0,
            speed: 1.5,
        },
    );
    press_attack(&world);

    // EquippedWeapon(read) -> CombatState(write): the canonical order.
    {
        let _weapon = world.query::<EquippedWeapon>().unwrap();
        let _state = world.resource_mut::<CombatState>();
    }

    combat_input_system(&world, 1.0 / 60.0);
}

/// A one-entry perk on `entry_point`, multiplying by `factor`.
fn xp_perk(form_id: u32, entry_point: u8, factor: f32) -> byroredux_plugin::esm::records::PerkRecord {
    use byroredux_plugin::esm::records::{PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
    PerkRecord {
        form_id,
        entries: vec![PerkEntry {
            rank: 0,
            priority: 0,
            body: PerkEntryBody::EntryPoint {
                entry_point_index: entry_point,
                function: 3,
                tab_count: 3,
                param_type: 1,
                function_data: PerkFunctionData::Float(factor),
                formatter: Vec::new(),
                extra_flags: Vec::new(),
                details: Default::default(),
            },
            condition_tabs: Vec::new(),
        }],
        ..Default::default()
    }
}

/// A world with a player at level 1 holding `held` perks of `index`, and the grants `grants` queued.
fn xp_world(
    index: &byroredux_plugin::esm::records::EsmIndex,
    held: &[u32],
    intelligence: f32,
    grants: &[(u32, bool)],
) -> (World, EntityId) {
    use byroredux_core::character::Perks;
    use byroredux_plugin::esm::records::AvifRecord;
    const INTELLIGENCE: u32 = 0x2C6;
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<Perks>();
    world.register::<ActorValues>();
    world.register::<CharacterLevel>();
    let mut names = byroredux_plugin::esm::records::EsmIndex::default();
    names.actor_values.insert(INTELLIGENCE, AvifRecord { form_id: INTELLIGENCE, editor_id: "AVIntelligence".into(), ..Default::default() });
    world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&names));
    byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, index);
    crate::combat::install_xp_modifier_rules(&mut world, index);
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    let mut values = ActorValues::default();
    values.set_base(INTELLIGENCE, intelligence);
    world.insert(player, values);
    world.insert(player, CharacterLevel { level: 1, xp: 0 });
    let mut perks = Perks::default();
    for &perk in held {
        perks.set_rank(perk, 1);
    }
    world.insert(player, perks);
    world
        .resource_mut::<byroredux_scripting::story_manager::PendingPlayerXp>()
        .0
        .extend(grants.iter().copied());
    (world, player)
}

/// Fallout 4 *Mod Exp* (22), "all EXP earned by the perk owner" (FO4 CK): a non-direct grant is scaled by each held
/// perk's entry on top of the Intelligence factor and rounded once, and `abDirect` "will bypass any XP modifiers
/// applied to the player" (CK *RewardPlayerXP*), perks included. The perk rows are `Fallout4.esm`'s: Well Rested
/// ×1.1 and Quiet Reflection ×1.05 (`WellRestedXPBonus`, `QuietReflectionXPBonus`).
#[test]
fn a_scripted_grant_takes_the_players_fallout4_mod_exp_perks() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{EsmIndex, GameSetting, SettingValue};
    const WELL_RESTED: u32 = 0x5C526;
    const QUIET_REFLECTION: u32 = 0x1C4028;
    const SQUIRREL_STEW_PERK: u32 = 0x21188D;
    let mut index = EsmIndex { game: GameKind::Fallout4, character_rules: CharacterRulesProfile::FALLOUT4, ..Default::default() };
    for perk in [xp_perk(WELL_RESTED, 22, 1.1), xp_perk(QUIET_REFLECTION, 22, 1.05), xp_perk(SQUIRREL_STEW_PERK, 22, 1.02)] {
        index.perks.insert(perk.form_id, perk);
    }
    let xp = |index: &EsmIndex, held: &[u32], intelligence: f32, grants: &[(u32, bool)]| {
        let (world, player) = xp_world(index, held, intelligence, grants);
        crate::combat::scripted_experience_system(&world, 0.0);
        world.get::<CharacterLevel>(player).unwrap().xp
    };

    // No Intelligence rules in this load order: the perks alone. 100 × 1.1 = 110; 200 × 1.1 × 1.05 = 231.
    assert_eq!(xp(&index, &[], 1.0, &[(100, false)]), 100, "no perk, no change");
    assert_eq!(xp(&index, &[WELL_RESTED], 1.0, &[(100, false)]), 110);
    assert_eq!(xp(&index, &[WELL_RESTED, QUIET_REFLECTION], 1.0, &[(200, false)]), 231, "the two multiply");
    assert_eq!(xp(&index, &[WELL_RESTED], 1.0, &[(100, true)]), 100, "a direct grant bypasses the perk");
    // The food perk's ×1.02.
    assert_eq!(xp(&index, &[SQUIRREL_STEW_PERK], 1.0, &[(100, false)]), 102);

    // With fXPModBase 1.0 + fXPModMult 0.03: Intelligence 10 makes 100 → 130, then × 1.1 = 143.
    for (form_id, name, value) in [(0x9101, "fXPModBase", 1.0), (0x9102, "fXPModMult", 0.03)] {
        index.insert_game_setting(GameSetting { form_id, editor_id: name.into(), value: SettingValue::Float(value) });
    }
    assert_eq!(xp(&index, &[], 10.0, &[(100, false)]), 130);
    assert_eq!(xp(&index, &[WELL_RESTED], 10.0, &[(100, false)]), 143, "the factor and the perk compose");
    assert_eq!(xp(&index, &[WELL_RESTED], 10.0, &[(100, true), (100, false)]), 243, "direct 100, then 143");
}

/// FO3 / FNV *Adjust Experience Points* (9) is "run when the player gains any experience" (GECK *Entry Point*), so
/// a script's `RewardXP` takes it too, as a kill's reward does. Swift Learner's shape: ×1.1 at rank 1.
#[test]
fn a_scripted_grant_takes_the_players_fallout_new_vegas_experience_perks() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::EsmIndex;
    const SWIFT_LEARNER: u32 = 0x31DD3;
    let mut index = EsmIndex { game: GameKind::Fallout3NV, character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS, ..Default::default() };
    index.perks.insert(SWIFT_LEARNER, xp_perk(SWIFT_LEARNER, 9, 1.1));
    let (world, player) = xp_world(&index, &[SWIFT_LEARNER], 5.0, &[(100, false)]);
    crate::combat::scripted_experience_system(&world, 0.0);
    assert_eq!(world.get::<CharacterLevel>(player).unwrap().xp, 110);
}

/// PERK-HOOK-014 -- *Modify Attack Speed* divides the swing cooldown.
#[test]
fn an_attack_speed_perk_shortens_the_cooldown() {
    use byroredux_core::character::Perks;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
    const PERK: u32 = 0x0004_0003;
    let (mut world, aggressor, target) = damage_fixture(50.0, Some(20.0), false);
    world.register::<Perks>();
    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    let faster = PerkEntry {
        rank: 0,
        priority: 0,
        body: PerkEntryBody::EntryPoint {
            entry_point_index: fnv::MODIFY_ATTACK_SPEED,
            function: 3,
            tab_count: 1,
            param_type: 1,
            function_data: PerkFunctionData::Float(1.25),
            formatter: Vec::new(),
            extra_flags: Vec::new(),
            details: Default::default(),
        },
        condition_tabs: Vec::new(),
    };
    index.perks.insert(PERK, PerkRecord { form_id: PERK, entries: vec![faster], ..Default::default() });
    install_perk_entry_points(&mut world, &index);
    let mut perks = Perks::default();
    perks.set_rank(PERK, 1);
    world.insert(aggressor, perks);
    assert!((attack_cooldown_seconds(&world, aggressor) - MELEE_COOLDOWN_SECONDS / 1.25).abs() < 1e-6);
    assert_eq!(attack_cooldown_seconds(&world, target), MELEE_COOLDOWN_SECONDS, "no perk");
}

/// #8140 — the directional unarmed moves compose their flag hooks and only select a move the player holds.
#[test]
fn directional_unarmed_special_moves_require_their_flag_hook() {
    use byroredux_core::character::Perks;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
    use byroredux_scripting::perk_entry_points::{install_perk_entry_points, UnarmedSpecialMove};
    let entry = |hook: u8| PerkEntry {
        rank: 0,
        priority: 0,
        body: PerkEntryBody::EntryPoint {
            entry_point_index: hook,
            function: 1,
            tab_count: 1,
            param_type: 1,
            function_data: PerkFunctionData::Float(1.0),
            formatter: Vec::new(),
            extra_flags: Vec::new(),
            details: Default::default(),
        },
        condition_tabs: Vec::new(),
    };
    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    let hooks = [61u8, 62, 64, 65, 66];
    for (n, hook) in hooks.into_iter().enumerate() {
        let id = 0x0009_0000 + n as u32;
        index.perks.insert(id, PerkRecord { form_id: id, entries: vec![entry(hook)], ..Default::default() });
    }
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<Perks>();
    install_perk_entry_points(&mut world, &index);
    let player = world.spawn();
    let target = world.spawn();
    let mut perks = Perks::default();
    for n in 0..hooks.len() as u32 {
        perks.set_rank(0x0009_0000 + n, 1);
    }
    world.insert(player, perks);
    let one = |forward, backward, left, right, counter_ready| AttackDirection {
        counter_ready,
        forward,
        backward,
        left,
        right,
    };
    assert_eq!(unarmed_special_move(&world, player, target, one(true, false, false, false, false)), Some(UnarmedSpecialMove::ForwardPowerAttack));
    assert_eq!(unarmed_special_move(&world, player, target, one(false, true, false, false, false)), Some(UnarmedSpecialMove::BackPowerAttack));
    assert_eq!(unarmed_special_move(&world, player, target, one(false, false, true, false, false)), Some(UnarmedSpecialMove::LeftPowerAttack));
    assert_eq!(unarmed_special_move(&world, player, target, one(false, false, false, true, false)), Some(UnarmedSpecialMove::RightPowerAttack));
    assert_eq!(unarmed_special_move(&world, player, target, one(false, false, false, false, true)), Some(UnarmedSpecialMove::CounterAttack));
    assert_eq!(unarmed_special_move(&world, player, target, one(false, false, false, false, false)), None, "no direction");

    // Without the perks, the same directions are ordinary attacks.
    let bare = world.spawn();
    assert_eq!(unarmed_special_move(&world, bare, target, one(true, true, true, true, true)), None);
}

/// #8140 — a successful block of a melee/unarmed hit opens the Scribe Counter window on the defender; a blocked
/// shot does not, and the window decays out through `MeleeState`.
#[test]
fn a_blocked_melee_hit_opens_the_scribe_counter_window() {
    use byroredux_core::character::BlockModel;
    let (mut world, aggressor, target) = damage_fixture(50.0, None, false);
    world.register::<MeleeState>();
    world.insert(aggressor, ActorVitals { health: 0x2D4 });
    world.insert(target, MeleeState { blocking: true, ..Default::default() });
    world.insert_resource(BlockModel::OBLIVION);
    combat_damage_system(&world, 0.0);
    let state = world.query::<MeleeState>().unwrap().get(target).copied().unwrap();
    assert_eq!(state.counter_window_remaining, COUNTER_WINDOW_SECONDS);
}

/// #8141 — *Has Meltdown* (FNV hook 46): a player kill with an Energy Weapon queues a blast from the DOBJ
/// default explosion (`MinePlasmaExplosion` 150 damage / 192 radius), hitting the player at 20 units for full
/// damage; a non-energy weapon or the missing perk queues nothing.
#[test]
fn energy_weapon_kills_trigger_meltdown_through_hook_46() {
    use byroredux_core::character::{CharacterRulesProfile, Perks};
    use byroredux_core::ecs::components::{ActorValues, GlobalTransform};
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{
        ExplRecord, EsmIndex, ItemKind, ItemRecord, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
    };
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
    use byroredux_scripting::PendingTrapHits;
    const ENERGY: u32 = 0x40;
    const BALLISTIC: u32 = 0x41;
    const MELTDOWN_PERK: u32 = 0x14609A;
    const BLAST: u32 = 0x7078C;
    let run = |energy: bool, perk: bool| {
        let (mut world, aggressor, target) = damage_fixture(10.0, Some(20.0), false);
        world.register::<GlobalTransform>();
        world.register::<Perks>();
        world.insert_resource(PlayerEntity(Some(aggressor)));
        world.insert_resource(PendingTrapHits::default());
        world.insert(aggressor, ActorVitals { health: 0x2D4 });
        world.insert(aggressor, ActorValues::from_pairs([(0x2D4, 100.0)]));
        world.insert(aggressor, GlobalTransform { translation: byroredux_core::math::Vec3::new(20.0, 0.0, 0.0), ..Default::default() });
        world.insert(target, GlobalTransform::default());
        world.get_mut::<EquippedWeapon>(aggressor).unwrap().base_form_id = if energy { ENERGY } else { BALLISTIC };
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            default_meltdown_explosion: Some(BLAST),
            ..Default::default()
        };
        index.items.insert(
            ENERGY,
            ItemRecord { form_id: ENERGY, common: Default::default(), kind: ItemKind::weapon_stub(20, 12).with_weapon_skill(34) },
        );
        index.items.insert(
            BALLISTIC,
            ItemRecord { form_id: BALLISTIC, common: Default::default(), kind: ItemKind::weapon_stub(20, 12).with_weapon_skill(41) },
        );
        index.explosions.insert(BLAST, ExplRecord { form_id: BLAST, damage: 150.0, radius: 192.0, inner_radius: 192.0, ..Default::default() });
        let mut perk_index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        if perk {
            perk_index.perks.insert(
                MELTDOWN_PERK,
                PerkRecord {
                    form_id: MELTDOWN_PERK,
                    entries: vec![PerkEntry {
                        rank: 0,
                        priority: 0,
                        body: PerkEntryBody::EntryPoint {
                            entry_point_index: fnv::HAS_MELTDOWN,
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
        }
        install_perk_entry_points(&mut world, &perk_index);
        let mut perks = Perks::default();
        if perk {
            perks.set_rank(MELTDOWN_PERK, 1);
        }
        world.insert(aggressor, perks);
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        combat_damage_system(&world, 0.0);
        assert!(world.has::<Dead>(target), "the hit kills the target");
        let queued = world.resource::<PendingTrapHits>().0.clone();
        let hits: Vec<_> = queued.iter().map(|hit| (hit.target, hit.damage)).collect();
        (aggressor, hits)
    };
    let (player, hits) = run(true, true);
    assert_eq!(hits, vec![(player, 150.0)], "the player is inside the 192-unit blast");
    assert!(run(true, false).1.is_empty(), "without Meltdown no blast");
    assert!(run(false, true).1.is_empty(), "a ballistic weapon is not Energy Weapons");
}
