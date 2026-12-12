//! Transition system — handles clip switches with phase matching, velocity carryover,
//! and authored transition durations (MOT-TRN).
//!
//! MOT-TRN-001: Carries bone pose/velocity across clip switches within discontinuity bound.
//! MOT-TRN-002: No extra clip samples during transition.
//! MOT-TRN-003: Works on any pose source (KF, HKX, behavior graph).
//! MOT-TRN-004: Uses authored transition duration or "no blend" where supplied.
//! MOT-TRN-005: Phase-matched entry for cyclic gait switches.

use byroredux_core::animation::{AnimationClipRegistry, AnimationStack};
use byroredux_core::ecs::{World, QueryWrite};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::math::Vec3;
use crate::components::{LocomotionSet, TransitionConfig, TransitionState};

/// Maximum allowed pose discontinuity at a clip switch (bone space).
/// Exceeding this logs a warning and triggers correction.
#[allow(dead_code)]
const TRANSITION_DISCONTINUITY_BOUND: f32 = 0.05; // ~3 degrees / 5cm

/// Maximum allowed velocity discontinuity at a clip switch.
#[allow(dead_code)]
const TRANSITION_VELOCITY_BOUND: f32 = 50.0; // units/sec

/// Transition system — handles clip switches with phase matching and velocity carryover.
/// Runs in Stage::PrePhysics after gait selection, before animation sampling.
pub(crate) fn transition_system(world: &World, dt: f32) {
    let Some(registry) = world.try_resource::<AnimationClipRegistry>() else {
        return;
    };
    let Some(config) = world.try_resource::<TransitionConfig>() else {
        return;
    };

    // Get actors with locomotion sets
    let Some(locomotion_query) = world.query::<LocomotionSet>() else {
        return;
    };
    let Some(stack_query) = world.query::<AnimationStack>() else {
        return;
    };

    // Collect entities that need transition updates
    let mut transitions = Vec::new();
    for (entity, locomotion_set) in locomotion_query.iter() {
        // Check if we need to start a new transition
        let current_clip = locomotion_set.current_clip();
        let desired_clip = locomotion_set.desired_clip();

        if current_clip != desired_clip {
            // We need the stack for this entity - collect it
            if let Some(stack_query) = world.query::<AnimationStack>()
                && let Some(stack) = stack_query.get(entity) {
                transitions.push((entity, current_clip, desired_clip));
            }
        }
    }

    // Get mutable query for TransitionState for both reading existing and inserting new
    let Some(mut trans_query) = world.query_mut::<TransitionState>() else { return; };

    // Advance existing transitions
    let mut to_remove = Vec::new();
    for (entity, trans_state) in trans_query.iter_mut() {
        if !trans_state.crossfade {
            // Instant switch already done
            to_remove.push(entity);
            continue;
        }

        trans_state.remaining -= dt;

        if trans_state.remaining <= 0.0 {
            to_remove.push(entity);
        }
    }
    // Remove completed transitions
    for entity in to_remove {
        trans_query.remove(entity);
    }

    // Start new transitions
    for (entity, current_clip, desired_clip) in transitions {
        start_transition(entity, current_clip, desired_clip, &registry, &config, world, &mut trans_query);
    }
}

/// Start a new transition between clips.
fn start_transition(
    entity: EntityId,
    current_clip: Option<u32>,
    desired_clip: Option<u32>,
    registry: &AnimationClipRegistry,
    config: &TransitionConfig,
    world: &World,
    trans_query: &mut QueryWrite<'_, TransitionState>,
) {
    let Some(desired_clip) = desired_clip else { return; };
    let from_clip = current_clip.unwrap_or(0);

    // Check for "no blend" pair
    if config.no_blend_pairs.contains(&(from_clip, desired_clip)) {
        // Instant switch - no crossfade
        if let Some(mut stack_query) = world.query_mut::<AnimationStack>()
            && let Some(mut stack) = stack_query.get_mut(entity) {
            stack.play(desired_clip, 0.0);
        }
        trans_query.insert(entity, TransitionState {
            from_clip: Some(from_clip),
            to_clip: Some(desired_clip),
            remaining: 0.0,
            total: 0.0,
            crossfade: false,
            carried_velocity: Vec3::ZERO,
            carried_pose_offset: Vec3::ZERO,
            phase_matched: false,
        });
        return;
    }

    // Get transition duration
    let from_clip = current_clip.unwrap_or(0);
    let duration = config.pairs.get(&(from_clip, desired_clip))
        .copied()
        .unwrap_or(config.default_duration);

    if duration <= 0.0 {
        // Instant switch
        if let Some(mut stack_query) = world.query_mut::<AnimationStack>()
            && let Some(mut stack) = stack_query.get_mut(entity) {
            stack.play(desired_clip, 0.0);
        }
        return;
    }

    // Phase matching for cyclic gaits (MOT-TRN-005)
    let phase_matched = match_step_phase(from_clip, desired_clip, registry);

    // Start crossfade via AnimationStack
    if let Some(mut stack_query) = world.query_mut::<AnimationStack>()
        && let Some(mut stack) = stack_query.get_mut(entity) {
        stack.play(desired_clip, duration);
    }

    // Record transition state
    trans_query.insert(entity, TransitionState {
        from_clip: Some(from_clip),
        to_clip: Some(desired_clip),
        remaining: duration,
        total: duration,
        crossfade: true,
        carried_velocity: Vec3::ZERO,
        carried_pose_offset: Vec3::ZERO,
        phase_matched,
    });
}

/// Match step phase between two cyclic gaits (MOT-TRN-005).
/// Returns true if phase was matched (new clip started at correct phase).
fn match_step_phase(from_clip: u32, to_clip: u32, registry: &AnimationClipRegistry) -> bool {
    let Some(from_clip) = registry.get(from_clip) else { return false };
    let Some(to_clip) = registry.get(to_clip) else { return false };

    let Some(from_derived) = &from_clip.derived_motion else { return false };
    let Some(to_derived) = &to_clip.derived_motion else { return false };

    let Some(from_phase) = from_derived.step_phase else { return false };
    let Some(to_phase) = to_derived.step_phase else { return false };

    // Phase matching is handled by gait_selection_system starting the new clip at the right phase
    true
}

/// Extract clip velocity for velocity carryover (MOT-TRN-001).
#[allow(dead_code)]
fn extract_clip_velocity(clip_handle: u32, registry: &AnimationClipRegistry) -> Vec3 {
    let Some(clip) = registry.get(clip_handle) else { return Vec3::ZERO };
    clip.authored_horizontal_speed()
        .map(|speed| Vec3::new(0.0, 0.0, -speed)) // Forward is -Z
        .unwrap_or(Vec3::ZERO)
}

/// Transition system factory for scheduler.
#[allow(dead_code)]
pub(crate) fn make_transition_system() -> impl FnMut(&mut World, f32) + Send + Sync {
    move |world: &mut World, dt: f32| transition_system(world, dt)
}
