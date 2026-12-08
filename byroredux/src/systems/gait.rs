//! Gait animation system — stub for in-progress feature.
//!
//! This module was added as part of an in-progress movement/animation
//! integration that is not yet complete. The actual implementation
//! lives in a feature branch. This stub allows the main crate to
//! compile while the feature is being developed.
use byroredux_core::ecs::World;

pub fn gait_selection_system(world: &World, dt: f32) {
    let _ = (world, dt);
    // No-op stub — feature not yet implemented
}

pub fn resolve_locomotion_set(world: &World) {
    let _ = world;
    // No-op stub — feature not yet implemented
}
