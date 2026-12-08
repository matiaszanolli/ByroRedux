//! Pre-physics schedule — stub for in-progress feature.
//!
//! This module was added as part of an in-progress movement/physics
//! integration that is not yet complete. The actual implementation
//! lives in a feature branch. This stub allows the main crate to
//! compile while the feature is being developed.
use byroredux_core::ecs::scheduler::Scheduler;

pub fn register_pre_physics_systems(scheduler: &mut Scheduler) {
    let _ = scheduler;
    // No-op stub — feature not yet implemented
}
