//! Extracted from `save_io.rs`'s inline `mod tests` (#2407 / TD1-004).
//! Production code there is ~1030 LOC; the test bulk alone pushed the
//! file past 3000. Split by topic, contents unchanged.

use super::*;
use byroredux_core::form_id::FormIdPool;
use byroredux_core::math::Vec3;
use byroredux_core::string::StringPool;
use byroredux_save::decode;

const LIVE_LOAD_SOURCE: &str = include_str!("live_load.rs");

fn load_phase_source(signature: &str) -> &'static str {
    byroredux_core::source_scan::function_text(LIVE_LOAD_SOURCE, signature)
}

fn load_drain_source() -> &'static str {
    load_phase_source("pub fn execute_pending_save_loads(")
}

#[test]
fn live_load_drain_stays_within_its_size_budget() {
    let lines = byroredux_core::source_scan::code_line_count(load_drain_source());
    assert!(lines <= 200, "execute_pending_save_loads has {lines} code lines (limit 200, #7490)");
}

/// A session over real plugin files with the stores the save and load commands use: what boot installs for this
/// purpose, from `paths` in load order, saving under `dir`.
pub(crate) fn plugin_session(paths: &[&str], dir: &std::path::Path) -> (World, byroredux_plugin::esm::records::EsmIndex) {
    use crate::cell_loader::load_order::{GlobalFormIdResolver, install_form_resolver, parse_record_indexes_in_load_order};
    let (index, order) = parse_record_indexes_in_load_order(paths).unwrap();
    let mut world = World::new();
    world.insert_resource(FormIdPool::new());
    world.insert_resource(StringPool::new());
    world.insert_resource(build_save_registry());
    world.insert_resource(SaveState::new(dir.to_path_buf(), 4));
    world.insert_resource(PendingSaveLoadSlot::default());
    world.insert_resource(crate::extensions::SessionEventQueue::default());
    world.insert_resource(crate::cell_loader::CurrentCellContext {
        cell_editor_id: "FixtureCell".into(),
        esm_path: paths.last().unwrap().to_string(),
        masters: paths[..paths.len() - 1].iter().map(|path| (*path).to_owned()).collect(),
    });
    let resolver = GlobalFormIdResolver::from_load_order_with_records(&order, &index.record_types);
    install_form_resolver(&mut world, resolver, std::sync::Arc::new(order));
    crate::inventory::install_catalog(&mut world, &index);
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    (world, index)
}

/// The player body a save names and a load finds again.
pub(crate) fn spawn_saved_player(world: &mut World) -> byroredux_core::ecs::EntityId {
    use byroredux_core::ecs::components::FormIdComponent;
    use byroredux_core::form_id::PLAYER_FORM_ID_PAIR;
    let player = world.spawn();
    let id = world.resource_mut::<FormIdPool>().intern(PLAYER_FORM_ID_PAIR);
    world.insert(player, FormIdComponent(id));
    world.insert_resource(crate::systems::PlayerEntity(Some(player)));
    player
}

/// `load 0` as far as it goes without a cell to reload: the command reads the slot, then the drain's request
/// discard, resource restore and delta overlay run against `live`'s population and load order.
pub(crate) fn load_slot_zero(
    live: &mut World,
) -> std::collections::HashMap<byroredux_core::ecs::EntityId, byroredux_core::ecs::EntityId> {
    let loaded = LoadCommand.execute(live, "0");
    assert!(!command_output_is_failure(&loaded), "{:?}", loaded.lines);
    let snapshot = live.resource_mut::<PendingSaveLoadSlot>().snapshot.take().unwrap();
    discard_outgoing_session_requests(live);
    let registry = build_save_registry();
    let translator = session_translator(live);
    translated(translator.clone(), || byroredux_save::restore_resources(live, &registry, &snapshot)).0.unwrap();
    let remap = byroredux_save::build_form_id_remap(live, &registry, &snapshot);
    let bodies = live_load::package_body_remap(live, &remap);
    translated(translator, || live_load::apply_live_deltas(live, &registry, &snapshot, &remap, &bodies))
        .0
        .unwrap();
    remap
}

#[test]
fn skyrim_held_weapon_and_spell_survive_a_changed_plugin_slot() {
    use crate::cell_loader::load_order::{build_record, build_tes4_with_masters, wrap_group};
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
    use byroredux_plugin::esm::records::SlotHands;
    use byroredux_scripting::hands::{equip_to_hand, hand_item, Hand, HandEquip, HandFacts, HandItem};

    const RIGHT_SLOT: u32 = 0x0000_0800;
    const JUNK: u32 = 0x0000_0801;
    const OLD_SPELL: u32 = 0x0100_0900;
    const OLD_SWORD: u32 = 0x0100_0901;
    const NEW_SPELL: u32 = 0x0200_0900;
    const NEW_SWORD: u32 = 0x0200_0901;

    let dir = tempfile::tempdir().unwrap();
    let files = ["Skyrim.esm", "Other.esp", "Hands.esp"].map(|name| dir.path().join(name));
    let mut base = build_tes4_with_masters(0, &[]);
    let right = build_record(b"EQUP", RIGHT_SLOT, &[(b"EDID", b"RightHand\0".to_vec())]);
    base.extend(wrap_group(b"EQUP", &right));
    base.extend(wrap_group(b"MISC", &build_record(b"MISC", JUNK, &[])));
    std::fs::write(&files[0], base).unwrap();

    let item_slot = || (b"ETYP", RIGHT_SLOT.to_le_bytes().to_vec());
    let spell_plugin = |name: &[u8]| {
        let mut plugin = build_tes4_with_masters(0, &["Skyrim.esm"]);
        let spell = build_record(b"SPEL", OLD_SPELL, &[(b"EDID", name.to_vec()), item_slot()]);
        plugin.extend(wrap_group(b"SPEL", &spell));
        plugin
    };
    // The same local form in another plugin now occupies the old global FormID.
    std::fs::write(&files[1], spell_plugin(b"DifferentSpell\0")).unwrap();
    let mut hands = spell_plugin(b"SavedSpell\0");
    let sword = build_record(b"WEAP", OLD_SWORD, &[(b"DNAM", vec![1]), item_slot()]);
    hands.extend(wrap_group(b"WEAP", &sword));
    std::fs::write(&files[2], hands).unwrap();

    let session = |paths: &[&str]| plugin_session(paths, dir.path());

    let paths = files.each_ref().map(|path| path.to_str().unwrap());
    let (mut source, original) = session(&[paths[0], paths[2]]);
    assert_eq!(original.spells[&OLD_SPELL].editor_id, "SavedSpell");
    let saved_player = spawn_saved_player(&mut source);
    let mut inventory = Inventory::new();
    inventory.push(ItemStack::new(JUNK, 1));
    let held_index = inventory.push(ItemStack::new(OLD_SWORD, 2));
    source.insert(saved_player, inventory);
    let mut slots = EquipmentSlots::new();
    equip_to_hand(
        &mut slots,
        HandEquip::Weapon { index: held_index, hands: SlotHands::Right },
        Hand::Left,
        &HandFacts { stack_count: 2, ..Default::default() },
    ).unwrap();
    equip_to_hand(
        &mut slots,
        HandEquip::Spell { form: OLD_SPELL, hands: SlotHands::Right },
        Hand::Right,
        &HandFacts::default(),
    ).unwrap();
    source.insert(saved_player, slots);
    assert_eq!(hand_item(&source, saved_player, Hand::Left).weapon(), Some(OLD_SWORD));
    assert_eq!(hand_item(&source, saved_player, Hand::Right).spell(), Some(OLD_SPELL));
    let saved = SaveCommand.execute(&source, "0");
    assert!(!command_output_is_failure(&saved), "{:?}", saved.lines);

    let (mut live, reordered) = session(&paths);
    assert_eq!(reordered.spells[&OLD_SPELL].editor_id, "DifferentSpell");
    assert_eq!(reordered.spells[&NEW_SPELL].editor_id, "SavedSpell");
    live.spawn();
    let live_player = spawn_saved_player(&mut live);
    live.insert(live_player, Inventory::new());
    live.insert(live_player, EquipmentSlots::new());
    let remap = load_slot_zero(&mut live);
    assert_ne!(saved_player, live_player);
    assert_eq!(remap.get(&saved_player), Some(&live_player));

    assert_eq!(
        hand_item(&live, live_player, Hand::Left),
        HandItem::Weapon { index: held_index, base: NEW_SWORD, anim_type: 1, both: false },
    );
    assert_eq!(hand_item(&live, live_player, Hand::Right), HandItem::Spell { form: NEW_SPELL });
    let inventory = live.get::<Inventory>(live_player).unwrap();
    assert_eq!(inventory.get(held_index), Some(&ItemStack::new(NEW_SWORD, 2)));
}

/// FlyCam round-trip: capture reads the camera Transform + look
/// angles into [`PlayerPose`]; apply puts them back after the pose is
/// scrambled — the camera returns to the saved spot and InputState to
/// the saved yaw/pitch.
#[test]
fn player_pose_round_trips_flycam() {
    use crate::components::InputState;
    use crate::systems::PlayerMode;
    use byroredux_core::ecs::{ActiveCamera, Transform};

    let mut world = World::new();
    world.insert_resource(PlayerMode::FlyCam);
    world.insert_resource(PlayerPose::default());
    world.insert_resource(InputState {
        yaw: 1.25,
        pitch: -0.4,
        ..InputState::default()
    });

    let cam = world.spawn();
    world.insert(
        cam,
        Transform::from_translation(Vec3::new(10.0, 20.0, 30.0)),
    );
    world.insert_resource(ActiveCamera(cam));

    capture_player_pose(&world);
    let pose = *world.resource::<PlayerPose>();
    assert_eq!(pose.position, [10.0, 20.0, 30.0]);
    assert!((pose.yaw - 1.25).abs() < 1e-6);
    assert!((pose.pitch + 0.4).abs() < 1e-6);
    assert!(!pose.character_mode);

    // Scramble, then restore.
    {
        let mut tq = world.query_mut::<Transform>().unwrap();
        tq.get_mut(cam).unwrap().translation = Vec3::ZERO;
    }
    {
        let mut i = world.resource_mut::<InputState>();
        i.yaw = 0.0;
        i.pitch = 0.0;
    }
    apply_player_pose(&mut world, &pose);

    assert_eq!(
        world.get::<Transform>(cam).unwrap().translation,
        Vec3::new(10.0, 20.0, 30.0)
    );
    let i = world.resource::<InputState>();
    assert!((i.yaw - 1.25).abs() < 1e-6);
    assert!((i.pitch + 0.4).abs() < 1e-6);
}

/// Character mode keys the captured position off the player *body*
/// (not the camera), and apply moves that body — the camera follows
/// it the next frame via `camera_follow_system`.
#[test]
fn player_pose_character_tracks_body() {
    use crate::components::InputState;
    use crate::systems::{PlayerEntity, PlayerMode};
    use byroredux_core::ecs::{GlobalTransform, Transform};
    use byroredux_core::math::Quat;

    let mut world = World::new();
    world.insert_resource(PlayerMode::Character);
    world.insert_resource(PlayerPose::default());
    world.insert_resource(InputState::default());
    let body = world.spawn();
    world.insert(
        body,
        Transform::from_translation(Vec3::new(-5.0, 64.0, 12.0)),
    );
    world.insert(
        body,
        GlobalTransform::new(Vec3::new(-5.0, 64.0, 12.0), Quat::IDENTITY, 1.0),
    );
    world.insert_resource(PlayerEntity(Some(body)));

    capture_player_pose(&world);
    let pose = *world.resource::<PlayerPose>();
    assert_eq!(pose.position, [-5.0, 64.0, 12.0]);
    assert!(pose.character_mode);

    // Apply a different saved pose; the body relocates (no Rapier
    // handles in the test → `set_kinematic_translation` is a no-op).
    let restored = PlayerPose {
        position: [100.0, 50.0, -25.0],
        yaw: 0.5,
        pitch: 0.1,
        character_mode: true,
    };
    apply_player_pose(&mut world, &restored);
    let tq = world.query::<Transform>().unwrap();
    assert_eq!(
        tq.get(body).unwrap().translation,
        Vec3::new(100.0, 50.0, -25.0)
    );
}

/// #2018 / SAVE-D6-03 — a pose saved in FlyCam mode (`pose.position` is
/// the CAMERA position) reloaded into a live Character-mode session
/// must still relocate the BODY, not fall through to the camera-only
/// branch (which `camera_follow_system` would silently overwrite one
/// frame later). The body's feet land `eye_height` below the saved
/// camera position, mirroring `snap_character_body_to_camera`'s
/// `cam_pos - eye_height` — so `camera_follow_system` re-derives
/// exactly the saved camera vantage (`body.y + eye_height ==
/// saved_camera.y`) every subsequent frame instead of reverting.
#[test]
fn player_pose_flycam_saved_relocates_body_in_live_character_mode() {
    use crate::components::InputState;
    use crate::systems::{PlayerEntity, PlayerMode};
    use byroredux_core::ecs::{GlobalTransform, Transform};
    use byroredux_core::math::Quat;
    use byroredux_physics::CharacterController;

    let mut world = World::new();
    world.insert_resource(PlayerMode::Character);
    world.insert_resource(InputState::default());
    let body = world.spawn();
    // Body sits far from the saved pose before restore — proves the
    // fallback branch (which left it untouched pre-fix) didn't run.
    world.insert(body, Transform::from_translation(Vec3::new(0.0, 0.0, 0.0)));
    world.insert(
        body,
        GlobalTransform::new(Vec3::new(0.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
    );
    world.insert(body, CharacterController::HUMAN);
    world.insert_resource(PlayerEntity(Some(body)));

    // A FlyCam-mode save: `position` is the camera's absolute position.
    let saved = PlayerPose {
        position: [10.0, 200.0, 30.0],
        yaw: 0.3,
        pitch: -0.1,
        character_mode: false,
    };
    apply_player_pose(&mut world, &saved);

    let expected_body_y = 200.0 - CharacterController::HUMAN.eye_height;
    let tq = world.query::<Transform>().unwrap();
    let body_pos = tq.get(body).unwrap().translation;
    assert_eq!(
        body_pos,
        Vec3::new(10.0, expected_body_y, 30.0),
        "body must relocate to camera_pos - eye_height, not stay untouched"
    );

    // `camera_follow_system`'s derivation must reproduce the exact
    // saved camera Y from this body placement.
    assert_eq!(
        body_pos.y + CharacterController::HUMAN.eye_height,
        200.0,
        "camera_follow_system's body.y + eye_height must reproduce the saved camera Y"
    );
}

/// A `PlayerPose` rides along in the snapshot as a registered resource
/// and decodes back out by name — the wire the live load reads.
#[test]
fn player_pose_survives_snapshot_round_trip() {
    let reg = build_save_registry();
    let mut world = World::new();
    world.insert_resource(StringPool::new());
    world.insert_resource(FormIdPool::new());
    world.insert_resource(PlayerPose {
        position: [1.0, 2.0, 3.0],
        yaw: 0.7,
        pitch: -0.2,
        character_mode: true,
    });

    let snap = save_world(&world, &reg).unwrap();
    let bytes = encode(&snap, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let pose = snapshot_player_pose(&decoded).expect("pose column present");
    assert_eq!(pose.position, [1.0, 2.0, 3.0]);
    assert!(pose.character_mode);
    assert!((pose.yaw - 0.7).abs() < 1e-6);
}

/// The day/night clock is persistent gameplay state, not a render-only
/// parameter. Exercise the same resource overlay used by a live `load`,
/// including the hidden rate retained while the clock is paused.
#[test]
fn game_time_survives_live_resource_restore() {
    use crate::components::GameTimeRes;

    let reg = build_save_registry();
    let mut source = World::new();
    source.insert_resource(StringPool::new());
    source.insert_resource(FormIdPool::new());
    let mut game_time = GameTimeRes::new(23.5, 120.0);
    game_time.advance_hours(49.0);
    game_time.pause();
    source.insert_resource(game_time);

    let snapshot = save_world(&source, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut restored = World::new();
    restored.insert_resource(GameTimeRes::default());
    byroredux_save::restore_resources(&mut restored, &reg, &decoded).unwrap();

    let mut time = restored.resource_mut::<GameTimeRes>();
    assert_eq!(time.day, 3);
    assert!((time.hour - 0.5).abs() < 1e-6);
    assert!(time.is_paused());
    time.resume();
    assert_eq!(time.time_scale, 120.0);
}

/// #1862 / SAVE-07 — `QuestStageState` and `QuestObjectiveState` are
/// live gameplay state (Papyrus `SetStage`/`GetStageDone` and
/// `SetObjectiveDisplayed`/`SetObjectiveCompleted`/`SetObjectiveFailed`),
/// mutated every frame by real recognizer-emitted scripts. Pre-fix
/// neither type carried a `Serialize`/`Deserialize` derive and neither
/// was registered in `build_save_registry`, so both silently reverted
/// to default on every save/load. This pins the round trip through the
/// same snapshot → encode → decode → restore_resources pipeline the
/// live M45.1 overlay load uses.
#[test]
fn quest_stage_and_objective_state_survive_snapshot_round_trip() {
    use byroredux_scripting::quest_stages::{QuestFormId, QuestObjectiveState, QuestStageState};

    let reg = build_save_registry();
    let mut world = World::new();
    world.insert_resource(StringPool::new());
    world.insert_resource(FormIdPool::new());

    let quest = QuestFormId(0x0002_2f08); // the real DA10 quest FormID
    let mut stages = QuestStageState::default();
    stages.set_stage(quest, 37);
    stages.set_stage(quest, 40);
    world.insert_resource(stages);

    let mut objectives = QuestObjectiveState::default();
    objectives.set_displayed(quest, 10, true);
    objectives.set_completed(quest, 10, true);
    world.insert_resource(objectives);

    let snap = save_world(&world, &reg).unwrap();
    let bytes = encode(&snap, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    // Full restore_world path (loose/test load).
    let mut restored_world = World::new();
    byroredux_save::restore_world(&mut restored_world, &reg, &decoded).unwrap();
    let restored_stages = restored_world.resource::<QuestStageState>();
    assert_eq!(restored_stages.get_stage(quest), 40);
    assert!(restored_stages.get_stage_done(quest, 37));
    assert!(restored_stages.get_stage_done(quest, 40));
    assert!(
        !restored_stages.get_stage_done(quest, 20),
        "never-visited stage stays false"
    );
    // #3819 — drop before acquiring `QuestObjectiveState` below. The
    // `BYRO_LOCK_ORDER_CHECK=1` thread-local graph tracks acquisitions by
    // TYPE, not by which `World` instance a `ResourceRead` came from — an
    // un-dropped guard here (its lexical scope runs to the end of this
    // test fn) would still record a `QuestStageState → QuestObjectiveState`
    // edge against this thread even though `overlay_world` below is a
    // completely different `World`. Without this drop (and the matching
    // one after `restored_objectives`), that edge plus the reverse one at
    // `overlay_stages` closes a same-thread cycle and panics.
    drop(restored_stages);

    let restored_objectives = restored_world.resource::<QuestObjectiveState>();
    let status = restored_objectives.get(quest, 10);
    assert!(status.displayed);
    assert!(status.completed);
    assert!(!status.failed);
    drop(restored_objectives);

    // Live M45.1 overlay path (restore_resources — resource-only, no
    // entity clear/respawn).
    let mut overlay_world = World::new();
    overlay_world.insert_resource(StringPool::new());
    overlay_world.insert_resource(FormIdPool::new());
    byroredux_save::restore_resources(&mut overlay_world, &reg, &decoded).unwrap();
    let overlay_stages = overlay_world.resource::<QuestStageState>();
    assert_eq!(overlay_stages.get_stage(quest), 40);
    assert!(overlay_stages.get_stage_done(quest, 37));
}

/// QUST alias CNTO entries are permanent grants. The alias resolver's
/// ledger must survive a live resource restore where the reloaded actor's
/// session-local entity ID differs from the one present at save time.
#[test]
fn quest_alias_inventory_grant_ledger_survives_live_reload_with_new_entity_id() {
    use byroredux_plugin::esm::records::{
        AliasFillType, AliasInjectedData, QuestAlias, QustRecord,
    };
    use byroredux_scripting::{
        install_scene_quest_aliases, refresh_scene_actor_bindings, SceneAliasCandidate,
    };

    let reg = build_save_registry();
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    let actor = world.spawn();
    world.insert(
        actor,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    let quest_record = QustRecord {
        form_id: 0x100,
        aliases: vec![QuestAlias {
            alias_id: 1,
            fill_type: Some(AliasFillType::ForcedReference(0xA1)),
            injected: AliasInjectedData {
                inventory: vec![(0xC1, 2), (0xC2, 1)],
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    install_scene_quest_aliases(&mut world, [quest_record.clone()]);
    refresh_scene_actor_bindings(&world);

    let snap = save_world(&world, &reg).unwrap();
    let grants = snap.resources["QuestAliasInjectionState"]["inventory_grants"]
        .as_array()
        .expect("grant ledger serializes as a sequence");
    assert_eq!(grants.len(), 2);

    let bytes = encode(&snap, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();
    let mut restored = World::new();
    byroredux_scripting::register(&mut restored);
    let _unrelated = restored.spawn();
    let restored_actor = restored.spawn();
    assert_ne!(
        restored_actor, actor,
        "live reload advances allocation and must not preserve entity ids"
    );
    restored.insert(
        restored_actor,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    let mut inventory = byroredux_core::ecs::components::Inventory::new();
    inventory.push(byroredux_core::ecs::components::ItemStack::new(0xC1, 2));
    inventory.push(byroredux_core::ecs::components::ItemStack::new(0xC2, 1));
    restored.insert(restored_actor, inventory);
    byroredux_save::restore_resources(&mut restored, &reg, &decoded).unwrap();
    install_scene_quest_aliases(&mut restored, [quest_record]);
    refresh_scene_actor_bindings(&restored);
    assert_eq!(
        restored
            .get::<byroredux_core::ecs::components::Inventory>(restored_actor)
            .unwrap()
            .items
            .len(),
        2,
        "restored ledger prevents duplicate CNTO stacks on first refresh"
    );
    let restored_snap = save_world(&restored, &reg).unwrap();
    let restored_grants = restored_snap.resources["QuestAliasInjectionState"]["inventory_grants"]
        .as_array()
        .expect("restored grant ledger remains serializable");
    assert_eq!(restored_grants.len(), 2);
}

/// #3789 — the saved `ReferenceEnableState` must be in the world BEFORE the
/// cell reload spawns anything. #4135 — but that pre-reload restore must be
/// the `PRE_RELOAD_RESOURCES` *subset*, not the wholesale `restore_resources`,
/// or it clobbers `ItemInstancePool` before the reload's own teardown
/// releases the live session's item instances into it (see
/// `pre_reload_item_instance_pool_survives_teardown_release` below for the
/// corruption this once caused).
///
/// Since #3278 the ledger has a *spawn-time* consumer:
/// `cell_loader::spawn::placement_is_disabled` consults it per placed REFR,
/// ahead of any mesh, collider or light. `restore_resources` used to run
/// only after the reload, so the reload took its spawn decisions against the
/// live session's ledger — on a fresh `--load N` that is
/// `ReferenceEnableState::default()`, i.e. everything enabled, so every
/// reference the save recorded as disabled came back solid. `apply_deltas`,
/// which follows, is additive-only by contract and can neither spawn nor
/// despawn, so nothing downstream could correct it.
///
/// Pinned by source ordering: `execute_pending_save_loads` needs a live
/// `VulkanContext` and on-disk archives, so the spawn decision itself is not
/// reachable from a unit test. What is checkable — and what actually broke —
/// is that the restore precedes the reload.
#[test]
fn saved_resources_are_restored_before_the_cell_reload() {
    let body = load_drain_source();
    let preflight = body.find("if !preflight_snapshot(").expect("the drain checks the snapshot before restoring it");
    let pre_restore = body
        .find(
            "byroredux_save::restore_resources_subset(world, &registry, &snapshot, \
             PRE_RELOAD_RESOURCES)",
        )
        .expect(
            "the drain must restore saved resources before reload via the PRE_RELOAD_RESOURCES \
             subset, not the wholesale restore_resources (#4135 — a wholesale pre-reload \
             restore clobbers ItemInstancePool before the reload's teardown releases into it)",
        );
    let reload = body.find("let outcome = reload_saved_destination(").expect("the drain reloads the destination");
    let reload_phase = load_phase_source("fn reload_saved_destination(");
    for call in ["reload_interior_session(", "reload_exterior_session("] {
        assert!(reload_phase.contains(call), "the reload phase must dispatch {call}");
    }

    assert!(
        preflight < pre_restore && pre_restore < reload,
        "saved resources must be restored BEFORE either reload branch — the \
         spawn gate reads `ReferenceEnableState` while the cell is being \
         built, and a post-reload restore arrives too late to affect it \
         (#3789)"
    );

    // Both branches are equally exposed: `assemble_exterior_streaming`
    // reaches the same `spawn_placed_instances`. And the post-reload restore
    // must survive, since it is what re-asserts saved values over what the
    // reload itself rebuilt (`CurrentCellContext`, `PlayerPose`).
    let after_reload = body[reload..]
        .find("byroredux_save::restore_resources(world, &registry, &snapshot)")
        .expect(
            "the post-reload restore must stay — it re-asserts saved values \
             over resources the reload rebuilds",
        );
    assert!(after_reload > 0);
}

/// #5060 — the post-reload half of the drain is order-critical past the
/// wholesale restore pinned above, and only unit tests of the individual
/// steps existed:
/// - `restore_resident` (#4695) above the post-reload `restore_resources`
///   runs with the saved reference-state store still absent, a silent no-op
///   that re-opens the in-cell pickup duplication;
/// - `reseat_ambient_packages_after_restore` (#4815) after `apply_deltas`
///   lets the first Update tick clear the overlaid procedure state as a
///   package change.
#[test]
fn post_reload_drain_steps_keep_their_order() {
    let body = load_drain_source();

    // #6087 — the remap and the ScriptPackage pre-seat run BEFORE the
    // re-seat (the re-seat's selection honours a running script package,
    // so seating without it stamps the scheduled winner and the next
    // minute's tick clears the overlaid markers as a "change"); the full
    // overlay still runs last. The pre-seat and the full apply share a
    // call shape, so the markers key on their column arguments.
    let steps = [
        "byroredux_save::restore_resources(world, &registry, &snapshot)",
        // #7341 / #7351 — the blocks the reload's spawns noted are restarted at the clock `restore_resources` has just
        // put back, ahead of the re-seat that reads them: a deleted call, or one moved after the restore of the
        // resident rows, leaves them dated under the outgoing clock (the loaded game would suppress a package for the
        // gap between the two clocks on top of its 24 hours).
        "package_flags::restart_day_blocks_at_loaded_clock(world)",
        "reference_state::restore_resident(world)",
        "byroredux_save::build_form_id_remap(world, &registry, &snapshot)",
        "&[\"ScriptPackage\"])",
        // #7694 — the alias overlays and the saved pose the re-seat selects against.
        "seat_alias_package_overlays(world)",
        "ai_package::reseat_ambient_packages_after_restore(world)",
        // #7350 — after the re-seat, which decides which package each actor runs.
        "package_flags::drop_day_blocks_of_packages_not_running(world)",
        "apply_live_deltas(world, &registry, &snapshot, &remap, &bodies)",
        // #5460 — the worn-gear reconcile lives in the apply_deltas
        // reconciler arm and must run exactly once (a merge slip had left
        // it doubled; `matches().count() == 1` below pins that).
        "reconcile_overlaid_actors(world)",
    ];
    let actors = load_phase_source("fn reconcile_overlaid_actors(");
    let worn_gear = "loot_appearance::reconcile_worn_gear(world, player)";
    assert_eq!(actors.matches(worn_gear).count(), 1);
    assert!(!body.contains(worn_gear));
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| {
            assert_eq!(
                body.matches(step).count(),
                1,
                "`{step}` must be called exactly once in the drain"
            );
            body.find(step).unwrap()
        })
        .collect();
    for (pair, step) in positions.windows(2).zip(steps.windows(2)) {
        assert!(
            pair[0] < pair[1],
            "`{}` must run before `{}` (#4695 / #4815 / #5060)",
            step[0],
            step[1]
        );
    }
}

/// #4135 — a pre-reload restore must not install the saved `ItemInstancePool`
/// early, because the reload's own teardown
/// (`cell_loader::release_victim_item_instances`) releases the *live*
/// session's item instances into whichever pool is currently installed.
///
/// Discriminates "which pool is installed" structurally rather than by
/// content (`ItemInstance` carries no fields yet to tag with): the saved
/// pool is built with TWO populated slots, the live pool with only ONE
/// (matching real production shape — a fresh live session's pool has
/// whatever the current cell allocated, almost never as much as a
/// same-slot-range saved pool). If the pre-reload restore wrongly installs
/// the saved pool, the world's `ItemInstancePool` right after the teardown
/// release will have that second, saved-only slot present; if it correctly
/// left the live pool alone, that slot never existed and resolves `None`.
///
/// (Also confirms — see the last assertion — that a later *full*
/// `restore_resources` call, i.e. the real code's unconditional post-reload
/// call, would silently paper over the corruption in the success path by
/// re-deserializing a pristine copy from the snapshot; the corruption only
/// becomes permanent if that second call is skipped, e.g. because the
/// reload itself then fails after the destructive teardown already ran.
/// The fix removes the hazard either way by never installing the saved
/// pool before a *known-successful* reload.)
#[test]
fn pre_reload_restore_must_not_install_saved_item_instance_pool_early() {
    use byroredux_core::ecs::components::{Inventory, ItemStack};
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};

    // --- "Saved" snapshot: two populated slots, as if the save held two
    // named/modded/unique items. ---
    let reg = build_save_registry();
    let mut source = World::new();
    source.insert_resource(StringPool::new());
    source.insert_resource(FormIdPool::new());
    let mut saved_pool = ItemInstancePool::new();
    let saved_id_1 = saved_pool.allocate(ItemInstance::default()); // slot 1
    let saved_id_2 = saved_pool.allocate(ItemInstance::default()); // slot 2
    source.insert_resource(saved_pool);

    let snapshot = save_world(&source, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    // --- "Live" world: a *different* pool instance with only ONE
    // populated slot (the victim entity's), which happens to collide with
    // the saved pool's slot 1 — the realistic case, since both pools are
    // simple monotonically-growing arenas starting at slot 1. ---
    let mut world = World::new();
    world.insert_resource(StringPool::new());
    world.insert_resource(FormIdPool::new());
    let mut live_pool = ItemInstancePool::new();
    let live_id = live_pool.allocate(ItemInstance::default()); // slot 1 only
    assert_eq!(
        live_id, saved_id_1,
        "test setup: both pools must collide on slot 1 to exercise the hazard"
    );
    world.insert_resource(live_pool);

    let victim = world.spawn();
    let mut inventory = Inventory::new();
    inventory.push(ItemStack {
        base_form_id: 0x1234,
        count: 1,
        instance: Some(live_id),
    });
    world.insert(victim, inventory);

    // --- Step 1: the pre-reload restore (#3789/#4135's call). ---
    byroredux_save::restore_resources_subset(&mut world, &reg, &decoded, PRE_RELOAD_RESOURCES)
        .unwrap();

    // --- Step 2: cell teardown releases the victim's item instance into
    // whichever pool is currently installed. ---
    crate::cell_loader::release_victim_item_instances(&mut world, &[victim]);

    // The discriminating check: slot 2 only ever existed in the SAVED
    // pool. If the pre-reload restore had wrongly installed it (the #4135
    // bug), it would still be here (untouched by releasing slot 1) — a
    // false `Some` proving the wrong pool is live. The fix must leave the
    // live pool (which never had a slot 2) installed instead.
    assert!(
        world.resource::<ItemInstancePool>().get(saved_id_2).is_none(),
        "the world's ItemInstancePool must still be the LIVE pool after the \
         pre-reload restore + teardown release — finding the saved pool's \
         second slot here means the saved pool was installed too early \
         (#4135)"
    );
    // And the live release itself must have actually happened.
    assert!(
        world.resource::<ItemInstancePool>().get(live_id).is_none(),
        "teardown must have released the live pool's slot"
    );

    // --- Step 3: the real code's unconditional post-reload restore now
    // safely installs the saved pool — both its slots intact, since
    // nothing touched it before this point. ---
    byroredux_save::restore_resources(&mut world, &reg, &decoded).unwrap();
    assert!(world.resource::<ItemInstancePool>().get(saved_id_1).is_some());
    assert!(world.resource::<ItemInstancePool>().get(saved_id_2).is_some());
}

/// #5919 — the scripted-faction ledger is what `stamp_quest_reference`
/// replays onto each NPC the reload re-spawns, so it must be installed by the
/// *pre*-reload subset: a live (default) ledger at that moment returns every
/// recruited follower to its record factions, and the wholesale post-reload
/// restore arrives after the NPCs were stamped.
#[test]
fn pre_reload_restore_installs_the_scripted_faction_ledger() {
    use byroredux_scripting::ScriptedFactionChanges;

    const FOLLOWER: u32 = 0x0001_A696;
    const PLAYER_FACTION: u32 = 0x0000_0DB1;
    let reg = build_save_registry();
    let mut source = World::new();
    source.insert_resource(StringPool::new());
    source.insert_resource(FormIdPool::new());
    let mut ledger = ScriptedFactionChanges::default();
    ledger.record(FOLLOWER, PLAYER_FACTION, Some(0));
    source.insert_resource(ledger);
    let snapshot = save_world(&source, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    // The live session after "start engine, quickload": the ledger is empty.
    let mut world = World::new();
    world.insert_resource(StringPool::new());
    world.insert_resource(FormIdPool::new());
    world.insert_resource(ScriptedFactionChanges::default());
    assert!(world.resource::<ScriptedFactionChanges>().changes_for(FOLLOWER).is_empty());

    byroredux_save::restore_resources_subset(&mut world, &reg, &decoded, PRE_RELOAD_RESOURCES)
        .unwrap();
    assert_eq!(
        world.resource::<ScriptedFactionChanges>().changes_for(FOLLOWER),
        [(PLAYER_FACTION, Some(0))],
        "the saved ledger must be live before the reload re-spawns the cell's NPCs"
    );
}

/// XCT-LOC-002 (#6852) — `skipped_at_home` reads the relocation ledger as the
/// reload re-spawns the home cell, so the *pre*-reload subset must install the
/// save's: with the live ledger an actor the save moved away spawns at home,
/// and one only the outgoing session moved is skipped and never respawned.
#[test]
fn pre_reload_restore_installs_the_relocation_ledger() {
    use byroredux_scripting::{ActorRelocations, CreatedCell, CreatedPlacement};

    const MOVED_IN_SAVE: u32 = 0x0010_4E85;
    const MOVED_IN_LIVE: u32 = 0x0099_0001;
    let away = CreatedPlacement {
        cell: CreatedCell::Exterior { worldspace: "wastelandnv".into(), grid: (-17, 0) },
        position_zup: [-68000.0, 100.0, 8000.0],
        rotation_zup: [0.0; 3],
    };
    let reg = build_save_registry();
    let mut source = World::new();
    source.insert_resource(StringPool::new());
    source.insert_resource(FormIdPool::new());
    let mut saved = ActorRelocations::default();
    saved.relocate(MOVED_IN_SAVE, away.clone());
    source.insert_resource(saved);
    let snapshot = save_world(&source, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut world = World::new();
    world.insert_resource(StringPool::new());
    world.insert_resource(FormIdPool::new());
    let mut live = ActorRelocations::default();
    live.relocate(MOVED_IN_LIVE, away);
    world.insert_resource(live);

    byroredux_save::restore_resources_subset(&mut world, &reg, &decoded, PRE_RELOAD_RESOURCES)
        .unwrap();
    assert!(
        crate::cell_loader::relocated::skipped_at_home(&world, MOVED_IN_SAVE),
        "the save's move must govern the reload's home-cell spawn"
    );
    assert!(
        !crate::cell_loader::relocated::skipped_at_home(&world, MOVED_IN_LIVE),
        "the outgoing session's move must not hide its actor from the reload"
    );
}

/// #6081 — a load refused at its pre-teardown preflight keeps the live
/// session, so the pre-reload restore (which overwrites the four ledgers with
/// the save's) must be undone: the player keeps their own `Disable()`, lock,
/// once-only and scripted-faction entries.
#[test]
fn an_aborted_load_hands_the_live_ledgers_back() {
    use byroredux_scripting::{
        ReferenceEnableState, ReferenceLockState, ReferenceScriptState, ScriptedFactionChanges,
    };

    let reg = build_save_registry();
    let make = |reference: u32| {
        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(FormIdPool::new());
        let mut enable = ReferenceEnableState::default();
        enable.set_enabled(reference, false);
        let mut lock = ReferenceLockState::default();
        lock.set_locked(reference, 50, None);
        let mut script = ReferenceScriptState::default();
        script.park(reference);
        let mut factions = ScriptedFactionChanges::default();
        factions.record(reference, 0x0DB1, Some(0));
        world.insert_resource(enable);
        world.insert_resource(lock);
        world.insert_resource(script);
        world.insert_resource(factions);
        world
    };

    // The save's timeline touched reference 0x10; the live session's, 0x20.
    let saved = save_world(&make(0x10), &reg).unwrap();
    let bytes = encode(&saved, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();
    let mut live = make(0x20);

    let ledgers = LiveReloadLedgers::capture(&live);
    byroredux_save::restore_resources_subset(&mut live, &reg, &decoded, PRE_RELOAD_RESOURCES)
        .unwrap();
    assert_eq!(
        live.resource::<ReferenceEnableState>().override_for(0x20),
        None,
        "the restore replaced the live ledger with the save's"
    );

    ledgers.reinstate(&mut live);
    assert_eq!(live.resource::<ReferenceEnableState>().override_for(0x20), Some(false));
    assert_eq!(live.resource::<ReferenceEnableState>().override_for(0x10), None);
    assert!(live.resource::<ReferenceLockState>().override_for(0x20).is_some());
    assert!(live.resource::<ReferenceLockState>().override_for(0x10).is_none());
    assert!(live.resource::<ReferenceScriptState>().is_parked(0x20));
    assert!(!live.resource::<ReferenceScriptState>().is_parked(0x10));
    assert_eq!(
        live.resource::<ScriptedFactionChanges>().changes_for(0x20),
        [(0x0DB1, Some(0))]
    );
    assert!(live.resource::<ScriptedFactionChanges>().changes_for(0x10).is_empty());
}

/// #6081 — the drain wiring: the live values are captured BEFORE the
/// pre-reload restore, and a refused/failed reload (`outcome` is `None`)
/// reinstates them before returning. `LiveReloadLedgers` carries one field per
/// `PRE_RELOAD_RESOURCES` entry, so a ledger added to that list must be added
/// to the struct too.
#[test]
fn the_drain_captures_before_the_pre_reload_restore_and_reinstates_on_abort() {
    let body = load_drain_source();
    let capture = body
        .find("LiveReloadLedgers::capture(world)")
        .expect("the drain must capture the live ledgers (#6081)");
    let restore = body
        .find("byroredux_save::restore_resources_subset(world, &registry, &snapshot, PRE_RELOAD_RESOURCES)")
        .expect("the pre-reload restore must exist");
    assert!(capture < restore, "capture the live ledgers before they are overwritten");

    let none_arm = body
        .find("let Some(ReloadOutcome {")
        .expect("the drain must destructure the reload outcome");
    let reinstate = body[none_arm..]
        .find("live_ledgers.reinstate(world)")
        .expect("a refused reload must reinstate the live ledgers (#6081)");
    let session_replaced = body[none_arm..]
        .find("discard_replaced_session_state(world)")
        .expect("the post-reload reset must exist");
    assert!(
        reinstate < session_replaced,
        "the reinstate belongs to the abort arm, before the session-replaced tail"
    );

    let struct_src = &LIVE_LOAD_SOURCE[LIVE_LOAD_SOURCE.find("pub(super) struct LiveReloadLedgers").unwrap()..];
    let fields = struct_src[..struct_src.find('}').unwrap()].matches("Option<").count();
    assert_eq!(
        fields,
        PRE_RELOAD_RESOURCES.len(),
        "LiveReloadLedgers must mirror PRE_RELOAD_RESOURCES one for one"
    );
}

/// #5435 — an in-process load must not leak the outgoing session's CLOC
/// location. Before the reset, loading a save in a different cell raised a
/// CLOC whose `L1` was the pre-load session's LCTN, and loading a save in
/// the same cell raised nothing; now both behave like a fresh boot (one
/// CLOC, `L1 = None`).
#[test]
fn load_reset_makes_the_first_cloc_independent_of_the_outgoing_session() {
    use byroredux_scripting::story_manager::{
        emit_change_location_on_key_change, StoryEvent, StoryLocationCursor,
    };
    let cloc_after_load = |loaded_key: u64, loaded_lctn: u32| {
        let mut world = World::new();
        world.register::<StoryEvent>();
        world.insert_resource(StoryLocationCursor::default());
        let player = world.spawn();
        // The outgoing session sat in key 1 / LCTN 0xAAAA.
        assert!(emit_change_location_on_key_change(&world, Some(1), player, Some(0xAAAA)));
        world.remove::<StoryEvent>(player);

        reset_story_location_cursor(&world);

        assert!(
            emit_change_location_on_key_change(&world, Some(loaded_key), player, Some(loaded_lctn)),
            "the first post-load frame raises CLOC whatever the outgoing key was"
        );
        *world.get::<StoryEvent>(player).expect("the CLOC marker")
    };
    for (key, lctn) in [(2, 0xBBBB), (1, 0xAAAA)] {
        let event = cloc_after_load(key, lctn);
        assert_eq!(event.mnemonic, *b"CLOC");
        assert_eq!(event.location_1, None, "no leaked pre-load location (key {key})");
        assert_eq!(event.location_2, Some(lctn));
    }
}

/// #5435 — the reset has to sit inside the live-load drain, after the
/// session replacement: `execute_pending_save_loads` needs a live
/// `VulkanContext`, so what is checkable is that the call is there.
#[test]
fn live_load_drain_resets_the_story_location_cursor() {
    let body = load_drain_source();
    let reload = body.find("let outcome = reload_saved_destination(").expect("the drain must reload");
    let discard = body.find("discard_replaced_session_state(world)").expect("the drain must discard outgoing state");
    assert!(reload < discard, "discard follows the session replacement");
    let phase = load_phase_source("fn discard_replaced_session_state(");
    assert!(phase.contains("reset_story_location_cursor(world)"), "reset the CLOC cursor on load (#5435)");
    assert!(phase.contains("discard_pending_story_events(world)"), "drop pending StoryEvent markers on load (#5435)");
}

/// #6083 — the drain drops the unload deliveries its own teardown queued and
/// re-baselines the actor watch, both after the session was replaced.
#[test]
fn live_load_drain_discards_the_outgoing_sessions_script_events() {
    let body = load_drain_source();
    let reload = body
        .find("let outcome = reload_saved_destination(")
        .expect("the drain must reload the saved exterior");
    assert!(load_phase_source("fn discard_replaced_session_state(").contains("discard_pending_unload_deliveries(world)"));
    let unloads = body
        .find("discard_replaced_session_state(world)")
        .expect("the drain must discard the teardown's unload deliveries (#6083)");
    let post_restore = body
        .find("byroredux_save::restore_resources(world, &registry, &snapshot)")
        .expect("the post-reload restore must exist");
    assert!(
        reload < unloads && unloads < post_restore,
        "discard after the reload that queued them, before the restored state exists to be hit"
    );
    let apply = body
        .find("byroredux_save::apply_deltas(")
        .expect("the delta overlay must exist");
    let watch = body
        .find("rebaseline_actor_watch(world)")
        .expect("the drain must re-baseline the actor watch (#6083)");
    assert!(apply < watch, "re-baseline against the overlaid world");
}

/// #6238 — the reload notes each rebuilt cell against the outgoing session's
/// `CellVisits` and clock, so a cell that session left >= 72 h ago is queued
/// for a reset the loaded game does not owe. The drain drops it after the
/// reload, before the restored state exists to be reset.
#[test]
fn live_load_drain_discards_the_cell_resets_its_reload_raised() {
    use byroredux_scripting::obscript_state::{
        discard_pending_cell_resets, note_cell_entered, CellVisits, PendingCellResets,
    };
    let mut world = World::new();
    world.insert_resource(CellVisits::default());
    world.insert_resource(PendingCellResets::default());
    // The outgoing session was last in the cell at hour 10; its clock reads 100.
    assert!(!note_cell_entered(&world, 0x0001_2345, 10.0, None));
    assert!(note_cell_entered(&world, 0x0001_2345, 100.0, None), "the outgoing clock owes a reset");
    assert_eq!(world.resource::<PendingCellResets>().cells(), [0x0001_2345]);
    discard_pending_cell_resets(&world);
    assert!(world.resource::<PendingCellResets>().cells().is_empty());

    let body = load_drain_source();
    let reload = body
        .find("let outcome = reload_saved_destination(")
        .expect("the drain must reload the saved exterior");
    assert!(load_phase_source("fn discard_replaced_session_state(").contains("discard_pending_cell_resets(world)"));
    let resets = body
        .find("discard_replaced_session_state(world)")
        .expect("the drain must discard the reload's cell resets (#6238)");
    let post_restore = body
        .find("byroredux_save::restore_resources(world, &registry, &snapshot)")
        .expect("the post-reload restore must exist");
    assert!(reload < resets && resets < post_restore);
}

/// #6239 — value-keyed requests the outgoing session's scripts queued (a
/// player `MoveTo`, XP / skill grants, sleep, music, messages) are dropped
/// by the drain instead of resolving in the loaded world.
#[test]
fn live_load_drain_discards_the_outgoing_sessions_requests() {
    use byroredux_scripting::music_requests::{MusicTypeRequest, PendingMusicTypes};
    use byroredux_scripting::obscript_more::{MusicTrack, PendingMusic, PendingSleep};
    use byroredux_scripting::story_manager::PendingPlayerXp;
    use byroredux_scripting::{PendingScriptMessages, PendingSkillAdvances, PlayerMoveRequest};
    let mut world = World::new();
    world.insert_resource(PlayerMoveRequest(Some(0x0001_2345)));
    world.insert_resource(PendingPlayerXp(vec![(25, false)]));
    world.insert_resource(PendingSkillAdvances(vec![("Lockpicking".into(), 10.0)]));
    world.insert_resource(PendingSleep(8.0));
    world.insert_resource(PendingMusic(vec![MusicTrack { form_id: 1, file: "explore.mp3".into(), looping: false, decibels: 0.0 }]));
    world.insert_resource(PendingMusicTypes(vec![MusicTypeRequest::Add(1)]));
    world.insert_resource(PendingScriptMessages::default());
    world.insert_resource(crate::notifications::MessageBoxQueue::default());
    // #6574 — the M43 transients: an open crafting session, a bench queued this tick, a drop awaiting REMP.
    world.insert_resource(crate::crafting::ActiveCrafting(Some(crate::crafting::Station::at(byroredux_core::ecs::EntityId::from(7u32)))));
    world.insert_resource(crate::crafting::CraftingRequest(Some(crate::crafting::Station::at(byroredux_core::ecs::EntityId::from(8u32)))));
    world.insert_resource(crate::inventory::PendingDroppedItems(vec![(0xFF00_0001, 2.5)]));
    // #6508 — an F9 taken inside VATS must not bring the loaded session up frozen on stale entity ids.
    let stale_part = crate::components::VatsTargetPart {
        entity: byroredux_core::ecs::EntityId::from(9u32),
        part_index: 0,
        part_name: "Torso".into(),
        anchor: None,
        hit_chance: 50.0,
        ap_cost: 20.0,
        damage_mult: 1.0,
        body_location: Some(0),
        limb_actor_value: 255,
    };
    world.insert_resource(crate::components::VatsState {
        mode: crate::components::VatsMode::TargetSelect,
        ap_reserved: 30.0,
        targets: vec![stale_part.clone()],
        queue: vec![stale_part],
        roll_state: 0xDEAD_BEEF,
        sequence_targets: Vec::new(),
        menu_feed: None,
        playback: None,
    });
    assert_eq!(world.resource::<crate::components::VatsState>().world_time_scale(), 0.0);
    // #6927 — a relocation, a scripted move and an Unroutable reason raised before the load name
    // the outgoing timeline's actors.
    let placement = byroredux_scripting::CreatedPlacement {
        cell: byroredux_scripting::CreatedCell::Interior { editor_id: "GSProspectorSaloonInterior".into() },
        position_zup: [0.0; 3],
        rotation_zup: [0.0; 3],
    };
    world.insert_resource(byroredux_scripting::PendingRelocations(vec![byroredux_scripting::Relocation {
        actor: 0x104C1C,
        placement,
        onward: None,
    }]));
    world.insert_resource(byroredux_scripting::PendingActorMoves(vec![byroredux_scripting::ActorMoveRequest::ToPackageLocation {
        actor: 0x104C1C,
    }]));
    let mut reports = crate::cell_loader::relocated::TravelReports::default();
    reports.0.insert(0x104C1C, "no load door leaves its space");
    world.insert_resource(reports);
    // INC4-1 — the player's seat names the outgoing world's furniture entity.
    world.register::<byroredux_core::ecs::components::Seated>();
    let seated_player = world.spawn();
    world.insert_resource(crate::systems::PlayerEntity(Some(seated_player)));
    let old_couch = world.spawn();
    world.insert(seated_player, byroredux_core::ecs::components::Seated { furniture: old_couch, animation_restore: Default::default() });
    // SAVE-3 — a Late-raised story event and a script weapon equip name the surviving player.
    world.insert_resource(byroredux_scripting::story_manager::PendingScriptStoryEvents(vec![byroredux_scripting::StoryEvent {
        mnemonic: *b"KILL",
        reference_1: seated_player,
        reference_2: None,
        location_1: None,
        location_2: None,
        scripted: None,
    }]));
    world.insert_resource(byroredux_scripting::PendingNonArmorEquips(vec![(seated_player, 0x1234, byroredux_scripting::hands::Hand::Right)]));
    // SAVE-6 — M65 detection transients: a hearing event and the last attack's noise, both taken by the next detection tick.
    world.insert_resource(byroredux_scripting::PendingDetectionEvents(vec![byroredux_scripting::DetectionEvent { source: 0x10, owner: 0x14, sound_level: 60 }]));
    world.insert_resource(crate::detection::PlayerActionNoise { rating: 40.0 });
    world.register::<byroredux_scripting::obscript_speech::SpeakingLine>();
    world.insert(
        seated_player,
        byroredux_scripting::obscript_speech::SpeakingLine { topic_form_id: 0x10, info_form_id: None, remaining: 2.0, started: true },
    );
    // #7229 — an arrow in flight and a queued trap hit name the outgoing session's shooter and target.
    world.insert_resource(crate::systems::projectiles::ActiveProjectiles(vec![
        crate::systems::projectiles::Projectile::in_flight_from(seated_player),
    ]));
    world.insert_resource(byroredux_scripting::PendingTrapHits(vec![byroredux_scripting::TrapHit {
        target: old_couch,
        trap: seated_player,
        damage: 5.0,
        sneak_attack: false,
        arrow: true,
        physical: None,
        ignores_resistance: false,
    }]));
    // #7230 — a draw held and a cast interval running when the load came.
    world.insert_resource(crate::bow::BowState { held: 0.8, cooldown: 0.4, last: None, shots: 3 });
    world.insert_resource(byroredux_scripting::player_cast::CastState { cooldown_remaining: 0.6, interval: 1.0, last: None, impact: None });
    discard_outgoing_session_requests(&world);
    {
        let bow = world.resource::<crate::bow::BowState>();
        assert_eq!((bow.held, bow.cooldown, bow.shots), (0.0, 0.0, 0), "#7230: no draw carries into the loaded game");
        assert_eq!(world.resource::<byroredux_scripting::player_cast::CastState>().cooldown_remaining, 0.0, "#7230: nor a cast interval");
    }
    assert!(world.resource::<crate::systems::projectiles::ActiveProjectiles>().0.is_empty(), "#7229: no shot flies on");
    assert!(world.resource::<byroredux_scripting::PendingTrapHits>().0.is_empty(), "#7229: no queued hit lands");
    assert!(
        world.get::<byroredux_scripting::obscript_speech::SpeakingLine>(seated_player).is_none(),
        "SCR-2026-11-15-02: a line in flight from the outgoing session is dropped"
    );
    assert!(world.resource::<byroredux_scripting::story_manager::PendingScriptStoryEvents>().0.is_empty(), "SAVE-3: queued story events are dropped");
    assert!(world.resource::<byroredux_scripting::PendingNonArmorEquips>().0.is_empty(), "SAVE-3: queued weapon equips are dropped");
    assert!(world.resource::<byroredux_scripting::PendingDetectionEvents>().0.is_empty(), "SAVE-6: queued detection events are dropped");
    assert_eq!(world.resource::<crate::detection::PlayerActionNoise>().rating, 0.0, "SAVE-6: the outgoing attack's noise is dropped");
    assert!(world.get::<byroredux_core::ecs::components::Seated>(seated_player).is_none(), "INC4-1: the loaded player stands");
    assert!(world.resource::<byroredux_scripting::PendingRelocations>().0.is_empty(), "#6927: queued relocations are dropped");
    assert!(world.resource::<byroredux_scripting::PendingActorMoves>().0.is_empty(), "#6927: queued scripted moves are dropped");
    assert!(world.resource::<crate::cell_loader::relocated::TravelReports>().0.is_empty(), "#6927: stale route reasons are dropped");
    {
        let vats = world.resource::<crate::components::VatsState>();
        assert_eq!(vats.mode, crate::components::VatsMode::None, "VATS mode ends");
        assert!(vats.targets.is_empty() && vats.queue.is_empty(), "stale entity-keyed lists are dropped");
        assert_eq!(vats.ap_reserved, 0.0);
        assert_eq!(vats.world_time_scale(), 1.0, "the loaded world must not stay frozen");
        assert_eq!(vats.roll_state, 0xDEAD_BEEF, "the replayable die sequence is kept");
    }
    assert_eq!(world.resource::<crate::crafting::ActiveCrafting>().0, None, "the crafting session ends");
    assert_eq!(world.resource::<crate::crafting::CraftingRequest>().0, None, "a queued bench is dropped");
    assert!(world.resource::<crate::inventory::PendingDroppedItems>().0.is_empty(), "pending REMPs are dropped");
    assert_eq!(world.resource::<PlayerMoveRequest>().0, None);
    assert!(world.resource::<PendingPlayerXp>().0.is_empty());
    assert!(world.resource::<PendingSkillAdvances>().0.is_empty());
    assert_eq!(world.resource::<PendingSleep>().0, 0.0);
    assert!(world.resource::<PendingMusic>().0.is_empty());
    assert!(world.resource::<PendingMusicTypes>().0.is_empty());

    let body = load_drain_source();
    let reload = body.find("let outcome = reload_saved_destination(").expect("the drain must reload");
    let discard = body
        .find("discard_replaced_session_state(world)")
        .expect("the drain must discard the outgoing session's requests (#6239)");
    assert!(load_phase_source("fn discard_replaced_session_state(").contains("discard_outgoing_session_requests(world)"));
    let pose = body.find("restore_loaded_pose(").expect("the drain must restore the saved pose");
    assert!(load_phase_source("fn restore_loaded_pose(").contains("apply_player_pose(world, &pose)"));
    assert!(reload < discard && discard < pose, "discard after the reload, before the saved pose lands");
}

/// #5435 — a Late-stage `StoryEvent` marker (AHEL / drowning KILL) can be
/// pending on the frame boundary a load drains on; it names the outgoing
/// session's entities, so the load must drop it rather than let the next
/// dispatch fire it in the loaded game.
#[test]
fn load_discards_story_event_markers_pending_from_the_outgoing_session() {
    use byroredux_scripting::story_manager::StoryEvent;
    let mut world = World::new();
    world.register::<StoryEvent>();
    let (a, b) = (world.spawn(), world.spawn());
    for entity in [a, b] {
        world.insert(
            entity,
            StoryEvent {
                mnemonic: *b"AHEL",
                reference_1: entity,
                reference_2: None,
                location_1: None,
                location_2: None,
                scripted: None,
            },
        );
    }
    discard_pending_story_events(&world);
    let events = world.query::<StoryEvent>().expect("storage");
    assert_eq!(events.iter().count(), 0);
}

/// #5530 — a save file's pose is untrusted. A non-finite or beyond-the-world
/// position, or a non-finite look angle, is refused whole: nothing moves, the
/// look angles stay, and the call reports it. In both modes the player keeps
/// the spawn the reloaded cell gave them.
#[test]
fn a_corrupt_saved_pose_is_refused_and_leaves_the_player_where_the_cell_spawned_them() {
    use crate::components::InputState;
    use crate::systems::PlayerMode;
    use byroredux_core::ecs::{ActiveCamera, Transform};

    let mut world = World::new();
    world.insert_resource(PlayerMode::FlyCam);
    world.insert_resource(InputState {
        yaw: 0.5,
        pitch: 0.25,
        ..InputState::default()
    });
    let spawn = Vec3::new(1.0, 2.0, 3.0);
    let cam = world.spawn();
    world.insert(cam, Transform::from_translation(spawn));
    world.insert_resource(ActiveCamera(cam));

    let good = PlayerPose {
        position: [10.0, 20.0, 30.0],
        yaw: 1.0,
        pitch: -0.5,
        character_mode: false,
    };
    for corrupt in [
        PlayerPose { position: [f32::NAN, 0.0, 0.0], ..good },
        PlayerPose { position: [0.0, f32::INFINITY, 0.0], ..good },
        PlayerPose { position: [0.0, 0.0, 3.0e30], ..good },
        PlayerPose { yaw: f32::NAN, ..good },
        PlayerPose { pitch: f32::INFINITY, ..good },
    ] {
        assert!(!apply_player_pose(&mut world, &corrupt), "{corrupt:?} must be refused");
        let tq = world.query::<Transform>().unwrap();
        assert_eq!(tq.get(cam).unwrap().translation, spawn);
        drop(tq);
        let input = world.resource::<InputState>();
        assert_eq!((input.yaw, input.pitch), (0.5, 0.25), "look angles stay on a refusal");
    }

    // The control: a sane pose is applied, so the refusals above are the gate and
    // not an apply that never works in this fixture.
    assert!(apply_player_pose(&mut world, &good));
    let tq = world.query::<Transform>().unwrap();
    assert_eq!(tq.get(cam).unwrap().translation, Vec3::new(10.0, 20.0, 30.0));
}

/// SAVE-2 — the live overlay replaces the surviving player's `Perks`, so the drain must drop what
/// `perk_body_system` last saw of them: otherwise every rank the save holds beyond the outgoing
/// player's reads as freshly taken and re-runs its Quest entries. Without the state the next pass
/// baselines (`reconcile_perk_bodies` runs no Quest entry on first sight). The drain needs a device,
/// so this reads the source: the removal must follow the delta overlay.
#[test]
fn a_live_load_rebaselines_the_players_perk_bodies() {
    let src = include_str!("live_load.rs");
    let overlay = src.find("apply_live_deltas(world, &registry, &snapshot, &remap, &bodies)").expect("the delta overlay");
    let removal = src
        .find("world.remove::<byroredux_scripting::perk_entry_points::PerkBodyState>(player);")
        .expect("the live load must drop the player's PerkBodyState (SAVE-2)");
    assert!(removal > overlay, "after the overlay that replaced the player's Perks");
}

/// #7252 — the Once Per Day blocks are cleared before the load's cell reload, not after it: the reload's spawns note
/// the blocks of the packages they select, and the drain that runs after the reload used to erase those, which a
/// cold start keeps. An aborted reload gives the live session its own blocks back.
#[test]
fn the_day_blocks_restart_before_the_reload_and_survive_an_aborted_one() {
    use super::live_load::{discard_outgoing_session_requests, reload_with_fresh_day_blocks};
    use crate::npc_spawn::package_flags::PackageDayBlocks;
    use byroredux_core::ecs::EntityId;
    let (outgoing, respawned) = (EntityId::from(3u32), EntityId::from(4u32));
    let mut world = World::new();
    world.insert_resource(PackageDayBlocks::default());
    world.resource_mut::<PackageDayBlocks>().note(outgoing, 0x10, 9.0);

    let loaded = reload_with_fresh_day_blocks(&mut world, |world| {
        assert!(!world.resource::<PackageDayBlocks>().holds(outgoing, 0x10), "the reload starts with no blocks");
        world.resource_mut::<PackageDayBlocks>().note(respawned, 0x20, 30.0);
        Some(())
    });
    assert!(loaded.is_some());
    discard_outgoing_session_requests(&world);
    let blocks = world.resource::<PackageDayBlocks>();
    assert!(blocks.holds(respawned, 0x20), "the drain after the reload keeps the reload's own spawn-time block");
    assert!(!blocks.holds(outgoing, 0x10));
    drop(blocks);

    let aborted: Option<()> = reload_with_fresh_day_blocks(&mut world, |_| None);
    assert!(aborted.is_none());
    assert!(
        world.resource::<PackageDayBlocks>().holds(respawned, 0x20),
        "an aborted reload keeps the current session, blocks included"
    );
    // …and the load sequence runs its reload through it.
    let sequence = load_phase_source("fn reload_saved_destination(");
    assert!(sequence.contains("crate::cell_loader::reference_state::without_parked_state(world"));
    let reload_call = sequence.find("reload_interior_session(world").unwrap();
    assert!(sequence[..reload_call].contains("reload_with_fresh_day_blocks(world, |world|"), "the reload must run inside reload_with_fresh_day_blocks");
}

/// #7347 — a load whose saved profile differs from the session's is reported in the log and nowhere on the HUD: the
/// profile summary was pushed through `notify_player`, which ignores its text and shows `LOAD_FAILED`, so a load
/// that succeeded told the player "Load failed.".
#[test]
fn a_profile_difference_is_logged_and_never_shown_as_a_failed_load() {
    use crate::profile_fingerprint::{HashedEntry, ProfileRecord, SessionProfile};
    let registry = build_save_registry();
    let record = |plugins: &[(&str, u64)]| ProfileRecord {
        fingerprint: 0,
        plugins: plugins.iter().map(|(name, hash)| HashedEntry { name: (*name).into(), content_hash: *hash }).collect(),
        ..Default::default()
    }
    .sealed();
    let mut world = World::new();
    world.insert_resource(crate::notifications::PlayerNotifications::default());
    world.insert_resource(SessionProfile(record(&[("skyrim.esm", 1), ("mod.esp", 2)])));
    let snapshot = byroredux_save::save_world(&world, &registry).expect("save");
    // The session now runs without the mod the save was made with.
    world.insert_resource(SessionProfile(record(&[("skyrim.esm", 1)])));

    let before = world.resource::<SessionProfile>().0.clone();
    assert!(live_load::report_profile_difference(Some(&before), &snapshot) >= 2, "the difference is reported");
    let shown = crate::notifications::drain(&world);
    assert!(shown.is_empty(), "nothing reaches the HUD, least of all {LOAD_FAILED:?}: {shown:?}");

    // And the drain does not route the report through `notify_player` (which always shows `LOAD_FAILED`).
    let body = load_drain_source();
    let call = body.find("report_profile_difference(").expect("the drain reports the profile difference");
    let window = &body[call..(call + 300).min(body.len())];
    assert!(!window.contains("notify_player("), "a profile difference is not a failed load (#7347): {window}");
}

/// #7367 — `notify_player` ignores its text and shows `LOAD_FAILED`, so it belongs on a failure path only. The
/// removed-mod report (LMC-SAV-002) was pushed through it inside the arm that handles a load that went through, and a
/// successful load that dropped a plugin told the player "Load failed." (#7347 fixed the same thing for the profile
/// report). Every call must sit directly under the `log::error!` of the failure it reports.
#[test]
fn notify_player_is_only_ever_called_for_a_failed_load() {
    let source = byroredux_core::source_scan::production_text(include_str!("live_load.rs"));
    let calls: Vec<usize> = source.match_indices("notify_player(world,").map(|(at, _)| at).collect();
    assert!(calls.len() >= 10, "the drain's failure arms call notify_player: {}", calls.len());
    for at in calls {
        let before = &source[at.saturating_sub(120)..at];
        assert!(
            before.contains("log::error!"),
            "notify_player shows `Load failed.`, so it follows a `log::error!` for a real failure (#7367): {before}"
        );
    }
    // The removed-mod report is logged and never reaches the HUD.
    let drain = load_drain_source();
    let report = drain.find("removed_mod_report(&removed_plugins").expect("the drain reports removed mods");
    let window = &drain[report..(report + 300).min(drain.len())];
    assert!(window.contains("log::warn!") && !window.contains("notify_player("), "{window}");
}

/// #7349 — the load reports against the profile the session ran BEFORE the reload. The reload installs the save's own
/// plugin list and `install_form_resolver` rebuilds `SessionProfile` from it, so against the resource every plugin the
/// player added or removed since the save looked unchanged and the report could never fire; and the capture must sit
/// ahead of the reload in the drain.
#[test]
fn a_load_reports_against_the_profile_captured_before_the_reload() {
    use crate::profile_fingerprint::{HashedEntry, ProfileRecord, SessionProfile};
    let registry = build_save_registry();
    let record = |plugins: &[(&str, u64)]| ProfileRecord {
        fingerprint: 0,
        plugins: plugins.iter().map(|(name, hash)| HashedEntry { name: (*name).into(), content_hash: *hash }).collect(),
        ..Default::default()
    }
    .sealed();
    let made_with = record(&[("skyrim.esm", 1), ("mod.esp", 2)]);
    let mut world = World::new();
    world.insert_resource(SessionProfile(made_with.clone()));
    let snapshot = byroredux_save::save_world(&world, &registry).expect("save");

    // The player now runs without `mod.esp`; the reload then rebuilds the resource from the save's own plugin list.
    let before = record(&[("skyrim.esm", 1)]);
    world.insert_resource(SessionProfile(made_with));
    let after_reload = world.resource::<SessionProfile>().0.clone();
    assert_eq!(live_load::report_profile_difference(Some(&after_reload), &snapshot), 0, "the rebuilt record cannot differ");
    assert!(live_load::report_profile_difference(Some(&before), &snapshot) >= 2, "the pre-load record shows the removal");
    assert_eq!(live_load::report_profile_difference(None, &snapshot), 0, "no record before the load, nothing to say");

    // The drain captures it ahead of the reload.
    let body = load_drain_source();
    let captured = body.find("let profile_before =").expect("the drain captures the pre-load profile");
    let reload = body.find("let outcome = reload_saved_destination(").expect("the reload runs in the drain");
    let reported = body.find("report_profile_difference(profile_before.as_ref()").expect("the report reads the capture");
    assert!(captured < reload && reload < reported, "capture, then reload, then report (#7349)");
}

/// #8207 — a ring actor can have a script identity without a resident body.
#[test]
fn a_remote_alias_keeps_its_identity_but_parks_package_progress() {
    use crate::cell_loader::stream_snapshot::{park_unresolved_actor_progress, StreamStateSnapshots};
    use byroredux_core::ecs::components::{Escorted, FormIdComponent, Traveled};
    use byroredux_core::ecs::Transform;
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};
    use byroredux_scripting::{ActorRelocations, CreatedCell, CreatedPlacement, Journey, RemoteSceneActorStub};

    let mut src = World::new();
    let mut dst = World::new();
    let mut ledger = ActorRelocations::default();
    for world in [&mut src, &mut dst] {
        world.insert_resource(FormIdPool::new());
        world.register::<Traveled>();
        world.register::<Escorted>();
    }
    let mut actors = Vec::new();
    for form in [1, 2, 3] {
        let pair = FormIdPair { plugin: PluginId::from_filename("Skyrim.esm"), local: LocalFormId(form) };
        let old = src.spawn();
        let saved = src.resource_mut::<FormIdPool>().intern(pair);
        src.insert(old, FormIdComponent(saved));
        src.insert(old, Transform::from_translation(Vec3::X));
        src.insert(old, Traveled);
        src.insert(old, Escorted);

        let actor = dst.spawn();
        let live = dst.resource_mut::<FormIdPool>().intern(pair);
        dst.insert(actor, FormIdComponent(live));
        dst.insert(actor, Transform::from_translation(Vec3::ZERO));
        if form != 1 {
            dst.insert(actor, RemoteSceneActorStub);
        }
        actors.push(actor);
    }
    let place = CreatedPlacement {
        cell: CreatedCell::Interior { editor_id: "Inn".into() },
        position_zup: [0.0; 3],
        rotation_zup: [0.0; 3],
    };
    ledger.start_journey(3, Journey {
        destination: 4, origin: place.clone(), arrival: place.clone(), last_door: None, arrives_at_hours: 1.0,
    });
    dst.insert_resource(ledger);
    dst.insert_resource(StreamStateSnapshots::default());
    let registry = build_save_registry();
    let snapshot = save_world(&src, &registry).unwrap();
    let remap = byroredux_save::build_form_id_remap(&dst, &registry, &snapshot);
    let bodies = live_load::package_body_remap(&dst, &remap);
    let unresolved = byroredux_save::unresolved_form_id_pairs(&registry, &snapshot, &bodies);
    assert_eq!(unresolved.len(), 2);
    assert_eq!(park_unresolved_actor_progress(&mut dst, &snapshot, &unresolved), 1);
    live_load::apply_live_deltas(&mut dst, &registry, &snapshot, &remap, &bodies).unwrap();
    assert!(dst.has::<Traveled>(actors[0]) && dst.has::<Escorted>(actors[0]));
    assert!(!dst.has::<Traveled>(actors[1]) && !dst.has::<Escorted>(actors[1]));
    assert_eq!(dst.get::<Transform>(actors[1]).unwrap().translation, Vec3::X);
    let parked = *dst.resource::<StreamStateSnapshots>().get(2).unwrap();
    assert!(parked.traveled && parked.escorted);
    assert!(dst.resource::<StreamStateSnapshots>().get(3).is_none(), "the ledger journey wins");
    crate::cell_loader::relocated::record_relocation(&dst, 2, place);
    assert!(dst.resource::<StreamStateSnapshots>().is_empty(), "a later relocation discards the parked row");
}
