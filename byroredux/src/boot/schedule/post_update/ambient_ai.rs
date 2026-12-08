//! The ambient AI motion systems behind the single BYRO_NO_AI_LOCOMOTION kill switch.
//!
//! Split out of `post_update.rs` (#6704); the rows, their order and their comments are unchanged.

use byroredux_core::ecs::{Scheduler, Stage};

/// The ambient AI motion systems behind the single BYRO_NO_AI_LOCOMOTION kill switch.
/// NOTE: Locomotion systems (wander, travel, follow, escort, guard, flee, find, patrol, eat_sleep)
/// and walk animation / graph locomotion have been moved to Stage::PrePhysics so they run
/// AFTER animation sampling (Update) and transform propagation (PostUpdate), ensuring bone
/// colliders are at layer-2 pose for movement (MOT-SIM-007).
pub(super) fn register_ambient_ai_systems(scheduler: &mut Scheduler) {
    let locomotion_enabled = super::ai_locomotion_enabled();
    if locomotion_enabled {
        // M42.1 — sandbox seat-snap. The seat placement + clip-swap
        // pipeline is fully verified (live bone inspection: actors land on
        // the correct furniture marker and the sit clip *is* applied —
        // L-thigh matches the authored folded pose). M42.1 fixed the
        // earlier float bug (the generic `dynamicidle_*` sit loops carry
        // no pelvis/root channel) by holding the FNV/FO3 sit-**enter**
        // transition clip's final frame instead, which does lower
        // `Bip01`/`NonAccum` onto the seat; see `systems::sandbox` module
        // docs for the full mechanism. The rest of the M42 foundation
        // (Sandbox package tagging, `Furniture` markers, `Seated`,
        // resources) runs regardless.
        scheduler.add_exclusive(
            Stage::PostUpdate,
            crate::systems::make_sandbox_seat_system(),
        );
        // NOTE: Locomotion procedure systems (wander, travel, follow, escort, guard,
        // flee, find, patrol, eat_sleep) and walk animation / graph locomotion
        // are now registered in Stage::PrePhysics (see pre_physics.rs).
    }
}