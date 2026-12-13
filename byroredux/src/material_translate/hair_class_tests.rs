//! M57 classification (PRD `hair-shading` §5.1, A1, #7775). One test per
//! signal and per rule that overrules one.

use super::*;
use byroredux_core::ecs::components::hair::{HairClass, HairSignal, HairWithheld};
use byroredux_nif::import::{ImportedMaterial, MaterialTextureSet, TextureSlotLayout, bs_lighting};

fn classed(source: &ImportedMaterial, base_color: &str) -> HairClass {
    let textures = MaterialTextureSet {
        base_color: Some(base_color.to_string()),
        ..MaterialTextureSet::default()
    };
    let paths = ResolvedPaths {
        textures,
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    translate_material(source, None, paths, 0).hair
}

fn hair_tint(layout: TextureSlotLayout) -> ImportedMaterial {
    ImportedMaterial {
        shader_type: bs_lighting::HAIR_TINT,
        material_kind: bs_lighting::HAIR_TINT,
        texture_slot_layout: layout,
        ..ImportedMaterial::default()
    }
}

const HAIR: &str = "textures\\actors\\character\\hair\\hairlong.dds";
const CUIRASS: &str = "textures\\dlc01\\Armor\\falmer\\falmerheavycuirass.dds";
const TINT: HairClass = HairClass::Fibre(HairSignal::HairTintShader);

#[test]
fn skyrim_hair_tint_sets_hair_class() {
    assert_eq!(classed(&hair_tint(TextureSlotLayout::Skyrim), HAIR), TINT);
    assert_eq!(classed(&hair_tint(TextureSlotLayout::Fallout4), HAIR), TINT);
    // Out of scope, or classed by its material database later.
    for layout in [TextureSlotLayout::Fallout76, TextureSlotLayout::Starfield] {
        assert_eq!(classed(&hair_tint(layout), HAIR), HairClass::Surface);
    }
}

#[test]
fn fo3nv_hair_bit_sets_hair_class() {
    let source = ImportedMaterial {
        fallout_hair: true,
        ..ImportedMaterial::default()
    };
    assert_eq!(
        classed(&source, "textures\\characters\\hair\\hairbase.dds"),
        HairClass::Fibre(HairSignal::FalloutHairFlag)
    );
}

/// HAIR-CLS-006 — what a path says never sets the class.
#[test]
fn hair_keyword_path_without_signal_has_no_hair_class() {
    assert_eq!(classed(&ImportedMaterial::default(), HAIR), HairClass::Surface);
}

/// HAIR-CLS-016 — the folder rule withholds, on Skyrim only, and only for
/// a folder, not a file name.
#[test]
fn skyrim_hair_tint_on_armor_texture_has_no_hair_class() {
    let skyrim = hair_tint(TextureSlotLayout::Skyrim);
    assert_eq!(
        classed(&skyrim, CUIRASS),
        HairClass::Withheld(HairSignal::HairTintShader, HairWithheld::ArmorTexture)
    );
    assert_eq!(classed(&skyrim, "textures/hair/armor.dds"), TINT);
    assert_eq!(classed(&skyrim, "textures\\armory\\wig.dds"), TINT);
    assert_eq!(classed(&hair_tint(TextureSlotLayout::Fallout4), CUIRASS), TINT);
}

/// HAIR-CLS-011 — a material file with `bHair` off overrules the shader
/// type; with it on, or with no file read, the shader type stands.
#[test]
fn fo4_material_file_overrules_shader_type() {
    let mut source = hair_tint(TextureSlotLayout::Fallout4);
    source.material_file_hair = Some(false);
    assert_eq!(
        classed(&source, HAIR),
        HairClass::Withheld(HairSignal::HairTintShader, HairWithheld::MaterialFileHairOff)
    );
    source.material_file_hair = Some(true);
    assert_eq!(classed(&source, HAIR), TINT);
}
