//! Owner row 12 of the Memory Residency PRD's §3.1: textures uploaded only for
//! a role the shader never samples. **VRAM**, not RAM, so the report keeps it
//! out of the host sum.
//!
//! A role is dead when, for the entity that binds it:
//! - `lighting` or `wrinkle`: always. No shader samples them
//!   (`shaders/include/bindings.glsl`, #2712).
//! - `flow`: unless the entity is mesh water. `water.frag` samples the flow map
//!   that `attach_mesh_water` takes from this role; `triangle.frag` never does.
//! - `greyscale_lut`: unless the material sets `EFFECT_PALETTE_COLOR` or
//!   `EFFECT_PALETTE_ALPHA`, the gate on its only sample in `triangle.frag`.
//!
//! Not counted yet: Starfield's emissive map while its emissive settings are
//! parked (`asset_provider/material/merge.rs`). Whether the shader weights it
//! to zero depends on more than the parked fields, and that is not settled.

use std::collections::HashSet;

use byroredux_core::ecs::components::{Material, WaterPlane};
use byroredux_core::ecs::{TextureHandle, World};
use byroredux_renderer::VulkanContext;
use byroredux_renderer::vulkan::material::material_flag::{EFFECT_PALETTE_ALPHA, EFFECT_PALETTE_COLOR};

use crate::components::MaterialTextureHandles;

/// Whether `role` is sampled for an entity, by the rules of the module doc.
fn role_is_live(role: &str, mesh_water: bool, palette: bool) -> bool {
    match role {
        "lighting" | "wrinkle" => false,
        "flow" => mesh_water,
        "greyscale_lut" => palette,
        _ => true,
    }
}

/// Bytes of the textures every binding of which is a dead role. A texture
/// that any live role, or a plain `TextureHandle`, also binds is not counted.
/// Walks every material, so it is for a report, not a frame.
///
/// Holds one component lock at a time: frame systems take `Material` before
/// `MaterialTextureHandles`, and holding them in any fixed order here risks
/// closing a lock-order cycle with some system (the tracker panicked on the
/// reverse order).
pub(crate) fn dead_role_texture_bytes(world: &World, ctx: &VulkanContext) -> u64 {
    let palette: HashSet<_> = world.query::<Material>().map_or_else(HashSet::new, |q| {
        q.iter()
            .filter(|(_, m)| m.effect_shader_flags & (EFFECT_PALETTE_COLOR | EFFECT_PALETTE_ALPHA) != 0)
            .map(|(entity, _)| entity)
            .collect()
    });
    let water: HashSet<_> = world
        .query::<WaterPlane>()
        .map_or_else(HashSet::new, |q| q.iter().map(|(entity, _)| entity).collect());
    let mut live = HashSet::new();
    let mut dead = HashSet::new();
    {
        let Some(handles) = world.query::<MaterialTextureHandles>() else {
            return 0;
        };
        for (entity, set) in handles.iter() {
            let (mesh_water, palette) = (water.contains(&entity), palette.contains(&entity));
            for (role, &handle) in set.textures.roles() {
                if handle == 0 {
                    continue;
                }
                if role_is_live(role, mesh_water, palette) {
                    live.insert(handle);
                } else {
                    dead.insert(handle);
                }
            }
        }
    }
    if let Some(plain) = world.query::<TextureHandle>() {
        live.extend(plain.iter().map(|(_, handle)| handle.0));
    }
    dead.difference(&live)
        .map(|&handle| ctx.texture_registry.texture_bytes(handle))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::role_is_live;

    #[test]
    fn only_the_unsampled_roles_are_dead() {
        for role in ["lighting", "wrinkle"] {
            assert!(!role_is_live(role, true, true), "{role}");
        }
        assert!(!role_is_live("flow", false, true));
        assert!(role_is_live("flow", true, false));
        assert!(!role_is_live("greyscale_lut", true, false));
        assert!(role_is_live("greyscale_lut", false, true));
        for role in ["base_color", "normal", "emissive", "back_lighting", "decal0"] {
            assert!(role_is_live(role, false, false), "{role}");
        }
    }
}
