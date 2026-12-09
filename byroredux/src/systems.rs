//! ECS systems for the application — organised by subsystem.
//!
//! Each submodule owns one system (plus any pure helpers + regression
//! tests that pin that system's contract). Items are re-exported here
//! so call sites in `main.rs` can keep importing
//! `crate::systems::{name}` without caring which file a given system
//! lives in.

mod animation;
mod audio;
mod billboard;
mod bounds;
mod camera;
mod character;
pub(crate) mod dialogue_face;
pub(crate) mod dialogue_voice;
pub(crate) mod projectiles;
pub(crate) mod scripted_sound;
pub(crate) mod trap_hits;
pub(crate) mod script_queries;
pub(crate) mod knockdown;
pub(crate) mod flee;
pub(crate) mod script_requests;
pub(crate) mod archetype_idle;
pub(crate) mod door;
pub(crate) mod eat_sleep;
mod cinematic;
#[cfg(test)]
mod request_drain_tests;
pub(crate) mod magic_shader;
pub(crate) mod head_look;
pub(crate) mod revive;
pub(crate) mod combat_ai;
pub(crate) mod stance;
pub(crate) mod vats;
pub(crate) mod vats_anim;
pub(crate) mod vats_camera;
pub(crate) mod vats_view;
mod debug;
mod loading_model;
mod escort;
pub(crate) mod dead_body;
pub(crate) mod faction_hostility;
pub(crate) mod attraction;
pub(crate) mod iron_sights;
pub(crate) mod mines;
pub(crate) mod pass_clock;
mod flee_package;
mod find_package;
mod follow;
mod use_weapon_package;
mod guard;
mod light_anim;
pub(crate) mod locomotion;
mod metrics;
mod astar;
pub(crate) mod navmesh_path;
pub(crate) mod pathgrid_path;
pub(crate) mod npc_dialogue;
mod particle;
mod patrol;
pub(crate) mod restoration;
pub(crate) mod sandbox;
// #5367 Phase F — force-greet (Dialogue AI package procedure).
pub(crate) mod forcegreet;
// #5366 — Story Manager event producers (CLOC via the cell-loader
// location contexts; KILL lives at the combat death site).
pub(crate) mod random_conversation;
pub(crate) mod story_events;
mod travel;
mod gait;
mod graph_locomotion;
mod transition;
mod walk_anim;
mod combat_anim;
mod wander;
mod water;
// `pub(crate)` so the EXAL bootstrap (`scene::world_setup`) can seed the
// initial sun direction from the same `compute_sun_arc` model the per-frame
// system runs (EXAL step 4).
pub(crate) mod weather;

pub(crate) use animation::*;
pub(crate) use audio::*;
pub(crate) use billboard::*;
pub(crate) use bounds::*;
pub(crate) use camera::*;
pub(crate) use character::*;
pub(crate) use cinematic::*;
pub(crate) use combat_ai::*;
pub(crate) use debug::*;
pub(crate) use loading_model::loading_model_turntable_system;
pub(crate) use escort::*;
pub(crate) use faction_hostility::*;
pub(crate) use flee_package::*;
pub(crate) use find_package::*;
pub(crate) use follow::*;
pub(crate) use use_weapon_package::*;
pub(crate) use guard::*;
pub(crate) use light_anim::*;
pub(crate) use locomotion::*;
pub(crate) use metrics::*;
pub(crate) use particle::*;
pub(crate) use pass_clock::PassClock;
pub(crate) use patrol::*;
pub(crate) use eat_sleep::make_eat_sleep_system;
pub(crate) use sandbox::*;
pub(crate) use travel::*;
pub(crate) use gait::{gait_selection_system, resolve_locomotion_set};
pub(crate) use graph_locomotion::*;
pub(crate) use transition::*;
pub(crate) use walk_anim::*;
pub(crate) use combat_anim::*;
pub(crate) use wander::*;
pub(crate) use water::*;
pub(crate) use weather::*;

/// Drain this frame's one-shot `T` requests (#6150): every `(entity, request)` the storage holds, removed
/// from it, one read lock and one write lock. The request-driven systems (`ForceFlee`, `PushActorAway`,
/// `Resurrect`, `UseWeapon`, `ResetInventory`, `PickIdle`, `SetMotionType`, `ApplyHavokImpulse`) open
/// with it; empty when nothing was asked or the storage is not registered.
pub(crate) fn take_requests<T>(world: &byroredux_core::ecs::World) -> Vec<(byroredux_core::ecs::EntityId, T)>
where
    T: byroredux_core::ecs::storage::Component + Copy,
{
    let asked: Vec<_> = match world.query::<T>() {
        Some(requests) if !requests.is_empty() => requests.iter().map(|(entity, request)| (entity, *request)).collect(),
        _ => return Vec::new(),
    };
    if let Some(mut requests) = world.query_mut::<T>() {
        for (entity, _) in &asked {
            requests.remove(*entity);
        }
    }
    asked
}
