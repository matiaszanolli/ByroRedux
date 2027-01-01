//! Ammunition case recovery (#8148).
//!
//! Fallout 3 / New Vegas `AMMO.DAT2` names a casing item and a consumed percentage (the chance per shot to
//! create that item in the shooter's inventory; GECK *Ammo*). The player's shot rolls the authored percentage,
//! composed through *Modify Chance for Ammo Item* (entry point 57, with the firing weapon as tab 1), and adds
//! the casing on success. The roll uses the session's `StoryManagerRng` so a seed reproduces the same
//! recoveries. Only the player's shots recover; titles without the field or the hook are unchanged.

use byroredux_core::ecs::{EntityId, World};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::ItemKind;

/// Roll the spent casing for one `player` shot that consumed `ammo` (#8148).
///
/// Does nothing when the load order is not Fallout 3 / New Vegas, the ammo has no casing form or authored
/// percentage, no session RNG is installed, or the composed chance loses the roll. On success adds one casing
/// item through the inventory transfer path (`fragment::add_items`), so `OnItemAdded` and story events fire.
pub(crate) fn recover_spent_casing(world: &World, player: EntityId, ammo: u32) {
    let Some(index) = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return;
    };
    if index.game != GameKind::Fallout3NV {
        return;
    }
    let Some((casing_form, base_percent)) = index.items.get(&ammo).and_then(|item| match &item.kind {
        ItemKind::Ammo { casing_form, casing_chance, .. } => Some((*casing_form, *casing_chance)),
        _ => None,
    }) else {
        return;
    };
    if casing_form == 0 || !base_percent.is_finite() || base_percent <= 0.0 {
        return;
    }
    let chance = byroredux_scripting::perk_entry_points::compose_ammo_case_chance(
        world,
        player,
        base_percent.clamp(0.0, 100.0),
    );
    if !chance.is_finite() || chance <= 0.0 {
        return;
    }
    let roll = {
        let Some(mut rng) = world.try_resource_mut::<byroredux_scripting::story_manager::StoryManagerRng>() else {
            return;
        };
        rng.unit_inclusive() * 100.0
    };
    if chance >= 100.0 || roll < chance {
        byroredux_scripting::fragment::add_items(world, player, casing_form, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::{CharacterRulesProfile, Perks};
    use byroredux_core::ecs::components::{ActorValues, EquipmentSlots, EquippedWeapon, Inventory, InventoryIndex, ItemStack};
    use byroredux_core::ecs::resources::ItemInstancePool;
    use byroredux_core::math::Vec3;
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue, RunOn};
    use byroredux_plugin::esm::records::{
        EsmIndex, ItemRecord, PerkConditionTab, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord, ProjRecord,
    };
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
    use byroredux_scripting::story_manager::StoryManagerRng;

    const WEAPON: u32 = 0x400;
    const AMMO: u32 = 0x100;
    const CASING: u32 = 0x101;
    const CASE_50: u32 = 0x102;
    const CASE_100: u32 = 0x103;
    const CASE_0: u32 = 0x104;
    const HAND_LOADER: u32 = 0x0016581B;
    const VIGILANT_RECYCLER: u32 = 0x00165816;
    const GUNS: u32 = 41;
    const ENERGY_WEAPONS: u32 = 34;

    fn ammo(form_id: u32, casing_form: u32, chance: f32) -> ItemRecord {
        ItemRecord {
            form_id,
            common: CommonItemFields { editor_id: format!("Ammo{form_id:X}"), ..Default::default() },
            kind: ItemKind::Ammo {
                damage: 1.0,
                dt_mult: 1.0,
                spread: 0.0,
                projectile_form: 0,
                casing_form,
                casing_chance: chance,
                health: 0,
                clip_rounds: 1,
                speed: 1.0,
                flags: 0,
            },
        }
    }

    fn fixture(round: u32, skill: u32, owned: &[u32], seed: u64) -> (World, EntityId) {
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.items.insert(AMMO, ammo(AMMO, CASING, 25.0));
        index.items.insert(CASE_50, ammo(CASE_50, CASING, 50.0));
        index.items.insert(CASE_100, ammo(CASE_100, CASING, 100.0));
        index.items.insert(CASE_0, ammo(CASE_0, CASING, 0.0));
        index.items.insert(CASING, ItemRecord {
            form_id: CASING,
            common: CommonItemFields { editor_id: "Ammo9mmCase".into(), ..Default::default() },
            kind: ItemKind::Misc,
        });
        let mut weapon_kind = ItemKind::weapon_stub(10, 12);
        if let ItemKind::Weapon { ammo_form, health, anim_type, projectile_form, skill_actor_value, min_spread, .. } = &mut weapon_kind {
            *ammo_form = round;
            *min_spread = 0.5;
            *health = 80;
            *anim_type = 3;
            *projectile_form = 0x300;
            *skill_actor_value = Some(skill);
        }
        index.items.insert(WEAPON, ItemRecord {
            form_id: WEAPON,
            common: CommonItemFields { editor_id: "WeapTestGun".into(), ..Default::default() },
            kind: weapon_kind,
        });
        index.projectiles.insert(0x300, ProjRecord { form_id: 0x300, muzzle_speed: 100.0, ..Default::default() });
        for perk in [recovery_perk(HAND_LOADER, GUNS), recovery_perk(VIGILANT_RECYCLER, ENERGY_WEAPONS)] {
            index.perks.insert(perk.form_id, perk);
        }
        let index = std::sync::Arc::new(index);
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.register::<EquippedWeapon>();
        world.register::<ActorValues>();
        world.register::<Perks>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(index.clone()));
        world.insert_resource(ItemInstancePool::default());
        world.insert_resource(StoryManagerRng { state: seed });
        world.insert_resource(byroredux_scripting::ScriptGame(index.game));
        install_perk_entry_points(&mut world, &index);
        let player = world.spawn();
        // Slot 0 must stay equipped when the last round's stack is removed.
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(WEAPON, 1));
        world.insert(player, inventory);
        world.insert(player, ActorValues::default());
        let mut perks = Perks::default();
        for &perk in owned {
            perks.set_rank(perk, 1);
        }
        world.insert(player, perks);
        world.insert(
            player,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: WEAPON,
                damage: 10.0,
                reach: 0.0,
                speed: 0.0,
            },
        );
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        (world, player)
    }

    fn recovery_perk(form_id: u32, skill: u32) -> PerkRecord {
        PerkRecord {
            form_id,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: fnv::MODIFY_CHANCE_FOR_AMMO_ITEM,
                    function: 3,
                    tab_count: 2,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(2.0),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: vec![PerkConditionTab {
                    tab: 1,
                    conditions: vec![Condition {
                        function_index: 109, // IsWeaponSkillType
                        param_1: skill,
                        comparator: ComparisonOp::Eq,
                        comparand: ConditionValue::Literal(1.0),
                        run_on: RunOn::Subject,
                        ..Default::default()
                    }],
                }],
            }],
            ..Default::default()
        }
    }

    fn casings(world: &World, player: EntityId) -> u32 {
        world.get::<Inventory>(player).unwrap().count_of(CASING)
    }

    #[test]
    fn amr_recovery_rolls_the_authored_chance_with_the_session_rng() {
        let (world, player) = fixture(CASE_100, GUNS, &[], 0x5EED);
        for _ in 0..1000 {
            recover_spent_casing(&world, player, CASE_100);
        }
        assert_eq!(casings(&world, player), 1000, "100% always returns the casing");
        for _ in 0..50 {
            recover_spent_casing(&world, player, CASE_0);
        }
        assert_eq!(casings(&world, player), 1000, "0% never returns it");

        // The same seed reproduces the same sequence of recoveries.
        let run = |seed| {
            let (world, player) = fixture(CASE_100, GUNS, &[], seed);
            for _ in 0..400 {
                recover_spent_casing(&world, player, CASE_50);
            }
            casings(&world, player)
        };
        assert_eq!(run(0xABCD), run(0xABCD));
        let count = run(0xABCD);
        assert!(count > 100 && count < 300, "50% chance lands near half, got {count}");
    }

    #[test]
    fn amr_firing_a_weapon_recovers_its_casing() {
        let (world, player) = fixture(CASE_100, GUNS, &[], 0x5EED);
        {
            let mut inventory = world.query_mut::<Inventory>().unwrap();
            inventory.get_mut(player).unwrap().push(ItemStack::new(CASE_100, 1));
        }
        assert!(crate::combat::fire_player_gun(
            &world,
            player,
            byroredux_core::math::Vec3::ZERO,
            byroredux_core::math::Vec3::NEG_Z,
        ));
        assert_eq!(casings(&world, player), 1, "a 100% authored chance returns the casing on firing");
        let ammo_left = world.get::<Inventory>(player).unwrap().count_of(CASE_100);
        assert_eq!(ammo_left, 0, "the round was spent");
    }

    #[test]
    fn amr_catalog_consumes_hook_57_at_casing_recovery() {
        use byroredux_core::character::PerkEntryPointDialect::Fallout3NV;
        use byroredux_scripting::perk_entry_points::{hook, HookState};

        let row = hook(Fallout3NV, 57).unwrap();
        assert_eq!(row.subjects, Some(["Weapon"].as_slice()));
        assert_eq!(row.state, HookState::Consumed { site: "byroredux/src/ammo_recovery.rs::recover_spent_casing" });
    }

    #[test]
    fn amr_fired_shots_recover_only_on_winning_rolls_with_matching_weapon_perks() {
        const SEED: u64 = 0x5EED;
        const SHOTS: u32 = 64;
        let fire = |skill, perks: &[u32], chance: f32| {
            let (world, player) = fixture(AMMO, skill, perks, SEED);
            {
                let mut inventory = world.query_mut::<Inventory>().unwrap();
                inventory.get_mut(player).unwrap().push(ItemStack::new(AMMO, SHOTS));
            }
            let mut expected = StoryManagerRng { state: SEED };
            let mut recovered = 0;
            for shot in 1..=SHOTS {
                // Positive Min Spread consumes two draws for aim before the casing roll.
                expected.unit_inclusive();
                expected.unit_inclusive();
                let roll = expected.unit_inclusive() * 100.0;
                recovered += u32::from(roll < chance);
                assert!(crate::combat::fire_player_gun(&world, player, Vec3::ZERO, Vec3::NEG_Z));
                let inventory = world.get::<Inventory>(player).unwrap();
                assert_eq!(inventory.count_of(AMMO), SHOTS - shot, "shot {shot} must spend a round");
                assert_eq!(
                    inventory.count_of(CASING), recovered,
                    "skill {skill}, perks {perks:?}, shot {shot}, roll {roll}"
                );
            }
            casings(&world, player)
        };

        for (skill, matching, other) in [
            (GUNS, HAND_LOADER, VIGILANT_RECYCLER),
            (ENERGY_WEAPONS, VIGILANT_RECYCLER, HAND_LOADER),
        ] {
            let base = fire(skill, &[], 25.0);
            let boosted = fire(skill, &[matching], 50.0);
            assert_eq!(fire(skill, &[other], 25.0), base);
            // The two weapon conditions are mutually exclusive, even when the player owns both perks.
            assert_eq!(fire(skill, &[HAND_LOADER, VIGILANT_RECYCLER], 50.0), boosted);
            assert!(0 < base && base < boosted && boosted < SHOTS, "skill {skill}, base {base}, boosted {boosted}");
        }
    }
}
