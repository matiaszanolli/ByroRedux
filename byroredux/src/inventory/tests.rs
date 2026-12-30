use super::*;
use byroredux_core::ecs::components::{Children, MeshHandle, Parent};
use byroredux_plugin::esm::reader::GameKind;

/// #4571 — pickup_loot's marker must reach the placement's MESH
/// entities, not just the root: the root never carries a MeshHandle
/// (spawn_placement_root), and both render skips read `PickedUp` on the
/// mesh/skinned entity itself, so a root-only marker never hid anything.
/// The two test asserts the render skips' own docs claimed ("will hide
/// the placement's meshes") were testing the mesh entity directly and
/// could not see the placement-root shape.
#[test]
fn pickup_stamps_the_subtree_meshes_not_just_the_root() {
    let mut world = World::new();
    world.register::<PickedUp>();
    world.register::<MeshHandle>();
    world.register::<Parent>();
    world.register::<Children>();
    // placement root -> mesh child (the cell-loader shape).
    let root = world.spawn();
    let mesh = world.spawn();
    world.insert(mesh, Parent(root));
    crate::helpers::add_child(&mut world, root, mesh);
    world.insert(mesh, MeshHandle(7));

    // Same shape as `pickup_loot`: walk first, then take the marker write
    // (#4983).
    let meshes = crate::npc_spawn::loot_appearance::mesh_entities_under(&world, root);
    if let Some(mut markers) = world.query_mut::<PickedUp>() {
        markers.insert(root, PickedUp);
        for entity in meshes {
            markers.insert(entity, PickedUp);
        }
    }

    let q = world.query::<PickedUp>().unwrap();
    assert!(q.get(root).is_some(), "the root keeps its marker");
    assert!(
        q.get(mesh).is_some(),
        "the mesh descendant must carry the marker too — the render skips \
         read it there (#4571)"
    );
}

/// #4707 — a refused `Consume` leaves exactly one player-visible
/// "Can't use … now" line (and nothing else) behind.
fn assert_one_refusal(world: &World) {
    let lines = crate::notifications::drain(world);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Can't use "), "{lines:?}");
}

fn restoration(
    actor_value: u32,
    magnitude: f32,
) -> byroredux_plugin::consumables::ConditionalRestoration {
    byroredux_plugin::consumables::ConditionalRestoration {
        actor_value,
        magnitude,
        duration: 0,
        conditions: Vec::new(),
        medicine: None,
    }
}

fn restorative_fixture() -> (World, byroredux_core::ecs::EntityId) {
    use byroredux_core::ecs::components::{ActorValues, ActorVitals, Dead};
    let (mut world, player) = fixture();
    world.register::<ActorValues>();
    world.register::<ActorVitals>();
    world.register::<Dead>();
    let mut values = ActorValues::from_pairs([(1000, 100.0)]);
    values.apply_damage(1000, 60.0);
    world.insert(player, values);
    world.insert(player, ActorVitals { health: 1000 });
    world.get_mut::<Inventory>(player).unwrap().items[1].count = 2;
    world
        .resource_mut::<InventoryCatalog>()
        .restorations
        .insert(0x5678, vec![restoration(1000, 25.0)]);
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    (world, player)
}

#[test]
fn timed_consumption_ticks_partial_frames_and_stops_on_death() {
    use byroredux_core::ecs::components::{ActorValues, Dead, TimedRestorations};
    let (mut world, player) = restorative_fixture();
    world
        .resource_mut::<InventoryCatalog>()
        .restorations
        .get_mut(&0x5678)
        .unwrap()[0]
        .duration = 3;
    let action = byroredux_native_ui::InventoryAction::Consume {
        index: 1,
        form_id: 0x5678,
    };
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        40.0
    );
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 1);
    crate::systems::restoration::restoration_system(&world, 0.5);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        52.5
    );
    crate::systems::restoration::restoration_system(&world, 0.0);
    assert_eq!(
        world.get::<TimedRestorations>(player).unwrap().effects[0].remaining,
        2.5
    );
    world.insert(player, Dead);
    crate::systems::restoration::restoration_system(&world, 1.0);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        52.5
    );
    assert!(world
        .get::<TimedRestorations>(player)
        .unwrap()
        .effects
        .is_empty());
    world.remove::<Dead>(player);
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    // Health may reach zero before the structural death marker is stamped.
    world
        .get_mut::<ActorValues>(player)
        .unwrap()
        .apply_damage(1000, 52.5);
    crate::systems::restoration::restoration_system(&world, 1.0);
    assert_eq!(world.get::<ActorValues>(player).unwrap().current(1000), 0.0);
    assert!(world
        .get::<TimedRestorations>(player)
        .unwrap()
        .effects
        .is_empty());
}

#[test]
fn medicine_scaling_uses_live_composed_skill_and_preflights_missing_or_invalid_values() {
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::consumables::MedicineScaling;
    let (mut world, player) = restorative_fixture();
    let scale = Some(MedicineScaling {
        actor_value: 2000,
        base: 1.0,
        multiplier: 2.0,
    });
    world
        .resource_mut::<InventoryCatalog>()
        .restorations
        .get_mut(&0x5678)
        .unwrap()[0]
        .medicine = scale;
    let action = byroredux_native_ui::InventoryAction::Consume {
        index: 1,
        form_id: 0x5678,
    };
    for bad in [None, Some(f32::NAN), Some(f32::INFINITY)] {
        if let Some(value) = bad {
            world
                .get_mut::<ActorValues>(player)
                .unwrap()
                .set_base(2000, value);
        }
        assert_eq!(
            apply_action(&mut world, action),
            MutationResult::Unavailable
        );
        assert_eq!(
            world.get::<ActorValues>(player).unwrap().current(1000),
            40.0
        );
        assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 2);
    }
    let values = world.get_mut::<ActorValues>(player).unwrap();
    values.set_base(2000, 50.0);
    values.set_base(3000, 100.0);
    values.apply_damage(3000, 80.0);
    let mut limb = restoration(3000, 25.0);
    limb.medicine = scale;
    world
        .resource_mut::<InventoryCatalog>()
        .restorations
        .get_mut(&0x5678)
        .unwrap()
        .push(limb);
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        90.0
    );
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(3000),
        70.0
    );
    world
        .get_mut::<ActorValues>(player)
        .unwrap()
        .mod_permanent(2000, 50.0);
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        100.0
    );
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(3000),
        100.0
    );
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 0);
}

/// #8145 — the shipped masters' addictive chems: Jet is admitted with its `UMON` monitor (magnitude
/// 30) and its `WithdrawalJet` `SpellType::Addiction` spell, whose constant modifiers are negative
/// withdrawal penalties, and the `fAddictionUsageMonitorThreshold` GMST (70) is read.
#[test]
#[ignore = "requires installed Fallout 3 and New Vegas masters"]
fn real_masters_admit_addictive_chems_with_their_umon_and_withdrawal_spells() {
    for (path, master) in [
        (byroredux_plugin::esm::test_paths::fo3_esm(), "Fallout3.esm"),
        (byroredux_plugin::esm::test_paths::fnv_esm(), "FalloutNV.esm"),
    ] {
        let index = byroredux_plugin::esm::parse_esm(&std::fs::read(&path).unwrap()).unwrap();
        let jet = index
            .items
            .iter()
            .find(|(_, item)| item.common.editor_id == "Jet")
            .map(|(&id, _)| id)
            .unwrap_or_else(|| panic!("{master} has a Jet ingestible"));
        let mut world = World::new();
        install_catalog(&mut world, &index);
        let catalog = world.resource::<InventoryCatalog>();
        let rule = *catalog
            .addictions
            .get(&jet)
            .unwrap_or_else(|| panic!("{master}: Jet has an addiction rule"));
        assert!(rule.usage_monitor, "{master}: Jet authors UMON");
        assert_eq!(rule.usage_magnitude, 30.0, "{master}: Jet's UMON value");
        assert_eq!(catalog.addiction_usage_threshold, 70.0, "{master}: fAddictionUsageMonitorThreshold");
        assert!(
            catalog.script_effects.contains_key(&jet),
            "{master}: Jet reaches the caster runtime (its UMON monitor included)"
        );
        let spells = byroredux_scripting::SpellCatalog::from_index(&index);
        let withdrawal = spells
            .get(rule.withdrawal)
            .unwrap_or_else(|| panic!("{master}: Jet's withdrawal spell {:08X}", rule.withdrawal));
        assert!(withdrawal.constant, "{master}: an Addiction spell is constant");
        assert!(
            withdrawal.constant_modifiers.iter().any(|modifier| modifier.amount < 0.0),
            "{master}: WithdrawalJet's constant modifiers are negative penalties"
        );
    }
}

#[test]
#[ignore = "requires installed Fallout 3 and New Vegas masters"]
fn real_stimpaks_restore_scaled_health_and_limbs_but_hardcore_only_health() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::{ActorValues, ActorVitals, Dead, TimedRestorations};
    use byroredux_core::ecs::resources::HardcoreMode;
    for (path, master, nv) in [
        (byroredux_plugin::esm::test_paths::fo3_esm(), "Fallout3.esm", false),
        (byroredux_plugin::esm::test_paths::fnv_esm(), "FalloutNV.esm", true),
    ] {
        let index = byroredux_plugin::esm::parse_esm(&std::fs::read(path).unwrap()).unwrap();
        let health = index.health_actor_value_key().unwrap();
        let medicine = index.actor_value_form_id("Medicine").unwrap();
        let derived =
            byroredux_plugin::esm::records::derive_npc_actor_values(&index.npcs[&7], &index);
        let base = ActorValues::from_pairs(derived);
        assert!(
            base.get(medicine).is_some(),
            "player spawn must seed Medicine"
        );
        for name in byroredux_plugin::consumables::BODY_CONDITION_VALUES {
            assert_eq!(
                base.current(index.actor_value_form_id(name).unwrap()),
                100.0,
                "{master} {name}"
            );
        }
        for hardcore in [false, true]
            .into_iter()
            .filter(|&hardcore| nv || !hardcore)
        {
            for perk in [false, true] {
                let (mut world, player) = fixture();
                world.register::<Dead>();
                install_catalog(&mut world, &index);
                world.insert_resource(HardcoreMode { enabled: hardcore });
                let mut values = base.clone();
                values.set_base(health, 1000.0);
                values.apply_damage(health, 960.0);
                values.set_base(medicine, 50.0);
                for name in byroredux_plugin::consumables::BODY_CONDITION_VALUES {
                    values.apply_damage(index.actor_value_form_id(name).unwrap(), 80.0);
                }
                world.insert(player, values);
                world.insert(player, ActorVitals { health });
                world.insert(
                    player,
                    Inventory {
                        items: vec![ItemStack::new(0x15169, 1)],
                    },
                );
                let mut perks = Perks::default();
                if perk {
                    perks.set_rank(0x94ebf, 1);
                }
                world.insert(player, perks);
                assert!(snapshot(&world).unwrap().items[0].consumable);
                assert_eq!(
                    apply_action(
                        &mut world,
                        byroredux_native_ui::InventoryAction::Consume {
                            index: 0,
                            form_id: 0x15169
                        }
                    ),
                    MutationResult::Consumed
                );
                let amount = if perk { 72.0 } else { 60.0 };
                assert_eq!(
                    world.get::<ActorValues>(player).unwrap().current(health),
                    if hardcore { 40.0 } else { 40.0 + amount }
                );
                if hardcore {
                    assert_eq!(
                        world
                            .get::<TimedRestorations>(player)
                            .unwrap()
                            .effects
                            .len(),
                        1
                    );
                    // The dose snapshots Medicine rather than changing as
                    // a skill buff expires partway through the duration.
                    world
                        .get_mut::<ActorValues>(player)
                        .unwrap()
                        .set_base(medicine, 0.0);
                    crate::systems::restoration::restoration_system(&world, 3.0);
                    assert_eq!(
                        world.get::<ActorValues>(player).unwrap().current(health),
                        40.0 + amount * 0.5
                    );
                    crate::systems::restoration::restoration_system(&world, 100.0);
                    assert_eq!(
                        world.get::<ActorValues>(player).unwrap().current(health),
                        40.0 + amount
                    );
                    assert!(world
                        .get::<TimedRestorations>(player)
                        .unwrap()
                        .effects
                        .is_empty());
                }
                for name in byroredux_plugin::consumables::BODY_CONDITION_VALUES {
                    let id = index.actor_value_form_id(name).unwrap();
                    assert_eq!(
                        world.get::<ActorValues>(player).unwrap().current(id),
                        if hardcore { 20.0 } else { 20.0 + amount },
                        "{master} {name}"
                    );
                }
                assert_eq!(world.get::<Inventory>(player).unwrap().items[0].count, 0);
            }
        }
    }
}

#[test]
fn conditional_consumption_observes_perks_at_use_time() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::esm::reader::SubRecord;
    use byroredux_plugin::esm::records::{parse_alch_for_game, AvifRecord, MgefRecord};
    let (mut world, player) = restorative_fixture();
    let mut index = EsmIndex {
        game: GameKind::Skyrim,
        ..Default::default()
    };
    index.actor_values.insert(
        1000,
        AvifRecord {
            form_id: 1000,
            editor_id: "AVHealth".into(),
            ..Default::default()
        },
    );
    index.magic_effects.insert(
        20,
        MgefRecord {
            instant_restoration_av: Some(24),
            ..Default::default()
        },
    );
    let mut subs = vec![SubRecord {
        sub_type: *b"ENIT",
        data: vec![0; 20],
    }];
    for (magnitude, comparand) in [(10f32, 0f32), (30.0, 1.0)] {
        let mut condition = vec![0; 32];
        condition[4..8].copy_from_slice(&comparand.to_le_bytes());
        condition[8..10].copy_from_slice(&448u16.to_le_bytes());
        condition[12..16].copy_from_slice(&77u32.to_le_bytes());
        condition[20..24].copy_from_slice(&1u32.to_le_bytes()); // target is consumer
        subs.extend([
            SubRecord {
                sub_type: *b"EFID",
                data: 20u32.to_le_bytes().to_vec(),
            },
            SubRecord {
                sub_type: *b"EFIT",
                data: [magnitude.to_le_bytes(), [0; 4], [0; 4]].concat(),
            },
            SubRecord {
                sub_type: *b"CTDA",
                data: condition,
            },
        ]);
    }
    index.items.insert(
        0x5678,
        parse_alch_for_game(0x5678, &subs, index.game, &None),
    );
    install_catalog(&mut world, &index);
    let action = byroredux_native_ui::InventoryAction::Consume {
        index: 1,
        form_id: 0x5678,
    };
    assert!(
        snapshot(&world)
            .unwrap()
            .items
            .iter()
            .find(|i| i.index == 1)
            .unwrap()
            .consumable
    );
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        50.0
    );
    let mut perks = Perks::default();
    perks.set_rank(77, 1);
    world.insert(player, perks);
    // Same catalog; runtime ownership selects the other branch.
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        80.0
    );
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 0);
    assert_eq!(crate::notifications::drain(&world).len(), 2);

    // All-false conditions leave both inventory and health unchanged.
    world.get_mut::<Inventory>(player).unwrap().items[1].count = 1;
    world
        .resource_mut::<InventoryCatalog>()
        .restorations
        .get_mut(&0x5678)
        .unwrap()
        .truncate(1);
    assert_eq!(
        apply_action(&mut world, action),
        MutationResult::Unavailable
    );
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        80.0
    );
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 1);
    assert_one_refusal(&world);
}

#[test]
fn consuming_restores_damage_decrements_once_and_keeps_equipment_indices() {
    use byroredux_core::ecs::components::ActorValues;
    let (mut world, player) = restorative_fixture();
    world
        .get_mut::<EquipmentSlots>(player)
        .unwrap()
        .equip_weapon(InventoryIndex(2));
    assert!(
        snapshot(&world)
            .unwrap()
            .items
            .iter()
            .find(|i| i.index == 1)
            .unwrap()
            .consumable
    );
    let action = byroredux_native_ui::InventoryAction::Consume {
        index: 1,
        form_id: 0x5678,
    };
    for health in [65.0, 90.0] {
        assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
        assert_eq!(
            world.get::<ActorValues>(player).unwrap().current(1000),
            health
        );
    }
    assert_eq!(
        apply_action(&mut world, action),
        MutationResult::Unavailable
    );
    assert_eq!(world.get::<Inventory>(player).unwrap().items.len(), 3);
    assert_eq!(
        world.get::<EquipmentSlots>(player).unwrap().weapon,
        Some(InventoryIndex(2))
    );
    // Two "Used" lines, then the refusal of the emptied row (#4707).
    let lines = crate::notifications::drain(&world);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[2].starts_with("Can't use "), "{lines:?}");
}

#[test]
fn unavailable_consumption_never_changes_health_or_count() {
    use byroredux_core::ecs::components::{ActorValues, Dead};
    for variant in 0..5 {
        let (mut world, player) = restorative_fixture();
        let mut form_id = 0x5678;
        match variant {
            0 => form_id = 0x1234, // stale UI identity
            1 => {
                world.insert(player, Dead);
            }
            2 => {
                world
                    .resource_mut::<InventoryCatalog>()
                    .restorations
                    .clear();
            }
            3 => {
                world
                    .resource_mut::<InventoryCatalog>()
                    .restorations
                    .get_mut(&form_id)
                    .unwrap()
                    .push(restoration(9999, 10.0));
            }
            _ => {
                world
                    .get_mut::<EquipmentSlots>(player)
                    .unwrap()
                    .equip_weapon(InventoryIndex(1));
            }
        }
        assert_eq!(
            apply_action(
                &mut world,
                byroredux_native_ui::InventoryAction::Consume { index: 1, form_id }
            ),
            MutationResult::Unavailable
        );
        assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 2);
        assert_eq!(
            world.get::<ActorValues>(player).unwrap().current(1000),
            40.0
        );
        assert_one_refusal(&world);
    }
}

#[test]
fn consuming_invalid_instance_is_atomic() {
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    for missing_pool in [false, true] {
        for count in [1, 2] {
            let (mut world, player) = restorative_fixture();
            let mut pool = ItemInstancePool::new();
            let id = pool.allocate(ItemInstance::default());
            pool.release(id).unwrap();
            if !missing_pool {
                world.insert_resource(pool);
            }
            {
                let inventory = world.get_mut::<Inventory>(player).unwrap();
                inventory.items[1].count = count;
                inventory.items[1].instance = Some(id);
            }
            assert_eq!(
                apply_action(
                    &mut world,
                    byroredux_native_ui::InventoryAction::Consume {
                        index: 1,
                        form_id: 0x5678,
                    },
                ),
                MutationResult::Unavailable,
                "missing_pool={missing_pool}, count={count}"
            );
            let inventory = world.get::<Inventory>(player).unwrap();
            assert_eq!(inventory.items[1].count, count);
            assert_eq!(inventory.items[1].instance, Some(id));
            drop(inventory);
            assert_eq!(
                world.get::<ActorValues>(player).unwrap().current(1000),
                40.0
            );
            assert_one_refusal(&world);
            if !missing_pool {
                let mut pool = world.resource_mut::<ItemInstancePool>();
                assert_eq!(pool.live_count(), 0);
                assert_eq!(pool.allocate(ItemInstance::default()), id);
                assert_ne!(pool.allocate(ItemInstance::default()), id);
            }
        }
    }
}

#[test]
fn consuming_final_instance_releases_pool_and_never_overheals() {
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    let (mut world, player) = restorative_fixture();
    let mut pool = ItemInstancePool::new();
    let id = pool.allocate(ItemInstance::default());
    world.insert_resource(pool);
    {
        let inventory = world.get_mut::<Inventory>(player).unwrap();
        inventory.items[1].count = 1;
        inventory.items[1].instance = Some(id);
    }
    world
        .resource_mut::<InventoryCatalog>()
        .restorations
        .insert(0x5678, vec![restoration(1000, 9999.0)]);
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::Consume {
                index: 1,
                form_id: 0x5678
            }
        ),
        MutationResult::Consumed
    );
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        100.0
    );
    assert_eq!(world.resource::<ItemInstancePool>().live_count(), 0);
    assert!(world.get::<Inventory>(player).unwrap().items[1]
        .instance
        .is_none());
}

#[test]
#[ignore = "requires installed Skyrim SE master"]
fn real_skyrim_healing_potion_runs_through_native_action() {
    use byroredux_core::ecs::components::ActorValues;
    let path = byroredux_plugin::esm::test_paths::skyrim_se_esm();
    let index =
        byroredux_plugin::esm::parse_esm(&std::fs::read(path).expect("Skyrim master required"))
            .unwrap();
    let (mut world, player) = restorative_fixture();
    install_catalog(&mut world, &index);
    world.get_mut::<Inventory>(player).unwrap().items[1] = ItemStack::new(0x3EADD, 1);
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::Consume {
                index: 1,
                form_id: 0x3EADD
            }
        ),
        MutationResult::Consumed
    );
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(1000),
        65.0
    );
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 0);
}

#[test]
#[ignore = "requires installed Fallout 3 master"]
fn real_fallout3_bloodpack_selects_live_perk_bonus() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::{ActorValues, ActorVitals};
    let path = byroredux_plugin::esm::test_paths::fo3_esm();
    let index = byroredux_plugin::esm::parse_esm(
        &std::fs::read(path).expect("Fallout 3 master required"),
    )
    .unwrap();
    assert_eq!(index.items[&0x34051].common.editor_id, "BloodPack");
    let health = index.health_actor_value_key().unwrap();
    let (mut world, player) = restorative_fixture();
    install_catalog(&mut world, &index);
    world.get_mut::<Inventory>(player).unwrap().items[1] = ItemStack::new(0x34051, 2);
    let mut values = ActorValues::from_pairs([(health, 100.0)]);
    values.apply_damage(health, 60.0);
    world.insert(player, values);
    world.insert(player, ActorVitals { health });
    let action = byroredux_native_ui::InventoryAction::Consume {
        index: 1,
        form_id: 0x34051,
    };
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(health),
        41.0
    );
    let mut perks = Perks::default();
    perks.set_rank(0x3131, 1);
    world.insert(player, perks);
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(health),
        61.0
    );
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 0);
    assert_eq!(crate::notifications::drain(&world).len(), 2);
}

fn fixture() -> (World, byroredux_core::ecs::EntityId) {
    let mut world = World::new();
    world.register::<Inventory>();
    world.register::<EquipmentSlots>();
    world.register::<EquippedWeapon>();
    world.register::<byroredux_scripting::EquipmentEventBatch>();
    let player = world.spawn();
    let mut inventory = Inventory::new();
    inventory.push(ItemStack::new(0x1234, 1));
    inventory.push(ItemStack::new(0x5678, 12));
    inventory.push(ItemStack::new(0x9ABC, 1));
    world.insert(player, inventory);
    world.insert(player, EquipmentSlots::new());
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(InventoryCatalog {
        restorations: Default::default(),
        script_effects: Default::default(),
        containers: Default::default(),
        player_base_form_id: PLAYER_NPC_FORM_ID,
        chems: Default::default(),
        addictions: Default::default(),
        addiction_usage_threshold: 70.0,
        radiation_value: None,
        entries: FxHashMap::from_iter([
            (
                0x1234,
                InventoryItemDefinition {
                    name: "Iron Armor".to_owned(),
                    category: "Armor",
                    value: 125,
                    weight: 30.0,
                    details: "Armor rating 25.0".to_owned(),
                    equip_target: Some(EquipTarget::BipedSlots(1 << 12)),
                    weapon_damage: None,
                    weapon_reach: 0.0,
                    weapon_speed: 0.0,
                    weapon_sound: None,
                    weapon_sneak: None,
                },
            ),
            (
                0x5678,
                InventoryItemDefinition {
                    name: "Iron Arrow".to_owned(),
                    category: "Ammo",
                    value: 1,
                    weight: 0.0,
                    details: "Damage 8.0".to_owned(),
                    equip_target: None,
                    weapon_damage: None,
                    weapon_reach: 0.0,
                    weapon_speed: 0.0,
                    weapon_sound: None,
                    weapon_sneak: None,
                },
            ),
            (
                0x9ABC,
                InventoryItemDefinition {
                    name: "Iron Sword".to_owned(),
                    category: "Weapon",
                    value: 100,
                    weight: 8.0,
                    details: "Damage 12".to_owned(),
                    equip_target: Some(EquipTarget::Weapon),
                    weapon_damage: Some(12.0),
                    weapon_reach: 90.0,
                    weapon_speed: 1.1,
                    weapon_sound: None,
                    weapon_sneak: None,
                },
            ),
        ]),
    });
    (world, player)
}

/// M47.2 — encumbrance weighs the fixture's 38 units against Carry
/// Weight, writes InventoryWeight, and slows a Fallout player once over.
#[test]
fn encumbrance_weighs_the_player_inventory_against_carry_weight() {
    use crate::encumbrance::{encumbrance_system, PlayerEncumbrance};
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::esm::records::AvifRecord;
    let (mut world, player) = fixture();
    world.register::<ActorValues>();
    world.insert_resource(PlayerEncumbrance::default());
    let mut index = EsmIndex {
        game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    for (form_id, editor_id) in [(0x2D1, "CarryWeight"), (0x2D2, "InventoryWeight")] {
        index.actor_values.insert(
            form_id,
            AvifRecord {
                form_id,
                editor_id: editor_id.into(),
                ..Default::default()
            },
        );
    }
    crate::encumbrance::install_encumbrance_rules(&mut world, &index);
    world.insert(player, ActorValues::from_pairs([(0x2D1, 40.0)]));

    encumbrance_system(&world, 0.0);
    let encumbrance = *world.resource::<PlayerEncumbrance>();
    assert_eq!((encumbrance.weight, encumbrance.capacity), (38.0, 40.0));
    assert_eq!(encumbrance.movement(), (1.0, true));
    assert_eq!(world.get::<ActorValues>(player).unwrap().current(0x2D2), 38.0);

    world.get_mut::<ActorValues>(player).unwrap().set_base(0x2D1, 30.0);
    encumbrance_system(&world, 0.0);
    assert_eq!(world.resource::<PlayerEncumbrance>().movement(), (0.4, true));

    // A Get Max Carry Weight (22) perk adding 25 lifts the capacity to 55.
    use byroredux_core::character::Perks;
    use byroredux_plugin::esm::records::{
        PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
    };
    const STRONG_BACK: u32 = 0x0003_1DBA;
    index.perks.insert(
        STRONG_BACK,
        PerkRecord {
            form_id: STRONG_BACK,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: 22,
                    function: 2,
                    tab_count: 1,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(25.0),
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
    world.register::<Perks>();
    let mut perks = Perks::default();
    perks.set_rank(STRONG_BACK, 1);
    world.insert(player, perks);
    encumbrance_system(&world, 0.0);
    let encumbrance = *world.resource::<PlayerEncumbrance>();
    assert_eq!((encumbrance.capacity, encumbrance.over()), (55.0, false));
}

fn activated_container(
    world: &mut World,
    player: byroredux_core::ecs::EntityId,
) -> byroredux_core::ecs::EntityId {
    world
        .resource_mut::<InventoryCatalog>()
        .containers
        .insert(0xCAFE);
    let container = world.spawn();
    world.insert(
        container,
        byroredux_scripting::SceneAliasCandidate {
            reference_form_id: 0xDEAD,
            base_form_id: 0xCAFE,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    world.insert(
        container,
        Inventory {
            items: vec![ItemStack::new(0x5678, 7)],
        },
    );
    world.insert(
        container,
        byroredux_scripting::ActivateEvent { activator: player },
    );
    container
}

/// #7231 — take-all over a source with a row zeroed in place (rows keep their position) moves the live rows only: the
/// emptied form reports no transfer, so no `OnAdd` / `OnDrop` runs for it and no stolen row is noted, and the player
/// gains no zero-count row for it.
#[test]
fn take_all_reports_and_moves_only_the_rows_that_hold_items() {
    let (mut world, player) = fixture();
    let container = activated_container(&mut world, player);
    world.get_mut::<Inventory>(container).unwrap().items = vec![ItemStack::new(0x4444, 0), ItemStack::new(0x5678, 7)];
    let before = world.get::<Inventory>(player).unwrap().count_of(0x5678);
    let outcome = transfer_loot(&world, player, container, LootSelection::All).unwrap();
    assert_eq!(outcome.rows, vec![(0x5678, 7)], "the emptied row reports no transfer");
    assert_eq!(outcome.item_count, 7);
    let inventory = world.get::<Inventory>(player).unwrap();
    assert!(!inventory.items.iter().any(|stack| stack.base_form_id == 0x4444), "no zero-count row reaches the player");
    assert_eq!(inventory.count_of(0x5678), before + 7);
}

/// #7837 — a Fallout Non-Playable item (the NPC Pip-Boy a corpse wears) is not listed, cannot be taken on its own,
/// and stays on the source, still equipped, when the rest is taken; the taken rows keep the kept row's position.
#[test]
fn a_non_playable_item_is_not_listed_and_stays_on_its_source() {
    const PIP_BOY: u32 = 0x1111;
    let (mut world, player) = fixture();
    let mut index = EsmIndex::default();
    index.items.insert(
        PIP_BOY,
        byroredux_plugin::esm::records::ItemRecord {
            form_id: PIP_BOY,
            common: byroredux_plugin::esm::records::common::CommonItemFields { non_playable: true, ..Default::default() },
            kind: ItemKind::Misc,
        },
    );
    world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(index)));
    let corpse = activated_container(&mut world, player);
    world.get_mut::<Inventory>(corpse).unwrap().items = vec![ItemStack::new(PIP_BOY, 1), ItemStack::new(0x5678, 7)];
    let mut slots = EquipmentSlots::new();
    slots.equip_weapon(InventoryIndex(0));
    world.insert(corpse, slots);

    let listed = snapshot_for(&world, corpse).unwrap();
    assert_eq!(listed.items.iter().map(|item| item.form_id).collect::<Vec<_>>(), vec![0x5678]);

    let take = LootSelection::Amount { index: InventoryIndex(0), expected: ItemStack::new(PIP_BOY, 1), count: 1 };
    assert!(transfer_loot(&world, player, corpse, take).is_none(), "the row cannot be taken on its own");

    let before = world.get::<Inventory>(player).unwrap().count_of(0x5678);
    let outcome = transfer_loot(&world, player, corpse, LootSelection::All).unwrap();
    assert_eq!(outcome.rows, vec![(0x5678, 7)]);
    {
        let carried = world.get::<Inventory>(player).unwrap();
        assert_eq!(carried.count_of(PIP_BOY), 0);
        assert_eq!(carried.count_of(0x5678), before + 7);
        let source = world.get::<Inventory>(corpse).unwrap();
        assert_eq!(source.items, vec![ItemStack::new(PIP_BOY, 1), ItemStack::new(0x5678, 0)], "positions are kept");
    }
    // The `Inventory` guards are gone first: `transfer_loot` takes the pair `TypeId`-sorted, and holding one across the
    // other closes a cycle under the detector whenever the sort puts `EquipmentSlots` first (the workspace build).
    assert!(world.get::<EquipmentSlots>(corpse).unwrap().is_equipped(InventoryIndex(0)), "it is still worn");
}

#[test]
fn exact_container_transfers_keep_the_equipped_row_until_it_is_empty() {
    let (mut world, player) = fixture();
    let container = activated_container(&mut world, player);
    let stock = ItemStack::new(0x5678, 7);
    let original = world.get::<Inventory>(player).unwrap().count_of(stock.base_form_id);
    let take = LootSelection::Amount { index: InventoryIndex(0), expected: stock, count: 2 };
    assert_eq!(transfer_loot(&world, player, container, take).unwrap().item_count, 2);
    assert!(transfer_loot(&world, player, container, take).is_none(), "a stale choice moves nothing");
    let (index, carrying) = {
        let inventory = world.get::<Inventory>(player).unwrap();
        let index = inventory.first_row_of(stock.base_form_id).unwrap();
        (InventoryIndex(index as u32), inventory.items[index])
    };
    world.get_mut::<EquipmentSlots>(player).unwrap().equip_weapon(index);
    assert_eq!(carrying.count, original + 2);
    deposit_stack(&world, player, container, index, carrying, 1).unwrap();
    assert!(world.get::<EquipmentSlots>(player).unwrap().is_equipped(index));
    let carrying = *world.get::<Inventory>(player).unwrap().get(index).unwrap();
    deposit_stack(&world, player, container, index, carrying, carrying.count).unwrap();
    assert!(!world.get::<EquipmentSlots>(player).unwrap().is_equipped(index));
    assert_eq!(world.get::<Inventory>(player).unwrap().get(index).unwrap().count, 0);
    assert_eq!(world.get::<Inventory>(container).unwrap().count_of(stock.base_form_id), 7 + original);
}

#[test]
fn container_loot_preserves_stacks_instances_equipment_and_activation() {
    let (mut world, player) = fixture();
    let container = activated_container(&mut world, player);
    world
        .get_mut::<EquipmentSlots>(player)
        .unwrap()
        .equip_weapon(InventoryIndex(2));
    let instance =
        byroredux_core::ecs::components::ItemInstanceId(std::num::NonZeroU32::new(17).unwrap());
    let stacks = vec![
        ItemStack::new(0x5678, u32::MAX),
        ItemStack {
            base_form_id: 0x9ABC,
            count: 1,
            instance: Some(instance),
        },
        ItemStack {
            base_form_id: 0x1111,
            count: 0,
            instance: Some(byroredux_core::ecs::components::ItemInstanceId(
                std::num::NonZeroU32::new(18).unwrap(),
            )),
        },
    ];
    world.get_mut::<Inventory>(container).unwrap().items = stacks.clone();
    let original = world.get::<Inventory>(player).unwrap().items.clone();
    container_loot_system(&world, 0.0);
    container_loot_system(&world, 0.0);
    let inventory = world.get::<Inventory>(player).unwrap();
    // #5871 — the plain 0x5678 stack folds into the player's existing
    // row for it (saturating); the rows keep their positions, and the
    // instanced stacks keep their identities as appended rows.
    let mut expected = original.clone();
    let merged = expected.iter().position(|row| row.base_form_id == 0x5678).unwrap();
    expected[merged].count = u32::MAX;
    assert_eq!(&inventory.items[..original.len()], expected.as_slice());
    assert_eq!(&inventory.items[original.len()..], &stacks[1..]);
    drop(inventory);
    assert!(world.get::<Inventory>(container).unwrap().is_empty());
    assert_eq!(
        world.get::<EquipmentSlots>(player).unwrap().weapon,
        Some(InventoryIndex(2))
    );
    assert!(
        world
            .get::<byroredux_scripting::ActivateEvent>(container)
            .is_some(),
        "script consumers must still observe the activation"
    );
}

#[test]
fn fallout_activation_opens_container_once_without_transferring_items() {
    use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuRegistry};
    use crate::menu_stack::{MenuRequest, MenuRequests};

    let (mut world, player) = fixture();
    world.insert_resource(MenuRegistry::new(MenuGame::Fallout3NV));
    world.insert_resource(MenuRequests::default());
    let container = activated_container(&mut world, player);
    let before = world.get::<Inventory>(player).unwrap().count_of(0x5678);
    container_loot_system(&world, 0.0);
    container_loot_system(&world, 0.0);
    assert_eq!(world.resource::<MenuRequests>().queue, [MenuRequest::OpenContainer(container)]);
    assert_eq!(world.get::<Inventory>(player).unwrap().count_of(0x5678), before);
    assert_eq!(world.get::<Inventory>(container).unwrap().count_of(0x5678), 7);
}

/// #4712 — a scripted `ContainerRef.Activate(PlayerRef)` from a quest
/// fragment or package leaf is queued, then turned into an
/// `ActivateEvent` by `fragment_activation_flush_system`. Run in the
/// schedule's order (flush, then loot — pinned by
/// `activation_flush_is_scheduled_before_every_activate_event_consumer`),
/// the queued activation must actually loot the container.
#[test]
fn scripted_fragment_activate_loots_the_container() {
    let (mut world, player) = fixture();
    world.register::<byroredux_scripting::ActivateEvent>();
    let container = activated_container(&mut world, player);
    world.remove::<byroredux_scripting::ActivateEvent>(container);
    let mut queue = byroredux_scripting::PendingFragmentActivations::default();
    queue.push(container, player);
    world.insert_resource(queue);

    byroredux_scripting::fragment_activation_flush_system(&world, 0.0);
    container_loot_system(&world, 0.0);

    assert!(world.get::<Inventory>(container).unwrap().is_empty());
    // #5871 — folded into the player's existing 0x5678 row (12 + 7).
    let inventory = world.get::<Inventory>(player).unwrap();
    assert_eq!(
        inventory.items.iter().find(|row| row.base_form_id == 0x5678),
        Some(&ItemStack::new(0x5678, 19))
    );
    assert_eq!(inventory.items.iter().filter(|row| row.base_form_id == 0x5678).count(), 1);
}

#[test]
fn container_loot_rejects_locked_nonplayer_and_noncontainer_targets() {
    let (mut world, player) = fixture();
    let locked = activated_container(&mut world, player);
    world.insert(
        locked,
        byroredux_core::ecs::components::Locked {
            lock_level: 25,
            key_form_id: None,
        },
    );
    let npc = world.spawn();
    let npc_activation = activated_container(&mut world, npc);
    let actor_inventory = activated_container(&mut world, player);
    world
        .get_mut::<byroredux_scripting::SceneAliasCandidate>(actor_inventory)
        .unwrap()
        .base_form_id = 0xBEEF;
    container_loot_system(&world, 0.0);
    assert_eq!(world.get::<Inventory>(player).unwrap().len(), 3);
    for target in [locked, npc_activation, actor_inventory] {
        assert_eq!(
            world.get::<Inventory>(target).unwrap().items,
            vec![ItemStack::new(0x5678, 7)]
        );
    }
}

/// #4699 — the theft rule's three inputs: player-owned property is the
/// Player base (0x7) in `XOWN`, never stolen; CELL ownership reaches
/// only containers/items with no `XOWN` of their own; and the faction
/// exemption honours the `XRNK` rank bar.
#[test]
fn theft_rule_reads_the_player_base_cell_ownership_and_the_rank_bar() {
    use byroredux_core::ecs::components::{FactionRanks, Owned};
    use byroredux_plugin::esm::cell::CellOwnership;
    let (mut world, player) = fixture();
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.register::<Owned>();

    let own_chest = activated_container(&mut world, player);
    world.insert(
        own_chest,
        Owned {
            owner_form_id: PLAYER_NPC_FORM_ID,
            faction_rank: None,
            global_var_form_id: None,
        },
    );
    transfer_loot(&world, player, own_chest, LootSelection::All).unwrap();
    assert_eq!(
        crate::notifications::drain(&world),
        vec!["Took 7 items".to_owned()]
    );

    // A shop interior: CELL XOWN names the merchant faction, rank 2+.
    let first = world.next_entity_id();
    let shop_chest = activated_container(&mut world, player);
    let refr_owned = activated_container(&mut world, player);
    world.insert(
        refr_owned,
        Owned {
            owner_form_id: 0xABBA,
            faction_rank: None,
            global_var_form_id: None,
        },
    );
    let shopkeeper = world.spawn();
    world.insert(
        shopkeeper,
        byroredux_scripting::SceneAliasCandidate {
            reference_form_id: 0x5EED,
            base_form_id: 0xBEEF,
            ..Default::default()
        },
    );
    let merchants = CellOwnership {
        owner_form_id: 0xF00D,
        faction_rank: Some(2),
        global_var_form_id: None,
    };
    let last = world.next_entity_id();
    stamp_cell_ownership(&mut world, Some(&merchants), first, last);
    assert_eq!(
        world
            .get::<Owned>(shop_chest)
            .map(|owned| owned.owner_form_id),
        Some(0xF00D),
        "a container with no XOWN inherits its cell's"
    );
    assert_eq!(
        world
            .get::<Owned>(refr_owned)
            .map(|owned| owned.owner_form_id),
        Some(0xABBA),
        "a REFR's own XOWN overrides its cell's"
    );
    assert!(!world.has::<Owned>(shopkeeper), "actors are not property");

    // Below the rank bar it is theft; at the bar it is not.
    world.insert(player, FactionRanks::from_pairs([(0xF00D, 1)]));
    assert!(foreign_owner(&world, player, shop_chest).is_some());
    world.insert(player, FactionRanks::from_pairs([(0xF00D, 2)]));
    assert!(foreign_owner(&world, player, shop_chest).is_none());
    world.remove::<FactionRanks>(player);
    // #5866 — a script's ownership change reaches the theft rule: cleared
    // or handed to the player it is no theft; handed to someone else it is.
    world.init_resource::<byroredux_scripting::OwnerOverrides>();
    {
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        world.register::<byroredux_core::ecs::components::FormIdComponent>();
        world.init_resource::<FormIdPool>();
        let id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("Skyrim.esm"),
            local: LocalFormId(0xDEAD),
        });
        world.insert(shop_chest, byroredux_core::ecs::components::FormIdComponent(id));
    }
    assert!(foreign_owner(&world, player, shop_chest).is_some());
    world.resource_mut::<byroredux_scripting::OwnerOverrides>().set(0xDEAD, 0);
    assert!(foreign_owner(&world, player, shop_chest).is_none(), "SetActorOwner(None) clears it");
    world.resource_mut::<byroredux_scripting::OwnerOverrides>().set(0xDEAD, PLAYER_NPC_FORM_ID);
    assert!(foreign_owner(&world, player, shop_chest).is_none());
    world.resource_mut::<byroredux_scripting::OwnerOverrides>().set(0xDEAD, 0xABBA);
    assert!(foreign_owner(&world, player, shop_chest).is_some());
    transfer_loot(&world, player, shop_chest, LootSelection::All).unwrap();
    assert_eq!(
        crate::notifications::drain(&world),
        vec!["Stolen 7 items".to_owned()]
    );
}

/// An actor holds what its own NPC_ base owns and what a faction it is ranked in owns (CK *Sandbox*: "owned
/// by the NPC or its faction"), at the `XRNK` bar when one is authored; a script's `SetActorOwner` /
/// `SetFactionOwner` replaces the stamped owner, and a cleared owner is nobody's. The rule is the player's
/// ([`foreign_owner`]) read against the actor's own base and ranks instead of the player's.
#[test]
fn an_actor_holds_its_base_and_its_factions_and_nothing_else() {
    use byroredux_core::ecs::components::{FactionRanks, FormIdComponent, Owned};
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    const BASE: u32 = 0x0100_0A01;
    const HOUSE: u32 = 0x0100_0F01;
    let mut world = World::new();
    world.register::<Owned>();
    world.register::<FactionRanks>();
    world.register::<FormIdComponent>();
    world.register::<byroredux_scripting::SceneAliasCandidate>();
    world.init_resource::<FormIdPool>();
    world.init_resource::<byroredux_scripting::OwnerOverrides>();
    let actor = world.spawn();
    world.insert(
        actor,
        byroredux_scripting::SceneAliasCandidate { reference_form_id: 0x5EED, base_form_id: BASE, ..Default::default() },
    );
    let bed = world.spawn();
    let id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
        plugin: PluginId::from_filename("Skyrim.esm"),
        local: LocalFormId(0xBED),
    });
    world.insert(bed, FormIdComponent(id));
    let own = |world: &World| ActorHolds::of(world, actor).foreign_owner(world, bed);
    let owned_by = |world: &mut World, owner_form_id, faction_rank| {
        world.insert(bed, Owned { owner_form_id, faction_rank, global_var_form_id: None });
    };

    assert_eq!(own(&world), None, "a bed nobody owns is nobody's to be refused");
    owned_by(&mut world, BASE, None);
    assert_eq!(own(&world), None, "the actor's own base");
    owned_by(&mut world, 0x0100_0A02, None);
    assert_eq!(own(&world), Some(0x0100_0A02), "another NPC's");
    owned_by(&mut world, HOUSE, None);
    assert_eq!(own(&world), Some(HOUSE), "a faction the actor is not in");
    world.insert(actor, FactionRanks::from_pairs([(HOUSE, 0)]));
    assert_eq!(own(&world), None, "a faction it is in, at any rank");
    owned_by(&mut world, HOUSE, Some(2));
    assert_eq!(own(&world), Some(HOUSE), "below the XRNK bar");
    world.insert(actor, FactionRanks::from_pairs([(HOUSE, 2)]));
    assert_eq!(own(&world), None, "at the bar");

    world.remove::<FactionRanks>(actor);
    owned_by(&mut world, 0x0100_0A02, None);
    let reassign = |world: &World, owner| world.resource_mut::<byroredux_scripting::OwnerOverrides>().set(0xBED, owner);
    reassign(&world, 0);
    assert_eq!(own(&world), None, "SetActorOwner(None) clears the stamped owner");
    reassign(&world, BASE);
    assert_eq!(own(&world), None, "handed to the actor");
    reassign(&world, 0x0100_0A03);
    assert_eq!(own(&world), Some(0x0100_0A03), "handed to someone else");
}

/// A theft of the merchants' chest (7 arrows, value 1 each) in a world
/// with the Oblivion crime model: the faction flag is set whoever looks,
/// the bounty (`7 × 0.5`, rounded up) only when an NPC can see the thief.
fn crime_world(witness_at: Option<byroredux_core::math::Vec3>) -> (World, byroredux_core::ecs::EntityId, byroredux_core::ecs::EntityId) {
    use byroredux_core::ecs::components::{GlobalTransform, Owned};
    use byroredux_core::math::Vec3;
    use byroredux_plugin::esm::records::{ActorAiData, Aggression, Confidence, FactionRecord};
    let (mut world, player) = fixture();
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.register::<Owned>();
    world.register::<GlobalTransform>();
    world.register::<byroredux_core::ecs::components::Dead>();
    world.register::<crate::systems::faction_hostility::CombatDisposition>();
    world.insert_resource(byroredux_core::character::CrimeModel::OBLIVION);
    world.insert_resource(byroredux_scripting::obscript_ledger::ObScriptLedger::default());
    world.insert_resource(crate::detection::DetectionConfig { max_distance: 1000.0, exterior_mult: 1.0 });
    let mut index = byroredux_plugin::esm::records::EsmIndex::default();
    index.factions.insert(
        0xF00D,
        FactionRecord {
            form_id: 0xF00D,
            editor_id: String::new(),
            full_name: String::new(),
            flags: 0,
            relations: Vec::new(),
            ranks: Vec::new(),
            reputation: None,
            vendor: None,
            crime: None,
        },
    );
    byroredux_scripting::install_owner_kinds(&mut world, &index);
    world.insert(player, GlobalTransform::new(Vec3::ZERO, Default::default(), 1.0));
    if let Some(at) = witness_at {
        let witness = world.spawn();
        world.insert(witness, GlobalTransform::new(at, Default::default(), 1.0));
        world.insert(
            witness,
            crate::systems::faction_hostility::CombatDisposition(ActorAiData {
                aggression: Aggression::Unaggressive,
                confidence: Confidence::Average,
                responsibility: None,
                attack_radius: None,
            }),
        );
    }
    let chest = activated_container(&mut world, player);
    world.insert(chest, Owned { owner_form_id: 0xF00D, faction_rank: None, global_var_form_id: None });
    (world, player, chest)
}

#[test]
fn a_witnessed_theft_adds_the_bounty_and_marks_the_faction() {
    use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
    let (world, player, chest) = crime_world(Some(byroredux_core::math::Vec3::new(0.0, 0.0, 500.0)));
    transfer_loot(&world, player, chest, LootSelection::All).unwrap();
    let ledger = world.resource::<ObScriptLedger>();
    assert_eq!(ledger.crime_gold, 4, "7 arrows × 1 gold × 0.5 = 3.5, rounded up");
    assert_eq!(ledger.stolen_goods(), vec![(0x5678, 7)], "the seven arrows are on record as stolen");
    assert!(ledger.flag(FactionFlag::Steal, 0xF00D));
    drop(ledger);
    assert!(crate::notifications::drain(&world).contains(&"You were seen stealing. Your bounty is now 4 gold".to_owned()));
}

/// PRD §7.2 scenario 6 (SNK-USE-001, Q5): with detection rules installed, a witness is a detector whose
/// level toward the player is Seen. The same onlooker in range and in sight reports nothing while its level
/// is below Seen (the player sneaked past it), and adds the authored bounty once it is Seen.
#[test]
fn a_theft_is_witnessed_only_by_a_detector_whose_level_is_seen() {
    use byroredux_core::ecs::components::Awareness;
    use byroredux_core::stealth::{DetectionLevel, StealthKind, StealthRules};
    use byroredux_scripting::obscript_ledger::ObScriptLedger;
    let near = byroredux_core::math::Vec3::new(0.0, 0.0, 500.0);
    let theft = |level: DetectionLevel| {
        let (mut world, player, chest) = crime_world(Some(near));
        world.insert_resource(StealthRules::resolve(StealthKind::FalloutNv, |_| None).0);
        world.register::<Awareness>();
        let onlooker = world
            .query::<crate::systems::faction_hostility::CombatDisposition>()
            .unwrap()
            .iter()
            .map(|(entity, _)| entity)
            .next()
            .unwrap();
        world.insert(onlooker, Awareness { level, ..Awareness::default() });
        transfer_loot(&world, player, chest, LootSelection::All).unwrap();
        world.resource::<ObScriptLedger>().crime_gold
    };
    assert_eq!(theft(DetectionLevel::Lost), 0, "every detector below Seen: no witness, no bounty");
    assert_eq!(theft(DetectionLevel::Noticed), 0, "Noticed is not Seen (Q5)");
    assert_eq!(theft(DetectionLevel::Seen), 4, "one detector at Seen: the authored bounty");
}

#[test]
fn an_unwitnessed_theft_marks_the_faction_but_costs_nothing() {
    use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
    // The only NPC is past the detection range.
    let (world, player, chest) = crime_world(Some(byroredux_core::math::Vec3::new(0.0, 0.0, 5000.0)));
    transfer_loot(&world, player, chest, LootSelection::All).unwrap();
    let ledger = world.resource::<ObScriptLedger>();
    assert_eq!(ledger.crime_gold, 0);
    assert!(ledger.flag(FactionFlag::Steal, 0xF00D), "no witness is needed for the flag");
    assert_eq!(ledger.stolen_goods(), vec![(0x5678, 7)], "unseen goods are still stolen goods");
}

#[test]
fn a_dead_or_creature_onlooker_reports_nothing() {
    use byroredux_scripting::obscript_ledger::ObScriptLedger;
    let near = byroredux_core::math::Vec3::new(0.0, 0.0, 500.0);
    for kind in ["dead", "creature"] {
        let (mut world, player, chest) = crime_world(Some(near));
        let witness = world
            .query::<crate::systems::faction_hostility::CombatDisposition>()
            .unwrap()
            .iter()
            .map(|(entity, _)| entity)
            .next()
            .unwrap();
        if kind == "dead" {
            world.insert(witness, byroredux_core::ecs::components::Dead);
        } else {
            world.register::<byroredux_core::ecs::components::CreatureActor>();
            world.insert(witness, byroredux_core::ecs::components::CreatureActor);
        }
        transfer_loot(&world, player, chest, LootSelection::All).unwrap();
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0, "{kind}");
    }
}

#[test]
fn a_game_without_a_crime_model_charges_nothing() {
    use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
    let (mut world, player, chest) = crime_world(Some(byroredux_core::math::Vec3::new(0.0, 0.0, 500.0)));
    world.remove_resource::<byroredux_core::character::CrimeModel>();
    transfer_loot(&world, player, chest, LootSelection::All).unwrap();
    assert_eq!(
        crate::notifications::drain(&world),
        vec!["Stolen 7 items".to_owned()],
        "still classified as theft"
    );
    let ledger = world.resource::<ObScriptLedger>();
    assert_eq!(ledger.crime_gold, 0);
    assert!(!ledger.flag(FactionFlag::Steal, 0xF00D));
}

#[test]
fn corpse_loot_clears_source_equipment_and_emits_each_unequip_once() {
    let (mut world, player) = fixture();
    let corpse = activated_container(&mut world, player);
    world.remove::<byroredux_scripting::SceneAliasCandidate>(corpse);
    world.insert(corpse, byroredux_core::ecs::components::Dead);
    world.get_mut::<Inventory>(corpse).unwrap().items =
        vec![ItemStack::new(0x1234, 1), ItemStack::new(0x9ABC, 1)];
    let mut slots = EquipmentSlots::new();
    slots.equip(0b110, InventoryIndex(0));
    slots.equip_weapon(InventoryIndex(1));
    world.insert(corpse, slots);
    world.insert(
        corpse,
        EquippedWeapon {
            inventory_index: InventoryIndex(1),
            base_form_id: 0x9ABC,
            damage: 12.0,
            reach: 1.0,
            speed: 1.0,
        },
    );
    container_loot_system(&world, 0.0);
    container_loot_system(&world, 0.0);
    assert!(world.get::<Inventory>(corpse).unwrap().is_empty());
    // #5871 — the corpse's plain 0x1234 / 0x9ABC fold into the player's
    // existing rows for them instead of appending two more.
    assert_eq!(world.get::<Inventory>(player).unwrap().len(), 3);
    assert_eq!(
        world
            .get::<EquipmentSlots>(corpse)
            .unwrap()
            .equipped_indices()
            .count(),
        0
    );
    assert!(world.get::<EquippedWeapon>(corpse).is_none());
    assert_eq!(
        world
            .get::<byroredux_scripting::EquipmentEventBatch>(corpse)
            .unwrap()
            .0,
        vec![
            byroredux_scripting::EquipmentChange {
                item_form_id: 0x1234,
                equipped: false
            },
            byroredux_scripting::EquipmentChange {
                item_form_id: 0x9ABC,
                equipped: false
            },
        ]
    );
    world.insert(player, byroredux_core::ecs::components::Dead);
    assert!(
        !is_loot_source(&world, player),
        "the player must not target their own inventory"
    );
}

#[test]
fn container_loot_keeps_source_when_player_inventory_is_missing() {
    let (mut world, player) = fixture();
    let container = activated_container(&mut world, player);
    world.remove::<Inventory>(player);
    container_loot_system(&world, 0.0);
    assert_eq!(
        world.get::<Inventory>(container).unwrap().items,
        vec![ItemStack::new(0x5678, 7)]
    );
}

/// #3488 — the removal direction across a live load. The save overlay is
/// additive-only, so a snapshot taken while unarmed carries no
/// `EquippedWeapon` row at all; the live component on the surviving
/// player body is never touched by `apply_deltas`. This reconstructs the
/// post-overlay state — restored `EquipmentSlots.weapon == None`, live
/// `EquippedWeapon` still standing — and pins that the reconciler clears
/// it.
#[test]
fn load_reconciler_clears_a_weapon_the_save_did_not_have() {
    let (mut world, player) = fixture();

    // Live session: the player equips the Iron Sword (index 2).
    world
        .get_mut::<EquipmentSlots>(player)
        .unwrap()
        .equip_weapon(InventoryIndex(2));
    reconcile_player_equipped_weapon(&mut world, player);
    assert_eq!(
        world.get::<EquippedWeapon>(player).map(|w| w.base_form_id),
        Some(0x9ABC),
        "precondition: the live session is holding the sword"
    );

    // The overlay lands the saved (unarmed) `EquipmentSlots` — and
    // cannot remove the live `EquippedWeapon`, which is the whole bug.
    world.insert(player, EquipmentSlots::new());
    assert!(
        world.get::<EquippedWeapon>(player).is_some(),
        "apply_deltas is additive-only: the stale weapon is still here"
    );

    reconcile_player_equipped_weapon(&mut world, player);
    assert!(
        world.get::<EquippedWeapon>(player).is_none(),
        "the load reconciler must clear a weapon the save did not have — \
         otherwise melee keeps dealing the live session's weapon damage \
         instead of the saved unarmed damage (#3488)"
    );
}

/// The other direction, so the reconciler cannot pass by removing
/// unconditionally: a save taken while armed must re-derive the weapon
/// onto a body that is currently unarmed.
#[test]
fn load_reconciler_restores_a_weapon_the_save_did_have() {
    let (mut world, player) = fixture();
    world
        .get_mut::<EquipmentSlots>(player)
        .unwrap()
        .equip_weapon(InventoryIndex(2));

    reconcile_player_equipped_weapon(&mut world, player);
    let weapon = world
        .get::<EquippedWeapon>(player)
        .expect("armed slots must re-derive the component");
    assert_eq!(weapon.base_form_id, 0x9ABC);
    assert_eq!(weapon.inventory_index, InventoryIndex(2));
    assert_eq!(weapon.damage, 12.0);
}

#[test]
fn snapshot_resolves_metadata_and_equipped_state() {
    let (mut world, player) = fixture();
    world
        .get_mut::<EquipmentSlots>(player)
        .unwrap()
        .equip(1 << 12, InventoryIndex(0));

    let snapshot = snapshot(&world).unwrap();
    assert_eq!(snapshot.items.len(), 3);
    let armor = snapshot
        .items
        .iter()
        .find(|item| item.form_id == 0x1234)
        .unwrap();
    assert_eq!(armor.name, "Iron Armor");
    assert!(armor.equipped);
    assert!(armor.equippable);
    assert_eq!(snapshot.total_weight, 38.0);
    let metadata = world
        .resource::<InventoryCatalog>()
        .sdk_metadata(0x1234)
        .unwrap();
    assert_eq!(metadata.name(), "Iron Armor");
    assert_eq!(metadata.category(), ItemCategory::Armor);
    assert_eq!((metadata.value(), metadata.weight()), (125, 30.0));
}

#[test]
fn scroll_catalog_exposes_metadata_without_claiming_cast_support() {
    let mut index = EsmIndex::default();
    let item = byroredux_plugin::esm::records::parse_scrl(0x1234, &[], &None);
    index.items.insert(0x1234, item);
    let mut world = World::new();
    install_catalog(&mut world, &index);
    let catalog = world.resource::<InventoryCatalog>();
    let definition = &catalog.entries[&0x1234];
    assert_eq!(definition.category, "Scroll");
    assert!(definition.equip_target.is_none());
    assert!(definition.details.contains("casting unavailable"));
    assert_eq!(
        catalog.sdk_metadata(0x1234).unwrap().category(),
        ItemCategory::Scroll
    );
}

#[test]
fn carried_light_catalog_does_not_claim_equipping_support() {
    let mut index = EsmIndex::default();
    let mut data = vec![0; 48];
    data[12] = 2;
    let item = byroredux_plugin::esm::records::parse_carryable_light(
        0x1234,
        &[byroredux_plugin::esm::reader::SubRecord {
            sub_type: *b"DATA",
            data,
        }],
        GameKind::Skyrim,
        &None,
    )
    .unwrap();
    index.items.insert(0x1234, item);
    let mut world = World::new();
    install_catalog(&mut world, &index);
    let catalog = world.resource::<InventoryCatalog>();
    assert!(catalog.entries[&0x1234].equip_target.is_none());
    assert!(catalog.entries[&0x1234]
        .details
        .contains("equipping unavailable"));
    assert_eq!(
        catalog.sdk_metadata(0x1234).unwrap().category(),
        ItemCategory::Light
    );
}

#[test]
fn apparatus_catalog_exposes_metadata_without_claiming_crafting() {
    let mut index = EsmIndex::default();
    let item =
        byroredux_plugin::esm::records::parse_appa(0x1234, &[], GameKind::Oblivion, &None)
            .unwrap();
    index.items.insert(0x1234, item);
    let mut world = World::new();
    install_catalog(&mut world, &index);
    let catalog = world.resource::<InventoryCatalog>();
    assert!(catalog.entries[&0x1234].equip_target.is_none());
    assert!(catalog.entries[&0x1234]
        .details
        .contains("crafting unavailable"));
    assert_eq!(
        catalog.sdk_metadata(0x1234).unwrap().category(),
        ItemCategory::Apparatus
    );
}

#[test]
fn toggle_equip_mutates_only_supported_items() {
    let (mut world, player) = fixture();
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 }
        ),
        MutationResult::Equipped
    );
    assert_eq!(
        world.get::<EquipmentSlots>(player).unwrap().at(12),
        Some(InventoryIndex(0))
    );
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 }
        ),
        MutationResult::Unequipped
    );
    assert_eq!(world.get::<EquipmentSlots>(player).unwrap().at(12), None);
    assert!(world.get::<EquippedWeapon>(player).is_none());
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::ToggleEquip { index: 1 }
        ),
        MutationResult::Unavailable
    );
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::ToggleEquip { index: 2 }
        ),
        MutationResult::Equipped
    );
    let weapon = world.get::<EquippedWeapon>(player).unwrap();
    assert_eq!(weapon.inventory_index, InventoryIndex(2));
    assert_eq!(weapon.base_form_id, 0x9ABC);
    assert_eq!(weapon.damage, 12.0);
    assert_eq!(weapon.reach, 90.0);
    assert_eq!(weapon.speed, 1.1);
    drop(weapon);
    assert_eq!(
        world.get::<EquipmentSlots>(player).unwrap().weapon,
        Some(InventoryIndex(2))
    );
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::ToggleEquip { index: 2 }
        ),
        MutationResult::Unequipped
    );
    assert!(world.get::<EquippedWeapon>(player).is_none());
    assert_eq!(
        world
            .get::<byroredux_scripting::EquipmentEventBatch>(player)
            .unwrap()
            .0,
        vec![
            byroredux_scripting::EquipmentChange {
                item_form_id: 0x1234,
                equipped: true,
            },
            byroredux_scripting::EquipmentChange {
                item_form_id: 0x1234,
                equipped: false,
            },
            byroredux_scripting::EquipmentChange {
                item_form_id: 0x9ABC,
                equipped: true,
            },
            byroredux_scripting::EquipmentChange {
                item_form_id: 0x9ABC,
                equipped: false,
            },
        ]
    );
}

/// #4701 / #4707 — a `Dead` player's equip toggle is refused without
/// touching `EquipmentSlots`, and every refused menu action tells the
/// player so instead of only logging.
#[test]
fn refused_menu_actions_notify_and_a_dead_player_cannot_toggle_equipment() {
    use byroredux_core::ecs::components::Dead;
    let (mut world, player) = fixture();
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.insert(player, Dead);

    let result = apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 },
    );
    assert_eq!(result, MutationResult::Unavailable);
    assert!(!world
        .get::<EquipmentSlots>(player)
        .unwrap()
        .is_equipped(InventoryIndex(0)));
    let result = apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::Consume {
            index: 1,
            form_id: 0x5678,
        },
    );
    assert_eq!(result, MutationResult::Unavailable);
    assert_eq!(
        crate::notifications::drain(&world),
        vec![
            "Can't equip Iron Armor now".to_owned(),
            "Can't use Iron Arrow now".to_owned(),
        ]
    );

    world.remove::<Dead>(player);
    let result = apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 },
    );
    assert_eq!(result, MutationResult::Equipped);
    assert!(
        crate::notifications::drain(&world).is_empty(),
        "a successful toggle says nothing new"
    );
}

#[test]
fn fallout_categories_are_preserved_for_native_inventory() {
    assert_eq!(describe_kind(&ItemKind::Mod { was_junk: false }).0, "Mods");
    assert_eq!(describe_kind(&ItemKind::Junk).0, "Junk");
    assert_eq!(describe_kind(&ItemKind::Misc).0, "Misc");
}

// ── weapon slot vs. authored biped masks (#3112) ────────────────────

/// The headline regression: a Skyrim/FO4 ARMO whose `BOD2` sets bit 31
/// (body-part 61 / `FX01`) is a real authorable record. Pre-fix the
/// weapon lived at `occupants[31]`, so equipping such an armor wrote
/// over it and `reconcile_equipped_weapon` — reading that same bit and
/// finding an armor with `weapon_damage: None` — removed the player's
/// `EquippedWeapon`, silently dropping melee damage to `UNARMED_DAMAGE`.
#[test]
fn equipping_a_bit31_armor_does_not_unequip_the_weapon() {
    let (mut world, player) = fixture();
    // Re-author the armor with the exact mask that used to collide.
    world
        .try_resource_mut::<InventoryCatalog>()
        .unwrap()
        .entries
        .get_mut(&0x1234)
        .unwrap()
        .equip_target = Some(EquipTarget::BipedSlots(1 << 31));

    // Wield the sword first.
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::ToggleEquip { index: 2 }
        ),
        MutationResult::Equipped
    );
    assert!(world.get::<EquippedWeapon>(player).is_some());

    // Now equip the bit-31 armor — the weapon must survive.
    assert_eq!(
        apply_action(
            &mut world,
            byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 }
        ),
        MutationResult::Equipped
    );
    let weapon = world
        .get::<EquippedWeapon>(player)
        .expect("a bit-31 armor must not unequip the wielded weapon (#3112)");
    assert_eq!(weapon.inventory_index, InventoryIndex(2));
    assert_eq!(weapon.damage, 12.0);
    drop(weapon);

    // And the armor really did land in biped bit 31 — the two occupy
    // genuinely disjoint storage, not one displacing the other.
    let slots = world.get::<EquipmentSlots>(player).unwrap();
    assert_eq!(slots.at(31), Some(InventoryIndex(0)));
    assert_eq!(slots.weapon, Some(InventoryIndex(2)));
}

/// The reverse direction from the same finding: wielding a weapon must
/// not evict an armor that occupies bit 31.
#[test]
fn equipping_a_weapon_does_not_displace_a_bit31_armor() {
    let (mut world, player) = fixture();
    world
        .try_resource_mut::<InventoryCatalog>()
        .unwrap()
        .entries
        .get_mut(&0x1234)
        .unwrap()
        .equip_target = Some(EquipTarget::BipedSlots(1 << 31));

    apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 },
    );
    apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::ToggleEquip { index: 2 },
    );

    let slots = world.get::<EquipmentSlots>(player).unwrap();
    assert_eq!(
        slots.at(31),
        Some(InventoryIndex(0)),
        "wielding a weapon must not displace an armor from biped bit 31"
    );
    assert_eq!(slots.weapon, Some(InventoryIndex(2)));
}

/// `describe_kind` is the only producer of `EquipTarget`, so the
/// collision is closed at the source: no `ItemKind::Armor` — whatever
/// its authored mask — can ever yield `EquipTarget::Weapon`.
#[test]
fn no_armor_describe_kind_output_can_target_the_weapon_slot() {
    for biped_flags in [1u64 << 63, 1u64 << 31, u64::MAX, 0x8000_1000, 1, 0] {
        let (_, _, target) = describe_kind(&ItemKind::Armor {
            female_model_path: String::new(),
            biped_flags,
            dt: 0.0,
            dr: 0,
            health: 0,
            armor_rating_x100: 0,
            equip_type: 0,
            armor_type: None,
            armatures: Vec::new(),
        });
        assert_ne!(
            target,
            Some(EquipTarget::Weapon),
            "armor with biped_flags {biped_flags:#010X} must never target the weapon slot",
        );
    }
}

/// An armor toggle must leave `EquippedWeapon` untouched entirely —
/// not merely "re-derive to the same value". Pins the `weapon_changed`
/// gate in `apply_action`.
#[test]
fn armor_toggles_never_touch_the_equipped_weapon() {
    let (mut world, player) = fixture();
    apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::ToggleEquip { index: 2 },
    );
    let before = *world.get::<EquippedWeapon>(player).unwrap();

    // Equip then unequip the armor.
    apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 },
    );
    apply_action(
        &mut world,
        byroredux_native_ui::InventoryAction::ToggleEquip { index: 0 },
    );

    let after = *world.get::<EquippedWeapon>(player).unwrap();
    assert_eq!(before.inventory_index, after.inventory_index);
    assert_eq!(before.base_form_id, after.base_form_id);
    assert_eq!(before.damage, after.damage);
}

#[test]
fn player_template_uses_authored_inventory_and_equipment_slots() {
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_plugin::esm::records::{ItemRecord, NpcInventoryEntry, NpcRecord};

    let armor_form = 0x0001_2345;
    let ammo_form = 0x0001_2346;
    let synthetic_player_form = 0x00AB_CDEF;
    let mut index = EsmIndex::default();
    index.npcs.insert(
        synthetic_player_form,
        NpcRecord {
            inventory: vec![
                NpcInventoryEntry {
                    item_form_id: armor_form,
                    count: 1,
                    condition: None,
                },
                NpcInventoryEntry {
                    item_form_id: ammo_form,
                    count: 20,
                    condition: None,
                },
            ],
            level: 1,
            ..Default::default()
        },
    );
    index.items.insert(
        armor_form,
        ItemRecord {
            form_id: armor_form,
            common: CommonItemFields::default(),
            kind: ItemKind::Armor {
                female_model_path: String::new(),
                biped_flags: 1 << 12,
                dt: 0.0,
                dr: 0,
                health: 0,
                armor_rating_x100: 0,
                equip_type: 0,
                armor_type: None,
                armatures: Vec::new(),
            },
        },
    );
    index.items.insert(
        ammo_form,
        ItemRecord {
            form_id: ammo_form,
            common: CommonItemFields::default(),
            kind: ItemKind::Ammo {
                damage: 8.0,
                dt_mult: 1.0,
                spread: 0.0,
                projectile_form: 0,
                casing_form: 0,
                casing_chance: 0.0,
                health: 0,
                clip_rounds: 0,
                speed: 0.0,
                flags: 0,
            },
        },
    );

    let template = build_player_template_for(&index, synthetic_player_form);
    assert_eq!(template.inventory.items.len(), 2);
    assert_eq!(
        template
            .inventory
            .items
            .iter()
            .find(|stack| stack.base_form_id == ammo_form)
            .unwrap()
            .count,
        20
    );
    assert_eq!(template.equipment.at(12), Some(InventoryIndex(0)));
}

#[test]
fn player_npc_form_id_is_canonical_across_supported_games() {
    for game in [
        GameKind::Oblivion,
        GameKind::Fallout3NV,
        GameKind::Skyrim,
        GameKind::Fallout4,
        GameKind::Fallout76,
        GameKind::Starfield,
    ] {
        assert_eq!(player_npc_form_id(game), 0x0000_0007, "{game:?}");
    }
}

/// #4458 — the player's CHARAL seed derives from the base Player
/// `NPC_` record through the same population path every NPC takes.
/// Pre-fix, `consume_item` / `apply_player_drowning_damage` gated on
/// the player carrying `ActorValues` + `ActorVitals` while no
/// production path stamped either, so every consumable use silently
/// returned `Unavailable`; the tests that covered those paths
/// hand-inserted the components. The seed must be a POPULATED
/// derivation (the scene.rs #3158 note's zero-SPECIAL warning is why
/// an empty stub was never acceptable), and it must degrade to `None`
/// — the pre-fix state — when the index has nothing to derive from.
#[test]
fn player_character_template_derives_from_the_player_npc_record() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_core::ecs::components::ActorVitals;
    use byroredux_plugin::esm::records::{AvifRecord, ClassRecord, NpcRecord};

    let mut index = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        game: GameKind::Fallout3NV,
        ..EsmIndex::default()
    };
    for (fid, name) in [
        (0x100u32, "AVStrength"),
        (0x101, "AVPerception"),
        (0x102, "AVEndurance"),
        (0x103, "AVCharisma"),
        (0x104, "AVIntelligence"),
        (0x105, "AVAgility"),
        (0x106, "AVLuck"),
        (0x2C9, "AVHealth"),
        (0x2D1, "AVActionPoints"),
    ] {
        index.actor_values.insert(
            fid,
            AvifRecord {
                form_id: fid,
                editor_id: name.to_owned(),
                ..Default::default()
            },
        );
    }
    index.classes.insert(
        0x2000,
        ClassRecord {
            form_id: 0x2000,
            base_attributes: [5, 6, 5, 4, 7, 6, 5],
            ..Default::default()
        },
    );
    index.npcs.insert(
        PLAYER_NPC_FORM_ID,
        NpcRecord {
            class_form_id: 0x2000,
            level: 1,
            ..Default::default()
        },
    );

    let template = build_player_character_template(&index);
    let values = template.values.expect("a populated derivation");
    let health = index.health_actor_value_key().expect("Health AVIF");
    assert_eq!(
        values.current(health),
        200.0,
        "FNV player Health 100 + 20·END(5) + 5·(L 1 − 1) = 200, the \
         player_only() ruleset row (#5342) — not the NPC curve (which \
         gives 20 here)"
    );
    assert_eq!(values.current(index.actor_value_form_id("Luck").unwrap()), 5.0);
    // #4674 — AP is PlayerOnly and was never seeded pre-fix (read 0.0);
    // the player formula 65 + 3·AGI(6) now applies at stamping.
    assert_eq!(
        values.current(index.actor_value_form_id("AVActionPoints").unwrap()),
        83.0,
        "FNV player AP = 65 + 3·AGI(6), evaluated from the PlayerOnly row"
    );
    assert_eq!(template.vitals, Some(ActorVitals { health }));

    // Degradation: no Player NPC_ in the index → no seed, never an
    // empty zero-SPECIAL component.
    let empty = build_player_character_template(&EsmIndex::default());
    assert!(empty.values.is_none());
    assert_eq!(empty.vitals, None);

    // #4699 — factions do not hinge on the derivation: a Player record
    // whose values derive to nothing (no AVIFs) still seeds them.
    let mut bare = EsmIndex::default();
    bare.npcs.insert(
        PLAYER_NPC_FORM_ID,
        NpcRecord {
            factions: vec![byroredux_plugin::esm::records::FactionMembership {
                faction_form_id: 0x1B2A4,
                rank: 0,
            }],
            ..Default::default()
        },
    );
    let seeded = build_player_character_template(&bare);
    assert!(seeded.values.is_none());
    assert_eq!(
        seeded.factions.map(|ranks| ranks.rank(0x1B2A4)),
        Some(Some(0))
    );

    // #6767 — nor do the level and the race/class provenance: Oblivion,
    // FO76 and Starfield derive nothing, yet their Player is a leveled actor
    // with a race and a class like every NPC.
    let mut provenance = EsmIndex::default();
    provenance.npcs.insert(
        PLAYER_NPC_FORM_ID,
        NpcRecord {
            race_form_id: 0x0007,
            class_form_id: 0x2000,
            level: 4,
            ..Default::default()
        },
    );
    let seeded = build_player_character_template(&provenance);
    assert!(seeded.values.is_none(), "no AVIFs: nothing derives");
    assert_eq!(seeded.level, Some(4));
    assert_eq!(
        seeded.background,
        Some(byroredux_core::character::Background {
            race_form_id: 0x0007,
            class_form_id: 0x2000,
        })
    );
}

#[test]
fn oblivion_player_template_derives_all_three_pools_from_the_formulas() {
    use byroredux_plugin::esm::records::actor::{OblivionActorPools, OblivionNpcStats};
    use byroredux_plugin::esm::reader::GlobalSlot;
    let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: byroredux_core::character::CharacterRulesProfile::OBLIVION, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
    index.npcs.insert(PLAYER_NPC_FORM_ID, byroredux_plugin::esm::records::NpcRecord {
        form_id: PLAYER_NPC_FORM_ID,
        level: 1,
        acbs_flags: 0x10,
        oblivion_npc_stats: Some(OblivionNpcStats { skills: std::array::from_fn(|i| i as u8 + 10), health: 123, attributes: [31, 32, 33, 34, 35, 36, 37, 38] }),
        oblivion_pools: Some(OblivionActorPools { magicka: 77, fatigue: 88, calc_max: 0 }),
        ..Default::default()
    });
    let values = build_player_character_template(&index).values.unwrap();
    // #7037, #7041: the player's pools are their formulas, replacing the record's placeholders (the original
    // zeroes them at load): Health 2 x End 36 = 72 (record 123), Magicka 2 x Int 32 = 64 (77), Fatigue
    // Str 31 + End 36 + Agi 34 + Wil 33 = 134 (88).
    assert_eq!(values.current(index.actor_value_form_id("Health").unwrap()), 72.0);
    assert_eq!(values.current(index.actor_value_form_id("Magicka").unwrap()), 64.0);
    assert_eq!(values.current(index.actor_value_form_id("Fatigue").unwrap()), 134.0);
    for code in 0..8 {
        assert_eq!(values.current(index.oblivion_actor_value(code, false).unwrap()), (code + 31) as f32);
    }
    assert_eq!(values.current(index.actor_value_form_id("Encumbrance").unwrap()), 155.0);
    for code in 12..33 {
        assert_eq!(values.current(index.oblivion_actor_value(code, false).unwrap()), (code - 2) as f32);
    }
}

/// #5058 — the post-load reset gives the player the authored record
/// answer: a stale alias-injected membership (which the pre-load
/// session's refresh recorded as authored after the wholesale ledger
/// reset) is stripped, and a drifted rank on an authored faction
/// returns to the record value, so the first post-load alias refresh
/// re-injects only what the loaded save still binds.
#[test]
fn load_reset_strips_stale_alias_injected_player_factions() {
    use std::sync::Arc;

    use byroredux_core::ecs::components::FactionRanks;
    use byroredux_plugin::esm::records::NpcRecord;

    let mut index = EsmIndex::default();
    index.npcs.insert(
        PLAYER_NPC_FORM_ID,
        NpcRecord {
            factions: vec![byroredux_plugin::esm::records::FactionMembership {
                faction_form_id: 0x1B2A4,
                rank: 1,
            }],
            ..Default::default()
        },
    );
    let mut world = World::new();
    world.insert_resource(crate::cell_loader::LoadedCellIndex(Arc::new(index)));
    let player = world.spawn();
    // The pre-load session's live ranks: the authored faction drifted
    // to rank 5, and the alias-injected membership the save does not
    // carry sits beside it.
    world.insert(
        player,
        FactionRanks::from_pairs([(0x1B2A4, 5), (0x0000_DEAD, 0)]),
    );

    reset_player_factions_to_record(&mut world, player);

    {
        let ranks = world
            .get::<FactionRanks>(player)
            .expect("an authored membership re-seeds the component");
        assert_eq!(ranks.rank(0x1B2A4), Some(1), "record rank wins over session drift");
        assert_eq!(
            ranks.rank(0x0000_DEAD),
            None,
            "a stale alias-injected membership must not survive the load"
        );
    }

    // Degradation: a record seeding no factions removes the component
    // outright rather than leaving session residue behind.
    let mut bare = EsmIndex::default();
    bare.npcs.insert(PLAYER_NPC_FORM_ID, NpcRecord::default());
    world.insert_resource(crate::cell_loader::LoadedCellIndex(Arc::new(bare)));
    reset_player_factions_to_record(&mut world, player);
    assert!(world.get::<FactionRanks>(player).is_none());
}

/// #4458 — the production path end to end: `install_catalog` builds
/// the seed resource, `attach_to_player` stamps both components onto
/// the body. This is the leg every pre-fix test faked with
/// hand-inserted `ActorValues`/`ActorVitals`.
#[test]
fn attach_to_player_stamps_the_character_seed() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_core::ecs::components::{ActorValues, ActorVitals};
    use byroredux_plugin::esm::records::{
        AvifRecord, ClassRecord, FactionMembership, NpcRecord,
    };

    let mut index = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        game: GameKind::Fallout3NV,
        ..EsmIndex::default()
    };
    index.actor_values.insert(
        0x2C9,
        AvifRecord {
            form_id: 0x2C9,
            editor_id: "AVHealth".to_owned(),
            ..Default::default()
        },
    );
    index.classes.insert(
        0x2000,
        ClassRecord {
            form_id: 0x2000,
            base_attributes: [5, 5, 5, 5, 5, 5, 5],
            ..Default::default()
        },
    );
    index.npcs.insert(
        PLAYER_NPC_FORM_ID,
        NpcRecord {
            class_form_id: 0x2000,
            race_form_id: 0x0007,
            level: 1,
            factions: vec![FactionMembership {
                faction_form_id: 0x1B2A4,
                rank: 0,
            }],
            // #5920 — the Player record's PRKR perks.
            perks: vec![(0x000F_11A9, 1), (0x000C_F788, 1)],
            ..Default::default()
        },
    );

    // #4415 — a racial spell reaches the player's spell list.
    index.races.insert(
        0x0007,
        byroredux_plugin::esm::records::RaceRecord {
            form_id: 0x0007,
            spells: vec![0x0070],
            ..Default::default()
        },
    );
    index.spells.insert(
        0x0070,
        byroredux_plugin::esm::records::SpelRecord {
            form_id: 0x0070,
            ..Default::default()
        },
    );

    let mut world = World::new();
    install_catalog(&mut world, &index);
    let player = world.spawn();
    attach_to_player(&mut world, player);
    assert_eq!(
        world
            .get::<byroredux_scripting::SpellList>(player)
            .map(|l| l.0.clone()),
        Some(vec![0x0070])
    );
    // #4699 — the Player record's own factions ride the same attach.
    assert_eq!(
        world
            .get::<byroredux_core::ecs::components::FactionRanks>(player)
            .map(|ranks| ranks.rank(0x1B2A4)),
        Some(Some(0))
    );
    // #5920 — the Player record's perks reach the player through the
    // production attach (the unit tests used to hand-insert `Perks`, which
    // hid that nothing stamped it), so `HasPerk` and the perk entry
    // points can see them.
    let perks = world
        .get::<byroredux_core::character::Perks>(player)
        .expect("attach_to_player must stamp the Player record's perks");
    assert_eq!(
        perks.entries,
        vec![
            byroredux_core::character::PerkRank { perk_form_id: 0x000F_11A9, rank: 1 },
            byroredux_core::character::PerkRank { perk_form_id: 0x000C_F788, rank: 1 },
        ]
    );
    drop(perks);
    // #5413 — the racial SPLO subset rides the attach too, in the same
    // pair `stamp_spell_list` stamps on NPC roots. Pre-fix the player
    // (the only actor the #4415 lowering targets) never carried
    // `RaceSpells`, so both scripted entry points below were silent
    // no-ops on it — the exact writers-vs-stamps gap of #4458.
    assert_eq!(
        world
            .get::<byroredux_scripting::RaceSpells>(player)
            .map(|spells| spells.0.clone()),
        Some(vec![0x0070]),
        "attach_to_player must stamp the racial subset beside SpellList"
    );
    // End to end through the scripted pair, against a player built by
    // the production path (not one with hand-inserted components).
    assert!(
        byroredux_scripting::magic::remove_race_spells(&world, player),
        "RemoveRaceSpells must clear the attached racial set"
    );
    assert_eq!(
        world
            .get::<byroredux_scripting::SpellList>(player)
            .map(|list| list.0.clone()),
        Some(Vec::new()),
        "RemoveRaceSpells empties the player's list"
    );
    assert!(
        byroredux_scripting::magic::add_race_spells(&world, player),
        "AddRaceSpells must re-apply the attached racial set"
    );
    assert_eq!(
        world
            .get::<byroredux_scripting::SpellList>(player)
            .map(|list| list.0.clone()),
        Some(vec![0x0070]),
        "the round trip restores the player's racial spell"
    );

    let values = world
        .get::<ActorValues>(player)
        .expect("the player body must carry its derived actor values");
    // #5238 — the sourced NPC curve with no authored Base Health:
    // 0 + 5·(END 5−1) + 5·(L 1−1) = 20 (was the player curve's 200).
    assert_eq!(
        values.current(index.health_actor_value_key().unwrap()),
        20.0,
        "0 + 5·(END 5−1) + 5·(L 1−1)"
    );
    // #4984 — release before the ActorVitals read: production takes
    // `ActorVitals → ActorValues` (`commit_actor_value_deaths`).
    drop(values);
    assert_eq!(
        world.get::<ActorVitals>(player).map(|v| *v),
        Some(ActorVitals {
            health: index.health_actor_value_key().unwrap()
        })
    );
    // #4678 — level + Background ride the same attach, off the same
    // Player record the derivation consumed: GetLevel reads 1 (not 0),
    // GetXPForNextLevel computes for L1 (not L0), and the race/class
    // provenance is the record the values actually came from.
    assert_eq!(
        world.get::<byroredux_core::character::CharacterLevel>(player).map(|l| l.level),
        Some(1)
    );
    assert_eq!(
        world.get::<byroredux_core::character::Background>(player).map(|b| *b),
        Some(byroredux_core::character::Background {
            race_form_id: 0x0007,
            class_form_id: 0x2000,
        })
    );
}

#[test]
#[ignore = "needs FNV game data on disk; parses the whole master (~850 MB resident)"]
fn installed_fnv_player_base_builds_a_nonempty_template() {
    let esm = byroredux_plugin::esm::test_paths::fnv_esm();
    let Ok(bytes) = std::fs::read(&esm) else {
        byroredux_plugin::esm::test_paths::require_or_skip(&format!(
            "real-data #3099 regression: {}",
            esm.display()
        ));
        return;
    };
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse FalloutNV.esm");
    let player_form_id = player_npc_form_id(index.game);
    let player = index
        .npcs
        .get(&player_form_id)
        .expect("canonical Player NPC_ 00000007");

    assert_eq!(player.editor_id, "Player");
    assert!(
        !index.npcs.contains_key(&0x0000_0014),
        "00000014 is the placed player reference, not an NPC_ base",
    );
    assert!(
        !build_player_template(&index).inventory.items.is_empty(),
        "the authored Player inventory must reach the startup template",
    );
}

#[test]
fn vitals_snapshot_composes_layers_and_skips_absent_values() {
    let mut world = World::new();
    world.register::<byroredux_core::ecs::components::ActorValues>();
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(PlayerVitals {
        bars: vec![("Health", "Health", 1000), ("Magicka", "Magicka", 1001), ("Fatigue", "Fatigue", 1002)],
        by_editor_id: FxHashMap::from_iter([
            ("Health", 1000),
            ("Magicka", 1001),
            ("Fatigue", 1002),
        ]),
        radiation: None,
    });
    let mut values = byroredux_core::ecs::components::ActorValues::new();
    values.set_base(1000, 100.0);
    values.apply_damage(1000, 35.0);
    values.set_base(1001, 50.0);
    values.mod_temporary(1001, 20.0);
    // 1002 (Fatigue) carries no entry at all — the absent-AV contract.
    world.insert(player, values);

    let bars = vitals_snapshot(&world).expect("a populated player must compose bars");
    assert_eq!(
        bars,
        vec![
            byroredux_native_ui::VitalBarView {
                label: "Health".into(),
                actor_value: "Health",
                current: 65.0,
                max: 100.0
            },
            byroredux_native_ui::VitalBarView {
                label: "Magicka".into(),
                actor_value: "Magicka",
                current: 70.0,
                max: 70.0
            },
        ],
        "current subtracts the damage layer; absent values drop their bar"
    );
}

/// M48 GUI-HUD-004 — while an original HUD is up it draws the vitals; the native layer draws no
/// second copy, and draws them again once `hud.off` hides the original.
#[test]
fn vitals_snapshot_yields_to_a_visible_original_hud() {
    let mut world = World::new();
    world.register::<byroredux_core::ecs::components::ActorValues>();
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(PlayerVitals {
        bars: vec![("Health", "Health", 1000)],
        by_editor_id: FxHashMap::from_iter([("Health", 1000)]),
        radiation: None,
    });
    let mut values = byroredux_core::ecs::components::ActorValues::new();
    values.set_base(1000, 100.0);
    world.insert(player, values);
    assert!(vitals_snapshot(&world).is_some(), "no original HUD: the native bars draw");
    world.insert_resource(crate::hud::HudControl { visible: true, ..Default::default() });
    assert!(vitals_snapshot(&world).is_none(), "the original HUD draws the vitals");
    world.resource_mut::<crate::hud::HudControl>().visible = false;
    assert!(vitals_snapshot(&world).is_some(), "hud.off brings the native bars back");
}

/// #5508 — a routed player `SetBase` lives in `set_override`; the
/// vitals `max` must include it or the panel reports `base − damage`
/// (negative once damage passes the formula base).
#[test]
fn vitals_snapshot_max_includes_the_set_override_layer() {
    let mut world = World::new();
    world.register::<byroredux_core::ecs::components::ActorValues>();
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(PlayerVitals {
        bars: vec![("Health", "Health", 1000)],
        by_editor_id: FxHashMap::from_iter([("Health", 1000)]),
        radiation: None,
    });
    let mut values = byroredux_core::ecs::components::ActorValues::new();
    values.set_base(1000, 105.0);
    values.set_override(1000, 500.0);
    values.apply_damage(1000, 200.0);
    world.insert(player, values);

    let bars = vitals_snapshot(&world).expect("a populated player must compose bars");
    assert_eq!(
        bars,
        vec![byroredux_native_ui::VitalBarView {
            label: "Health".into(),
            actor_value: "Health",
            current: 405.0,
            max: 605.0
        }],
    );
}

/// The FO3 / FNV rad meter accumulates: it reads the current rads
/// against the last sickness stage, shows an empty gauge before any rads
/// land (no `RadiationRads` entry yet), and pins at the full scale.
#[test]
fn vitals_snapshot_appends_the_rad_gauge_after_the_pools() {
    let mut world = World::new();
    world.register::<byroredux_core::ecs::components::ActorValues>();
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(PlayerVitals {
        bars: vec![("HP", "Health", 1000), ("AP", "ActionPoints", 1001)],
        by_editor_id: FxHashMap::from_iter([("Health", 1000), ("ActionPoints", 1001), ("RadiationRads", 0x5E4)]),
        radiation: Some(("RAD", "RadiationRads", 0x5E4, 1000.0)),
    });
    let mut values = byroredux_core::ecs::components::ActorValues::new();
    values.set_base(1000, 200.0);
    values.set_base(1001, 70.0);
    world.insert(player, values);
    let rad = |world: &World| vitals_snapshot(world).unwrap().pop().unwrap();
    assert_eq!(rad(&world), byroredux_native_ui::VitalBarView { label: "RAD".into(), actor_value: "RadiationRads", current: 0.0, max: 1000.0 });

    world.get_mut::<byroredux_core::ecs::components::ActorValues>(player).unwrap().mod_temporary(0x5E4, 250.0);
    assert_eq!(rad(&world).current, 250.0);
    world.get_mut::<byroredux_core::ecs::components::ActorValues>(player).unwrap().mod_temporary(0x5E4, 5000.0);
    assert_eq!(rad(&world).current, 1000.0, "pinned at the fatal stage");
    assert_eq!(vitals_snapshot(&world).unwrap().len(), 3, "HP, AP, RAD");
}

/// #6428 — the HUD gauge and the affliction model read the rad pool from
/// the same layer, so one write moves both.
#[test]
fn the_rad_gauge_and_the_affliction_pool_read_one_write() {
    use byroredux_core::character::AfflictionTable;
    let mut world = World::new();
    world.register::<byroredux_core::ecs::components::ActorValues>();
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(PlayerVitals {
        bars: vec![("HP", "Health", 1000)],
        by_editor_id: FxHashMap::from_iter([("Health", 1000), ("RadiationRads", 0x5E4)]),
        radiation: Some(("RAD", "RadiationRads", 0x5E4, 1000.0)),
    });
    let mut values = byroredux_core::ecs::components::ActorValues::new();
    values.set_base(1000, 200.0);
    values.mod_temporary(0x5E4, 250.0);
    world.insert(player, values);
    let table = AfflictionTable { pool_avif: 0x5E4, bands: vec![] };
    let pool = table.pool_value(&world.get::<byroredux_core::ecs::components::ActorValues>(player).unwrap());
    let gauge = vitals_snapshot(&world).unwrap().pop().unwrap().current;
    assert_eq!((pool, gauge), (250.0, 250.0));
}

#[test]
fn vitals_snapshot_without_a_player_or_bars_is_none() {
    let mut world = World::new();
    assert!(vitals_snapshot(&world).is_none(), "no player resource");

    world.insert_resource(PlayerEntity(None));
    world.insert_resource(PlayerVitals::default());
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    assert!(
        vitals_snapshot(&world).is_none(),
        "no resolvable bars → the HUD draws nothing"
    );
}

#[test]
fn install_catalog_resolves_per_game_vital_keys() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::records::AvifRecord;
    let avif = |form_id: u32, editor_id: &str| AvifRecord {
        form_id,
        editor_id: editor_id.to_owned(),
        ..Default::default()
    };
    // #4679 — the roster comes from the CHARACTER RULES PROFILE now,
    // not the GameKind match, so each fixture names its profile.
    let build = |game: GameKind, profile: CharacterRulesProfile| {
        let mut index = EsmIndex {
            game,
            character_rules: profile,
            ..Default::default()
        };
        index.actor_values.insert(0x3E8, avif(0x3E8, "AVHealth"));
        index.actor_values.insert(0x3E9, avif(0x3E9, "AVMagicka"));
        index.actor_values.insert(0x3EA, avif(0x3EA, "Fatigue"));
        index.actor_values.insert(0x3EB, avif(0x3EB, "ActionPoints"));
        index
    };

    let mut world = World::new();
    install_catalog(
        &mut world,
        &build(GameKind::Oblivion, CharacterRulesProfile::OBLIVION),
    );
    let labels: Vec<_> = world
        .try_resource::<PlayerVitals>()
        .unwrap()
        .bars
        .iter()
        .map(|&(label, _, _)| label)
        .collect();
    assert_eq!(labels, vec!["Health", "Magicka", "Fatigue"]);

    let mut world = World::new();
    install_catalog(
        &mut world,
        &build(GameKind::Fallout3NV, CharacterRulesProfile::FALLOUT_NEW_VEGAS),
    );
    let labels: Vec<_> = world
        .try_resource::<PlayerVitals>()
        .unwrap()
        .bars
        .iter()
        .map(|&(label, _, _)| label)
        .collect();
    assert_eq!(
        labels,
        vec!["HP", "AP"],
        "FO3/FNV vocabulary, and the Magicka/Fatigue AVIFs this game does not use drop out"
    );
}

/// #6426 — the RAD gauge comes from the profile row plus the master's
/// authored sickness stages: FNV installs it (scale = the highest stage
/// threshold), Skyrim never does, and an FNV load order without the
/// `RadiationRads` AVIF or without stages degrades to no gauge.
#[test]
fn install_catalog_installs_the_rad_gauge_only_where_the_profile_says() {
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::records::{AvifRecord, RadiationStageRecord};
    let master = |game: GameKind, profile: CharacterRulesProfile, stages: bool| {
        let mut index = EsmIndex {
            game,
            character_rules: profile,
            ..Default::default()
        };
        index.actor_values.insert(
            0x5E4,
            AvifRecord {
                form_id: 0x5E4,
                editor_id: "RadiationRads".to_owned(),
                ..Default::default()
            },
        );
        if stages {
            for (id, threshold) in [(1u32, 200u32), (2, 1000)] {
                index.radiation_stages.insert(
                    id,
                    RadiationStageRecord { threshold, ..Default::default() },
                );
            }
        }
        index
    };
    let radiation = |index: &EsmIndex| {
        let mut world = World::new();
        install_catalog(&mut world, index);
        let vitals = world.try_resource::<PlayerVitals>().unwrap();
        vitals.radiation
    };

    let fnv = CharacterRulesProfile::FALLOUT_NEW_VEGAS;
    assert_eq!(
        radiation(&master(GameKind::Fallout3NV, fnv, true)),
        Some(("RAD", "RadiationRads", 0x5E4, 1000.0))
    );
    // No stages authored -> no scale -> no gauge (the degraded rule).
    assert_eq!(radiation(&master(GameKind::Fallout3NV, fnv, false)), None);
    // Skyrim carries no gauge row, whatever the master holds.
    assert_eq!(
        radiation(&master(GameKind::Skyrim, CharacterRulesProfile::SKYRIM, true)),
        None
    );
}

/// #4674 (CHAR-2026-09-21-D4-01) — the real-master leg. Reads the
/// actual Player `NPC_` 0x7 records: FO4's PRPS authors Health 40 /
/// ActionPoints 0 and DNAM pushes calc_health 150 / calc_ap 100 after
/// them, so the pre-fix stamp (NPC answer verbatim) left the player at
/// Health 150 / AP 100 — 1.76×/1.43× off the capture's player formulas
/// (85 / 70). FNV's ActionPoints was never seeded at all (read 0.0;
/// the capture gives 80 at AGI 5). Run with
/// `cargo test -p byroredux --bin byroredux
///  real_master_player_seed -- --ignored`.
#[test]
#[ignore = "requires installed Fallout 4 and New Vegas masters"]
fn real_master_player_seed_evaluates_the_player_only_rows() {
    let fo4 = byroredux_plugin::esm::test_paths::fo4_esm();
    let index = byroredux_plugin::esm::parse_esm(&std::fs::read(fo4).unwrap()).unwrap();
    let template = build_player_character_template(&index);
    let values = template.values.expect("FO4 player seed");
    let health = index.actor_value_form_id("Health").expect("Health AVIF");
    let ap = index.actor_value_form_id("ActionPoints").expect("AP AVIF");
    assert_eq!(
        values.current(health),
        85.0,
        "FO4 player Health must come from the capture's player formula, \
         not the NPC-baked 150 the PRPS/DNAM push order produced"
    );
    assert_eq!(
        values.current(ap),
        70.0,
        "FO4 player AP must come from the capture's player formula, \
         not the NPC-baked 100"
    );

    let fnv = byroredux_plugin::esm::test_paths::fnv_esm();
    let index = byroredux_plugin::esm::parse_esm(&std::fs::read(fnv).unwrap()).unwrap();
    let template = build_player_character_template(&index);
    let values = template.values.expect("FNV player seed");
    let ap = index.actor_value_form_id("ActionPoints").expect("AP AVIF");
    assert_eq!(
        values.current(ap),
        80.0,
        "FNV player AP = 65 + 3·AGI(5) — pre-#4674 it was never seeded"
    );
}

/// #4675 — the HUD's bar keys resolve through `PlayerVitals` (real
/// FNV AVIF ids `AVHealth 0x450` / `AVActionPoints 0x44C` here, not
/// the fallout.rs test-fixture 0x2C9/0x2D0 the drivers used to
/// hardcode), and `bar_reading` reads the PLAYER only: an NPC inserted
/// first — whose values the old first-hit storage scan would have
/// reported — must not move the bar.
#[test]
fn hud_bars_resolve_through_player_vitals_and_read_the_player_only() {
    use crate::hud::{bar_reading, BarReading};
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::esm::records::AvifRecord;

    let mut index = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        game: GameKind::Fallout3NV,
        ..EsmIndex::default()
    };
    for (fid, name) in [(0x450u32, "AVHealth"), (0x44C, "AVActionPoints")] {
        index.actor_values.insert(
            fid,
            AvifRecord {
                form_id: fid,
                editor_id: name.to_owned(),
                ..Default::default()
            },
        );
    }
    let vitals = build_player_vitals(&index);
    assert_eq!(vitals.resolved("Health"), Some(0x450));
    assert_eq!(vitals.resolved("ActionPoints"), Some(0x44C));
    assert_eq!(vitals.resolved("Magicka"), None, "FNV authors no Magicka");

    let mut world = World::new();
    world.register::<ActorValues>();
    // An NPC carrying Health, inserted FIRST — the pre-#4675 scan
    // would have taken this dense-slot-first entry.
    let npc = world.spawn();
    let mut npc_values = ActorValues::new();
    npc_values.set_base(0x450, 10.0);
    world.insert(npc, npc_values);
    // The player, at half health.
    let player = world.spawn();
    let mut player_values = ActorValues::new();
    player_values.set_base(0x450, 100.0);
    player_values.apply_damage(0x450, 50.0);
    player_values.set_base(0x44C, 80.0);
    world.insert(player, player_values);
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(vitals);

    assert_eq!(
        bar_reading(&world, Some("Health"), None).fraction,
        0.5,
        "the bar must read the player's 50/100, not the first-scanned \
         NPC's 10/10"
    );
    // A key the table does not resolve is a pool the game does not author: hidden (#7043); pins still win.
    assert!(!bar_reading(&world, Some("Magicka"), None).shown, "FNV authors no Magicka");
    assert_eq!(bar_reading(&world, None, None), BarReading { fraction: 1.0, shown: true }, "no bar source wired");
    // #7041 — a pool the player carries with no maximum is empty, not full (both HUD drivers share this).
    world.get_mut::<ActorValues>(player).unwrap().set_base(0x44C, 0.0);
    assert_eq!(bar_reading(&world, Some("ActionPoints"), None), BarReading { fraction: 0.0, shown: true });
    assert_eq!(bar_reading(&world, Some("Health"), Some(0.3)), BarReading { fraction: 0.3, shown: true });
}

/// #4818 — a taken item's collision entities are standalone (never
/// descendants), so the `PickedUp` subtree marker cannot reach them.
/// `pickup_loot` must sweep the bodies out of the `PhysicsWorld`, or
/// the front bottle of a shelf row stays an invisible solid that
/// blocks the aim ray to the item behind it and can be shoved around.
#[test]
fn pickup_removes_the_taken_item_collision_bodies() {
    use byroredux_core::ecs::components::{
        CollisionShape, FormIdComponent, GlobalTransform, PhysicsSourceForm, RigidBodyData,
    };
    use byroredux_core::ecs::{EntityId, Transform};
    use byroredux_core::math::{Quat, Vec3};
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_core::ecs::resources::ItemInstancePool;
    use byroredux_physics::{PhysicsWorld, RapierHandles};
    use byroredux_scripting::SceneAliasCandidate;

    let mut world = World::new();
    world.register::<Transform>();
    world.register::<GlobalTransform>();
    world.register::<CollisionShape>();
    world.register::<RigidBodyData>();
    world.register::<RapierHandles>();
    world.register::<PickedUp>();
    world.register::<Inventory>();
    world.register::<FormIdComponent>();
    world.register::<PhysicsSourceForm>();
    world.register::<SceneAliasCandidate>();
    world.insert_resource(PhysicsWorld::new());
    world.insert_resource(FormIdPool::new());
    world.insert_resource(ItemInstancePool::new());
    world.insert_resource(
        crate::cell_loader::reference_state::PersistentReferenceStates::default(),
    );

    let id = world
        .resource_mut::<FormIdPool>()
        .intern(FormIdPair {
            plugin: PluginId::from_filename("FalloutNV"),
            local: LocalFormId(0x1234),
        });

    // The player and the placement.
    let player = world.spawn();
    world.insert(player, Inventory::new());
    let target = world.spawn();
    world.insert(target, FormIdComponent(id));
    world.insert(
        target,
        SceneAliasCandidate {
            reference_form_id: 0xC0DE_1234,
            base_form_id: 0x5678,
            ..Default::default()
        },
    );

    // The placement's collision proxy: standalone, tagged with the
    // placement's stable form id, and registered into Rapier exactly
    // as `physics_sync_system` would.
    let collider: EntityId = world.spawn();
    let position = Vec3::new(1.0, 0.5, 2.0);
    world.insert(collider, Transform::new(position, Quat::IDENTITY, 1.0));
    world.insert(
        collider,
        GlobalTransform {
            translation: position,
            ..GlobalTransform::IDENTITY
        },
    );
    world.insert(
        collider,
        CollisionShape::Cuboid {
            half_extents: Vec3::new(4.0, 4.0, 4.0),
        },
    );
    world.insert(collider, RigidBodyData::static_body());
    world.insert(collider, PhysicsSourceForm(id));

    // A second item behind the first, in the aim line, with its own
    // placement and collider.
    let behind = world.spawn();
    let behind_id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
        plugin: PluginId::from_filename("FalloutNV"),
        local: LocalFormId(0x2345),
    });
    world.insert(behind, FormIdComponent(behind_id));
    world.insert(
        behind,
        SceneAliasCandidate {
            reference_form_id: 0xC0DE_2345,
            base_form_id: 0x5678,
            ..Default::default()
        },
    );

    assert_eq!(
        byroredux_physics::register_newcomers_and_refresh_queries(&world),
        1,
        "the fixture's collider must register"
    );
    assert_eq!(world.resource::<PhysicsWorld>().body_count(), 1);

    // The catalog must know the base for the item to be a pickup
    // target.
    let mut entries = rustc_hash::FxHashMap::default();
    entries.insert(
        0x5678u32,
        InventoryItemDefinition {
            name: "Bottle".to_string(),
            category: "Misc",
            value: 1,
            weight: 0.1,
            details: String::new(),
            equip_target: None,
            weapon_damage: None,
            weapon_reach: 0.0,
            weapon_speed: 0.0,
            weapon_sound: None,
            weapon_sneak: None,
        },
    );
    world.insert_resource(InventoryCatalog {
        restorations: rustc_hash::FxHashMap::default(),
        script_effects: rustc_hash::FxHashMap::default(),
        entries,
        containers: rustc_hash::FxHashSet::default(),
        player_base_form_id: 0x14,
        chems: Default::default(),
        addictions: Default::default(),
        addiction_usage_threshold: 70.0,
        radiation_value: None,
    });

    assert!(pickup_loot(&world, player, target), "the front item must be pickable");
    assert_eq!(
        world.resource::<PhysicsWorld>().body_count(),
        0,
        "the taken item's body must leave the solver"
    );
    // The behind item was never picked up (no `PersistentReferenceStates`
    // restock here — just the collider bookkeeping): its collider never
    // existed, and the taken item's body is the only one that left.
    assert!(!pickup_loot(&world, player, target), "already picked up");
    assert_eq!(
        world.resource::<PhysicsWorld>().body_count(),
        0,
        "the taken item's body stays gone"
    );
}

#[test]
fn add_item_merges_same_base_and_appends_new_rows() {
    let (world, player) = fixture();
    let first = add_item(&world, 0xABCD, 2).expect("player inventory present");
    let merged = add_item(&world, 0xABCD, 1).expect("player inventory present");
    assert_eq!(
        first, merged,
        "a same-base add must merge, not grow a second row"
    );
    let appended = add_item(&world, 0xDBBA, 1).expect("player inventory present");
    assert_ne!(appended, first, "a new base lands in its own row");
    let inventory = world.get::<Inventory>(player).unwrap();
    assert_eq!(inventory.items.len(), 5);
    let merged_row = &inventory.items[first.0 as usize];
    assert_eq!((merged_row.base_form_id, merged_row.count), (0xABCD, 3));
}

/// A script's `player.equipitem <weapon>` (VCG02's tutorial hands over a Varmint Rifle that way)
/// is carried out through the menu's own equip door; armor and absent items are not this path's,
/// and a weapon that is already wielded is not toggled off.
#[test]
fn a_script_weapon_equip_is_queued_through_the_menu_door() {
    let (mut world, player) = fixture();
    world.insert_resource(PendingInventoryActions::default());
    world.insert_resource(byroredux_scripting::PendingNonArmorEquips::default());
    let request = |world: &World, actor, form| {
        world.resource_mut::<byroredux_scripting::PendingNonArmorEquips>().0.push((actor, form, byroredux_scripting::hands::Hand::Right));
    };

    // The fixture's row 2 is the Iron Sword; row 0 is armor, row 1 a stack of misc.
    request(&world, player, 0x9ABC);
    request(&world, player, 0x1234);
    request(&world, player, 0xDEAD);
    request(&world, player + 1, 0x9ABC);
    drain_pending_inventory_actions(&mut world);
    assert!(world.resource::<byroredux_scripting::PendingNonArmorEquips>().0.is_empty());
    {
        let slots = world.get::<EquipmentSlots>(player).unwrap();
        assert_eq!(slots.weapon.map(|index| index.0), Some(2), "the sword is wielded through ToggleEquip");
        assert_eq!(slots.occupants[12], None, "the armor request was not this path's");
    }
    assert!(world.get::<EquippedWeapon>(player).is_some(), "and its runtime state follows");

    // Asking again for the wielded weapon must not toggle it off.
    request(&world, player, 0x9ABC);
    drain_pending_inventory_actions(&mut world);
    assert_eq!(world.get::<EquipmentSlots>(player).unwrap().weapon.map(|index| index.0), Some(2));
}

/// #7232 — `inv.equip` takes the first row that holds the item, as `inv.use` and `inv.drop` do: a row of the form
/// zeroed in place (rows keep their position) is passed over for a later live one, rather than queued and refused.
#[test]
fn queued_equip_skips_a_zeroed_row_for_a_live_one() {
    let (mut world, player) = fixture();
    world.insert_resource(PendingInventoryActions::default());
    world.get_mut::<Inventory>(player).unwrap().items[0].count = 0;
    let live = {
        let inventory = world.get_mut::<Inventory>(player).unwrap();
        inventory.items.push(ItemStack::new(0x1234, 1));
        inventory.items.len() - 1
    };
    let message = queue_equip_by_form_id(&world, 0x1234).expect("a live row exists");
    assert!(message.contains(&format!("row {live}")), "{message}");
    assert!(matches!(
        world.resource::<PendingInventoryActions>().0.as_slice(),
        [byroredux_native_ui::InventoryAction::ToggleEquip { index }] if *index as usize == live
    ));
}

#[test]
fn queued_equip_drains_through_the_canonical_action() {
    let (mut world, player) = fixture();
    world.insert_resource(PendingInventoryActions::default());

    // The fixture's row 0 is the Iron Armor (equip target biped 1<<12).
    let message =
        queue_equip_by_form_id(&world, 0x1234).expect("the row exists");
    assert!(message.contains("row 0"), "{message}");
    assert!(
        queue_equip_by_form_id(&world, 0xDEAD).is_err(),
        "a form with no row must be refused at the queue, not silently dropped"
    );
    assert_eq!(world.resource::<PendingInventoryActions>().0.len(), 1);

    drain_pending_inventory_actions(&mut world);
    assert!(
        world.resource::<PendingInventoryActions>().0.is_empty(),
        "the drain empties the queue"
    );
    let slots = world.get::<EquipmentSlots>(player).unwrap();
    assert_eq!(slots.occupants[12].map(|index| index.0), Some(0));
    let batch = world
        .get::<byroredux_scripting::EquipmentEventBatch>(player)
        .expect("toggle_equip emitted the canonical batch");
    assert!(
        batch.0.iter().any(|change| change.item_form_id == 0x1234 && change.equipped),
        "the canonical batch is what the mid-life gear detection reads"
    );
}

/// One ALCH (form 10) of scripted effects (script 0x500 each), header and per-effect shape varied.
fn scripted_potion(simple_header: bool, effects: Vec<byroredux_plugin::esm::records::items::ConsumableEffect>) -> EsmIndex {
    let mut index = EsmIndex { game: byroredux_plugin::esm::reader::GameKind::Fallout3NV, ..Default::default() };
    index.items.insert(
        10,
        byroredux_plugin::esm::records::ItemRecord {
            form_id: 10,
            common: Default::default(),
            kind: ItemKind::Aid {
                magic_effects: Vec::new(),
                addiction_chance: 0.0,
                withdrawal_effect: None,
                immediate_effects: None,
                authored_effects: Some(effects),
                simple_consumption_header: simple_header,
                medicine: false,
                food: false,
            },
        },
    );
    index
}

fn effect(script: u32) -> byroredux_plugin::esm::records::items::ConsumableEffect {
    byroredux_plugin::esm::records::items::ConsumableEffect {
        effect: byroredux_plugin::esm::records::MagicEffectItem {
            effect_form_id: 20,
            magnitude: 5.0,
            script_form_id: script,
            ..Default::default()
        },
        delivery: Some(0),
        actor_value_cache: None,
        conditions: Vec::new(),
        condition_flags: Vec::new(),
    }
}

/// #6229 — the caster path keeps the restoration plan's all-or-nothing rule: a poison/addiction
/// header, an effect-local CTDA, a non-self delivery, or one unmodelled sibling refuses the item.
#[test]
fn caster_effects_refuse_what_the_runtime_cannot_play_whole() {
    let ok = scripted_potion(true, vec![effect(0x500), effect(0x501)]);
    assert_eq!(caster_effects(&ok, 10, false).map(|effects| effects.len()), Some(2));

    let poison = scripted_potion(false, vec![effect(0x500)]);
    assert!(caster_effects(&poison, 10, false).is_none(), "a non-simple header is refused");

    // #6610 — a plain effect-local CTDA travels with its effect and is evaluated when the item is used...
    let mut gated = effect(0x500);
    gated.conditions.push(Default::default());
    gated.condition_flags.push(0);
    let carried = caster_effects(&scripted_potion(true, vec![gated]), 10, false).expect("a plain CTDA is carried");
    assert_eq!((carried.len(), carried[0].conditions.len()), (1, 1));
    // ...but one the evaluator could never honour (an alias / global / swap-subject flag, a text parameter) still
    // refuses the item whole.
    for bad_flags in [0x02u8, 0x04, 0x08, 0x10] {
        let mut flagged = effect(0x500);
        flagged.conditions.push(Default::default());
        flagged.condition_flags.push(bad_flags);
        assert!(caster_effects(&scripted_potion(true, vec![flagged]), 10, false).is_none(), "flags {bad_flags:#x} are refused");
    }
    let mut texty = effect(0x500);
    texty.conditions.push(byroredux_plugin::esm::records::condition::Condition { param_1_text: Some(byroredux_plugin::esm::records::condition::ConditionStringId::from_text("x")), ..Default::default() });
    texty.condition_flags.push(0);
    assert!(caster_effects(&scripted_potion(true, vec![texty]), 10, false).is_none(), "a text parameter is refused");

    let mut touch = effect(0x500);
    touch.delivery = Some(1);
    assert!(caster_effects(&scripted_potion(true, vec![touch]), 10, false).is_none(), "touch is refused");

    let partial = scripted_potion(true, vec![effect(0x500), effect(0)]);
    assert!(caster_effects(&partial, 10, false).is_none(), "an unmodelled sibling refuses the item");
    // Planned: the plan applies the non-scripted effect, the caster runs only the script.
    assert_eq!(caster_effects(&partial, 10, true).map(|effects| effects.len()), Some(1));
}

/// #8145 — an FO3 / FNV ingestible with an addiction chance and a valid withdrawal `SPEL` is admitted:
/// its hard-coded `UMON` usage monitor is carried through `caster_effects` (even for a planned item),
/// its rule reaches the catalog with the per-use UMON magnitude, and a malformed withdrawal refuses it.
#[test]
fn an_addictive_chem_carries_its_umon_effect_and_catalog_rule() {
    use byroredux_plugin::esm::records::items::ConsumableEffect;
    use byroredux_plugin::esm::records::{MagicEffectItem, SpellType, SpelRecord};
    let umon = ConsumableEffect {
        effect: MagicEffectItem {
            effect_form_id: byroredux_scripting::magic_effects::UMON_EFFECT,
            magnitude: 30.0,
            duration: 108_000,
            ..Default::default()
        },
        delivery: Some(0),
        actor_value_cache: None,
        conditions: Vec::new(),
        condition_flags: Vec::new(),
    };
    let cases = [
        (0x6000, SpellType::Addiction, true),
        (0x6000, SpellType::Spell, false),
    ];
    for (spell, spell_type, admitted) in cases {
        let mut index = scripted_potion(true, vec![effect(0x500), umon.clone()]);
        if let ItemKind::Aid { magic_effects, addiction_chance, withdrawal_effect, .. } =
            &mut index.items.get_mut(&10).unwrap().kind
        {
            magic_effects.push(byroredux_scripting::magic_effects::UMON_EFFECT);
            *addiction_chance = 0.2;
            *withdrawal_effect = Some(spell);
        }
        index.spells.insert(spell, SpelRecord { form_id: spell, spell_type, ..Default::default() });
        let effects = caster_effects(&index, 10, false);
        assert_eq!(effects.is_some(), admitted, "{spell_type:?}");
        if !admitted {
            continue;
        }
        let effects = effects.unwrap();
        assert_eq!(effects.len(), 2, "the script effect and the UMON monitor both start");
        assert_eq!(effects[1].effect.mgef, byroredux_scripting::magic_effects::UMON_EFFECT);
        // The monitor is not skipped by the restoration plan: it stays beside the script effect.
        assert_eq!(caster_effects(&index, 10, true).map(|effects| effects.len()), Some(2));
        let mut world = World::new();
        install_catalog(&mut world, &index);
        let catalog = world.resource::<InventoryCatalog>();
        assert!(catalog.script_effects.contains_key(&10));
        assert_eq!(
            catalog.addictions.get(&10),
            Some(&AddictionRule {
                chance: 0.2,
                withdrawal: spell,
                usage_monitor: true,
                usage_magnitude: 30.0,
            })
        );
        assert_eq!(catalog.addiction_usage_threshold, 70.0, "the GECK default without the GMST");
    }
}

/// #7045 — an Oblivion restore potion (`ALCH` with an `REHE` effect code) is admitted by the catalog and its
/// effect is the value change the caster runtime applies to the player's installed Health, where the
/// Fallout-only parse and header gates refused every Oblivion ingestible.
#[test]
fn an_oblivion_restore_potion_is_catalogued_with_its_health_effect() {
    use byroredux_plugin::esm::reader::{GlobalSlot, SubRecord};
    use byroredux_plugin::esm::records::{parse_alch_for_game, parse_mgef_for_game};
    let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: byroredux_core::character::CharacterRulesProfile::OBLIVION, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
    let health = index.actor_value_form_id("Health").unwrap();
    // REHE: a self effect on the actor value its DATA names (Health, index 8).
    let mut mgef = vec![0u8; 36];
    mgef[..4].copy_from_slice(&((1u32 << 24) | 0x10).to_le_bytes());
    mgef[8..12].copy_from_slice(&8u32.to_le_bytes());
    index.magic_effects.insert(0x10, parse_mgef_for_game(0x10, &[SubRecord { sub_type: *b"DATA", data: mgef }], GameKind::Oblivion, &None));
    index.magic_effects_by_code.insert(*b"REHE", 0x10);
    let mut efit = b"REHE".to_vec();
    for word in [25u32, 0, 0, 0] {
        efit.extend(word.to_le_bytes());
    }
    efit.extend((-1i32).to_le_bytes());
    let subs = [
        SubRecord { sub_type: *b"ENIT", data: vec![0; 8] },
        SubRecord { sub_type: *b"EFID", data: b"REHE".to_vec() },
        SubRecord { sub_type: *b"EFIT", data: efit },
    ];
    index.items.insert(0x98496, parse_alch_for_game(0x98496, &subs, GameKind::Oblivion, &None));

    let effects = caster_effects(&index, 0x98496, false).expect("the potion is a simple self consumable");
    assert_eq!(effects.len(), 1);
    let value = effects[0].effect.value.expect("a modelled value effect");
    assert_eq!((value.actor_value, value.amount, value.recover), (health, 25.0, false));
    assert_eq!(effects[0].effect.duration, 0.0, "instant");

    let mut world = World::new();
    install_catalog(&mut world, &index);
    assert!(world.resource::<InventoryCatalog>().script_effects.contains_key(&0x98496));
}

/// #7045 — the real `Oblivion.esm` ingestibles through the catalog: how many of the 253 `ALCH` are admitted, and
/// which are refused (a touch / target / area effect, an effect the runtime does not model, a script).
#[test]
#[ignore = "needs installed Oblivion.esm"]
fn real_oblivion_ingestibles_census() {
    use byroredux_plugin::esm::reader::GlobalSlot;
    let path = byroredux_plugin::esm::test_paths::oblivion_data_dir().join("Oblivion.esm");
    let mut index = byroredux_plugin::esm::parse_esm(&std::fs::read(path).expect("Oblivion.esm")).unwrap();
    let free = (0u8..=0xfb).find(|slot| !index.record_types.keys().any(|id| (id >> 24) as u8 == *slot)).unwrap();
    index.install_oblivion_actor_values(GlobalSlot::Regular(free)).unwrap();
    let mut world = World::new();
    install_catalog(&mut world, &index);
    let catalog = world.resource::<InventoryCatalog>();
    let aids: Vec<_> = index.items.iter().filter(|(_, item)| matches!(item.kind, ItemKind::Aid { .. })).collect();
    let admitted = aids.iter().filter(|(id, _)| catalog.script_effects.contains_key(id) || catalog.restorations.contains_key(id)).count();
    let mut refused = std::collections::BTreeMap::<&str, Vec<String>>::new();
    for (id, item) in &aids {
        if catalog.script_effects.contains_key(id) || catalog.restorations.contains_key(id) {
            continue;
        }
        let ItemKind::Aid { authored_effects, simple_consumption_header, .. } = &item.kind else { continue };
        let why = match (authored_effects, simple_consumption_header) {
            (None, _) => "no authored chain (incomplete, or none)",
            (_, false) => "header not simple (a script)",
            (Some(effects), true) if effects.iter().any(|e| e.delivery != Some(0)) => "touch or target delivery",
            (Some(effects), true) if effects.iter().any(|e| e.effect.area != 0) => "an area effect",
            _ => "an effect the runtime does not model",
        };
        refused.entry(why).or_default().push(format!("{:08X} {}", id, item.common.editor_id));
    }
    eprintln!("[Oblivion/ingestibles] {} ALCH, {admitted} admitted", aids.len());
    for (why, items) in &refused {
        eprintln!("  refused ({}): {why}: {:?}", items.len(), &items[..items.len().min(6)]);
    }
    assert_eq!((aids.len(), admitted), (253, 239), "Oblivion.esm's ingestible census moved");
    assert_eq!(refused.values().map(Vec::len).collect::<Vec<_>>(), vec![11, 3], "the refusals moved: {refused:?}");
    assert!(catalog.script_effects.contains_key(&0x98496), "PotionRestoreHealth is admitted");
}

/// A scripted ingestible whose one effect is gated on `condition` for the player, used from the fixture inventory.
fn gated_script_use(condition: byroredux_plugin::esm::records::condition::Condition) -> (MutationResult, usize) {
    use byroredux_scripting::magic_effects::{ActiveMagicEffects, CastEffect};
    let (mut world, player) = restorative_fixture();
    byroredux_scripting::register(&mut world);
    world.register::<byroredux_scripting::SceneAliasCandidate>();
    world.insert(player, byroredux_scripting::SceneAliasCandidate { base_form_id: 7, ..Default::default() });
    world.get_mut::<Inventory>(player).unwrap().items[1] = ItemStack::new(0x6000, 1);
    {
        let mut catalog = world.resource_mut::<InventoryCatalog>();
        catalog.entries.insert(
            0x6000,
            InventoryItemDefinition {
                name: "Nuka-Cola".to_owned(),
                category: "Aid",
                value: 1,
                weight: 1.0,
                details: String::new(),
                equip_target: None,
                weapon_damage: None,
                weapon_reach: 0.0,
                weapon_speed: 0.0,
                weapon_sound: None,
                weapon_sneak: None,
            },
        );
        catalog.script_effects.insert(
            0x6000,
            vec![GatedCastEffect {
                effect: CastEffect { mgef: 20, script: 0x500, duration: 5.0, magnitude: 1.0, value: None, conditions: None, range: Default::default(), area: 0.0 },
                conditions: vec![condition],
                hostile: false,
            }],
        );
    }
    let result = apply_action(&mut world, byroredux_native_ui::InventoryAction::Consume { index: 1, form_id: 0x6000 });
    let active = world.get::<ActiveMagicEffects>(player).map_or(0, |effects| effects.0.len());
    (result, active)
}

/// #6610 — New Vegas's Nuka-Cola authors its script effect `GetIsID(player) == 1`; refusing every conditioned
/// effect left it unusable (`consume_item` Unavailable, no effect, item kept). The condition is now read when the
/// item is used: it holds for the player (effect starts, item spent), fails for another base (the effect is
/// left out, and an item that would do nothing is refused), and an unreadable term refuses the item whole.
#[test]
fn a_scripted_effect_gated_on_the_user_is_evaluated_at_use() {
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    let is_id = |base: u32| Condition {
        function_index: 72, // GetIsID
        param_1: base,
        comparator: ComparisonOp::Eq,
        comparand: ConditionValue::Literal(1.0),
        ..Default::default()
    };
    assert_eq!(gated_script_use(is_id(7)), (MutationResult::Consumed, 1), "the user is base 7: the effect starts");
    assert_eq!(gated_script_use(is_id(8)).0, MutationResult::Unavailable, "another base: nothing would happen");
    assert_eq!(
        gated_script_use(Condition { function_index: 999_999, ..Default::default() }).0,
        MutationResult::Unavailable,
        "an uncatalogued function cannot be read: the item is refused whole",
    );
}

/// #6229 — an installed catalog lists a refused item as neither consumable nor described as usable.
#[test]
fn a_refused_caster_item_is_unavailable_in_the_catalog() {
    let mut world = World::new();
    install_catalog(&mut world, &scripted_potion(false, vec![effect(0x500)]));
    let catalog = world.resource::<InventoryCatalog>();
    assert!(!catalog.script_effects.contains_key(&10) && !catalog.restorations.contains_key(&10));
    assert_eq!(catalog.entries[&10].details, "Consumable (effects unavailable)");
}

/// M43 — dropping an item: it leaves the inventory, a created reference of the base stands at the
/// player's spot, and once that reference has spawned the Story Manager's `REMP` is raised with the
/// reference in `R2` (a drop that never spawns raises nothing).
#[test]
fn dropping_an_item_creates_a_reference_and_raises_remove_from_player() {
    use byroredux_core::ecs::components::GlobalTransform;
    let (mut world, player) = fixture();
    byroredux_scripting::register(&mut world);
    world.register::<GlobalTransform>();
    world.insert(player, GlobalTransform { translation: byroredux_core::math::Vec3::new(10.0, 2.0, -30.0), ..Default::default() });
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.insert_resource(byroredux_scripting::CreatedReferences::default());
    world.insert_resource(PendingDroppedItems::default());
    world.insert_resource(crate::cell_loader::created::CreatedReferenceEntities::default());
    world.insert_resource(crate::cell_loader::CurrentCellContext {
        cell_editor_id: "Whiterun".to_owned(),
        esm_path: String::new(),
        masters: Vec::new(),
    });
    world.resource_mut::<InventoryCatalog>().containers.clear();

    let action = byroredux_native_ui::InventoryAction::Drop { index: 1, form_id: 0x5678 };
    assert_eq!(apply_action(&mut world, action), MutationResult::Dropped);
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 11);

    let created = world.resource::<byroredux_scripting::CreatedReferences>();
    let record = created.iter().next().expect("one created reference").clone();
    drop(created);
    assert_eq!(record.base, 0x5678);
    let placement = record.placement.expect("placed where the player stands");
    assert_eq!(placement.position_zup, [10.0, 30.0, 2.0], "Y-up (10, 2, -30) is Z-up (10, 30, 2)");

    // Not spawned yet: nothing raised.
    dropped_item_story_event_system(&world, 0.1);
    let raised = |world: &World| {
        world
            .query::<byroredux_scripting::story_manager::StoryEvent>()
            .map(|events| events.iter().filter(|(_, e)| e.mnemonic == *b"REMP").count())
            .unwrap_or(0)
    };
    assert_eq!(raised(&world), 0);

    // Spawned: REMP, once, with the reference in R2.
    let item = world.spawn();
    world.resource_mut::<crate::cell_loader::created::CreatedReferenceEntities>().0.insert(record.form_id, item);
    dropped_item_story_event_system(&world, 0.1);
    dropped_item_story_event_system(&world, 0.1);
    assert_eq!(raised(&world), 1);
    let event = world
        .query::<byroredux_scripting::story_manager::StoryEvent>()
        .and_then(|events| events.iter().map(|(_, e)| *e).find(|e| e.mnemonic == *b"REMP"))
        .unwrap();
    assert_eq!((event.slots().reference_2, event.slots().values), (Some(item), [4, 0]));

    // An equipped row cannot be dropped, nor a base the pickup path would not take.
    world.get_mut::<EquipmentSlots>(player).unwrap().equip(1 << 12, InventoryIndex(0));
    assert_eq!(
        apply_action(&mut world, byroredux_native_ui::InventoryAction::Drop { index: 0, form_id: 0x1234 }),
        MutationResult::Unavailable
    );
}

/// #7546 (and #7343) — an instanced row can be dropped, and the item comes back from the floor with the same
/// quality and condition: the created reference carries the `ItemInstance`, also through a save, and the pickup
/// moves it back into the pool. A row that keeps items keeps its own instance.
#[test]
fn a_dropped_item_keeps_its_instance_through_pickup() {
    use byroredux_core::ecs::components::GlobalTransform;
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    let (mut world, player) = fixture();
    byroredux_scripting::register(&mut world);
    world.register::<GlobalTransform>();
    world.register::<PickedUp>();
    world.insert(player, GlobalTransform::default());
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.insert_resource(byroredux_scripting::CreatedReferences::default());
    world.insert_resource(PendingDroppedItems::default());
    world.insert_resource(crate::cell_loader::created::CreatedReferenceEntities::default());
    world.insert_resource(crate::cell_loader::CurrentCellContext {
        cell_editor_id: "Whiterun".to_owned(),
        esm_path: String::new(),
        masters: Vec::new(),
    });
    world.resource_mut::<InventoryCatalog>().containers.clear();
    let state = ItemInstance { quality: 3, condition: Some(0.4), ..Default::default() };
    let mut pool = ItemInstancePool::new();
    let instance = pool.allocate(state.clone());
    world.insert_resource(pool);
    world.get_mut::<Inventory>(player).unwrap().items[2].instance = Some(instance);

    // Drop the only item of the instanced row: the reference takes the state and the slot is freed.
    let drop_it = byroredux_native_ui::InventoryAction::Drop { index: 2, form_id: 0x9ABC };
    assert_eq!(apply_action(&mut world, drop_it), MutationResult::Dropped);
    let row = world.get::<Inventory>(player).unwrap().items[2];
    assert_eq!((row.count, row.instance), (0, None));
    assert_eq!(world.resource::<ItemInstancePool>().live_count(), 0);
    let record = world.resource::<byroredux_scripting::CreatedReferences>().iter().next().expect("on the floor").clone();
    assert_eq!(record.instance, Some(state.clone()));

    // The carried state is part of the saved record.
    let saved = serde_json::to_string(&*world.resource::<byroredux_scripting::CreatedReferences>()).unwrap();
    let reloaded: byroredux_scripting::CreatedReferences = serde_json::from_str(&saved).unwrap();
    assert_eq!(reloaded.iter().next().and_then(|record| record.instance.clone()), Some(state.clone()));
    world.insert_resource(reloaded);

    // Pick the spawned reference up: the same state is back on a row, and the reference gives it up.
    let item = world.spawn();
    world.insert(
        item,
        byroredux_scripting::SceneAliasCandidate {
            reference_form_id: record.form_id,
            base_form_id: 0x9ABC,
            ..Default::default()
        },
    );
    assert!(pickup_loot(&world, player, item));
    let held = world
        .get::<Inventory>(player)
        .unwrap()
        .items
        .iter()
        .find(|row| row.base_form_id == 0x9ABC && row.count > 0)
        .copied()
        .expect("the item is back");
    let held_id = held.instance.expect("instanced again");
    assert_eq!(world.resource::<ItemInstancePool>().get(held_id), Some(&state));
    assert!(world
        .resource::<byroredux_scripting::CreatedReferences>()
        .iter()
        .all(|record| record.instance.is_none()));

    // A stack sharing one instance: the dropped item carries a copy and the rest keep theirs.
    let shared = world.resource_mut::<ItemInstancePool>().allocate(state.clone());
    {
        let inventory = world.get_mut::<Inventory>(player).unwrap();
        inventory.items[1].instance = Some(shared);
    }
    let before = world.get::<Inventory>(player).unwrap().items[1].count;
    let one_of_many = byroredux_native_ui::InventoryAction::Drop { index: 1, form_id: 0x5678 };
    assert_eq!(apply_action(&mut world, one_of_many), MutationResult::Dropped);
    let row = world.get::<Inventory>(player).unwrap().items[1];
    assert_eq!((row.count, row.instance), (before - 1, Some(shared)));
    assert_eq!(world.resource::<ItemInstancePool>().get(shared), Some(&state));
    assert!(world
        .resource::<byroredux_scripting::CreatedReferences>()
        .iter()
        .any(|record| record.base == 0x5678 && record.instance == Some(state.clone())));
}

/// M43 — an improved weapon (quality in its item instance) hits harder by the quality's rating bonus when it is
/// equipped; an unimproved copy of the same base does not.
#[test]
fn an_improved_weapons_instance_adds_its_quality_bonus_to_the_equipped_damage() {
    use byroredux_core::ecs::components::{EquippedWeapon, InventoryIndex};
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    const SWORD: u32 = 0x13989;
    let mut world = World::new();
    world.register::<Inventory>();
    world.register::<EquippedWeapon>();
    let player = world.spawn();
    let mut pool = ItemInstancePool::new();
    let improved = pool.allocate(ItemInstance { quality: 3, ..Default::default() }); // Exquisite: +5 damage
    world.insert_resource(pool);
    let mut inventory = Inventory::new();
    inventory.push(ItemStack::new(SWORD, 1));
    inventory.push(ItemStack { base_form_id: SWORD, count: 1, instance: Some(improved) });
    world.insert(player, inventory);
    world.insert_resource(InventoryCatalog {
        restorations: Default::default(),
        script_effects: Default::default(),
        containers: Default::default(),
        player_base_form_id: PLAYER_NPC_FORM_ID,
        chems: Default::default(),
        addictions: Default::default(),
        addiction_usage_threshold: 70.0,
        radiation_value: None,
        entries: FxHashMap::from_iter([(
            SWORD,
            InventoryItemDefinition {
                name: "Steel Sword".to_owned(),
                category: "Weapon",
                value: 45,
                weight: 10.0,
                details: String::new(),
                equip_target: None,
                weapon_damage: Some(8.0),
                weapon_reach: 0.0,
                weapon_speed: 0.0,
                weapon_sound: None,
                weapon_sneak: None,
            },
        )]),
    });
    super::actions::reconcile_equipped_weapon(&mut world, player, Some(InventoryIndex(0)));
    assert_eq!(world.get::<EquippedWeapon>(player).unwrap().damage, 8.0, "the plain sword");
    super::actions::reconcile_equipped_weapon(&mut world, player, Some(InventoryIndex(1)));
    assert_eq!(world.get::<EquippedWeapon>(player).unwrap().damage, 13.0, "8 + the Exquisite bonus of 5");
}

/// M43 — the inventory page shows an improved item's quality, its rating bonus and its raised value; a plain copy
/// of the same base is untouched.
#[test]
fn the_inventory_snapshot_shows_an_improved_weapons_quality_and_value() {
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    const SWORD: u32 = 0x13989;
    let mut world = World::new();
    world.register::<Inventory>();
    world.register::<EquipmentSlots>();
    let player = world.spawn();
    let mut pool = ItemInstancePool::new();
    let improved = pool.allocate(ItemInstance { quality: 2, ..Default::default() }); // Superior: +3 damage, value x1.333
    world.insert_resource(pool);
    let mut inventory = Inventory::new();
    inventory.push(ItemStack::new(SWORD, 1));
    inventory.push(ItemStack { base_form_id: SWORD, count: 1, instance: Some(improved) });
    world.insert(player, inventory);
    world.insert(player, EquipmentSlots::new());
    world.insert_resource(PlayerEntity(Some(player)));
    world.insert_resource(InventoryCatalog {
        restorations: Default::default(),
        script_effects: Default::default(),
        containers: Default::default(),
        player_base_form_id: PLAYER_NPC_FORM_ID,
        chems: Default::default(),
        addictions: Default::default(),
        addiction_usage_threshold: 70.0,
        radiation_value: None,
        entries: FxHashMap::from_iter([(
            SWORD,
            InventoryItemDefinition {
                name: "Steel Sword".to_owned(),
                category: "Weapon",
                value: 45,
                weight: 10.0,
                details: "Damage 8".to_owned(),
                equip_target: Some(EquipTarget::Weapon),
                weapon_damage: Some(8.0),
                weapon_reach: 0.0,
                weapon_speed: 0.0,
                weapon_sound: None,
                weapon_sneak: None,
            },
        )]),
    });
    let items = super::actions::snapshot(&world).expect("snapshot").items;
    let plain = items.iter().find(|item| item.index == 0).unwrap();
    let better = items.iter().find(|item| item.index == 1).unwrap();
    assert_eq!((plain.value, plain.details.as_str()), (45, "Damage 8"));
    assert_eq!(better.value, 60, "45 x 1.333");
    assert_eq!(better.details, "Damage 8 | Improved: Superior (+3 damage)");
}

/// #6942 — a weapon that is no longer equipped is not out: losing the equipped weapon clears the
/// `WeaponDrawn` mark its first attack set, so `IsWeaponOut` reads 0.
#[test]
fn unequipping_the_weapon_puts_it_away() {
    use byroredux_scripting::obscript_state::{is_weapon_out, WeaponDrawn};
    let mut world = World::new();
    world.register::<EquippedWeapon>();
    world.register::<WeaponDrawn>();
    let player = world.spawn();
    world.insert(
        player,
        EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1234, damage: 10.0, reach: 0.0, speed: 0.0 },
    );
    world.insert(player, WeaponDrawn);
    assert!(is_weapon_out(&world, player));
    super::actions::reconcile_equipped_weapon(&mut world, player, None);
    assert!(world.get::<EquippedWeapon>(player).is_none());
    assert!(!is_weapon_out(&world, player), "an unequipped weapon is not out");
}

/// Player-archery BOW-AMM-001: equipping an arrow type sets the player's arrow slot, choosing it again puts it away,
/// choosing another replaces it, and a game with no bow rules refuses (`inv.equip` on an arrow reaches this).
#[test]
fn equipping_an_arrow_type_sets_replaces_and_clears_the_slot() {
    use byroredux_core::ecs::components::EquippedAmmo;
    let mut world = World::new();
    world.register::<EquippedAmmo>();
    world.insert_resource(byroredux_core::character::BowModel::OBLIVION);
    let player = world.spawn();
    const IRON: u32 = 0x17829;
    const STEEL: u32 = 0x1782A;
    assert_eq!(actions::toggle_equipped_ammo(&mut world, player, IRON), actions::MutationResult::Equipped);
    assert_eq!(world.get::<EquippedAmmo>(player).map(|slot| slot.0), Some(Some(IRON)));
    assert_eq!(actions::toggle_equipped_ammo(&mut world, player, STEEL), actions::MutationResult::Equipped);
    assert_eq!(world.get::<EquippedAmmo>(player).map(|slot| slot.0), Some(Some(STEEL)), "another type replaces it");
    assert_eq!(actions::toggle_equipped_ammo(&mut world, player, STEEL), actions::MutationResult::Unequipped);
    assert_eq!(world.get::<EquippedAmmo>(player).map(|slot| slot.0), Some(None), "put away writes None, not a removal");
    world.remove_resource::<byroredux_core::character::BowModel>();
    assert_eq!(actions::toggle_equipped_ammo(&mut world, player, IRON), actions::MutationResult::Unavailable);
}

/// Hand Equipment #7398 — the equip-slot rules through the menu's actions: a sword right and a dagger
/// left; a shield takes the left hand off the dagger; a two-handed sword takes the shield off; a
/// left-hand dagger takes the two-hander off; a second dagger of the stack goes into the right; the
/// left toggle takes off only the left; a single sword moved left leaves the right empty.
#[test]
fn hands_follow_the_equip_slot_rules() {
    use byroredux_core::form_id::PluginId;
    use byroredux_native_ui::InventoryAction::{EquipLeft, ToggleEquip};
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_plugin::esm::records::SlotHands;
    use byroredux_scripting::hands::{hand_item, Hand, HandCatalog, HandWeapon};
    use byroredux_scripting::papyrus_demo::PapyrusPlayerEntity;
    use byroredux_scripting::quest_stages::QuestStageState;
    use byroredux_scripting::{LoadOrderIdentity, ScriptGame};
    const DAGGER: u32 = 0xD1;
    const GREATSWORD: u32 = 0xD2;
    const SHIELD: u32 = 0xD3;
    const LEFT_SWORD: u32 = 0xD4;
    const BOW: u32 = 0xD5;
    const TORCH: u32 = 0xD6;
    const SPELL: u32 = 0xD7;
    const RIGHT_SWORD: u32 = 0x9ABC;
    let (mut world, player) = fixture();
    let (left_sword, bow, torch) = {
        let mut inventory = world.query_mut::<Inventory>().unwrap();
        let inventory = inventory.get_mut(player).unwrap();
        inventory.push(ItemStack::new(DAGGER, 2)); // 3
        inventory.push(ItemStack::new(GREATSWORD, 1)); // 4
        inventory.push(ItemStack::new(SHIELD, 1)); // 5
        (
            inventory.push(ItemStack::new(LEFT_SWORD, 1)).0,
            inventory.push(ItemStack::new(BOW, 1)).0,
            inventory.push(ItemStack::new(TORCH, 1)).0,
        )
    };
    {
        let mut catalog = world.resource_mut::<InventoryCatalog>();
        let item = |name: &str, category: &'static str, target| InventoryItemDefinition {
            name: name.to_owned(),
            category,
            value: 1,
            weight: 1.0,
            details: String::new(),
            equip_target: Some(target),
            weapon_damage: (target == EquipTarget::Weapon).then_some(5.0),
            weapon_reach: 1.0,
            weapon_speed: 1.0,
            weapon_sound: None,
            weapon_sneak: None,
        };
        catalog.entries.insert(DAGGER, item("Dagger", "Weapon", EquipTarget::Weapon));
        catalog.entries.insert(GREATSWORD, item("Greatsword", "Weapon", EquipTarget::Weapon));
        catalog.entries.insert(SHIELD, item("Shield", "Armor", EquipTarget::BipedSlots(1 << 9)));
        catalog.entries.insert(LEFT_SWORD, item("Steel Sword", "Weapon", EquipTarget::Weapon));
        catalog.entries.insert(BOW, item("Bow", "Weapon", EquipTarget::Weapon));
        catalog.entries.insert(TORCH, item("Torch", "Light", EquipTarget::Torch));
    }
    let mut hands = HandCatalog::default();
    hands.insert_weapon(RIGHT_SWORD, HandWeapon { anim_type: 1, hands: SlotHands::Right });
    hands.insert_weapon(DAGGER, HandWeapon { anim_type: 2, hands: SlotHands::Right });
    hands.insert_weapon(GREATSWORD, HandWeapon { anim_type: 5, hands: SlotHands::Both });
    hands.insert_weapon(LEFT_SWORD, HandWeapon { anim_type: 1, hands: SlotHands::Right });
    hands.insert_weapon(BOW, HandWeapon { anim_type: 7, hands: SlotHands::Both });
    hands.insert_shield(SHIELD);
    hands.insert_torch(TORCH);
    hands.insert_spell(SPELL, SlotHands::Either);
    world.insert_resource(hands);
    let occupancy = |world: &World| {
        [Hand::Left, Hand::Right].map(|hand| {
            let item = hand_item(world, player, hand);
            (item.item_type_code(), item.form())
        })
    };
    let codes = |world: &World| {
        let [left, right] = occupancy(world);
        (left.0, right.0)
    };
    let right_weapon = |world: &World| world.get::<EquippedWeapon>(player).map(|weapon| weapon.base_form_id);

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 2 }), MutationResult::Equipped);
    assert_eq!(apply_action(&mut world, EquipLeft { index: 3 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (2, 1), "a dagger left, the sword right");
    assert_eq!(right_weapon(&world), Some(RIGHT_SWORD));

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 5 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (10, 1), "the shield takes the dagger's hand");
    assert_eq!(world.get::<EquipmentSlots>(player).unwrap().left_hand, None);

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 4 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (5, 5), "the two-hander takes the shield off");
    assert_eq!(world.get::<EquipmentSlots>(player).unwrap().at(9), None);
    assert_eq!(right_weapon(&world), Some(GREATSWORD));

    assert_eq!(apply_action(&mut world, EquipLeft { index: 3 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (2, 0), "a left dagger takes the two-hander off");
    assert_eq!(right_weapon(&world), None);

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 3 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (2, 2), "the stack's second dagger goes right");
    assert_eq!(right_weapon(&world), Some(DAGGER));

    assert_eq!(apply_action(&mut world, EquipLeft { index: 3 }), MutationResult::Unequipped);
    assert_eq!(codes(&world), (0, 2), "the left toggle takes off only the left");

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 2 }), MutationResult::Equipped);
    assert_eq!(apply_action(&mut world, EquipLeft { index: 2 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (1, 0), "one sword moved left leaves the right empty");
    assert_eq!(right_weapon(&world), None);

    // A script's EquipItem of a shield over a two-hander goes through the same rules.
    assert_eq!(apply_action(&mut world, ToggleEquip { index: 4 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (5, 5));
    world.insert_resource(PendingInventoryActions::default());
    world.insert_resource(byroredux_scripting::PendingNonArmorEquips(vec![(player, SHIELD, Hand::Right)]));
    drain_pending_inventory_actions(&mut world);
    assert_eq!(codes(&world), (10, 0), "the script's shield takes the two-hander off");
    assert_eq!(right_weapon(&world), None, "and the wielded-weapon cache follows");

    // PRD §7.2: both menu actions, the shield, the bow, the torch, then Papyrus EquipSpell.
    assert_eq!(apply_action(&mut world, ToggleEquip { index: 2 }), MutationResult::Equipped);
    for (action, expected) in [
        (EquipLeft { index: left_sword }, [(1, Some(LEFT_SWORD)), (1, Some(RIGHT_SWORD))]),
        (ToggleEquip { index: 5 }, [(10, Some(SHIELD)), (1, Some(RIGHT_SWORD))]),
        (ToggleEquip { index: bow }, [(7, Some(BOW)), (7, Some(BOW))]),
        (ToggleEquip { index: torch }, [(11, Some(TORCH)), (0, None)]),
    ] {
        assert_eq!(apply_action(&mut world, action), MutationResult::Equipped);
        assert_eq!(occupancy(&world), expected, "{action:?}");
    }
    assert_eq!(right_weapon(&world), None, "the torch put the bow away");

    byroredux_scripting::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world.insert_resource(PapyrusPlayerEntity(player));
    world.insert_resource(ScriptGame(GameKind::Skyrim));
    world.insert_resource(LoadOrderIdentity::new(vec![
        (GlobalSlot::Regular(0), PluginId::from_filename("Skyrim.esm")),
    ]));
    byroredux_scripting::run_debug_statement(
        &world,
        &format!("Game.GetPlayer().EquipSpell(Game.GetForm({SPELL}) as Spell, 1)"),
    ).unwrap();
    assert_eq!(occupancy(&world), [(11, Some(TORCH)), (9, Some(SPELL))]);
}

#[test]
fn authored_weapon_slots_control_player_equips_and_starting_inventory() {
    use byroredux_native_ui::InventoryAction::{EquipLeft, ToggleEquip};
    use byroredux_plugin::esm::reader::SubRecord;
    use byroredux_plugin::esm::records::{items::parse_weap, EqupRecord, NpcInventoryEntry, NpcRecord};
    use byroredux_scripting::hands::{hand_item, Hand, HandCatalog};

    const LEFT_ONLY_WEAPON: u32 = 0xD1;
    const NON_HAND_WEAPON: u32 = 0xD2;
    const LEFT_SLOT: u32 = 0x13F43;
    const VOICE_SLOT: u32 = 0x25BEE;
    const NO_SLOT_SWORD: u32 = 0x9ABC;

    let mut index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
    for (form_id, editor_id) in [(LEFT_SLOT, "LeftHand"), (VOICE_SLOT, "Voice")] {
        index.equip_slots.insert(form_id, EqupRecord { form_id, editor_id: editor_id.into(), ..Default::default() });
    }
    for (form_id, slot, damage) in [(LEFT_ONLY_WEAPON, LEFT_SLOT, 12u16), (NON_HAND_WEAPON, VOICE_SLOT, 20)] {
        let mut data = vec![0; 8];
        data.extend_from_slice(&damage.to_le_bytes());
        index.items.insert(form_id, parse_weap(form_id, &[
            SubRecord { sub_type: *b"ETYP", data: slot.to_le_bytes().to_vec() },
            SubRecord { sub_type: *b"DATA", data },
        ], GameKind::Skyrim, &None));
    }
    index.items.insert(NO_SLOT_SWORD, parse_weap(NO_SLOT_SWORD, &[], GameKind::Skyrim, &None));

    let (mut world, player) = fixture();
    world.insert_resource(HandCatalog::from_index(&index));
    {
        let mut inventory = world.query_mut::<Inventory>().unwrap();
        let inventory = inventory.get_mut(player).unwrap();
        inventory.push(ItemStack::new(LEFT_ONLY_WEAPON, 1));
        inventory.push(ItemStack::new(NON_HAND_WEAPON, 1));
    }
    {
        let mut catalog = world.resource_mut::<InventoryCatalog>();
        let definition = catalog.entries[&NO_SLOT_SWORD].clone();
        catalog.entries.insert(LEFT_ONLY_WEAPON, definition.clone());
        catalog.entries.insert(NON_HAND_WEAPON, definition);
    }
    let view = snapshot(&world).unwrap();
    let row = |form_id| view.items.iter().find(|item| item.form_id == form_id).unwrap();
    assert!(row(NO_SLOT_SWORD).either_hand);
    assert!(row(LEFT_ONLY_WEAPON).equippable && !row(LEFT_ONLY_WEAPON).either_hand);
    assert!(!row(NON_HAND_WEAPON).equippable);

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 2 }), MutationResult::Equipped);
    assert_eq!(apply_action(&mut world, ToggleEquip { index: 3 }), MutationResult::Equipped);
    let held = |world: &World, hand| hand_item(world, player, hand).weapon();
    assert_eq!(held(&world, Hand::Left), Some(LEFT_ONLY_WEAPON));
    assert_eq!(held(&world, Hand::Right), Some(NO_SLOT_SWORD));
    assert_eq!(apply_action(&mut world, ToggleEquip { index: 4 }), MutationResult::Unavailable);
    assert_eq!(apply_action(&mut world, EquipLeft { index: 4 }), MutationResult::Unavailable);
    assert_eq!(held(&world, Hand::Left), Some(LEFT_ONLY_WEAPON));
    assert_eq!(world.get::<EquippedWeapon>(player).unwrap().base_form_id, NO_SLOT_SWORD);

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 3 }), MutationResult::Unequipped);
    world.insert_resource(byroredux_scripting::PendingNonArmorEquips(vec![
        (player, LEFT_ONLY_WEAPON, Hand::Right),
        (player, LEFT_ONLY_WEAPON, Hand::Right),
        (player, NON_HAND_WEAPON, Hand::Left),
    ]));
    drain_pending_inventory_actions(&mut world);
    assert_eq!(held(&world, Hand::Left), Some(LEFT_ONLY_WEAPON));
    assert_eq!(held(&world, Hand::Right), Some(NO_SLOT_SWORD));
    assert!(!world.get::<byroredux_scripting::EquipmentEventBatch>(player).unwrap().0.iter()
        .any(|change| change.item_form_id == NON_HAND_WEAPON));

    // A save from before HND-SLOT-002 can still hold a fixed-left weapon in the right slot.
    {
        let slots = world.get_mut::<EquipmentSlots>(player).unwrap();
        slots.unequip_left_hand();
        slots.equip_weapon(InventoryIndex(3));
    }
    assert_eq!(apply_action(&mut world, ToggleEquip { index: 3 }), MutationResult::Unequipped);
    assert!(held(&world, Hand::Right).is_none());

    index.npcs.insert(PLAYER_NPC_FORM_ID, NpcRecord {
        form_id: PLAYER_NPC_FORM_ID,
        inventory: [NON_HAND_WEAPON, LEFT_ONLY_WEAPON].into_iter()
            .map(|item_form_id| NpcInventoryEntry { item_form_id, count: 1, condition: None }).collect(),
        ..Default::default()
    });
    let template = build_player_template(&index);
    let starting_left = template.equipment.left_hand.and_then(|row| template.inventory.get(row));
    assert_eq!(starting_left.map(|stack| stack.base_form_id), Some(LEFT_ONLY_WEAPON));
    assert!(template.equipment.weapon.is_none() && template.equipped_weapon.is_none());
}

/// Hand Equipment #7399 — a menu-equipped torch takes the left hand, follows its bone,
/// and consumes just the equipped copy at burnout.
#[test]
fn a_held_torch_takes_the_left_hand_and_lights_it() {
    use byroredux_core::ecs::{GlobalTransform, LightSource};
    use byroredux_native_ui::InventoryAction::{EquipLeft, ToggleEquip};
    use byroredux_plugin::esm::records::SlotHands;
    use byroredux_scripting::hands::{hand_item, Hand, HandCatalog, HandWeapon};
    const DAGGER: u32 = 0xD1;
    const TORCH: u32 = 0xD4;
    let (mut world, player) = fixture();
    {
        let mut inventory = world.query_mut::<Inventory>().unwrap();
        let inventory = inventory.get_mut(player).unwrap();
        inventory.push(ItemStack::new(DAGGER, 1)); // 3
        inventory.push(ItemStack::new(TORCH, 1)); // 4
        inventory.push(ItemStack::new(TORCH, 2)); // 5
    }
    {
        let mut catalog = world.resource_mut::<InventoryCatalog>();
        let item = |name: &str, category: &'static str, target| InventoryItemDefinition {
            name: name.to_owned(),
            category,
            value: 1,
            weight: 1.0,
            details: String::new(),
            equip_target: Some(target),
            weapon_damage: (target == EquipTarget::Weapon).then_some(5.0),
            weapon_reach: 1.0,
            weapon_speed: 1.0,
            weapon_sound: None,
            weapon_sneak: None,
        };
        catalog.entries.insert(DAGGER, item("Dagger", "Weapon", EquipTarget::Weapon));
        catalog.entries.insert(TORCH, item("Torch", "Light", EquipTarget::Torch));
    }
    let mut hands = HandCatalog::default();
    hands.insert_weapon(0x9ABC, HandWeapon { anim_type: 1, hands: SlotHands::Right });
    hands.insert_weapon(DAGGER, HandWeapon { anim_type: 2, hands: SlotHands::Right });
    hands.insert_torch(TORCH);
    world.insert_resource(hands);
    let mut index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
    index.cells.statics.insert(
        TORCH,
        byroredux_plugin::esm::cell::StaticObject {
            form_id: TORCH,
            editor_id: "Torch01".to_owned(),
            model_path: String::new(),
            record_type: byroredux_plugin::record::RecordType::LIGH,
            light_data: Some(byroredux_plugin::esm::cell::LightData {
                time_secs: 2,
                radius: 512.0,
                color: [1.0, 0.6, 0.3],
                // Skyrim.esm `Torch01` (`0001D4EC`): Dynamic | Can Carry | Flicker.
                flags: 0x0B,
                period_secs: 0.0,
                intensity_amplitude: 0.0,
                movement_amplitude: 0.0,
                falloff_exponent: 1.0,
                fov_degrees: 0.0,
                xpwr_form_id: None,
                god_rays_form: None,
                near_clip: 0.0,
                god_rays_near_clip: None,
                starfield_light_type: 0,
            }),
            addon_data: None,
            has_script: false,
            script_instance: None,
            script_form_id: 0,
            visible_when_distant: false,
            destruction: None,
            door: None,
            alternate_textures: Vec::new(),
        },
    );
    world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(index)));
    world.insert(player, GlobalTransform::new(byroredux_core::math::Vec3::new(1000.0, 0.0, 0.0), byroredux_core::math::Quat::IDENTITY, 1.0));
    let codes = |world: &World| {
        (hand_item(world, player, Hand::Left).item_type_code(), hand_item(world, player, Hand::Right).item_type_code())
    };
    let lights = |world: &World| world.query::<LightSource>().map_or(0, |lights| lights.iter().count());

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 2 }), MutationResult::Equipped);
    assert_eq!(apply_action(&mut world, EquipLeft { index: 3 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (2, 1));
    assert_eq!(apply_action(&mut world, ToggleEquip { index: 4 }), MutationResult::Equipped);
    assert_eq!(codes(&world), (11, 1), "the torch takes the dagger's hand; the sword stays");
    assert!(byroredux_scripting::hands::torch_out(&world, player));

    crate::held_torch::held_torch_light_system(&mut world, 0.0);
    assert_eq!(lights(&world), 1, "the held torch lights");
    let light = world.query::<LightSource>().unwrap().iter().next().unwrap().0;
    // #7907 — it flickers as the same record placed in a sconce does.
    assert_eq!(
        world.get::<byroredux_core::ecs::LightFlicker>(light).map(|flicker| flicker.animation_flags),
        Some(byroredux_core::ecs::LIGHT_FLAG_FLICKER),
    );
    let at = world.get::<GlobalTransform>(light).unwrap().translation;
    assert!(at.distance(byroredux_core::math::Vec3::new(1000.0, 0.0, 0.0)) < 200.0, "at its holder: {at:?}");
    let bone = world.spawn();
    let first_pose = byroredux_core::math::Vec3::new(1030.0, 20.0, 50.0);
    let next_pose = byroredux_core::math::Vec3::new(1020.0, 30.0, 70.0);
    let set_bone_pose = |world: &mut World, position| {
        world.insert(bone, GlobalTransform::new(position, byroredux_core::math::Quat::IDENTITY, 1.0));
    };
    set_bone_pose(&mut world, first_pose);
    world.insert(player, crate::npc_spawn::NpcSkeletonBones(
        [(std::sync::Arc::from("NPC L Hand [LHnd]"), bone)].into(),
    ));
    crate::held_torch::held_torch_light_system(&mut world, 0.75);
    assert_eq!(world.get::<GlobalTransform>(light).unwrap().translation, first_pose);
    set_bone_pose(&mut world, next_pose);
    crate::held_torch::held_torch_light_system(&mut world, 0.0);
    assert_eq!(lights(&world), 1, "one light, not one per frame");
    assert_eq!(world.get::<GlobalTransform>(light).unwrap().translation, next_pose);

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 4 }), MutationResult::Unequipped);
    assert_eq!(codes(&world), (0, 1));
    crate::held_torch::held_torch_light_system(&mut world, 0.0);
    assert_eq!(lights(&world), 0, "a torch put away puts its light out");

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 5 }), MutationResult::Equipped);
    crate::held_torch::held_torch_light_system(&mut world, 0.75);
    crate::held_torch::held_torch_light_system(&mut world, 1.5);
    crate::held_torch::held_torch_light_system(&mut world, 0.0);
    assert_eq!(codes(&world), (11, 1), "a new equip starts a full timer and pause spends no time");
    crate::held_torch::held_torch_light_system(&mut world, 0.5);
    assert_eq!(codes(&world), (0, 1), "burnout frees the left hand even with more copies in the row");
    assert_eq!(lights(&world), 0);
    {
        let inventory = world.get::<Inventory>(player).unwrap();
        assert_eq!(inventory.items[4].count, 1, "the unequipped row stays untouched");
        assert_eq!(inventory.items[5].count, 1, "one copy in the equipped row was consumed");
    }

    assert_eq!(apply_action(&mut world, ToggleEquip { index: 4 }), MutationResult::Equipped);
    crate::held_torch::held_torch_light_system(&mut world, 0.0);
    crate::held_torch::held_torch_light_system(&mut world, 1.5);
    crate::held_torch::reset_held_torch_lights(&mut world);
    assert_eq!(lights(&world), 0, "a live load discards the outgoing light and clock");
    crate::held_torch::held_torch_light_system(&mut world, 0.0);
    crate::held_torch::held_torch_light_system(&mut world, 1.5);
    assert_eq!(lights(&world), 1);
    world.despawn(player);
    crate::held_torch::held_torch_light_system(&mut world, 0.0);
    assert_eq!(lights(&world), 0, "a despawned holder's torch goes out");
}

/// #7828 — a race chosen in character creation moves the player's skills and racial abilities with
/// it. The stamps came from the Player record's own race (Nord here) and nothing touched them when the
/// player became a High Elf; the High Elf keeps the Nord column and the Nord's spell.
#[test]
fn a_race_chosen_in_character_creation_moves_the_players_skills_and_racial_spells() {
    use byroredux_core::character::{Background, CharacterIdentity, CharacterRulesProfile};
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::esm::records::{AvifRecord, ClassRecord, NpcRecord, RaceRecord, SpelRecord};
    use std::sync::Arc;
    // Skyrim's 18 skill AVIFs in actor-value order (6 One-Handed ... 23 Enchanting).
    const SKILLS: [&str; 18] = [
        "OneHanded", "TwoHanded", "Marksman", "Block", "Smithing", "HeavyArmor", "LightArmor", "Pickpocket", "Lockpicking",
        "Sneak", "Alchemy", "Speechcraft", "Alteration", "Conjuration", "Destruction", "Mysticism", "Restoration", "Enchanting",
    ];
    const NORD: u32 = 0x13746;
    const ELF: u32 = 0x13747;
    let index = || {
        let mut index = EsmIndex { game: GameKind::Skyrim, character_rules: CharacterRulesProfile::SKYRIM, ..Default::default() };
        index.actor_values.insert(0x3E8, AvifRecord { form_id: 0x3E8, editor_id: "AVHealth".to_owned(), ..Default::default() });
        for (offset, name) in SKILLS.iter().enumerate() {
            let form_id = 0x400 + offset as u32;
            index.actor_values.insert(form_id, AvifRecord { form_id, editor_id: (*name).to_owned(), ..Default::default() });
        }
        index.classes.insert(0x2000, ClassRecord { form_id: 0x2000, skyrim_skill_weights: Some([0; 18]), ..Default::default() });
        // Speechcraft 17, Destruction 20, Illusion (Mysticism) 21 (actor-value skill indices).
        index.races.insert(NORD, RaceRecord { form_id: NORD, skill_bonuses: vec![(17, 10), (20, 15), (21, 15)], spells: vec![0xA], ..Default::default() });
        index.races.insert(ELF, RaceRecord { form_id: ELF, skill_bonuses: vec![(17, 10), (20, 20), (21, 25)], spells: vec![0xB], ..Default::default() });
        for form_id in [0xA, 0xB, 0xC] {
            index.spells.insert(form_id, SpelRecord { form_id, ..Default::default() });
        }
        index.npcs.insert(
            PLAYER_NPC_FORM_ID,
            NpcRecord { race_form_id: NORD, class_form_id: 0x2000, level: 1, acbs_flags: 0x10, ..Default::default() },
        );
        index
    };
    let skill = |name: &str| 0x400 + SKILLS.iter().position(|skill| *skill == name).unwrap() as u32;
    let (illusion, destruction, speech, smithing) = (skill("Mysticism"), skill("Destruction"), skill("Speechcraft"), skill("Smithing"));

    let mut world = World::new();
    world.insert_resource(crate::components::LoadedCellIndex(Arc::new(index())));
    install_catalog(&mut world, &index());
    let player = world.spawn();
    world.insert_resource(PlayerEntity(Some(player)));
    attach_to_player(&mut world, player);
    let base = |world: &World, key| world.get::<ActorValues>(player).unwrap().get_base(key).unwrap().base;
    assert_eq!((base(&world, illusion), base(&world, destruction)), (30.0, 30.0), "the Nord column");
    // What the player has apart from the race: a spell, and a skill the races do not bonus.
    byroredux_scripting::magic::add_spell(&world, player, 0xC);
    world.get_mut::<ActorValues>(player).unwrap().set_base(smithing, 22.0);

    // The race screen's answer, through the production path.
    let rebuild = crate::chargen::apply(&mut world, byroredux_native_ui::ChargenChoice::RaceSex { female: false, race: ELF });
    assert!(rebuild, "the body is rebuilt for the new race");

    assert_eq!((base(&world, illusion), base(&world, destruction)), (40.0, 35.0), "the High Elf column");
    assert_eq!(base(&world, speech), 25.0, "a skill both races bonus the same stays put");
    assert_eq!(base(&world, smithing), 22.0, "what the race did not give is left alone");
    let spells = world.get::<byroredux_scripting::SpellList>(player).unwrap().0.clone();
    assert_eq!(spells, vec![0xC, 0xB], "the Nord's ability comes off, the High Elf's goes on, the rest stays");
    assert_eq!(world.get::<byroredux_scripting::RaceSpells>(player).unwrap().0, vec![0xB]);
    assert_eq!(world.get::<Background>(player).unwrap().race_form_id, ELF);

    // After a load: the values and the spell list come back from the save with the High Elf already
    // applied, the actor is re-stamped from the record (Nord), and the saved identity puts the race
    // back, with its racial set for AddRaceSpells / RemoveRaceSpells.
    world.insert(player, byroredux_scripting::RaceSpells(vec![0xA]));
    world.insert(player, Background { race_form_id: NORD, class_form_id: 0 });
    world.insert(player, CharacterIdentity { race_form_id: ELF, ..Default::default() });
    crate::systems::player_identity_sync_system(&world, 0.0);
    assert_eq!(world.get::<byroredux_scripting::RaceSpells>(player).unwrap().0, vec![0xB]);
    assert_eq!(base(&world, illusion), 40.0, "the saved values are not applied a second time");
}

/// #7842 — a Quest Item cannot be dropped: the row keeps its count, no reference is created, and the player is
/// told why instead of "Can't drop … now". The same flag still refuses a deposit.
#[test]
fn a_quest_item_cannot_be_dropped() {
    use byroredux_core::ecs::components::GlobalTransform;
    let (mut world, player) = fixture();
    byroredux_scripting::register(&mut world);
    world.register::<GlobalTransform>();
    world.insert(player, GlobalTransform::default());
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.insert_resource(byroredux_scripting::CreatedReferences::default());
    world.insert_resource(PendingDroppedItems::default());
    world.insert_resource(crate::cell_loader::created::CreatedReferenceEntities::default());
    world.insert_resource(crate::cell_loader::CurrentCellContext {
        cell_editor_id: "Whiterun".to_owned(),
        esm_path: String::new(),
        masters: Vec::new(),
    });
    world.resource_mut::<InventoryCatalog>().containers.clear();
    let quest = |quest_item| byroredux_plugin::esm::records::ItemRecord {
        form_id: 0x5678,
        common: byroredux_plugin::esm::records::common::CommonItemFields { quest_item, ..Default::default() },
        kind: ItemKind::Misc,
    };
    let mut index = EsmIndex::default();
    index.items.insert(0x5678, quest(true));
    world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(index)));

    let action = byroredux_native_ui::InventoryAction::Drop { index: 1, form_id: 0x5678 };
    assert_eq!(apply_action(&mut world, action), MutationResult::Unavailable);
    assert_eq!(world.get::<Inventory>(player).unwrap().items[1].count, 12);
    assert_eq!(world.resource::<byroredux_scripting::CreatedReferences>().iter().count(), 0);
    assert_eq!(crate::notifications::drain(&world), vec!["Quest items cannot be dropped.".to_owned()]);
    assert_eq!(item_transfer_restriction(&world, 0x5678), Some("Quest items cannot be stored."));

    // The same row without the flag drops.
    let mut index = EsmIndex::default();
    index.items.insert(0x5678, quest(false));
    world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(index)));
    assert_eq!(apply_action(&mut world, action), MutationResult::Dropped);
}

/// An index whose one perk, `PERK`, authors an unconditional entry `(hook, function, value)` per row, FNV dialect.
fn fnv_perk_index(entries: &[(u8, u8, f32)]) -> byroredux_plugin::esm::records::EsmIndex {
    use byroredux_plugin::esm::records::{EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
    let mut index = EsmIndex {
        game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    let entries = entries
        .iter()
        .map(|&(entry_point_index, function, value)| PerkEntry {
            rank: 0,
            priority: 0,
            body: PerkEntryBody::EntryPoint {
                entry_point_index,
                function,
                tab_count: 1,
                param_type: 1,
                function_data: PerkFunctionData::Float(value),
                formatter: Vec::new(),
                extra_flags: Vec::new(),
                details: Default::default(),
            },
            condition_tabs: Vec::new(),
        })
        .collect();
    index.perks.insert(0x9000, PerkRecord { form_id: 0x9000, entries, ..Default::default() });
    index
}

/// PERK-HOOK-014 -- using a chem: *Modify Positive Chem Duration* stretches its beneficial effects and not its
/// hostile ones, and *Modify Radiation Consumed* scales the radiation an item carries.
#[test]
fn a_used_chem_takes_the_duration_and_radiation_perks() {
    use byroredux_core::character::Perks;
    use byroredux_scripting::magic_effects::{ActiveMagicEffects, CastEffect, ValueEffect};
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
    const RADS: u32 = 1001;
    let (mut world, player) = restorative_fixture();
    byroredux_scripting::register(&mut world);
    install_perk_entry_points(
        &mut world,
        &fnv_perk_index(&[(fnv::MODIFY_POSITIVE_CHEM_DURATION, 3, 2.0), (fnv::MODIFY_RADIATION_CONSUMED, 3, 0.5)]),
    );
    world.register::<Perks>();
    let mut perks = Perks::default();
    perks.set_rank(0x9000, 1);
    world.insert(player, perks);
    world.get_mut::<Inventory>(player).unwrap().items[1] = ItemStack::new(0x6000, 1);
    let effect = |mgef, duration, value, hostile| GatedCastEffect {
        effect: CastEffect { mgef, script: 0x500, duration, magnitude: 10.0, value, conditions: None, range: Default::default(), area: 0.0 },
        conditions: Default::default(),
        hostile,
    };
    {
        let mut catalog = world.resource_mut::<InventoryCatalog>();
        catalog.chems.insert(0x6000);
        catalog.radiation_value = Some(RADS);
        let mut definition = catalog.entries.values().next().expect("the fixture has items").clone();
        definition.name = "Chem".to_owned();
        definition.category = "Aid";
        catalog.entries.insert(0x6000, definition);
        catalog.script_effects.insert(
            0x6000,
            vec![
                effect(20, 60.0, None, false),
                effect(21, 60.0, None, true),
                effect(22, 0.0, Some(ValueEffect { actor_value: RADS, amount: -10.0, recover: false }), true),
            ],
        );
    }
    let result = apply_action(&mut world, byroredux_native_ui::InventoryAction::Consume { index: 1, form_id: 0x6000 });
    assert_eq!(result, MutationResult::Consumed);
    let active = world.get::<ActiveMagicEffects>(player).expect("the effects start").0.clone();
    let of = |mgef| active.iter().find(|effect| effect.mgef == mgef).expect("started");
    assert_eq!((of(20).duration, of(21).duration), (120.0, 60.0), "only the beneficial effect lasts longer");
    assert_eq!(of(22).value.map(|value| value.amount), Some(-5.0), "half the radiation");
}

/// #8145 — a Fallout 3 / New Vegas chem with an authored addiction chance and withdrawal spell.
const WITHDRAWAL: u32 = 0x5000;
const CHEM_STRENGTH: u32 = 2000;

fn umon_effect() -> GatedCastEffect {
    use byroredux_scripting::magic_effects::CastEffect;
    GatedCastEffect {
        effect: CastEffect {
            mgef: byroredux_scripting::magic_effects::UMON_EFFECT,
            script: 0,
            duration: 108_000.0,
            magnitude: 30.0,
            value: None,
            conditions: None,
            range: Default::default(),
            area: 0.0,
        },
        conditions: Default::default(),
        hostile: false,
    }
}

fn seed_with_roll(range: std::ops::Range<f32>) -> u64 {
    (1u64..100_000)
        .find(|&state| {
            let mut rng = byroredux_scripting::story_manager::StoryManagerRng { state };
            range.contains(&rng.unit_inclusive())
        })
        .expect("a fixed seed whose first draw is in the range")
}

/// A world that can consume `0x5678` as a chem that addicts to `WITHDRAWAL` (a constant spell of
/// `CHEM_STRENGTH - 1`) under `rule`, with a fixed RNG seed and optionally ChemResistant.
fn addictive_chem_world(
    rule: AddictionRule,
    script_effects: Vec<GatedCastEffect>,
    hook_multiplier: Option<f32>,
    seed: u64,
) -> (World, byroredux_core::ecs::EntityId) {
    use byroredux_core::character::Perks;
    use byroredux_scripting::{CanonicalSpell, ConstantModifier, SpellCatalog};
    let (mut world, player) = restorative_fixture();
    byroredux_scripting::register(&mut world);
    world.register::<Perks>();
    world.insert(player, byroredux_scripting::SpellList::default());
    world.insert_resource(SpellCatalog::from_canonical(std::collections::HashMap::from([(
        WITHDRAWAL,
        CanonicalSpell {
            constant: true,
            constant_modifiers: vec![ConstantModifier { actor_value: CHEM_STRENGTH, amount: -1.0 }],
            ..Default::default()
        },
    )])));
    world.insert_resource(byroredux_scripting::story_manager::StoryManagerRng { state: seed });
    if let Some(multiplier) = hook_multiplier {
        use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
        install_perk_entry_points(
            &mut world,
            &fnv_perk_index(&[(fnv::MODIFY_ADDICTION_CHANCE, 3, multiplier)]),
        );
        let mut perks = Perks::default();
        perks.set_rank(0x9000, 1);
        world.insert(player, perks);
    }
    world
        .get_mut::<byroredux_core::ecs::components::ActorValues>(player)
        .unwrap()
        .set_base(CHEM_STRENGTH, 10.0);
    world.get_mut::<Inventory>(player).unwrap().items[1] = ItemStack::new(0x5678, 8);
    {
        let mut catalog = world.resource_mut::<InventoryCatalog>();
        let definition = catalog.entries.get_mut(&0x5678).unwrap();
        definition.name = "Jet".to_owned();
        definition.category = "Aid";
        catalog.addictions.insert(0x5678, rule);
        catalog.addiction_usage_threshold = 70.0;
        if !script_effects.is_empty() {
            catalog.script_effects.insert(0x5678, script_effects);
        }
    }
    (world, player)
}

/// #8145 — a chem without UMON rolls its authored chance through *Modify Addiction Chance* (hook 23):
/// a hit adds its withdrawal spell (`SpellList`, constant modifiers) and counts `Times Addicted`;
/// ChemResistant halves the chance, and an already-addicted player is not rolled again.
#[test]
fn a_consumed_chem_can_addict_and_chem_resistant_halves_the_chance() {
    use byroredux_core::ecs::components::ActorValues;
    const RULE: AddictionRule = AddictionRule {
        chance: 0.5,
        withdrawal: WITHDRAWAL,
        usage_monitor: false,
        usage_magnitude: 0.0,
    };
    let seed = seed_with_roll(0.25..0.5);
    let action = byroredux_native_ui::InventoryAction::Consume { index: 1, form_id: 0x5678 };

    let (mut world, player) = addictive_chem_world(RULE, Vec::new(), None, seed);
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(world.get::<byroredux_scripting::SpellList>(player).unwrap().0, vec![WITHDRAWAL]);
    assert_eq!(
        world.get::<ActorValues>(player).unwrap().current(CHEM_STRENGTH),
        9.0,
        "the withdrawal constant modifier applies"
    );
    assert_eq!(byroredux_scripting::obscript_more::misc_stat(&world, "Times Addicted"), 1);
    assert_eq!(
        crate::notifications::drain(&world),
        vec!["Used Jet".to_owned(), "You have become addicted to Jet".to_owned()]
    );
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(
        world.get::<byroredux_scripting::SpellList>(player).unwrap().0,
        vec![WITHDRAWAL],
        "already addicted: no second copy of the withdrawal"
    );
    assert_eq!(byroredux_scripting::obscript_more::misc_stat(&world, "Times Addicted"), 1);
    assert_eq!(crate::notifications::drain(&world), vec!["Used Jet".to_owned()]);

    let (mut world, player) = addictive_chem_world(RULE, Vec::new(), Some(0.5), seed);
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert!(world.get::<byroredux_scripting::SpellList>(player).unwrap().0.is_empty());
    assert_eq!(world.get::<ActorValues>(player).unwrap().current(CHEM_STRENGTH), 10.0);
    assert_eq!(byroredux_scripting::obscript_more::misc_stat(&world, "Times Addicted"), 0);
    assert_eq!(crate::notifications::drain(&world), vec!["Used Jet".to_owned()]);
}

/// #8145 — the GECK *Addiction Formula* UMON branch: uses add timed UMON effects, no roll below
/// `fAddictionUsageMonitorThreshold` (70), then `(usage - threshold) / 100` (the authored chance is
/// ignored), through hook 23; the timed effects expire.
#[test]
fn a_umon_chem_counts_active_uses_before_rolling() {
    const RULE: AddictionRule = AddictionRule {
        chance: 0.99,
        withdrawal: WITHDRAWAL,
        usage_monitor: true,
        usage_magnitude: 30.0,
    };
    let action = byroredux_native_ui::InventoryAction::Consume { index: 1, form_id: 0x5678 };

    // A tiny draw would addict on the authored 0.99 if it were used; the UMON threshold blocks the
    // first two uses (30, 60 < 70), and the third (90) has chance 20%.
    let tiny = seed_with_roll(0.0..0.05);
    let (mut world, player) = addictive_chem_world(RULE, vec![umon_effect()], None, tiny);
    for expected_uses in 1..=2 {
        assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
        assert_eq!(
            byroredux_scripting::magic_effects::spell_usage_count(&world, player, 0x5678),
            expected_uses
        );
        assert!(world.get::<byroredux_scripting::SpellList>(player).unwrap().0.is_empty());
    }
    assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
    assert_eq!(byroredux_scripting::magic_effects::spell_usage_count(&world, player, 0x5678), 3);
    assert_eq!(world.get::<byroredux_scripting::SpellList>(player).unwrap().0, vec![WITHDRAWAL]);

    // At the third use the chance is 20%; a draw in [10%, 20%) addicts without the perk and not
    // with ChemResistant's half.
    let seed = seed_with_roll(0.1..0.2);
    for (multiplier, addicts) in [(None, true), (Some(0.5), false)] {
        let (mut world, player) = addictive_chem_world(RULE, vec![umon_effect()], multiplier, seed);
        for _ in 0..3 {
            assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
        }
        assert_eq!(
            world.get::<byroredux_scripting::SpellList>(player).unwrap().0.contains(&WITHDRAWAL),
            addicts
        );
        if !addicts {
            // Once the 30 h UMON window lapses the usage drops back below the threshold.
            byroredux_scripting::magic_effects::magic_effect_system(&world, 0.0);
            byroredux_scripting::magic_effects::magic_effect_system(&world, 108_001.0);
            assert_eq!(byroredux_scripting::magic_effects::spell_usage_count(&world, player, 0x5678), 0);
            assert_eq!(apply_action(&mut world, action), MutationResult::Consumed);
            assert_eq!(byroredux_scripting::magic_effects::spell_usage_count(&world, player, 0x5678), 1);
            assert!(world.get::<byroredux_scripting::SpellList>(player).unwrap().0.is_empty());
        }
    }
}

/// #8145 — *Modify Positive Chem Duration* (hook 25) stretches a chem's positive effects but not
/// the UMON usage window.
#[test]
fn chem_duration_does_not_stretch_the_umon_usage_window() {
    use byroredux_core::character::Perks;
    use byroredux_scripting::magic_effects::{ActiveMagicEffects, CastEffect};
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
    let rule = AddictionRule {
        chance: 0.0,
        withdrawal: WITHDRAWAL,
        usage_monitor: true,
        usage_magnitude: 30.0,
    };
    let (mut world, player) = addictive_chem_world(rule, Vec::new(), None, 1);
    world.register::<Perks>();
    install_perk_entry_points(
        &mut world,
        &fnv_perk_index(&[(fnv::MODIFY_POSITIVE_CHEM_DURATION, 3, 2.0)]),
    );
    let mut perks = Perks::default();
    perks.set_rank(0x9000, 1);
    world.insert(player, perks);
    let beneficial = GatedCastEffect {
        effect: CastEffect { mgef: 20, script: 0x500, duration: 60.0, magnitude: 1.0, value: None, conditions: None, range: Default::default(), area: 0.0 },
        conditions: Default::default(),
        hostile: false,
    };
    {
        let mut catalog = world.resource_mut::<InventoryCatalog>();
        catalog.chems.insert(0x5678);
        catalog.script_effects.insert(0x5678, vec![beneficial, umon_effect()]);
    }
    assert_eq!(
        apply_action(&mut world, byroredux_native_ui::InventoryAction::Consume { index: 1, form_id: 0x5678 }),
        MutationResult::Consumed
    );
    let active = world.get::<ActiveMagicEffects>(player).expect("effects start");
    let umon = active
        .0
        .iter()
        .find(|effect| effect.mgef == byroredux_scripting::magic_effects::UMON_EFFECT)
        .expect("UMON starts");
    assert_eq!(umon.duration, 108_000.0, "the usage window is not a positive chem effect");
    assert_eq!(active.0.iter().find(|effect| effect.mgef == 20).unwrap().duration, 120.0);
}

/// PERK-HOOK-014 -- *Modify Light Items*: an item of weight 2 or less weighs half.
#[test]
fn a_pack_rat_carries_light_items_at_half_weight() {
    let mut catalog = InventoryCatalog::with_pickup_bases(&[1, 2, 3]);
    for (base, weight) in [(1, 2.0), (2, 2.5), (3, 0.5)] {
        catalog.entries.get_mut(&base).unwrap().weight = weight;
    }
    let mut inventory = Inventory::new();
    for (base, count) in [(1, 1), (2, 2), (3, 4)] {
        inventory.items.push(ItemStack::new(base, count));
    }
    assert_eq!(catalog.inventory_weight(&inventory, None, None, false), 9.0);
    assert_eq!(catalog.inventory_weight(&inventory, None, None, true), 7.0);
}

/// #8146 — a FO3 / FNV skill book reads for its base one point plus Comprehension's hook-11 Add 1.0 as a
/// permanent skill modifier, consumes the book, and shows up as usable in the inventory snapshot.
#[test]
fn reading_a_skill_book_grants_its_skill_point_and_comprehension_adds_one() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{
        EsmIndex, ItemKind, ItemRecord, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
    };
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
    const BOOK: u32 = 0x0003_403E;
    const SMALL_GUNS: u32 = 0x4B9;
    const COMPREHENSION: u32 = 0x31DE1;
    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    index.items.insert(
        BOOK,
        ItemRecord {
            form_id: BOOK,
            common: CommonItemFields { editor_id: "BookSkillGuns".into(), full_name: "Guns and Bullets".into(), value: 50, weight: 2.0, ..Default::default() },
            kind: ItemKind::Book { text: String::new(), teaches_skill: SMALL_GUNS, skill_bonus: 1, flags: 0 },
        },
    );
    index.perks.insert(
        COMPREHENSION,
        PerkRecord {
            form_id: COMPREHENSION,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: fnv::ADJUST_BOOK_SKILL_POINTS,
                    function: 2,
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
    let index = std::sync::Arc::new(index);
    let with_perk = |owned: bool, start: f32| {
        let (mut world, player) = fixture();
        world.register::<ActorValues>();
        world.register::<Perks>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::clone(&index)));
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        install_perk_entry_points(&mut world, &index);
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(BOOK, 1));
        world.insert(player, inventory);
        world.insert(player, ActorValues::from_pairs([(SMALL_GUNS, start)]));
        if owned {
            let mut perks = Perks::default();
            perks.set_rank(COMPREHENSION, 1);
            world.insert(player, perks);
        }
        let row = world.get::<Inventory>(player).unwrap().first_row_of(BOOK).unwrap();
        let action = byroredux_native_ui::InventoryAction::Consume { index: row as u32, form_id: BOOK };
        let result = apply_action(&mut world, action);
        let value = world.get::<ActorValues>(player).unwrap().current(SMALL_GUNS);
        let left = world.get::<Inventory>(player).unwrap().items[row].count;
        (result, value, left)
    };
    assert_eq!(with_perk(false, 50.0), (MutationResult::Consumed, 51.0, 0), "base one point");
    assert_eq!(with_perk(true, 50.0), (MutationResult::Consumed, 52.0, 0), "Comprehension adds one");
    assert_eq!(with_perk(true, 99.0), (MutationResult::Consumed, 100.0, 0), "skill cap 100");

    // The inventory view marks the skill book usable (not merely a plain Book with no action).
    let (mut world, player) = fixture();
    world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::clone(&index)));
    let mut inventory = Inventory::new();
    inventory.push(ItemStack::new(BOOK, 1));
    world.insert(player, inventory);
    let view = snapshot(&world).expect("a snapshot");
    let book = view.items.iter().find(|item| item.form_id == BOOK).expect("the book row");
    assert!(book.consumable && !book.readable, "FO3 / FNV skill books are used, not shown as text");
    assert_eq!(book.index, InventoryIndex(0).0);
}
