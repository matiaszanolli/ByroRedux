//! Carryable Skyrim lights follow the animated hand and burn for their authored time.

use byroredux_core::ecs::components::{EquipmentSlots, Inventory, InventoryIndex};
use byroredux_core::ecs::resources::ItemInstancePool;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::Component;
use byroredux_core::ecs::{EntityId, GlobalTransform, Transform, World};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_core::math::{Quat, Vec3};
use byroredux_scripting::hands::{Hand, HandItem, hand_item};
use byroredux_scripting::{
    EquipmentChange, ItemTransfer, emit_equipment_changes, emit_item_transfers,
};
use rustc_hash::FxHashMap;

const LEFT_HAND_BONE: &str = "NPC L Hand [LHnd]";
/// Actor-local Bethesda-unit offset for a body without a resolved hand bone.
const FALLBACK_HAND_OFFSET: Vec3 = Vec3::new(-20.0, 10.0, 100.0);

/// Derived emitter and the timer for this uninterrupted equip.
/// A live save load clears the outgoing lights and starts fresh timers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeldTorchLight {
    holder: EntityId,
    torch: u32,
    index: InventoryIndex,
    remaining_secs: Option<f64>,
}

impl Component for HeldTorchLight {
    type Storage = SparseSetStorage<Self>;
}

/// Keep one light per holder. `dt` is zero while simulation is paused.
pub(crate) fn held_torch_light_system(world: &mut World, dt: f32) {
    // Who holds a torch now (only an occupied left hand can).
    let candidates: Vec<EntityId> = world
        .query::<EquipmentSlots>()
        .map(|slots| {
            slots
                .iter()
                .filter(|(_, slots)| slots.left_hand.is_some())
                .map(|(entity, _)| entity)
                .collect()
        })
        .unwrap_or_default();
    let mut holders: FxHashMap<_, _> = candidates
        .into_iter()
        .filter_map(|actor| match hand_item(world, actor, Hand::Left) {
            HandItem::Torch { base, index } => Some((actor, (base, index, None))),
            _ => None,
        })
        .collect();
    let lit: Vec<(EntityId, HeldTorchLight)> = world
        .query::<HeldTorchLight>()
        .map(|lights| {
            lights
                .iter()
                .map(|(entity, light)| (entity, *light))
                .collect()
        })
        .unwrap_or_default();
    for (entity, mut light) in lit {
        let Some((torch, index, slot @ None)) = holders.get_mut(&light.holder) else {
            world.despawn(entity);
            continue;
        };
        if (*torch, *index) != (light.torch, light.index) {
            world.despawn(entity);
            continue;
        }
        if dt.is_finite()
            && dt > 0.0
            && let Some(remaining) = &mut light.remaining_secs
        {
            *remaining -= f64::from(dt);
            if *remaining <= 0.0 {
                burn_out(world, light);
                world.despawn(entity);
                holders.remove(&light.holder);
                continue;
            }
            world.insert(entity, light);
        }
        *slot = Some(entity);
    }
    for (actor, (torch, index, current)) in holders {
        let light = match current {
            Some(light) => light,
            None => {
                let Some((data, game)) = torch_light_data(world, torch) else {
                    continue;
                };
                let light = world.spawn();
                world.insert(light, crate::light_translate::esm_light_source(&data, game, Quat::IDENTITY));
                // The record's Flicker / Pulse bits, as a placed light of it gets them (#7907). Jitter
                // is off engine-wide, so the per-frame hand transform below is not fought.
                let seed = hand_position(world, actor).unwrap_or(Vec3::ZERO);
                crate::cell_loader::references::attach_light_flicker_if_needed(
                    world,
                    light,
                    &data,
                    seed,
                    seed,
                    crate::light_translate::canonical_light_animation_flags(game, data.flags),
                );
                let remaining_secs = (data.time_secs > 0).then_some(f64::from(data.time_secs));
                world.insert(
                    light,
                    HeldTorchLight {
                        holder: actor,
                        torch,
                        index,
                        remaining_secs,
                    },
                );
                light
            }
        };
        let Some(at) = hand_position(world, actor) else {
            continue;
        };
        world.insert(light, Transform::from_translation(at));
        world.insert(light, GlobalTransform::new(at, Quat::IDENTITY, 1.0));
    }
}

fn hand_position(world: &World, actor: EntityId) -> Option<Vec3> {
    let hand = world
        .get::<crate::npc_spawn::NpcSkeletonBones>(actor)
        .and_then(|bones| bones.0.get(LEFT_HAND_BONE).copied());
    hand.and_then(|bone| {
        world
            .get::<GlobalTransform>(bone)
            .map(|pose| pose.translation)
    })
    .or_else(|| {
        world
            .get::<GlobalTransform>(actor)
            .map(|pose| pose.translation + pose.rotation * FALLBACK_HAND_OFFSET)
    })
}

fn burn_out(world: &World, light: HeldTorchLight) {
    // Consume the equipped copy even when a different row carries this same base form.
    // Keep the row ordered so other inventory indices stay valid.
    let released_instance = {
        let Some((mut inventories, mut equipment)) =
            world.query_2_mut_mut::<Inventory, EquipmentSlots>()
        else {
            return;
        };
        let (Some(inventory), Some(slots)) = (
            inventories.get_mut(light.holder),
            equipment.get_mut(light.holder),
        ) else {
            return;
        };
        let Some(stack) = inventory.items.get_mut(light.index.0 as usize) else {
            return;
        };
        if slots.left_hand != Some(light.index)
            || stack.base_form_id != light.torch
            || stack.count == 0
        {
            return;
        }
        stack.count -= 1;
        slots.unequip_left_hand();
        if stack.count == 0 {
            stack.instance.take()
        } else {
            None
        }
    };
    if let Some(instance) = released_instance
        && let Some(mut pool) = world.try_resource_mut::<ItemInstancePool>()
    {
        pool.release(instance);
    }
    emit_equipment_changes(
        world,
        light.holder,
        [EquipmentChange {
            item_form_id: light.torch,
            equipped: false,
        }],
    );
    emit_item_transfers(
        world,
        light.holder,
        [ItemTransfer {
            item_form_id: light.torch,
            count: 1,
            added: false,
            stolen: false,
        }],
    );
}

/// Discard outgoing emitters and clocks after a successful live save load.
pub(crate) fn reset_held_torch_lights(world: &mut World) {
    let lights: Vec<_> = world
        .query::<HeldTorchLight>()
        .map(|lights| lights.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    for light in lights {
        world.despawn(light);
    }
}

/// The carried LIGH `torch`'s light data and the game that authored it.
fn torch_light_data(world: &World, torch: u32) -> Option<(byroredux_plugin::esm::cell::LightData, GameKind)> {
    let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
    let data = index.0.cells.statics.get(&torch)?.light_data.clone()?;
    Some((data, index.0.game))
}
