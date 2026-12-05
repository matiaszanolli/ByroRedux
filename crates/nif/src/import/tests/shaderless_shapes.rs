//! #7743 — a Fallout 3 / New Vegas shape with no shader property and no
//! `NiTexturingProperty` is a helper solid and is not imported.

use super::super::*;
use crate::blocks::base::{BSShaderPropertyData, NiObjectNETData};
use crate::blocks::properties::{NiMaterialProperty, NiTexturingProperty};
use crate::blocks::shader::BSShaderPPLightingProperty;
use crate::blocks::NiObject;
use crate::types::{BlockRef, NiColor};
use crate::version::bsver;
use byroredux_core::string::StringPool;

use super::{
    identity_transform, make_ni_node, make_ni_tri_shape, make_tri_shape_data, scene_from_blocks,
};

fn net() -> NiObjectNETData {
    NiObjectNETData {
        name: None,
        extra_data_refs: Vec::new(),
        controller_ref: BlockRef::NULL,
    }
}

/// The one property the vanilla helper solids carry, when they carry any.
fn material() -> Box<dyn NiObject> {
    let white = NiColor {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };
    Box::new(NiMaterialProperty {
        net: net(),
        ambient: white,
        diffuse: white,
        specular: NiColor::default(),
        emissive: NiColor::default(),
        shininess: 10.0,
        alpha: 1.0,
        emissive_mult: 1.0,
    })
}

fn shader() -> Box<dyn NiObject> {
    Box::new(BSShaderPPLightingProperty {
        net: net(),
        shader: BSShaderPropertyData {
            shade_flags: 0,
            shader_type: 1,
            shader_flags_1: 0,
            shader_flags_2: 0,
            env_map_scale: 0.0,
        },
        texture_clamp_mode: 3,
        texture_set_ref: BlockRef::NULL,
        refraction_strength: 0.0,
        refraction_fire_period: 0,
        parallax_max_passes: 4.0,
        parallax_scale: 0.04,
        emissive_color: [0.0, 0.0, 0.0, 1.0],
    })
}

fn texturing() -> Box<dyn NiObject> {
    Box::new(NiTexturingProperty {
        net: net(),
        flags: 0,
        apply_mode: 2,
        texture_count: 0,
        base_texture: None,
        dark_texture: None,
        detail_texture: None,
        gloss_texture: None,
        glow_texture: None,
        bump_texture: None,
        normal_texture: None,
        parallax_texture: None,
        parallax_offset: 0.0,
        decal_textures: Vec::new(),
    })
}

/// Imported mesh count for one shape under a root node, with `property`
/// (block 3) attached either to the shape or to the root.
fn meshes_for(game: u32, property: Box<dyn NiObject>, on_node: bool) -> [usize; 2] {
    let mut root = make_ni_node(identity_transform(), vec![BlockRef(1)]);
    let mut own = vec![BlockRef(3)];
    if on_node {
        root.av.properties = std::mem::take(&mut own);
    }
    let shape = make_ni_tri_shape("TTail1:0", identity_transform(), 2, own);
    let mut scene = scene_from_blocks(vec![
        Box::new(root),
        Box::new(shape),
        Box::new(make_tri_shape_data()),
        property,
    ]);
    scene.bsver = game;
    // Both walkers: the flat one and the hierarchical one.
    [
        import_nif(&scene, &mut StringPool::new()).len(),
        import_nif_scene(&scene, &mut StringPool::new()).meshes.len(),
    ]
}

#[test]
fn a_fallout_shape_with_only_a_material_is_not_imported() {
    assert_eq!(meshes_for(bsver::FO3_FNV, material(), false), [0, 0]);
}

#[test]
fn a_shader_or_texturing_property_keeps_the_shape_even_when_inherited() {
    for on_node in [false, true] {
        assert_eq!(meshes_for(bsver::FO3_FNV, shader(), on_node), [1, 1]);
        assert_eq!(meshes_for(bsver::FO3_FNV, texturing(), on_node), [1, 1]);
    }
}

#[test]
fn other_games_still_import_a_shape_with_only_a_material() {
    for game in [0, bsver::OBLIVION, bsver::SKYRIM_LE] {
        assert_eq!(meshes_for(game, material(), false), [1, 1], "bsver {game}");
    }
}
