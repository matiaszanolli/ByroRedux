//! Gait selection system — selects the appropriate gait clip for an actor
//! based on their current speed, heading, and stance.
//!
//! MOT-GAIT-001/002/003/007/015.

use byroredux_core::animation::AnimationClipRegistry;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_core::math::Vec3;

use crate::components::WalkAnimation;

/// The minimum speed to consider an actor "moving" for gait purposes.
#[allow(dead_code)]
const GAIT_MIN_SPEED: f32 = 8.0;

/// Hysteresis for gait switching — don't switch gaits until speed crosses midpoint.
#[allow(dead_code)]
const GAIT_HYSTERESIS: f32 = 0.15; // 15% hysteresis

/// Per-tick gait selection system — updates the actor's current gait clip
/// based on their current speed, heading, and stance.
/// Runs in Stage::PrePhysics after movement so it sees the post-movement speed.
pub(crate) fn gait_selection_system(world: &World, _dt: f32) {
    // Read all actors with locomotion sets and walk animation
    let Some(locomotion_query) = world.query::<crate::components::LocomotionSet>() else {
        return;
    };
    let Some(walk_anim_query) = world.query::<WalkAnimation>() else {
        return;
    };
    let Some(transform_query) = world.query::<byroredux_core::ecs::Transform>() else {
        return;
    };

    // Get sneaking entities
    let sneaking_query = world.query::<byroredux_core::ecs::components::Sneaking>();
    let sneaking_entities: std::collections::HashSet<EntityId> = sneaking_query
        .map(|q| q.iter().map(|(e, _)| e).collect())
        .unwrap_or_default();

    for (entity, locomotion_set) in locomotion_query.iter() {
        // Skip if no walk animation component (e.g., creatures without walk anim)
        if walk_anim_query.get(entity).is_none() {
            continue;
        }

        let Some(transform) = transform_query.get(entity) else {
            continue;
        };

        // Get current speed from WalkAnimation's last_pos delta
        let walk_anim = walk_anim_query.get(entity).unwrap();
        let current_pos = transform.translation;
        let last_pos = walk_anim.last_pos;
        let speed_xz = Vec3::new(
            current_pos.x - last_pos.x,
            0.0,
            current_pos.z - last_pos.z,
        ).length();

        // Check if sneaking
        let sneaking = sneaking_entities.contains(&entity);

        // Select gait
        if let Some((clip_handle, _speed_mult)) = locomotion_set.select_gait(speed_xz, 0.0, sneaking) {
            // Update WalkAnimation if gait changed
            if let Some(mut walk_anim_q) = world.query_mut::<WalkAnimation>()
                && let Some(walk_anim) = walk_anim_q.get_mut(entity) {
                if walk_anim.walk_handle != clip_handle {
                    walk_anim.walk_handle = clip_handle;
                    // The walk_animation_system will handle the take/restore
                }
            }
        }
    }
}

/// Gait selection system factory for scheduler.
#[allow(dead_code)]
pub(crate) fn make_gait_selection_system() -> impl FnMut(&World, f32) + Send + Sync {
    move |world: &World, dt: f32| gait_selection_system(world, dt)
}

/// Resolve an actor's locomotion set at spawn from their skeleton's authored clips.
#[allow(dead_code)]
pub(crate) fn resolve_locomotion_set(
    world: &mut World,
    entity: EntityId,
    _skeleton_root: EntityId,
) {
    // Get the actor's walk clip handle from WalkAnimation
    let walk_handle = world
        .get::<crate::components::WalkAnimation>(entity)
        .map(|wa| wa.walk_handle);

    let Some(walk_handle) = walk_handle else {
        return; // No walk clip = no locomotion set
    };

    // Get the walk clip's authored speed from the derived motion record
    let walk_speed = world
        .try_resource::<AnimationClipRegistry>()
        .and_then(|reg| reg.get(walk_handle).and_then(|clip| clip.authored_horizontal_speed()))
        .unwrap_or(crate::components::LOCOMOTION_WALK_SPEED);

    // Create the locomotion set with the walk clip as baseline
    let mut locomotion_set = crate::components::LocomotionSet {
        walk: Some(crate::components::GaitClip {
            handle: walk_handle,
            speed: walk_speed,
            gait_type: crate::components::GaitType::Walk,
        }),
        ..Default::default()
    };

    // Try to resolve run/sprint clips from the derived motion records of related clips
    // This is a best-effort attempt; the full gait resolution would come from
    // a more complete locomotion catalog at import time.
    // For now, estimate run/sprint speeds from walk speed
    locomotion_set.run = Some(crate::components::GaitClip {
        handle: walk_handle, // Placeholder; should be resolved from catalog
        speed: walk_speed * 2.0,
        gait_type: crate::components::GaitType::Run,
    });
    locomotion_set.sprint = Some(crate::components::GaitClip {
        handle: walk_handle,
        speed: walk_speed * 4.0,
        gait_type: crate::components::GaitType::Sprint,
    });

    // Insert the locomotion set
    world.insert(entity, locomotion_set);
    world.insert(entity, crate::components::WalkSpeed(walk_speed));
}
