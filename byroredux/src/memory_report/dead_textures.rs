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
//! - `environment`: when the material's environment strength is zero. Both
//!   reads of the cube in `triangle.frag` outside the eye branch feed
//!   `envColor`, which is weighted by `environmentStrength`: the
//!   `multiLayerEnvmapStrength` that carries `env_map_scale` for every kind but
//!   MultiLayerParallax. An authored cube with `env_map_scale <= 0` (FO4's
//!   BGSM with `environment_mapping` off) is therefore weighted to zero.
//!   MultiLayerParallax (its strength comes from the shader-type fields) and
//!   EyeEnvmap (its own `eyeCubemapScale` branch) always count as sampled.
//!
//! The same rule splits `tex.missing`: an unresolved texture in a dead role is
//! listed apart from the missing count, since nothing would draw it.
//!
//! Not counted yet: Starfield's emissive map while its emissive settings are
//! parked (`asset_provider/material/merge.rs`). Whether the shader weights it
//! to zero depends on more than the parked fields, and that is not settled.

use std::collections::{HashMap, HashSet};

use byroredux_core::ecs::components::{Material, WaterPlane};
use byroredux_core::ecs::{TextureHandle, World};
use byroredux_renderer::VulkanContext;
use byroredux_renderer::vulkan::material::material_flag::{EFFECT_PALETTE_ALPHA, EFFECT_PALETTE_COLOR};
use byroredux_renderer::{MATERIAL_KIND_EYE_ENVMAP, MATERIAL_KIND_MULTI_LAYER_PARALLAX};

use crate::components::MaterialTextureHandles;

/// The per-entity facts the rules of the module doc read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RoleGates {
    /// The entity is mesh water, so `water.frag` samples its flow map.
    pub(crate) mesh_water: bool,
    /// The material sets a palette flag, so the greyscale lookup is sampled.
    pub(crate) palette: bool,
    /// The material weights its environment cube to zero.
    pub(crate) environment_off: bool,
}

impl RoleGates {
    /// The gates of an entity with `material` (none: every material-dependent
    /// role counts as sampled, so nothing is called dead without evidence).
    pub(crate) fn of(material: Option<&Material>, mesh_water: bool) -> Self {
        Self {
            mesh_water,
            palette: material
                .is_some_and(|m| m.effect_shader_flags & (EFFECT_PALETTE_COLOR | EFFECT_PALETTE_ALPHA) != 0),
            environment_off: material.is_some_and(|m| {
                m.material_kind != MATERIAL_KIND_MULTI_LAYER_PARALLAX
                    && m.material_kind != MATERIAL_KIND_EYE_ENVMAP
                    && m.env_map_scale <= 0.0
            }),
        }
    }
}

/// Whether `role` is sampled for an entity, by the rules of the module doc.
pub(crate) fn role_is_sampled(role: &str, gates: RoleGates) -> bool {
    match role {
        "lighting" | "wrinkle" => false,
        "flow" => gates.mesh_water,
        "greyscale_lut" => gates.palette,
        "environment" => !gates.environment_off,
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
    let water: HashSet<_> = world
        .query::<WaterPlane>()
        .map_or_else(HashSet::new, |q| q.iter().map(|(entity, _)| entity).collect());
    let gates: HashMap<_, _> = world.query::<Material>().map_or_else(HashMap::new, |q| {
        q.iter()
            .map(|(entity, m)| (entity, RoleGates::of(Some(m), water.contains(&entity))))
            .collect()
    });
    let mut live = HashSet::new();
    let mut dead = HashSet::new();
    {
        let Some(handles) = world.query::<MaterialTextureHandles>() else {
            return 0;
        };
        for (entity, set) in handles.iter() {
            let gates = gates
                .get(&entity)
                .copied()
                .unwrap_or_else(|| RoleGates::of(None, water.contains(&entity)));
            for (role, &handle) in set.textures.roles() {
                if handle == 0 {
                    continue;
                }
                if role_is_sampled(role, gates) {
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
    use super::{role_is_sampled, RoleGates};
    use byroredux_core::ecs::components::Material;
    use byroredux_renderer::{MATERIAL_KIND_ENVMAP, MATERIAL_KIND_EYE_ENVMAP, MATERIAL_KIND_MULTI_LAYER_PARALLAX};

    const ALL: RoleGates = RoleGates { mesh_water: true, palette: true, environment_off: false };
    const NONE: RoleGates = RoleGates { mesh_water: false, palette: false, environment_off: true };

    #[test]
    fn only_the_unsampled_roles_are_dead() {
        for role in ["lighting", "wrinkle"] {
            assert!(!role_is_sampled(role, ALL), "{role}");
        }
        assert!(!role_is_sampled("flow", RoleGates { mesh_water: false, ..ALL }));
        assert!(role_is_sampled("flow", RoleGates { mesh_water: true, ..NONE }));
        assert!(!role_is_sampled("greyscale_lut", RoleGates { palette: false, ..ALL }));
        assert!(role_is_sampled("greyscale_lut", RoleGates { palette: true, ..NONE }));
        assert!(!role_is_sampled("environment", RoleGates { environment_off: true, ..ALL }));
        assert!(role_is_sampled("environment", RoleGates { environment_off: false, ..NONE }));
        for role in ["base_color", "normal", "emissive", "environment_mask", "back_lighting", "decal0"] {
            assert!(role_is_sampled(role, NONE), "{role}");
        }
    }

    fn material(kind: u32, env_map_scale: f32) -> Material {
        Material { material_kind: kind, env_map_scale, ..Material::default() }
    }

    /// The environment cube is dead only where the shader weights it by the
    /// material's `env_map_scale` and that scale is zero. MultiLayerParallax
    /// and EyeEnvmap take their strength elsewhere, so they stay sampled.
    #[test]
    fn a_zero_environment_scale_turns_the_cube_off_except_for_its_own_strength_kinds() {
        assert!(RoleGates::of(Some(&material(0, 0.0)), false).environment_off);
        assert!(RoleGates::of(Some(&material(MATERIAL_KIND_ENVMAP, 0.0)), false).environment_off);
        assert!(!RoleGates::of(Some(&material(MATERIAL_KIND_ENVMAP, 0.4)), false).environment_off);
        for kind in [MATERIAL_KIND_MULTI_LAYER_PARALLAX, MATERIAL_KIND_EYE_ENVMAP] {
            assert!(!RoleGates::of(Some(&material(kind, 0.0)), false).environment_off, "{kind}");
        }
        assert_eq!(
            RoleGates::of(None, false),
            RoleGates { mesh_water: false, palette: false, environment_off: false },
            "no material is no evidence: nothing is called dead"
        );
    }
}
