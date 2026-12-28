//! M57 hair edges (HAIR-EDGE-001…007): a hair-class entity draws as a solid,
//! depth-writing core and a blended fringe
//! (`docs/engine/hair-shading.md` § Edges).

use byroredux_core::ecs::components::Material;
use byroredux_renderer::vulkan::context::{DrawCommand, HairPass};
use byroredux_renderer::vulkan::material::material_flag;
use byroredux_renderer::MaterialTable;

/// Gamebryo `AlphaFunction` values of an alpha-over blend.
const SRC_ALPHA: u8 = 6;
const INV_SRC_ALPHA: u8 = 7;
/// Gamebryo `TestFunction` values.
const TEST_LESS: u32 = 1;
const TEST_LEQUAL: u8 = 3;
const TEST_GEQUAL: u32 = 6;

/// Intern `cmd`'s material. A hair-class draw is split first: `cmd` becomes its
/// core, and its fringe is interned and pushed to `draws`.
pub(super) fn intern_and_split(
    cmd: &mut DrawCommand,
    material: Option<&Material>,
    table: &mut MaterialTable,
    draws: &mut Vec<DrawCommand>,
) {
    if let Some(mut fringe) = split_hair_draw(cmd, material) {
        fringe.material_id = table.intern(fringe.to_gpu_material());
        draws.push(fringe);
    }
    cmd.material_id = table.intern(cmd.to_gpu_material());
}

/// Turn a hair-class draw into its core, and return the fringe to draw beside
/// it. Leaves `cmd` alone, and returns `None`, for a draw that is not hair or
/// that fades (material alpha below 1, HAIR-EDGE-007). An off-screen draw has
/// no fringe: the fringe is raster-only.
fn split_hair_draw(
    cmd: &mut DrawCommand,
    material: Option<&Material>,
) -> Option<DrawCommand> {
    let material = material?;
    if !material.hair.is_fibre() || cmd.material_alpha < 1.0 {
        return None;
    }
    let threshold = material.hair_core_threshold();
    if !threshold.authored {
        // Without it the shader could not tell this threshold from an
        // authored test, and would read an alpha-less BC1 diffuse's
        // punch-through as coverage.
        cmd.effect_shader_flags |= material_flag::HAIR_ENGINE_CORE;
    }
    cmd.alpha_threshold = threshold.value;

    let mut fringe = cmd.in_raster.then(|| cmd.clone());

    cmd.hair_pass = HairPass::Core;
    cmd.alpha_blend = false;
    cmd.alpha_test_func = TEST_GEQUAL;
    cmd.z_test = true;
    cmd.z_write = true;
    cmd.z_function = TEST_LEQUAL;

    if let Some(fringe) = fringe.as_mut() {
        fringe.hair_pass = HairPass::Fringe;
        fringe.alpha_blend = true;
        fringe.src_blend = SRC_ALPHA;
        fringe.dst_blend = INV_SRC_ALPHA;
        fringe.alpha_test_func = TEST_LESS;
        fringe.z_test = true;
        fringe.z_write = false;
        fringe.z_function = TEST_LEQUAL;
        // A second copy in the TLAS would attenuate shadow rays twice.
        fringe.in_tlas = false;
    }
    fringe
}

#[cfg(test)]
mod tests {
    use super::super::draw_sort_key_tests::cmd;
    use super::*;
    use byroredux_core::ecs::components::hair::{HairClass, HairSignal};

    fn hair() -> Material {
        Material {
            hair: HairClass::Fibre(HairSignal::HairTintShader),
            ..Material::default()
        }
    }

    fn blended_draw() -> DrawCommand {
        let mut draw = cmd(true, false, false);
        draw.in_raster = true;
        draw.in_tlas = true;
        draw.material_alpha = 1.0;
        draw.alpha_threshold = 0.0;
        draw
    }

    #[test]
    fn hair_edge_core_is_solid_and_fringe_is_blended_without_depth() {
        let mut core = blended_draw();
        let fringe = split_hair_draw(&mut core, Some(&hair())).expect("fringe");

        assert_eq!(core.hair_pass, HairPass::Core);
        assert!(!core.alpha_blend && core.z_test && core.z_write && core.in_tlas);
        assert_eq!(core.alpha_test_func, TEST_GEQUAL);

        assert_eq!(fringe.hair_pass, HairPass::Fringe);
        assert!(fringe.alpha_blend && fringe.z_test && !fringe.z_write && !fringe.in_tlas);
        assert_eq!((fringe.src_blend, fringe.dst_blend), (SRC_ALPHA, INV_SRC_ALPHA));
        assert_eq!(fringe.alpha_test_func, TEST_LESS);

        // One threshold: every texel belongs to exactly one of the two.
        assert_eq!(core.alpha_threshold, fringe.alpha_threshold);
    }

    #[test]
    fn hair_edge_marks_only_an_engine_threshold() {
        let mut core = blended_draw();
        split_hair_draw(&mut core, Some(&hair()));
        assert_eq!(core.alpha_threshold, 217.0 / 255.0);
        assert_ne!(core.effect_shader_flags & material_flag::HAIR_ENGINE_CORE, 0);

        let authored = Material {
            alpha_test: true,
            alpha_threshold: 0.5,
            ..hair()
        };
        let mut core = blended_draw();
        split_hair_draw(&mut core, Some(&authored));
        assert_eq!(core.alpha_threshold, 0.5);
        assert_eq!(core.effect_shader_flags & material_flag::HAIR_ENGINE_CORE, 0);
    }

    #[test]
    fn hair_edge_leaves_faded_and_non_hair_draws_alone() {
        let mut faded = blended_draw();
        faded.material_alpha = 0.5;
        assert!(split_hair_draw(&mut faded, Some(&hair())).is_none());
        assert!(faded.alpha_blend && faded.hair_pass == HairPass::None);

        let mut surface = blended_draw();
        assert!(split_hair_draw(&mut surface, Some(&Material::default())).is_none());
        assert!(surface.alpha_blend && surface.hair_pass == HairPass::None);
    }

    #[test]
    fn hair_edge_off_screen_draw_keeps_its_core_and_has_no_fringe() {
        let mut core = blended_draw();
        core.in_raster = false;
        assert!(split_hair_draw(&mut core, Some(&hair())).is_none());
        assert_eq!(core.hair_pass, HairPass::Core);
    }
}
