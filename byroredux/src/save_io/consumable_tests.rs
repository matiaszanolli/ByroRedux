//! Disk save/load commands followed by the production live-overlay helpers.
//! GPU cell reload is simulated by rebuilding entities in a different order.
use super::*;
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, EquipmentSlots, FormIdComponent, Inventory, InventoryIndex, ItemStack,
};
use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
use byroredux_core::string::StringPool;
use byroredux_plugin::esm::records::EsmIndex;

fn player(world: &mut World) -> byroredux_core::ecs::EntityId {
    let id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
        plugin: PluginId::from_filename("ConsumableFixture.esm"),
        local: LocalFormId(0x14),
    });
    let entity = world.spawn();
    world.insert(entity, FormIdComponent(id));
    world.insert_resource(crate::systems::PlayerEntity(Some(entity)));
    entity
}

fn world(index: &EsmIndex, directory: PathBuf) -> World {
    let mut world = World::new();
    let mut slots: Vec<_> = index.actor_values.keys().map(|&key| byroredux_scripting::load_order::global_slot_of(key)).collect();
    slots.sort_by_key(|slot| format!("{slot:?}"));
    slots.dedup();
    world.insert_resource(byroredux_scripting::LoadOrderIdentity::new(slots.into_iter().map(|slot| {
        (slot, PluginId::from_filename(&format!("fixture-{slot:?}")))
    }).collect()));
    world.insert_resource(FormIdPool::new());
    world.insert_resource(StringPool::new());
    world.insert_resource(byroredux_core::ecs::resources::HardcoreMode::default());
    world.insert_resource(build_save_registry());
    world.insert_resource(SaveState::new(directory, 4));
    world.insert_resource(PendingSaveLoadSlot::default());
    world.insert_resource(crate::extensions::SessionEventQueue::default());
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.insert_resource(crate::cell_loader::CurrentCellContext {
        cell_editor_id: "ConsumableFixtureCell".into(),
        esm_path: "ConsumableFixture.esm".into(),
        masters: vec![],
    });
    crate::inventory::install_catalog(&mut world, index);
    world
}

#[test]
fn ranked_empty_and_absent_perks_replace_live_state_on_disk_load() {
    use byroredux_core::character::Perks;
    let directory = tempfile::tempdir().unwrap();
    let index = EsmIndex::default();
    let mut source = world(&index, directory.path().to_owned());
    let saved_player = player(&mut source);
    let mut owned = Perks::default();
    owned.set_rank(77, 2);
    for slot in 0..3 {
        match slot {
            0 => {
                source.insert(saved_player, owned.clone());
            }
            1 => {
                source.insert(saved_player, Perks::default());
            }
            _ => {
                source.remove::<Perks>(saved_player);
            }
        }
        let output = SaveCommand.execute(&source, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
    }
    let mut live = world(&index, directory.path().to_owned());
    let unrelated = live.spawn();
    live.insert(unrelated, owned.clone());
    let live_player = player(&mut live);
    let mut outgoing = Perks::default();
    outgoing.set_rank(999, 1);
    live.insert(live_player, outgoing);
    for slot in [0, 1, 0, 2, 0, 2] {
        let output = LoadCommand.execute(&live, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
        let snapshot = live
            .resource_mut::<PendingSaveLoadSlot>()
            .snapshot
            .take()
            .unwrap();
        let registry = build_save_registry();
        byroredux_save::validate_snapshot_types(&registry, &snapshot).unwrap();
        translated(session_translator(&live), || byroredux_save::restore_resources(&mut live, &registry, &snapshot)).0.unwrap();
        let remap = byroredux_save::build_form_id_remap(&live, &registry, &snapshot);
        assert_eq!(remap.get(&saved_player), Some(&live_player));
        translated(session_translator(&live), || byroredux_save::apply_deltas(
            &mut live,
            &registry,
            &snapshot,
            &remap,
            MUTABLE_DELTA_COLUMNS,
        )).0
        .unwrap();
        let loaded = live.get::<Perks>(live_player);
        assert_eq!(
            loaded.as_ref().map_or(0, |p| p.rank(77)),
            if slot == 0 { 2 } else { 0 }
        );
        assert_eq!(loaded.as_ref().map_or(0, |p| p.rank(999)), 0);
        assert_eq!(loaded.is_some(), slot != 2);
        assert_eq!(live.get::<Perks>(unrelated).unwrap().rank(77), 2);
    }
}

fn disk_round_trip(index: &EsmIndex, potion: u32, restoration: f32) {
    disk_round_trip_with_perk(index, potion, restoration, None);
}

fn disk_round_trip_with_perk(index: &EsmIndex, potion: u32, restoration: f32, perk: Option<u32>) {
    use byroredux_core::character::Perks;
    let directory = tempfile::tempdir().unwrap();
    let health = index.health_actor_value_key().expect("health mapping");
    let plan = byroredux_plugin::consumables::restoration_plan(index, potion).unwrap();
    let limb_ids: Vec<_> = byroredux_plugin::consumables::BODY_CONDITION_VALUES
        .into_iter()
        .filter_map(|name| index.actor_value_form_id(name))
        .filter(|id| plan.iter().any(|e| e.actor_value == *id))
        .collect();
    let mut source = world(index, directory.path().to_owned());
    let saved_player = player(&mut source);
    if let Some(perk) = perk {
        let mut owned = Perks::default();
        owned.set_rank(perk, 1);
        source.insert(saved_player, owned);
    }
    let mut pool = ItemInstancePool::new();
    let potion_instance = pool.allocate(ItemInstance::default());
    let equipment_instance = pool.allocate(ItemInstance::default());
    source.insert_resource(pool);
    source.insert(
        saved_player,
        Inventory {
            items: vec![
                ItemStack {
                    base_form_id: potion,
                    count: 2,
                    instance: Some(potion_instance),
                },
                ItemStack {
                    base_form_id: 0x1234,
                    count: 1,
                    instance: Some(equipment_instance),
                },
            ],
        },
    );
    let mut equipment = EquipmentSlots::new();
    equipment.equip(1 << 4, InventoryIndex(1));
    source.insert(saved_player, equipment);
    source.insert(saved_player, ActorVitals { health });
    let mut values = ActorValues::from_pairs([(health, 100.0)]);
    seed_restoration_values(&mut values, index);
    for &id in &limb_ids {
        values.apply_damage(id, 80.0);
    }
    values.apply_damage(health, 60.0);
    source.insert(saved_player, values);

    for slot in 0..3 {
        if slot > 0 {
            assert_eq!(
                crate::inventory::apply_action(
                    &mut source,
                    byroredux_native_ui::InventoryAction::Consume {
                        index: 0,
                        form_id: potion
                    }
                ),
                crate::inventory::MutationResult::Consumed
            );
        }
        let output = SaveCommand.execute(&source, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
        assert!(output
            .lines
            .iter()
            .any(|line| line.contains(&format!("saved slot {slot}"))));
    }
    assert_eq!(source.resource::<ItemInstancePool>().live_count(), 1);

    let mut live = world(index, directory.path().to_owned());
    {
        live.spawn();
        live.spawn();
        live.spawn();
        let live_player = player(&mut live);
        assert_ne!(live_player, saved_player);
        // Deliberately poison live state; every loaded value must replace it.
        live.insert(live_player, ActorValues::from_pairs([(health, 999.0)]));
        live.insert(live_player, ActorVitals { health });
        live.insert(
            live_player,
            Inventory {
                items: vec![ItemStack::new(potion, 99)],
            },
        );
        live.insert(live_player, EquipmentSlots::new());
        let mut live_pool = ItemInstancePool::new();
        let stale = live_pool.allocate(ItemInstance::default());
        assert_eq!(stale, potion_instance, "force arena-handle collision");
        live.insert_resource(live_pool);
    }

    // Reuse the same world across backward, forward, and repeated loads. Each
    // overlay must replace the state left by the preceding load and use action.
    for slot in [2, 0, 1, 2, 2] {
        let live_player = live.resource::<crate::systems::PlayerEntity>().0.unwrap();
        // Opposite outgoing ownership must not select the wrong effect after
        // load. 0x3131 controls the real FO3 BloodPack's 19-point bonus.
        let mut outgoing = Perks::default();
        if perk.is_none() {
            outgoing.set_rank(0x3131, 1);
        }
        live.insert(live_player, outgoing);
        let output = LoadCommand.execute(&live, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
        let snapshot = live
            .resource_mut::<PendingSaveLoadSlot>()
            .snapshot
            .take()
            .expect("disk load queued");
        let registry = build_save_registry();
        byroredux_save::validate_snapshot_types(&registry, &snapshot).unwrap();
        translated(session_translator(&live), || byroredux_save::restore_resources(&mut live, &registry, &snapshot)).0.unwrap();
        let remap = byroredux_save::build_form_id_remap(&live, &registry, &snapshot);
        assert_eq!(remap.get(&saved_player), Some(&live_player));
        translated(session_translator(&live), || byroredux_save::apply_deltas(
            &mut live,
            &registry,
            &snapshot,
            &remap,
            MUTABLE_DELTA_COLUMNS,
        )).0
        .unwrap();
        assert_eq!(
            live.get::<Perks>(live_player)
                .as_ref()
                .map_or(0, |p| p.rank(perk.unwrap_or(0x3131))),
            u8::from(perk.is_some())
        );
        let inventory = live.get::<Inventory>(live_player).unwrap();
        assert_eq!(inventory.items.len(), 2);
        assert_eq!(inventory.items[0].count, 2 - slot);
        assert_eq!(
            inventory.items[0].instance,
            if slot == 2 {
                None
            } else {
                Some(potion_instance)
            }
        );
        assert_eq!(inventory.items[1].instance, Some(equipment_instance));
        drop(inventory);
        assert_eq!(
            live.get::<ActorValues>(live_player)
                .unwrap()
                .current(health),
            (40.0 + slot as f32 * restoration).min(100.0)
        );
        for &id in &limb_ids {
            assert_eq!(
                live.get::<ActorValues>(live_player).unwrap().current(id),
                (20.0 + slot as f32 * restoration).min(100.0)
            );
        }
        assert_eq!(
            live.get::<EquipmentSlots>(live_player).unwrap().at(4),
            Some(InventoryIndex(1))
        );
        assert_eq!(
            live.resource::<ItemInstancePool>().live_count(),
            if slot == 2 { 1 } else { 2 }
        );
        assert_eq!(
            live.resource::<ItemInstancePool>()
                .get(potion_instance)
                .is_some(),
            slot != 2
        );
        assert!(live
            .resource::<ItemInstancePool>()
            .get(equipment_instance)
            .is_some());
        // Loading itself must not re-emit the transient consumption message.
        assert!(crate::notifications::drain(&live).is_empty());
        let result = crate::inventory::apply_action(
            &mut live,
            byroredux_native_ui::InventoryAction::Consume {
                index: 0,
                form_id: potion,
            },
        );
        assert_eq!(
            result,
            if slot == 2 {
                crate::inventory::MutationResult::Unavailable
            } else {
                crate::inventory::MutationResult::Consumed
            }
        );
        let consumed = slot != 2;
        assert_eq!(
            live.get::<Inventory>(live_player).unwrap().items[0].count,
            2 - slot - u32::from(consumed)
        );
        assert_eq!(
            live.get::<ActorValues>(live_player)
                .unwrap()
                .current(health),
            (40.0 + (slot + u32::from(consumed)) as f32 * restoration).min(100.0)
        );
        // One line either way: "Used …" or, for the refused third
        // dose, the #4707 "Can't use … now".
        let lines = crate::notifications::drain(&live);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].starts_with("Used "), consumed, "{lines:?}");
    }
}

fn synthetic_index() -> EsmIndex {
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{
        AvifRecord, ItemKind, ItemRecord, MagicEffectItem, MgefRecord,
    };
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
    index.items.insert(
        10,
        ItemRecord {
            form_id: 10,
            common: Default::default(),
            kind: ItemKind::Aid {
                magic_effects: vec![20],
                addiction_chance: 0.0,
                withdrawal_effect: None,
                authored_effects: Some(vec![
                    byroredux_plugin::esm::records::items::ConsumableEffect {
                        effect: MagicEffectItem {
                            effect_form_id: 20,
                            magnitude: 25.0,
                            ..Default::default()
                        },
                        delivery: None,
                        actor_value_cache: None,
                        conditions: Vec::new(),
                        condition_flags: Vec::new(),
                    },
                ]),
                simple_consumption_header: true,
                medicine: false,
                food: false,
                immediate_effects: Some(vec![MagicEffectItem {
                    effect_form_id: 20,
                    magnitude: 25.0,
                    ..Default::default()
                }]),
            },
        },
    );
    index
}

#[test]
fn consumable_health_inventory_and_arena_survive_disk_load_overlay() {
    disk_round_trip(&synthetic_index(), 10, 25.0);
}

fn timed_disk_round_trip(
    index: &EsmIndex,
    potion: u32,
    instant: f32,
    rate: f32,
    duration: f32,
    perk: Option<u32>,
    hardcore: bool,
) {
    use byroredux_core::ecs::components::TimedRestorations;
    let directory = tempfile::tempdir().unwrap();
    let health = index.health_actor_value_key().unwrap();
    let mut source = world(index, directory.path().to_owned());
    source
        .resource_mut::<byroredux_core::ecs::resources::HardcoreMode>()
        .enabled = hardcore;
    let saved_player = player(&mut source);
    source.insert(saved_player, ActorVitals { health });
    let mut values = ActorValues::from_pairs([(health, 1000.0)]);
    seed_restoration_values(&mut values, index);
    values.apply_damage(health, 960.0);
    source.insert(saved_player, values);
    source.insert(
        saved_player,
        Inventory {
            items: vec![ItemStack::new(potion, 2)],
        },
    );
    if let Some(perk) = perk {
        let mut perks = byroredux_core::character::Perks::default();
        perks.set_rank(perk, 1);
        source.insert(saved_player, perks);
    }
    let output = SaveCommand.execute(&source, "0");
    assert!(!command_output_is_failure(&output), "{:?}", output.lines);
    assert_eq!(
        crate::inventory::apply_action(
            &mut source,
            byroredux_native_ui::InventoryAction::Consume {
                index: 0,
                form_id: potion
            }
        ),
        crate::inventory::MutationResult::Consumed
    );
    assert_eq!(
        source
            .get::<ActorValues>(saved_player)
            .unwrap()
            .current(health),
        40.0 + instant
    );
    crate::systems::restoration::restoration_system(&source, duration * 0.5);
    let midpoint = 40.0 + instant + rate * duration * 0.5;
    assert_eq!(
        source
            .get::<ActorValues>(saved_player)
            .unwrap()
            .current(health),
        midpoint
    );
    let output = SaveCommand.execute(&source, "1");
    assert!(!command_output_is_failure(&output), "{:?}", output.lines);
    let mut live = world(index, directory.path().to_owned());
    let _unrelated = live.spawn();
    let live_player = player(&mut live);
    live.insert(live_player, ActorVitals { health });
    live.insert(live_player, ActorValues::from_pairs([(health, 1000.0)]));
    // Repeat both directions: loading before consumption must remove outgoing
    // timed state; loading halfway through must restore remaining time once.
    for slot in [1, 0, 1, 0] {
        live.resource_mut::<byroredux_core::ecs::resources::HardcoreMode>()
            .enabled = !hardcore;
        let output = LoadCommand.execute(&live, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
        let snapshot = live
            .resource_mut::<PendingSaveLoadSlot>()
            .snapshot
            .take()
            .unwrap();
        let registry = build_save_registry();
        byroredux_save::validate_snapshot_types(&registry, &snapshot).unwrap();
        translated(session_translator(&live), || byroredux_save::restore_resources(&mut live, &registry, &snapshot)).0.unwrap();
        assert_eq!(
            live.resource::<byroredux_core::ecs::resources::HardcoreMode>()
                .enabled,
            hardcore
        );
        let remap = byroredux_save::build_form_id_remap(&live, &registry, &snapshot);
        assert_eq!(remap.get(&saved_player), Some(&live_player));
        translated(session_translator(&live), || byroredux_save::apply_deltas(
            &mut live,
            &registry,
            &snapshot,
            &remap,
            MUTABLE_DELTA_COLUMNS,
        )).0
        .unwrap();
        assert_eq!(
            live.get::<Inventory>(live_player).unwrap().items[0].count,
            if slot == 0 { 2 } else { 1 }
        );
        if slot == 1 {
            assert_eq!(
                live.get::<TimedRestorations>(live_player).unwrap().effects[0].remaining,
                f64::from(duration * 0.5)
            );
            assert_eq!(
                live.get::<ActorValues>(live_player)
                    .unwrap()
                    .current(health),
                midpoint
            );
            // Overshoot expiry: only the remaining half may restore health.
            crate::systems::restoration::restoration_system(&live, duration + 1.0);
            assert_eq!(
                live.get::<ActorValues>(live_player)
                    .unwrap()
                    .current(health),
                40.0 + instant + rate * duration
            );
            assert!(live
                .get::<TimedRestorations>(live_player)
                .unwrap()
                .effects
                .is_empty());
            // Leave a new outgoing effect before loading the absent column.
            assert_eq!(
                crate::inventory::apply_action(
                    &mut live,
                    byroredux_native_ui::InventoryAction::Consume {
                        index: 0,
                        form_id: potion
                    }
                ),
                crate::inventory::MutationResult::Consumed
            );
        } else {
            assert!(live.get::<TimedRestorations>(live_player).is_none());
            crate::systems::restoration::restoration_system(&live, duration);
            assert_eq!(
                live.get::<ActorValues>(live_player)
                    .unwrap()
                    .current(health),
                40.0
            );
        }
    }
}

#[test]
fn timed_consumable_midpoint_and_absence_survive_disk_overlay() {
    let mut index = synthetic_index();
    index
        .magic_effects
        .get_mut(&20)
        .unwrap()
        .timed_restoration_av = Some(24);
    if let byroredux_plugin::esm::records::ItemKind::Aid {
        authored_effects: Some(effects),
        ..
    } = &mut index.items.get_mut(&10).unwrap().kind
    {
        effects[0].effect.duration = 3;
    }
    timed_disk_round_trip(&index, 10, 0.0, 25.0, 3.0, None, false);
}

#[test]
#[ignore = "requires installed Fallout New Vegas master"]
fn real_new_vegas_timed_restoratives_survive_disk_overlay() {
    let path = byroredux_plugin::esm::test_paths::fnv_esm();
    let index = byroredux_plugin::esm::parse_esm(&std::fs::read(path).unwrap()).unwrap();
    timed_disk_round_trip(&index, 0x1613BD, 0.0, 2.0, 18.0, None, false);
    timed_disk_round_trip(&index, 0x34051, 1.0, 4.0, 5.0, Some(0x3131), false);
    disk_round_trip(&index, 0x34051, 1.0);
}

fn seed_restoration_values(values: &mut ActorValues, index: &EsmIndex) {
    if let Some(medicine) = index.actor_value_form_id("Medicine") {
        values.set_base(medicine, 0.0); // fixture verifies the authored base rate
    }
    for name in byroredux_plugin::consumables::BODY_CONDITION_VALUES {
        if let Some(id) = index.actor_value_form_id(name) {
            values.set_base(id, 100.0);
        }
    }
}

#[test]
#[ignore = "requires installed Fallout 3 and New Vegas masters"]
fn real_stimpaks_survive_disk_overlay_in_normal_and_hardcore_modes() {
    for (path, nv) in [
        (byroredux_plugin::esm::test_paths::fo3_esm(), false),
        (byroredux_plugin::esm::test_paths::fnv_esm(), true),
    ] {
        let index = byroredux_plugin::esm::parse_esm(&std::fs::read(path).unwrap()).unwrap();
        disk_round_trip(&index, 0x15169, 30.0);
        disk_round_trip_with_perk(&index, 0x15169, 36.0, Some(0x94ebf));
        if nv {
            timed_disk_round_trip(&index, 0x15169, 0.0, 5.0, 6.0, None, true);
            timed_disk_round_trip(&index, 0x15169, 0.0, 6.0, 6.0, Some(0x94ebf), true);
        }
    }
}

#[test]
#[ignore = "requires installed Skyrim SE master"]
fn real_skyrim_potion_survives_disk_load_overlay() {
    let path = byroredux_plugin::esm::test_paths::skyrim_se_esm();
    let index =
        byroredux_plugin::esm::parse_esm(&std::fs::read(path).expect("Skyrim master required"))
            .unwrap();
    disk_round_trip(&index, 0x3EADD, 25.0);
}

#[test]
#[ignore = "requires installed Fallout 3 master"]
fn real_fallout3_water_survives_disk_load_overlay() {
    let path = byroredux_plugin::esm::test_paths::fo3_esm();
    let index =
        byroredux_plugin::esm::parse_esm(&std::fs::read(path).expect("Fallout 3 master required"))
            .unwrap();
    assert_eq!(index.items[&0x151A3].common.editor_id, "WaterPurified");
    // Conditional Stimpak effects must not be flattened into one restoration.
    assert!(byroredux_plugin::consumables::instant_restorations(&index, 0x15169).is_none());
    disk_round_trip(&index, 0x151A3, 20.0);
    // BloodPack without its perk restores only the unconditional point.
    disk_round_trip(&index, 0x34051, 1.0);
    disk_round_trip_with_perk(&index, 0x34051, 20.0, Some(0x3131));
}

/// #6759 -- a reputation a quest script earned (`AddReputation` / `SetReputation`) rides the save, so a
/// load restores it instead of resetting the player to Neutral; a save taken before any reputation
/// existed clears one the outgoing session earned (the column is replacing).
#[test]
fn faction_reputation_round_trips_through_a_disk_save_and_load() {
    use byroredux_core::character::FactionReputation;
    let directory = tempfile::tempdir().unwrap();
    let index = EsmIndex::default();
    let mut source = world(&index, directory.path().to_owned());
    let saved_player = player(&mut source);
    let mut earned = FactionReputation::default();
    earned.add_fame(0x77, 12);
    earned.add_infamy(0x77, 3);
    for slot in 0..2 {
        if slot == 0 {
            source.insert(saved_player, earned.clone());
        } else {
            source.remove::<FactionReputation>(saved_player);
        }
        let output = SaveCommand.execute(&source, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
    }
    let mut live = world(&index, directory.path().to_owned());
    let live_player = player(&mut live);
    let mut outgoing = FactionReputation::default();
    outgoing.add_fame(0x99, 50);
    live.insert(live_player, outgoing);
    for slot in [0, 1] {
        let output = LoadCommand.execute(&live, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
        let snapshot = live.resource_mut::<PendingSaveLoadSlot>().snapshot.take().unwrap();
        let registry = build_save_registry();
        byroredux_save::validate_snapshot_types(&registry, &snapshot).unwrap();
        translated(session_translator(&live), || byroredux_save::restore_resources(&mut live, &registry, &snapshot)).0.unwrap();
        let remap = byroredux_save::build_form_id_remap(&live, &registry, &snapshot);
        translated(session_translator(&live), || byroredux_save::apply_deltas(&mut live, &registry, &snapshot, &remap, MUTABLE_DELTA_COLUMNS)).0.unwrap();
        let loaded = live.get::<FactionReputation>(live_player);
        if slot == 0 {
            let loaded = loaded.expect("the saved reputation is restored");
            assert_eq!((loaded.fame(0x77), loaded.infamy(0x77)), (12, 3));
            assert_eq!(loaded.fame(0x99), 0, "the outgoing session's standing is replaced");
        } else {
            assert!(loaded.is_none(), "a save without reputation clears the outgoing one");
        }
    }
}

/// VATS-LIMB-009 -- the dismemberment record an actor earned (a limb gone, the killing blow's location) rides the
/// save, so a load restores it for `IsLimbGone` / `GetKillingBlowLimb`; a save taken before any record existed
/// clears one the outgoing session wrote (the column is replacing).
#[test]
fn dismember_record_round_trips_through_a_disk_save_and_load() {
    use byroredux_core::character::DismemberRecord;
    let directory = tempfile::tempdir().unwrap();
    let index = EsmIndex::default();
    let mut source = world(&index, directory.path().to_owned());
    let saved_player = player(&mut source);
    let mut earned = DismemberRecord::default();
    earned.mark_gone(5);
    earned.mark_gone(10);
    earned.killing_blow = Some(1);
    for slot in 0..2 {
        if slot == 0 {
            source.insert(saved_player, earned);
        } else {
            source.remove::<DismemberRecord>(saved_player);
        }
        let output = SaveCommand.execute(&source, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
    }
    let mut live = world(&index, directory.path().to_owned());
    let live_player = player(&mut live);
    let mut outgoing = DismemberRecord::default();
    outgoing.mark_gone(7);
    live.insert(live_player, outgoing);
    for slot in [0, 1] {
        let output = LoadCommand.execute(&live, &slot.to_string());
        assert!(!command_output_is_failure(&output), "{:?}", output.lines);
        let snapshot = live.resource_mut::<PendingSaveLoadSlot>().snapshot.take().unwrap();
        let registry = build_save_registry();
        byroredux_save::validate_snapshot_types(&registry, &snapshot).unwrap();
        translated(session_translator(&live), || byroredux_save::restore_resources(&mut live, &registry, &snapshot)).0.unwrap();
        let remap = byroredux_save::build_form_id_remap(&live, &registry, &snapshot);
        translated(session_translator(&live), || byroredux_save::apply_deltas(&mut live, &registry, &snapshot, &remap, MUTABLE_DELTA_COLUMNS)).0.unwrap();
        let loaded = live.get::<DismemberRecord>(live_player).map(|record| *record);
        if slot == 0 {
            let loaded = loaded.expect("the saved record is restored");
            assert_eq!(loaded, earned);
            assert!(loaded.is_gone(5) && loaded.is_gone(10) && !loaded.is_gone(7), "the outgoing session's limb is replaced");
        } else {
            assert!(loaded.is_none(), "a save without a record clears the outgoing one");
        }
    }
}

/// XCT-LOC-003 (#6852, PRD scenario 2) / XCT-OFF-001 (#6854) — the relocation
/// ledger rides the save: a moved actor's cell and pose and an offscreen
/// actor's journey come back on a load, replacing the outgoing session's
/// ledger, so a reload puts the actor in its current space and not its home
/// cell (the loader reads the ledger, `cell_loader::relocated::skipped_at_home`).
#[test]
fn the_relocation_ledger_round_trips_through_a_disk_save_and_load() {
    use byroredux_scripting::{ActorRelocations, CreatedCell, CreatedPlacement, Journey};
    let directory = tempfile::tempdir().unwrap();
    let index = EsmIndex::default();
    let mut source = world(&index, directory.path().to_owned());
    player(&mut source);
    let outside = CreatedPlacement {
        cell: CreatedCell::Exterior { worldspace: "wastelandnv".into(), grid: (-17, 0) },
        position_zup: [-68000.0, 100.0, 8000.0],
        rotation_zup: [0.0, 0.0, 1.5],
    };
    let saloon = CreatedPlacement {
        cell: CreatedCell::Interior { editor_id: "GSProspectorSaloonInterior".into() },
        position_zup: [10.0, 20.0, 30.0],
        rotation_zup: [0.0; 3],
    };
    let mut ledger = ActorRelocations::default();
    ledger.relocate(0x0010_4E85, outside.clone());
    ledger.start_journey(
        0x0010_4E86,
        Journey { destination: 0x0010_A201, origin: saloon.clone(), arrival: outside.clone(), last_door: Some(outside), arrives_at_hours: 31.5 },
    );
    source.insert_resource(ledger.clone());
    let output = SaveCommand.execute(&source, "0");
    assert!(!command_output_is_failure(&output), "{:?}", output.lines);

    let mut live = world(&index, directory.path().to_owned());
    player(&mut live);
    let mut outgoing = ActorRelocations::default();
    outgoing.relocate(0x0099_0001, saloon);
    live.insert_resource(outgoing);
    let output = LoadCommand.execute(&live, "0");
    assert!(!command_output_is_failure(&output), "{:?}", output.lines);
    let snapshot = live.resource_mut::<PendingSaveLoadSlot>().snapshot.take().unwrap();
    let registry = build_save_registry();
    byroredux_save::validate_snapshot_types(&registry, &snapshot).unwrap();
    translated(session_translator(&live), || byroredux_save::restore_resources(&mut live, &registry, &snapshot)).0.unwrap();
    let restored = live.resource::<ActorRelocations>();
    assert_eq!(*restored, ledger, "the saved ledger replaces the outgoing one");
    assert!(restored.contains(0x0010_4E85) && restored.contains(0x0010_4E86));
    assert!(!restored.contains(0x0099_0001));
    drop(restored);
    assert!(
        crate::cell_loader::relocated::skipped_at_home(&live, 0x0010_4E85),
        "a reload does not spawn the moved actor in its home cell"
    );
    assert!(crate::cell_loader::relocated::skipped_at_home(&live, 0x0010_4E86), "nor the one on the road");
}
