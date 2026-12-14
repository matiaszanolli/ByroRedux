//! Gait selection system — selects the appropriate gait clip for an actor
//! based on their current speed, heading, and stance.
//!
//! MOT-GAIT-001/002/003/007/015.

use byroredux_core::animation::AnimationClipRegistry;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;

use super::walk_anim::xz_speed;
use crate::components::{WalkAnimation, LocomotionSet};

/// The minimum speed to consider an actor "moving" for gait purposes.
#[allow(dead_code)]
const GAIT_MIN_SPEED: f32 = 8.0;

/// Hysteresis for gait switching — don't switch gaits until speed crosses midpoint.
#[allow(dead_code)]
const GAIT_HYSTERESIS: f32 = 0.15; // 15% hysteresis

/// Per-tick gait selection system — updates the actor's current gait clip
/// based on their current speed, heading, and stance.
/// Runs in Stage::PrePhysics after movement so it sees the post-movement speed.
pub(crate) fn gait_selection_system(world: &World, dt: f32) {
    // The query guards end with this call, so the write below never re-enters
    // a lock this system still holds (#8039).
    let changes = changed_gaits(world, dt);
    if changes.is_empty() {
        return;
    }
    let Some(mut walk_anims) = world.query_mut::<WalkAnimation>() else {
        return;
    };
    for (entity, clip_handle) in changes {
        if let Some(walk_anim) = walk_anims.get_mut(entity) {
            walk_anim.walk_handle = clip_handle;
            // The walk_animation_system will handle the take/restore
        }
    }
}

/// The actors whose selected clip differs from the one they hold.
fn changed_gaits(world: &World, dt: f32) -> Vec<(EntityId, u32)> {
    // Read all actors with locomotion sets and walk animation
    let Some(locomotion_query) = world.query::<LocomotionSet>() else {
        return Vec::new();
    };
    let Some(walk_anim_query) = world.query::<WalkAnimation>() else {
        return Vec::new();
    };
    let Some(transform_query) = world.query::<byroredux_core::ecs::Transform>() else {
        return Vec::new();
    };

    // Get sneaking entities
    let sneaking_query = world.query::<byroredux_core::ecs::components::Sneaking>();
    let sneaking_entities: std::collections::HashSet<EntityId> = sneaking_query
        .map(|q| q.iter().map(|(e, _)| e).collect())
        .unwrap_or_default();

    let mut changes = Vec::new();
    for (entity, locomotion_set) in locomotion_query.iter() {
        // Skip if no walk animation component (e.g., creatures without walk anim)
        let Some(walk_anim) = walk_anim_query.get(entity) else {
            continue;
        };
        let Some(transform) = transform_query.get(entity) else {
            continue;
        };

        // Units per second from WalkAnimation's last_pos delta, on the
        // actor's own clock (VATS-PLAY-005) as the walk animation system reads it.
        let dt = dt * crate::components::actor_time_scale(world, entity);
        let speed = xz_speed(walk_anim.last_pos, transform.translation, dt);

        // Check if sneaking
        let sneaking = sneaking_entities.contains(&entity);

        // Select gait
        if let Some((clip_handle, _speed_mult)) = locomotion_set.select_gait(speed, 0.0, sneaking)
            && walk_anim.walk_handle != clip_handle
        {
            changes.push((entity, clip_handle));
        }
    }
    changes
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{GaitClip, GaitType};
    use byroredux_core::ecs::Transform;
    use byroredux_core::math::Vec3;

    /// The system reads and then writes `WalkAnimation`; doing both under one
    /// guard panics in the lock tracker once an actor has a locomotion set.
    /// The gait bands are per second, so one 60 Hz step at running speed must
    /// pick the run clip although it covers only a few units (#8039).
    #[test]
    fn a_faster_actor_takes_the_run_clip() {
        let mut world = World::new();
        let actor = world.spawn();
        let clip = |handle, speed, gait_type| Some(GaitClip { handle, speed, gait_type });
        world.insert(
            actor,
            LocomotionSet {
                walk: clip(1, 100.0, GaitType::Walk),
                run: clip(2, 200.0, GaitType::Run),
                ..Default::default()
            },
        );
        let tick = 1.0 / 60.0;
        world.insert(actor, Transform::from_translation(Vec3::new(200.0 * tick, 0.0, 0.0)));
        world.insert(
            actor,
            WalkAnimation {
                walk_handle: 1,
                walking: false,
                last_pos: Vec3::ZERO,
                captured: None,
                transition_secs: 0.0,
            },
        );

        gait_selection_system(&world, tick);

        assert_eq!(world.get::<WalkAnimation>(actor).unwrap().walk_handle, 2);
    }
}
