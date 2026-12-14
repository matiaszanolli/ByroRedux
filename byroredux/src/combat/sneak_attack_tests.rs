use super::*;
use byroredux_core::ecs::components::{
    Dead, EquippedWeapon,
};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;

use crate::systems::PlayerEntity;
use byroredux_core::ecs::components::{Awareness, GlobalTransform, LightSource, Sneaking};
use byroredux_core::math::{Quat, Vec3};
use byroredux_core::stealth::{StealthKind, StealthRules};

/// A sneaking player 400 BU down −Z from a detector at the origin. `aware`: the detector faces the player
/// and a lamp lights them; otherwise it faces away in the dark.
fn scene(kind: StealthKind, aware: bool) -> (World, EntityId, EntityId) {
    let mut world = World::new();
    world.register::<GlobalTransform>();
    world.register::<Awareness>();
    world.register::<Sneaking>();
    world.register::<LightSource>();
    world.register::<Dead>();
    world.register::<EquippedWeapon>();
    let player = world.spawn();
    world.insert(player, GlobalTransform::new(Vec3::new(0.0, 0.0, -400.0), Quat::IDENTITY, 1.0));
    world.insert(player, Sneaking);
    world.insert_resource(PlayerEntity(Some(player)));
    let target = world.spawn();
    let facing = if aware { Quat::IDENTITY } else { Quat::from_rotation_y(std::f32::consts::PI) };
    world.insert(target, GlobalTransform::new(Vec3::ZERO, facing, 1.0));
    if aware {
        let lamp = world.spawn();
        world.insert(lamp, GlobalTransform::new(Vec3::new(0.0, 0.0, -400.0), Quat::IDENTITY, 1.0));
        world.insert(
            lamp,
            LightSource {
                emitter: byroredux_core::lighting::Emitter::from_legacy_world_units(
                    512.0,
                    [1.0; 3],
                    byroredux_core::lighting::EmitterKind::Point,
                    [0.0; 3],
                    0.0,
                    1.0,
                    byroredux_core::lighting::VisibilityMask::for_legacy_local_light(),
                ),
                ..Default::default()
            },
        );
    }
    // Both masters author ranged ×2 and the unarmed crit ×1; melee ×5 is the executable's.
    world.insert_resource(
        StealthRules::resolve(kind, |name| match name {
            "fCombatDamageBonusSneakingMult" => Some(2.0),
            "fCombatUnarmedCritDamageMult" => Some(1.0),
            _ => None,
        })
        .0,
    );
    world.insert_resource(crate::detection::DetectionConfig { max_distance: 1500.0, exterior_mult: 2.0 });
    (world, player, target)
}

#[test]
fn a_strike_on_an_unaware_detector_is_a_sneak_attack_with_the_games_multiplier() {
    for kind in [StealthKind::Fallout3, StealthKind::FalloutNv] {
        // Unarmed: a critical of the damage × 1, then melee ×5.
        let (world, player, target) = scene(kind, false);
        assert_eq!(sneak_strike(&world, player, target, 10.0), ((10.0 + 10.0) * 5.0, true), "{kind:?} unaware");

        let (world, player, target) = scene(kind, true);
        assert_eq!(sneak_strike(&world, player, target, 10.0), (10.0, false), "{kind:?} aware: neither");

        let (world, player, target) = scene(kind, false);
        world.query_mut::<Sneaking>().unwrap().remove(player);
        assert_eq!(sneak_strike(&world, player, target, 10.0), (10.0, false), "{kind:?} not in the stance");
        assert_eq!(sneak_strike(&world, target, player, 10.0), (10.0, false), "{kind:?} only the player's strikes");
    }
}

/// PRD §7.2 scenario 8 (Oblivion, Skyrim; SNK-ATK-002, -004). Both read the target's stored value toward the
/// player (V12), and the strike carries a one-handed weapon the catalog does not describe: Oblivion's Novice
/// melee ladder (×4), Skyrim's one-handed sword (×2, `SkyrimSE.exe`'s default).
#[test]
fn oblivion_and_skyrim_strikes_read_the_stored_value_and_take_their_multipliers() {
    use byroredux_core::ecs::components::InventoryIndex;
    for (kind, expected) in [(StealthKind::Oblivion, 40.0), (StealthKind::Skyrim, 20.0)] {
        let strike = |stored: f32, fighting: bool| {
            let (mut world, player, target) = scene(kind, false);
            world.insert_resource(StealthRules::resolve(kind, |_| None).0);
            let weapon = EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1234, damage: 10.0, reach: 0.0, speed: 0.0 };
            world.insert(player, weapon);
            world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: stored, ..Default::default() }, ..Default::default() });
            if fighting {
                world.register::<byroredux_scripting::AiCombatState>();
                world.insert(target, byroredux_scripting::AiCombatState { target: player, attack_cooldown_remaining: 0.0 });
            }
            sneak_strike(&world, player, target, 10.0)
        };
        assert_eq!(strike(-5.0, false), (expected, true), "{kind:?}: stored value at most 0");
        assert_eq!(strike(3.0, false), (10.0, false), "{kind:?}: stored value above 0");
    }
    let oblivion = |stored, fighting| {
        let (mut world, player, target) = scene(StealthKind::Oblivion, false);
        world.insert_resource(StealthRules::resolve(StealthKind::Oblivion, |_| None).0);
        world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: stored, ..Default::default() }, ..Default::default() });
        if fighting {
            world.register::<byroredux_scripting::AiCombatState>();
            world.insert(target, byroredux_scripting::AiCombatState { target: player, attack_cooldown_remaining: 0.0 });
        }
        sneak_strike(&world, player, target, 10.0).1
    };
    assert!(!oblivion(-30.0, true), "fighting the player: above iAICombatMinDetection (-50) is aware");
    assert!(oblivion(-60.0, true));
}

#[test]
fn oblivion_sneak_attack_reads_the_players_installed_skill() {
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
    let (mut world, player, target) = scene(StealthKind::Oblivion, false);
    let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    let sneak = index.actor_value_form_id("Sneak").unwrap();
    world.insert(player, ActorValues::from_pairs([(sneak, 20.0)]));
    world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: -5.0, ..Default::default() }, ..Default::default() });
    assert_eq!(sneak_strike(&world, player, target, 10.0), (40.0, true));
    world.get_mut::<ActorValues>(player).unwrap().set_base(sneak, 100.0);
    assert_eq!(sneak_strike(&world, player, target, 10.0), (60.0, true));
}

/// Player-archery BOW-DMG-004: a hit from the player's arrow takes the bow's sneak multiplier from the stealth rules
/// (Oblivion: 2 at Sneak 0 to 24, 3 from 25), not the melee ladder's 4 and 6, and not a bow-local copy.
#[test]
fn a_bow_hit_takes_the_bow_sneak_multiplier() {
    use byroredux_core::ecs::components::{ActorValues, EquippedWeapon, InventoryIndex};
    use byroredux_plugin::esm::records::{common::CommonItemFields, ItemKind, ItemRecord};
    use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
    const BOW: u32 = 0x25231;
    let (mut world, player, target) = scene(StealthKind::Oblivion, false);
    let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
    let mut kind = ItemKind::weapon_stub(8, 0);
    if let ItemKind::Weapon { oblivion_type, .. } = &mut kind {
        *oblivion_type = 5;
    }
    index.items.insert(BOW, ItemRecord { form_id: BOW, common: CommonItemFields::default(), kind });
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    crate::inventory::install_catalog(&mut world, &index);
    // `Oblivion.esm`'s authored bow ladder (2 at Novice, 3 above) over the executable's defaults.
    world.insert_resource(
        StealthRules::resolve(StealthKind::Oblivion, |name| match name {
            "fPerkSneakAttackMarksmanNoviceMult" => Some(2.0),
            "fPerkSneakAttackMarksmanApprenticeMult"
            | "fPerkSneakAttackMarksmanJourneymanMult"
            | "fPerkSneakAttackMarksmanExpertMult"
            | "fPerkSneakAttackMarksmanMasterMult" => Some(3.0),
            _ => None,
        })
        .0,
    );
    world.register::<EquippedWeapon>();
    world.insert(player, EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: BOW, damage: 8.0, reach: 0.0, speed: 1.0 });
    let sneak = index.actor_value_form_id("Sneak").unwrap();
    world.insert(player, ActorValues::from_pairs([(sneak, 20.0)]));
    world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: -5.0, ..Default::default() }, ..Default::default() });
    assert_eq!(sneak_strike(&world, player, target, 10.0), (20.0, true), "bow, Novice: x2");
    world.get_mut::<ActorValues>(player).unwrap().set_base(sneak, 30.0);
    assert_eq!(sneak_strike(&world, player, target, 10.0), (30.0, true), "bow, Apprentice: x3");
}
