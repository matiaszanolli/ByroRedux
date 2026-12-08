//! Synthetic-child spawn + REFR script-instance selection tests.
//!
//! Extracted from `references/mod.rs`'s inline `mod tests`
//! (#2409 / TD1-006). Contents unchanged.

use super::synth_child::{is_fxlight_sprite_placement, stamp_visible_when_distant};
use super::*;
// Test-only symbols not referenced by production code in this module
// (they'd warn as unused at file scope). #1877 split.

fn actor_placement_fixture() -> esm::cell::PlacedRef {
    esm::cell::PlacedRef {
        level_offset: 0,
        form_id: 0x100,
        base_form_id: 0x200,
        merchant_container: None,
        group_type: 0xFF,
        position: [0.0; 3],
        rotation: [0.0; 3],
        scale: 1.0,
        enable_parent: None,
        teleport: None,
        reputation_ref: None,
        primitive: None,
        linked_refs: Vec::new(),
        activate_parents: Vec::new(),
        parent_activate_only: false,
        location_ref_types: Vec::new(),
        rooms: Vec::new(),
        portals: Vec::new(),
        radius_override: None,
        alt_texture_ref: None,
        teleport_message_ref: None,
        texture_slot_swaps: Vec::new(),
        emissive_light_ref: None,
        material_swap_ref: None,
        layered_material_swap_refs: Vec::new(),
        ownership: None,
        script_instance: None,
        lock: None,
        open_by_default: false,
        water_velocity: None,
        item_count: None,
        initially_disabled: false,
        starts_dead: false,
        starts_unconscious: false,
        ragdoll_pose: Vec::new(),
        map_marker: None,
        audio_marker: None,
        encounter_zone_form: None,
    }
}

#[test]
fn actor_placement_stamp_restores_only_the_looted_instance_of_a_shared_base() {
    use crate::cell_loader::reference_state::{capture, PersistentReferenceStates};
    use byroredux_core::ecs::components::{Dead, Inventory, ItemStack};
    let mut world = World::new();
    world.insert_resource(FormIdPool::new());
    world.insert_resource(PersistentReferenceStates::default());
    let placement = actor_placement_fixture();
    let order = crate::cell_loader::load_order::LoadOrder::all_regular(vec!["Test.esm".into()]);
    let old = world.spawn();
    world.insert(old, Inventory::new());
    stamp_quest_reference(&mut world, old, &placement, &order);
    world.insert(old, Dead);
    capture(&mut world, &[old]);
    world.despawn(old);

    // Both actor jobs produce the same authored inventory. Only the ACHR
    // identity stamped after each job distinguishes their persisted state.
    let other = world.spawn();
    world.insert(
        other,
        Inventory {
            items: vec![ItemStack::new(0xAAAA, 3)],
        },
    );
    let mut other_placement = placement.clone();
    other_placement.form_id = 0x101;
    stamp_quest_reference(&mut world, other, &other_placement, &order);
    assert_eq!(world.get::<Inventory>(other).unwrap().items[0].count, 3);
    assert!(world.get::<Dead>(other).is_none());

    let restored = world.spawn();
    world.insert(
        restored,
        Inventory {
            items: vec![ItemStack::new(0xAAAA, 3)],
        },
    );
    stamp_quest_reference(&mut world, restored, &placement, &order);
    assert!(world.get::<Inventory>(restored).unwrap().is_empty());
    assert!(world.get::<Dead>(restored).is_some());
    assert_eq!(
        world
            .get::<byroredux_scripting::SceneAliasCandidate>(restored)
            .unwrap()
            .base_form_id,
        placement.base_form_id
    );
}

#[test]
fn actor_placement_stamp_restores_travel_using_placed_not_base_identity() {
    use crate::cell_loader::stream_snapshot::{capture_actor_snapshots, StreamStateSnapshots};
    use byroredux_core::ecs::components::{Inventory, Transform, TravelState, Traveled};
    let mut world = World::new();
    world.insert_resource(FormIdPool::new());
    world.insert_resource(StreamStateSnapshots::default());
    let placement = actor_placement_fixture();
    let order = crate::cell_loader::load_order::LoadOrder::all_regular(vec!["Test.esm".into()]);
    let old = world.spawn();
    world.insert(old, Inventory::new());
    world.insert(old, Transform::from_translation(Vec3::new(400.0, 0.0, 0.0)));
    world.insert(
        old,
        TravelState {
            destination: Vec3::new(500.0, 0.0, 0.0),
        },
    );
    world.insert(old, Traveled);
    stamp_quest_reference(&mut world, old, &placement, &order);
    capture_actor_snapshots(&mut world, &[old]);
    world.despawn(old);

    let other = world.spawn();
    world.insert(other, Inventory::new());
    world.insert(other, Transform::IDENTITY);
    let mut other_placement = placement.clone();
    other_placement.form_id = 0x101;
    stamp_quest_reference(&mut world, other, &other_placement, &order);
    assert!(!world.has::<Traveled>(other));
    assert_eq!(
        world.get::<Transform>(other).unwrap().translation,
        Vec3::ZERO
    );
    let restored = world.spawn();
    world.insert(restored, Inventory::new());
    world.insert(restored, Transform::IDENTITY);
    stamp_quest_reference(&mut world, restored, &placement, &order);
    assert!(world.has::<Traveled>(restored));
    assert_eq!(
        world.get::<Transform>(restored).unwrap().translation,
        Vec3::new(400.0, 0.0, 0.0)
    );
    assert_eq!(
        world.get::<TravelState>(restored).unwrap().destination,
        Vec3::new(500.0, 0.0, 0.0)
    );
    assert!(world.resource::<StreamStateSnapshots>().is_empty());
}

#[test]
fn skyrim_npc_hands_survive_cell_eviction() {
    use crate::cell_loader::load::stamp_cell_root;
    use crate::cell_loader::reference_state::PersistentReferenceStates;
    use crate::cell_loader::unload::prepare_cell_eviction;
    use crate::components::CellRootIndex;
    use byroredux_core::ecs::components::{CellRoot, EquipmentSlots, Inventory, ItemStack};
    use byroredux_plugin::esm::records::SlotHands;
    use byroredux_scripting::condition::resolve_entity_by_global_form_id;
    use byroredux_scripting::hands::{
        equip_to_hand, hand_item, Hand, HandCatalog, HandEquip, HandFacts, HandItem, HandWeapon,
    };

    const STARTING_WEAPON: u32 = 0x300;
    const HELD_WEAPON: u32 = 0x301;
    const HELD_SPELL: u32 = 0x400;

    let mut world = World::new();
    world.insert_resource(CellRootIndex::new());
    world.insert_resource(FormIdPool::new());
    world.insert_resource(PersistentReferenceStates::default());
    let mut catalog = HandCatalog::default();
    let sword = HandWeapon { anim_type: 1, hands: SlotHands::Right };
    for form in [STARTING_WEAPON, HELD_WEAPON] {
        catalog.insert_weapon(form, sword);
    }
    catalog.insert_spell(HELD_SPELL, SlotHands::Right);
    world.insert_resource(catalog);

    let placement = actor_placement_fixture();
    let order = LoadOrder::all_regular(vec!["Test.esm".into()]);
    let spawn_cell = |world: &mut World| {
        // Stand in for the mesh-bearing NPC job, which installs its starting loadout before stamping.
        let actor = world.spawn();
        let mut inventory = Inventory::new();
        let starting_weapon = inventory.push(ItemStack::new(STARTING_WEAPON, 1));
        let mut equipment = EquipmentSlots::new();
        equipment.equip_weapon(starting_weapon);
        world.insert(actor, inventory);
        world.insert(actor, equipment);
        stamp_quest_reference(world, actor, &placement, &order);
        let end = world.next_entity_id();
        let root = world.spawn();
        stamp_cell_root(world, root, actor, end);
        (root, actor)
    };

    let (old_root, old_actor) = spawn_cell(&mut world);
    let held_index = world
        .get_mut::<Inventory>(old_actor)
        .unwrap()
        .push(ItemStack::new(HELD_WEAPON, 2));
    {
        let slots = world.get_mut::<EquipmentSlots>(old_actor).unwrap();
        equip_to_hand(
            slots,
            HandEquip::Weapon { index: held_index, hands: SlotHands::Right },
            Hand::Left,
            &HandFacts { stack_count: 2, ..Default::default() },
        ).expect("equip the left weapon");
        equip_to_hand(
            slots,
            HandEquip::Spell { form: HELD_SPELL, hands: SlotHands::Right },
            Hand::Right,
            &HandFacts::default(),
        ).expect("ready the right spell");
    }
    let held_weapon = HandItem::Weapon {
        index: held_index,
        base: HELD_WEAPON,
        anim_type: sword.anim_type,
        both: false,
    };
    let held_spell = HandItem::Spell { form: HELD_SPELL };
    assert_eq!(hand_item(&world, old_actor, Hand::Left), held_weapon);
    assert_eq!(hand_item(&world, old_actor, Hand::Right), held_spell);

    let victims = prepare_cell_eviction(
        &mut world,
        old_root,
        &Default::default(),
        &Default::default(),
        &mut Default::default(),
    );
    // The synthetic cell owns only ECS rows, so it can despawn without a renderer.
    world.despawn_batch(victims);
    assert!(!world.has::<CellRoot>(old_root));
    assert!(resolve_entity_by_global_form_id(&world, placement.form_id).is_none());

    let (new_root, _) = spawn_cell(&mut world);
    let restored = resolve_entity_by_global_form_id(&world, placement.form_id)
        .expect("reloaded NPC reference");
    assert_ne!(restored, old_actor);
    assert_eq!(world.get::<CellRoot>(restored).unwrap().0, new_root);
    assert_eq!(hand_item(&world, restored, Hand::Left), held_weapon);
    assert_eq!(hand_item(&world, restored, Hand::Right), held_spell);
    let inventory = world.get::<Inventory>(restored).unwrap();
    let stack = inventory.get(held_index).expect("held stack restored at its inventory index");
    assert_eq!((stack.base_form_id, stack.count), (HELD_WEAPON, 2));
}

/// #1890 / DELTA-01 — the spawn-path half of the VWD chain: a base record
/// whose `visible_when_distant` flag is set ends with a `VisibleWhenDistant`
/// marker on its placement root, and an unflagged one does not. Complements
/// the record→flag pin in `esm/cell/tests/addn_stat.rs` (#1889), closing the
/// parse→spawn plumbing the audit flagged as untested.
#[test]
fn stamp_visible_when_distant_marks_only_flagged_roots() {
    let mut world = World::new();

    let flagged = world.spawn();
    stamp_visible_when_distant(&mut world, flagged, true);
    let unflagged = world.spawn();
    stamp_visible_when_distant(&mut world, unflagged, false);

    let q = world
        .query::<VisibleWhenDistant>()
        .expect("VisibleWhenDistant storage exists after one insert");
    assert!(
        q.get(flagged).is_some(),
        "a VWD-flagged base record must stamp the marker on its placement root",
    );
    assert!(
        q.get(unflagged).is_none(),
        "an unflagged base record must NOT carry the marker",
    );
}

/// #2026 / SCR-D7-NEW2-01 — a VMAD-carrying SCOL/PKIN outer REFR must
/// attach its own script instance to the first synthetic child only;
/// every later child gets `None`, not a copy. Pre-fix, every
/// synthetic child received the same `Some(&script_instance)`, so a
/// SCOL/PKIN expansion would instantiate the outer REFR's behavior
/// (including `OnCellLoadEvent`) once per decorative piece instead
/// of once per REFR.
#[test]
fn refr_script_instance_attaches_to_first_synth_child_only() {
    let script_instance = esm::records::script_instance::ScriptInstanceData {
        version: 5,
        object_format: 2,
        scripts: vec![esm::records::script_instance::ScriptInstance {
            name: "MyTriggerScript".to_string(),
            status: 0,
            properties: Vec::new(),
        }],
    };

    assert_eq!(
        refr_script_instance_for_synth_child(0, Some(&script_instance)),
        Some(&script_instance),
        "the first synthetic child (idx 0) must receive the outer REFR's VMAD",
    );
    for idx in 1..5 {
        assert_eq!(
            refr_script_instance_for_synth_child(idx, Some(&script_instance)),
            None,
            "synthetic child {idx} must NOT receive a copy of the outer REFR's VMAD",
        );
    }
    // A REFR with no VMAD at all: every child (including the first)
    // correctly gets `None` — nothing to propagate in the first place.
    assert_eq!(refr_script_instance_for_synth_child(0, None), None);
}

/// #3015 — `placed_ref.primitive` (the outer REFR's own `XPRM`) is
/// REFR-level data, authored exactly once, so the trigger-volume branch
/// must spawn for the first synthetic child only, regardless of whether
/// a later child's own base record independently has a mesh or a
/// script. Pre-fix, only `stamp_quest_reference` inside the branch was
/// gated on `is_primary_synth` — the branch itself, and therefore the
/// entity + `TriggerVolume` + `accum.trigger_volumes` count, was not,
/// so a scripted mesh-less SCOL/PKIN expansion spawned one
/// differently-placed volume per child from a single authored XPRM.
#[test]
fn trigger_volume_spawns_for_the_first_synth_child_only() {
    use super::synth_child::trigger_volume_should_spawn_for_synth_child as should_spawn;

    // The exact reachable shape the branch guards against: a later
    // child with no mesh of its own and a script from its OWN base
    // record (or the outer REFR's pre-gated VMAD) must still decline —
    // there is no per-child XPRM to build a volume from.
    assert!(
        !should_spawn(false, false, true),
        "a non-primary, mesh-less, scripted child must NOT spawn a \
         second trigger volume from the outer REFR's one XPRM",
    );
    // The first child, mesh-less and scripted: this is the one and only
    // case that should ever build a volume from `placed_ref.primitive`.
    assert!(
        should_spawn(true, false, true),
        "the first synthetic child of a scripted, mesh-less REFR must \
         spawn the authored trigger volume",
    );
    // Orthogonal gates unaffected by #3015: a visible scripted activator
    // (has a mesh) never takes this branch even as the first child —
    // #1737's whole point is that only genuinely invisible triggers do.
    assert!(!should_spawn(true, true, true));
    // No script at all: nothing to trigger on, regardless of primacy.
    assert!(!should_spawn(true, false, false));
}

#[test]
fn enabling_resident_primitive_trigger_fills_its_existing_root() {
    use crate::cell_loader::enabled::RealizingPlacementRoots;
    use crate::components::PlacementContentWithheld;
    use byroredux_scripting::{TriggerShape, TriggerVolume};

    let mut world = World::new();
    world.insert_resource(FormIdPool::new());
    let mut placed = actor_placement_fixture();
    placed.initially_disabled = true;
    let order = crate::cell_loader::load_order::LoadOrder::all_regular(vec!["Test.esm".into()]);
    let pose = Transform::from_translation(Vec3::new(5.0, 10.0, 15.0));
    let root = super::synth_child::spawn_primitive_trigger(&mut world, &placed, &order, pose, None);
    assert!(world.has::<PlacementContentWithheld>(root));
    assert!(!world.has::<TriggerVolume>(root));

    let fid = world.get::<FormIdComponent>(root).unwrap().0;
    world.insert_resource(RealizingPlacementRoots::new([(fid, root)]));
    let volume = TriggerVolume {
        center: pose.translation,
        half_extents: Vec3::splat(4.0),
        rotation: Quat::IDENTITY,
        shape: TriggerShape::Box,
        occupant_inside: None,
    };
    let next = world.next_entity_id();
    let enabled = super::synth_child::spawn_primitive_trigger(&mut world, &placed, &order, pose, Some(volume));
    assert_eq!(enabled, root);
    assert_eq!(world.next_entity_id(), next);
    assert!(!world.has::<PlacementContentWithheld>(root));
    assert!(world.get::<TriggerVolume>(root).unwrap().contains(pose.translation));
}

/// #3016 — a synthetic child's own base-record script must attach
/// regardless of whether it's the first child (`synth_idx == 0`) or a
/// later one, because `attach_quest_reference_script` is keyed by
/// `child_form_id`, not by the outer REFR. Two of `spawn_synth_child`'s
/// five branches (LIGH light-only, fxlight) used to wrap this call in
/// `if is_primary_synth { .. }`, which dropped it — along with the
/// unrelated `stamp_quest_reference` call it was bundled with — for
/// every child past the first.
///
/// Pins the fix by simulating exactly the two children's call shape:
/// `refr_script_instance: None` for both (correct for a REFR with no
/// VMAD of its own, and the pre-gated value `refr_script_instance_for_
/// synth_child` always produces past child 0), but each child's own
/// `child_form_id` carrying a distinct base-record `SCRI` → SCPT
/// (Obscript, the M47.0 registry path — lighter to construct than the
/// VMAD/`.pex` path, which needs a real script archive). Both must
/// attach — a regression that re-gates the call would silently drop the
/// second.
#[test]
fn base_record_script_attaches_for_every_synth_child_not_just_the_first() {
    use byroredux_core::ecs::world::World;
    use esm::records::{ActiRecord, ScriptRecord};

    const CHILD_0: u32 = 0x00AA_0001;
    const CHILD_1: u32 = 0x00AA_0002;
    const SCRI_0: u32 = 0x00BB_0001;
    const SCRI_1: u32 = 0x00BB_0002;

    fn spawn_marker(world: &mut World, entity: byroredux_core::ecs::EntityId) {
        use byroredux_scripting::papyrus_demo::RumbleOnActivate;
        let Some(mut q) = world.query_mut::<RumbleOnActivate>() else {
            return;
        };
        q.insert(entity, RumbleOnActivate::default());
    }

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    let mut registry = byroredux_scripting::ScriptRegistry::new();
    registry.register("FirstChildScript", spawn_marker);
    registry.register("SecondChildScript", spawn_marker);
    world.insert_resource(registry);

    let mut index = esm::records::EsmIndex::default();
    index.activators.insert(
        CHILD_0,
        ActiRecord {
            form_id: CHILD_0,
            editor_id: "Light0".to_string(),
            script_form_id: SCRI_0,
            ..Default::default()
        },
    );
    index.activators.insert(
        CHILD_1,
        ActiRecord {
            form_id: CHILD_1,
            editor_id: "Light1".to_string(),
            script_form_id: SCRI_1,
            ..Default::default()
        },
    );
    index.scripts.insert(
        SCRI_0,
        ScriptRecord {
            form_id: SCRI_0,
            editor_id: "FirstChildScript".to_string(),
            ..Default::default()
        },
    );
    index.scripts.insert(
        SCRI_1,
        ScriptRecord {
            form_id: SCRI_1,
            editor_id: "SecondChildScript".to_string(),
            ..Default::default()
        },
    );

    let mut accum = RefLoadAccum::new();
    let entity0 = world.spawn();
    let entity1 = world.spawn();

    // Both calls use `refr_script_instance: None` — the value every
    // caller already passes for a REFR with no VMAD of its own, and
    // exactly what `refr_script_instance_for_synth_child` returns for
    // every non-first child regardless. Only `child_form_id` differs.
    attach_quest_reference_script(&mut world, entity0, CHILD_0, &index, None, &mut accum);
    attach_quest_reference_script(&mut world, entity1, CHILD_1, &index, None, &mut accum);

    assert!(
        world.has::<byroredux_scripting::papyrus_demo::RumbleOnActivate>(entity0),
        "the first child's own base-record SCRI/SCPT must attach",
    );
    assert!(
        world.has::<byroredux_scripting::papyrus_demo::RumbleOnActivate>(entity1),
        "a LATER child's own base-record SCRI/SCPT must attach too — it \
         is not the outer REFR's VMAD and must not share its \
         child-0-only gate",
    );
    assert_eq!(
        accum.scripts_recognized, 2,
        "both children's base-record scripts count toward the summary",
    );
}

/// #2541 / SCR-D7-NEW10-01 — `spawn_synth_child` has no test pinning the
/// `is_primary_synth` gate that keeps a SCOL/PKIN expansion's
/// `SceneAliasCandidate` registration to exactly one entity per REFR
/// (otherwise `SceneActorBindings`'s alias-fill resolution sees N
/// candidates for one authored alias-fillable reference). A live spawn
/// fixture would need a real `VulkanContext` (out of unit-test scope, the
/// same constraint `source_pin_tests.rs`'s sibling pins document), so this
/// pins the invariant by construction:
///
/// 1. `stamp_quest_reference`/`spawn_logical_quest_reference` themselves
///    correctly register exactly one `SceneAliasCandidate` when called
///    exactly once (the shape every gated branch below produces).
/// 2. A source-scan over `spawn_synth_child`'s body confirms every one of
///    its `stamp_quest_reference(`/`spawn_logical_quest_reference(` call
///    sites is actually gated — 8 directly by `if`/`else if
///    is_primary_synth`, plus the trigger-volume branch's `stamp_quest_
///    reference` call, gated one level up by `trigger_volume_should_spawn_
///    for_synth_child(is_primary_synth, ..)`. If a future 9th branch adds
///    an ungated call site, or an existing gate is dropped in a
///    refactor, the call-site count and the gate count diverge and this
///    assertion fails — closing the gap at zero Vulkan-fixture cost.
#[test]
fn is_primary_synth_gates_every_identity_stamp_call_site() {
    // Part 1: the stamping primitives themselves produce exactly one
    // SceneAliasCandidate when called once — the shape every gated branch
    // in `spawn_synth_child` produces for the first (and only the first)
    // synthetic child of a SCOL/PKIN expansion.
    let mut world = World::new();
    world.insert_resource(byroredux_core::form_id::FormIdPool::new());
    let placed_ref = esm::cell::PlacedRef {
        level_offset: 0,
        form_id: 0x00AA_0001,
        base_form_id: 0x00AA_0002,
        merchant_container: None,
        group_type: 0xFF,
        position: [0.0; 3],
        rotation: [0.0; 3],
        scale: 1.0,
        enable_parent: None,
        teleport: None,
        reputation_ref: None,
        primitive: None,
        linked_refs: Vec::new(),
        activate_parents: Vec::new(),
        parent_activate_only: false,
        location_ref_types: Vec::new(),
        rooms: Vec::new(),
        portals: Vec::new(),
        radius_override: None,
        alt_texture_ref: None,
        teleport_message_ref: None,
        texture_slot_swaps: Vec::new(),
        emissive_light_ref: None,
        material_swap_ref: None,
        layered_material_swap_refs: Vec::new(),
        ownership: None,
        script_instance: None,
        lock: None,
        open_by_default: false,
        water_velocity: None,
        item_count: None,
        initially_disabled: false,
        starts_dead: false,
        starts_unconscious: false,
        ragdoll_pose: Vec::new(),
        map_marker: None,
        audio_marker: None,
        encounter_zone_form: None,
    };
    let load_order =
        crate::cell_loader::load_order::LoadOrder::all_regular(vec!["Test.esm".to_string()]);

    // Simulate a 3-child expansion: only child 0 is primary.
    for idx in 0..3u32 {
        let is_primary_synth = idx == 0;
        if is_primary_synth {
            spawn_logical_quest_reference(
                &mut world,
                &placed_ref,
                &load_order,
                Vec3::ZERO,
                Quat::IDENTITY,
                1.0,
            );
        }
    }
    let count = world
        .query::<byroredux_scripting::SceneAliasCandidate>()
        .expect("SceneAliasCandidate storage exists after one insert")
        .iter()
        .count();
    assert_eq!(
        count, 1,
        "a multi-child SCOL/PKIN expansion must register exactly one \
         SceneAliasCandidate for the whole REFR, not one per child",
    );

    // Part 2: source-scan `spawn_synth_child`'s own body — every call site
    // must actually be gated, not just the stamping primitives above.
    let src = include_str!("synth_child.rs");
    let start = src
        .find("pub(super) fn spawn_synth_child(")
        .expect("spawn_synth_child must still exist");
    let end = src[start..]
        .find("pub(super) fn trigger_volume_should_spawn_for_synth_child(")
        .expect("trigger_volume_should_spawn_for_synth_child must still follow spawn_synth_child");
    let body = &src[start..start + end];

    // #6160 — the logical-child and light-child tails are helpers now:
    // `spawn_logical_synth_child` (identity + scripts, no gate of its own, so
    // every call must be gated here) and `finish_light_synth_child` (gates its
    // own `stamp_quest_reference` on the `is_primary_synth` it is handed).
    let stamp_calls = body.matches("stamp_quest_reference(").count();
    let trigger_calls = body.matches("spawn_primitive_trigger(").count();
    let logical_calls = body.matches("spawn_logical_synth_child(").count();
    let light_calls = body.matches("finish_light_synth_child(").count();
    assert_eq!(
        body.matches("spawn_logical_quest_reference(").count(),
        0,
        "spawn_synth_child spawns logical references only through spawn_logical_synth_child"
    );
    let total_call_sites = stamp_calls + logical_calls + trigger_calls;

    let direct_gates = body.matches("if is_primary_synth {").count();
    // The trigger-volume branch's `spawn_primitive_trigger` isn't behind a
    // literal `if is_primary_synth {` — it's gated one level up, by
    // `trigger_volume_should_spawn_for_synth_child(is_primary_synth, ..)`.
    let composed_gates = body
        .matches("trigger_volume_should_spawn_for_synth_child(is_primary_synth,")
        .count();
    let total_gates = direct_gates + composed_gates;

    assert_eq!(
        (stamp_calls, logical_calls, light_calls, trigger_calls),
        (1, 5, 2, 1),
        "expected 1 stamp_quest_reference + 5 spawn_logical_synth_child + 2 \
         finish_light_synth_child + 1 spawn_primitive_trigger call sites in spawn_synth_child; a changed \
         count means a branch was added/removed — re-verify its \
         is_primary_synth gate before updating this baseline",
    );
    assert_eq!(
        total_gates, total_call_sites,
        "every placement identity call site \
         in spawn_synth_child must be gated by is_primary_synth (directly or, \
         for the trigger-volume branch, via trigger_volume_should_spawn_for_\
         synth_child) — a mismatch means some call site lost its gate",
    );
    // The light helper's own gate, and every call handing it the real flag.
    let light_fn = src
        .split("fn finish_light_synth_child(")
        .nth(1)
        .expect("finish_light_synth_child");
    let light_fn = &light_fn[..light_fn.find("\n}\n").expect("function end")];
    assert!(
        light_fn.contains("if is_primary_synth {\n        stamp_quest_reference("),
        "finish_light_synth_child must stamp the outer-REFR identity only on the primary child"
    );
    assert_eq!(
        body.matches("finish_light_synth_child(\n                accum, world, entity, placed_ref, load_order, is_primary_synth,").count(),
        light_calls,
        "every finish_light_synth_child call must pass spawn_synth_child's own is_primary_synth"
    );
    let logical_fn = src
        .split("fn spawn_logical_synth_child(")
        .nth(1)
        .expect("spawn_logical_synth_child");
    let logical_fn = &logical_fn[..logical_fn.find("\n}\n").expect("function end")];
    assert!(logical_fn.contains("spawn_logical_quest_reference(") && !logical_fn.contains("stamp_quest_reference("));
}

/// #4112 / #4331 — both logical-actor-stub paths spawned an identity and
/// stopped there, so a stub actor's base SCRI/VMAD and the ACHR's own VMAD
/// were dropped for as long as it stayed a stub. The fix pairs the two steps
/// in `spawn_logical_quest_reference_with_scripts`, which is what this pins:
/// the identity AND the script, from one call.
///
/// The fixture uses an ACTI base with a SCRI/SCPT rather than an NPC_: the
/// helper is base-record-agnostic (it forwards `base_form_id` straight to
/// `attach_script_for_refr`), and this is the smallest base record that can
/// carry an attachable script. Driving either real caller needs a
/// `VulkanContext` and game data, out of `cargo test` scope — the call sites
/// themselves are pinned by source scans in `exterior.rs` and `script.rs`.
#[test]
fn logical_quest_reference_spawns_identity_and_attaches_scripts() {
    use esm::records::{ActiRecord, ScriptRecord};

    const BASE: u32 = 0x00BB_0001;
    const SCRI: u32 = 0x00BB_0002;
    const REFR: u32 = 0x00BB_0003;

    fn spawn_marker(world: &mut World, entity: EntityId) {
        use byroredux_scripting::papyrus_demo::RumbleOnActivate;
        let Some(mut q) = world.query_mut::<RumbleOnActivate>() else {
            return;
        };
        q.insert(entity, RumbleOnActivate::default());
    }

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(byroredux_core::form_id::FormIdPool::new());
    let mut registry = byroredux_scripting::ScriptRegistry::new();
    registry.register("StubActorScript", spawn_marker);
    world.insert_resource(registry);

    let mut index = esm::records::EsmIndex::default();
    index.activators.insert(
        BASE,
        ActiRecord {
            form_id: BASE,
            editor_id: "StubActorBase".to_string(),
            script_form_id: SCRI,
            ..Default::default()
        },
    );
    index.scripts.insert(
        SCRI,
        ScriptRecord {
            form_id: SCRI,
            editor_id: "StubActorScript".to_string(),
            ..Default::default()
        },
    );

    let placed = esm::cell::PlacedRef {
        level_offset: 0,
        form_id: REFR,
        base_form_id: BASE,
        merchant_container: None,
        group_type: 0xFF,
        position: [0.0; 3],
        rotation: [0.0; 3],
        scale: 1.0,
        enable_parent: None,
        teleport: None,
        reputation_ref: None,
        primitive: None,
        linked_refs: Vec::new(),
        activate_parents: Vec::new(),
        parent_activate_only: false,
        location_ref_types: Vec::new(),
        rooms: Vec::new(),
        portals: Vec::new(),
        radius_override: None,
        alt_texture_ref: None,
        teleport_message_ref: None,
        texture_slot_swaps: Vec::new(),
        emissive_light_ref: None,
        material_swap_ref: None,
        layered_material_swap_refs: Vec::new(),
        ownership: None,
        script_instance: None,
        lock: None,
        open_by_default: false,
        water_velocity: None,
        item_count: None,
        initially_disabled: false,
        starts_dead: false,
        starts_unconscious: false,
        ragdoll_pose: Vec::new(),
        map_marker: None,
        audio_marker: None,
        encounter_zone_form: None,
    };
    let load_order =
        crate::cell_loader::load_order::LoadOrder::all_regular(vec!["Test.esm".to_string()]);

    let (entity, attached) = spawn_logical_quest_reference_with_scripts(
        &mut world,
        &placed,
        &load_order,
        &index,
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
    );

    assert!(
        attached,
        "the stub's base-record SCRI/SCPT must attach — dropping it is the \
         whole of #4112 / #4331",
    );
    assert!(
        world.has::<byroredux_scripting::papyrus_demo::RumbleOnActivate>(entity),
        "the attached script must have run its spawn hook on the stub entity",
    );
    // The identity half must not have regressed while the attach was added:
    // without a transform the stub drops out of every distance-ranked alias
    // fill (#2664), silently and with no log line.
    assert!(
        world.has::<byroredux_core::ecs::GlobalTransform>(entity),
        "the stub must still carry the transform that keeps it rankable",
    );
    assert!(
        world.has::<byroredux_scripting::SceneAliasCandidate>(entity),
        "the stub must still register as an alias candidate",
    );
    // #5997 — a stub has no 3D: its scripts get `OnInit`, never the
    // `OnLoad` / `OnCellLoad` pair the marker stands for.
    assert!(world.has::<byroredux_scripting::OnInitEvent>(entity));
    assert!(
        !world.has::<byroredux_scripting::OnCellLoadEvent>(entity),
        "an identity-only stub must not receive OnCellLoad",
    );

    // Attach once per reference_form_id: a second stub for the same REFR
    // would run that reference's behavior twice.
    let (second, attached_again) = spawn_logical_quest_reference_with_scripts(
        &mut world,
        &placed,
        &load_order,
        &index,
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
    );
    assert!(
        !attached_again,
        "a second entity for the same reference must not attach the scripts again",
    );
    assert!(
        !world.has::<byroredux_scripting::papyrus_demo::RumbleOnActivate>(second),
        "the duplicate stub must carry no script instance of its own",
    );
}

/// #6727 / #6731 — a baked beam card is a STAT whose NIF must be imported so the beam
/// converters can run; the old blanket `fxlight` test returned a bare synth
/// child and the converters never fired in the live engine. The exemption is
/// limited to the game kind whose beams were measured (Fallout 3 / NV).
#[test]
fn baked_beam_cards_load_their_nif_while_fxlight_sprites_stay_synthetic() {
    use byroredux_plugin::esm::reader::GameKind;
    let fnv = GameKind::Fallout3NV;
    for beam in [
        "effects\\ambient\\fxlightbeamsuperwide01.nif",
        "effects\\ambient\\fxlightbeam01.nif",
        "effects\\ambient\\fxlightbeamsvaultwidow02.nif",
        "effects\\ambient\\nvfxlightbeamstreetlight.nif",
    ] {
        assert!(!is_fxlight_sprite_placement(beam, false, fnv), "{beam}");
    }
    // A LIGH record that points at a beam model is still a light placement.
    assert!(is_fxlight_sprite_placement(
        "effects\\ambient\\fxlightbeam01.nif",
        true,
        fnv
    ));
    // The non-beam fxlight sprites and the ray sheets keep the synthetic path.
    assert!(is_fxlight_sprite_placement("effects\\fxlightglow01.nif", false, fnv));
    assert!(is_fxlight_sprite_placement("effects\\fxlightrays\\rays01.nif", false, fnv));
    assert!(!is_fxlight_sprite_placement("clutter\\barrel01.nif", false, fnv));
}

/// #6731 / #6774 — Oblivion's `FXLightBeam*` converter coverage was measured on the real meshes (3 of the 5 models
/// the gate governs, 92.9 % of its beam placements), so it loads the NIF like FNV / FO3; every game kind not
/// measured (Skyrim, here) keeps the pre-3bb692bbb synthetic path.
#[test]
fn only_measured_games_load_beam_cards_the_rest_keep_the_synthetic_path() {
    use byroredux_plugin::esm::reader::GameKind;
    for game in [GameKind::Fallout3NV, GameKind::Oblivion] {
        assert!(
            !is_fxlight_sprite_placement("effects\\fxlightbeam01.nif", false, game),
            "{game:?} loads the beam NIF"
        );
    }
    for game in [GameKind::Skyrim, GameKind::Fallout4] {
        assert!(
            is_fxlight_sprite_placement("effects\\fxlightbeam01.nif", false, game),
            "{game:?}"
        );
        assert!(!is_fxlight_sprite_placement("clutter\\barrel01.nif", false, game));
    }
}
