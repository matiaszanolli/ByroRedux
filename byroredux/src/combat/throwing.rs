//! Thrown weapons and their effects (#8143).
//!
//! Fallout 3 / New Vegas thrown weapons are the ammo-less `WEAP` records whose `DNAM` animation type is
//! *Grenade Throw* (raw 10: frag/plasma/pulse/stun/incendiary/gas grenades, dynamite, a baseball) or *Thrown*
//! (raw 13: throwing knife, spear and hatchet). The weapon's `DNAM` projectile form names the `PROJ` it throws.
//! The player's attack edge throws one carried copy along the camera's aim; the copy leaves the inventory
//! (through the normal removal path, so `OnObjectRemoved` and unequipping the last copy follow), and the
//! projectile's velocity is the `PROJ` muzzle speed composed through *Modify Throwing Velocity* (FNV hook 59,
//! with the weapon on tab 1 — `HeaveHo` ×1.5, `LooseCannon` ×0.75 for the weapons in `PerkLooseCannonWeapons`).
//!
//! The shot then rides the shared straight-line projectile flight (`systems::projectiles`); its gravity field is
//! not applied because the unit is unspecified. An exploding projectile carries its `PROJ` `EXPL` and fuse, and
//! detonates through the same flight path (its blast radius composes *Adjust Explosion Radius*, hook 72).
//! Limits: no throw animation or arc, no manual aim trajectory preview, no bounce; mine placement (`anim_type`
//! 11/12) is not a throw and still has no player placement path.

use byroredux_core::ecs::components::{EquippedWeapon, Inventory};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_core::math::Vec3;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind};

use crate::components::LoadedCellIndex;

/// Raw FO3 / FNV `DNAM` animation type of the thrown-grenade class (xEdit `wbWeaponAnimTypeEnum`: Grenade Throw).
const GRENADE_THROW_ANIM_TYPE: u8 = 10;
/// Raw FO3 / FNV `DNAM` animation type of a thrown weapon (xEdit `wbWeaponAnimTypeEnum`: Thrown).
const THROWN_ANIM_TYPE: u8 = 13;

/// Whether `weapon` is a Fallout 3 / New Vegas thrown weapon: an ammo-less `WEAP` whose animation type is Grenade
/// Throw or Thrown. Mine weapons (`anim_type` 11/12), launchers and guns take ammunition or another animation
/// type and are not matched.
pub(crate) fn is_thrown_weapon(index: &EsmIndex, weapon: u32) -> bool {
    if index.game != GameKind::Fallout3NV {
        return false;
    }
    matches!(
        index.items.get(&weapon).map(|item| &item.kind),
        Some(ItemKind::Weapon { anim_type, ammo_form, .. })
            if *ammo_form == 0 && matches!(*anim_type, GRENADE_THROW_ANIM_TYPE | THROWN_ANIM_TYPE)
    )
}

/// Throw the player's equipped weapon if it is a thrown weapon (`is_thrown_weapon`). Returns whether the
/// equipped weapon was a thrown weapon's — `false` leaves the attack to the gun and melee paths.
///
/// The projectile's speed is the `PROJ` record's muzzle speed composed through *Modify Throwing Velocity*
/// (hook 59), the thrown copy is spent through `remove_items` (so an emptied stack unequips), and the shot
/// enters [`crate::systems::projectiles::ActiveProjectiles`] with its explosion form and fuse.
pub(crate) fn throw_player_weapon(
    world: &World,
    player: EntityId,
    origin: Vec3,
    direction: Vec3,
) -> bool {
    let Some(weapon) = world.get::<EquippedWeapon>(player).map(|weapon| weapon.base_form_id) else {
        return false;
    };
    let Some(index) = world.try_resource::<LoadedCellIndex>().map(|index| index.0.clone()) else {
        return false;
    };
    if !is_thrown_weapon(&index, weapon) {
        return false;
    }
    let (damage, projectile_form) = match index.items.get(&weapon).map(|item| &item.kind) {
        Some(ItemKind::Weapon { damage, projectile_form, .. }) => (*damage as f32, *projectile_form),
        _ => return false,
    };
    let Some(proj) = index.projectiles.get(&projectile_form) else {
        super::input::record_miss(world, "the thrown weapon names no projectile record");
        return true;
    };
    let base_speed = proj.muzzle_speed;
    if !(base_speed.is_finite() && base_speed > 0.0) {
        super::input::record_miss(world, "the thrown projectile has no speed");
        return true;
    }
    let speed = byroredux_scripting::perk_entry_points::compose_throwing_velocity(world, player, base_speed);
    if !(speed.is_finite() && speed > 0.0) {
        super::input::record_miss(world, "the thrown velocity is not positive");
        return true;
    }
    let carried = world.get::<Inventory>(player).is_some_and(|inventory| inventory.count_of(weapon) > 0);
    if !carried {
        super::input::record_miss(world, "out of thrown weapons");
        return true;
    }
    let Some(shot) = crate::systems::projectiles::thrown_shot(
        world, player, weapon, damage, proj, speed, origin, direction,
    ) else {
        super::input::record_miss(world, "the thrown weapon has no aim direction");
        return true;
    };
    super::input::draw_weapon(world, player);
    let removed = byroredux_scripting::fragment::remove_items(world, player, weapon, 1, None);
    if removed.is_empty() {
        super::input::record_miss(world, "the thrown weapon could not be spent");
        return true;
    }
    if let Some(mut active) = world.try_resource_mut::<crate::systems::projectiles::ActiveProjectiles>() {
        active.0.push(shot);
    }
    log::debug!("player throws {weapon:08X} at {speed:.1} u/s");
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::{CharacterRulesProfile, Perks};
    use byroredux_core::ecs::components::{EquipmentSlots, InventoryIndex, ItemStack};
    use byroredux_core::ecs::resources::ItemInstancePool;
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue, RunOn};
    use byroredux_plugin::esm::records::{
        EsmIndex, ExplRecord, FlstRecord, ItemRecord, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
        ProjRecord,
    };
    use byroredux_scripting::perk_entry_points::install_perk_entry_points;
    use std::sync::Arc;

    const GRENADE: u32 = 0x400;
    const UNLISTED: u32 = 0x401;
    const PROJECTILE: u32 = 0x402;
    const EXPLOSION: u32 = 0x403;
    const LIST: u32 = 0x410;
    const HEAVE_HO_ENTRY: u8 = 59;
    const HEAVE_HO: u32 = 0x500;
    const LOOSE_CANNON: u32 = 0x501;

    fn perk(form_id: u32, function: u8, value: f32, tabs: Vec<byroredux_plugin::esm::records::PerkConditionTab>) -> PerkRecord {
        PerkRecord {
            form_id,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: HEAVE_HO_ENTRY,
                    function,
                    tab_count: 2,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(value),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: tabs,
            }],
            ..Default::default()
        }
    }

    fn grenade(form_id: u32) -> ItemRecord {
        let mut kind = ItemKind::weapon_stub(1, 0);
        if let ItemKind::Weapon { anim_type, projectile_form, ammo_form, .. } = &mut kind {
            *anim_type = GRENADE_THROW_ANIM_TYPE;
            *projectile_form = PROJECTILE;
            *ammo_form = 0;
        }
        ItemRecord {
            form_id,
            common: CommonItemFields { editor_id: format!("Grenade{form_id:X}"), ..Default::default() },
            kind,
        }
    }

    fn fixture(owned: &[(u32, u8)], weapon: u32, count: u32) -> (World, EntityId) {
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.items.insert(GRENADE, grenade(GRENADE));
        index.items.insert(UNLISTED, grenade(UNLISTED));
        index.projectiles.insert(
            PROJECTILE,
            ProjRecord {
                form_id: PROJECTILE,
                editor_id: "GrenadeFragProjectile".into(),
                flags: 0x0006,
                gravity: 1.0,
                muzzle_speed: 1200.0,
                range: 10000.0,
                explosion: EXPLOSION,
                alt_trigger_timer: 2.5,
                ..Default::default()
            },
        );
        index.explosions.insert(
            EXPLOSION,
            ExplRecord { form_id: EXPLOSION, damage: 125.0, radius: 900.0, inner_radius: 900.0, ..Default::default() },
        );
        index.form_lists.insert(
            LIST,
            FlstRecord { form_id: LIST, entries: vec![GRENADE], ..Default::default() },
        );
        let in_list = Condition {
            function_index: 372,
            param_1: LIST,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(1.0),
            run_on: RunOn::Subject,
            ..Default::default()
        };
        let listed_tab = vec![byroredux_plugin::esm::records::PerkConditionTab {
            tab: 1,
            conditions: vec![in_list],
        }];
        index.perks.insert(HEAVE_HO, perk(HEAVE_HO, 3, 1.5, Vec::new()));
        index.perks.insert(LOOSE_CANNON, perk(LOOSE_CANNON, 3, 0.75, listed_tab));
        let index = Arc::new(index);
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.register::<EquippedWeapon>();
        world.register::<Perks>();
        world.register::<byroredux_core::ecs::components::ActorValues>();
        world.insert_resource(LoadedCellIndex::from_arc(index.clone()));
        world.insert_resource(ItemInstancePool::default());
        world.insert_resource(crate::systems::projectiles::ActiveProjectiles::default());
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
        byroredux_scripting::form_lists::install_form_lists(&mut world, &index);
        install_perk_entry_points(&mut world, &index);
        let player = world.spawn();
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(weapon, count));
        world.insert(player, inventory);
        world.insert(player, EquipmentSlots::default());
        let mut perks = Perks::default();
        for &(form, rank) in owned {
            perks.set_rank(form, rank);
        }
        world.insert(player, perks);
        world.insert(
            player,
            EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: weapon, damage: 1.0, reach: 0.0, speed: 0.0 },
        );
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        (world, player)
    }

    #[test]
    fn throwing_spends_one_copy_and_composes_the_throwing_velocity() {
        let (world, player) = fixture(&[(HEAVE_HO, 1)], GRENADE, 2);
        assert!(throw_player_weapon(&world, player, Vec3::ZERO, Vec3::NEG_Z));
        let (speed, weapon_field, explosion, lifetime) = {
            let active = world.resource::<crate::systems::projectiles::ActiveProjectiles>();
            assert_eq!(active.0.len(), 1);
            let shot = &active.0[0];
            (shot.velocity.length(), shot.weapon, shot.explosion, shot.lifetime_left)
        };
        assert!((speed - 1800.0).abs() < 1e-3, "HeaveHo ×1.5 on 1200: {speed}");
        assert_eq!(weapon_field, GRENADE);
        assert_eq!(explosion, EXPLOSION);
        assert_eq!(lifetime, Some(2.5), "the 2.5 s fuse is the flight lifetime");
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(GRENADE), 1, "one copy spent");

        // LooseCannon ×0.75 applies only to a weapon in PerkLooseCannonWeapons.
        let (world, player) = fixture(&[(LOOSE_CANNON, 1)], GRENADE, 1);
        assert!(throw_player_weapon(&world, player, Vec3::ZERO, Vec3::NEG_Z));
        assert!((world.resource::<crate::systems::projectiles::ActiveProjectiles>().0[0].velocity.length() - 900.0).abs() < 1e-3);
        let (world, player) = fixture(&[(LOOSE_CANNON, 1)], UNLISTED, 1);
        assert!(throw_player_weapon(&world, player, Vec3::ZERO, Vec3::NEG_Z));
        assert!((world.resource::<crate::systems::projectiles::ActiveProjectiles>().0[0].velocity.length() - 1200.0).abs() < 1e-3);
        assert!(world.get::<EquippedWeapon>(player).is_none(), "the last thrown copy unequips the weapon");

        let (world, player) = fixture(&[], GRENADE, 1);
        assert!(throw_player_weapon(&world, player, Vec3::ZERO, Vec3::NEG_Z));
        assert!((world.resource::<crate::systems::projectiles::ActiveProjectiles>().0[0].velocity.length() - 1200.0).abs() < 1e-3);
    }
}
