use super::constants::material_optical_scalar;
use super::msn_z_source::msn_has_authored_z;
use super::normal_alpha_spec::{normal_alpha_spec_applies, normal_alpha_spec_roughness};
use super::water::{
    water_kind_from_mesh_geometry, water_kind_from_mesh_name, water_material_from_mesh,
    water_volume_from_mesh, water_volume_from_phantom,
};
use super::*;
use crate::components::{AlphaBlend, IsDecalMesh, NoSorter, TwoSided};
use byroredux_core::ecs::World;
use byroredux_core::ecs::components::material::Material;
use byroredux_core::ecs::components::water::{
    WaterFlow, WaterKind, WaterMaterial, WaterPlane, WaterVolume,
};
use byroredux_core::math::{Quat, Vec3};
use byroredux_nif::import::{ImportedMaterial, MaterialTextureSet};

/// #3613 / REN-2026-08-30-D17-03 — the rationale beside `anisotropic:
/// 0.0` used to be filed under "no source-format equivalent (no
/// BGSM/BGEM/inline-NIF field maps to them)". Half of that is wrong: the
/// enable bit exists in both families. Pin the corrected claim against the
/// code it describes, so the comment cannot drift back to denying source
/// data that demonstrably parses one crate away — a reader acting on the
/// old wording would conclude there is nothing to read and stop looking,
/// when only the strength scalar is actually missing.
#[test]
fn anisotropic_rationale_matches_what_the_source_formats_carry() {
    let src = include_str!("core.rs");
    let prod = byroredux_core::source_scan::production_text_or_whole(src);

    // The claim: an enable bit exists, a strength scalar does not.
    assert!(
        prod.contains("aniso_lighting"),
        "the `anisotropic: 0.0` rationale must name `BgsmFile::aniso_lighting`, the \
         parsed enable bit the old wording denied existed (#3613)"
    );
    assert!(
        prod.contains("ANISOTROPIC_LIGHTING"),
        "the rationale must name the SLSF2 enable bits Skyrim and FO4 both define \
         (#3613)"
    );

    // …and the code that backs it must still be there.
    assert!(
        include_str!("../../../crates/bgsm/src/bgsm.rs").contains("pub aniso_lighting: bool"),
        "BgsmFile lost `aniso_lighting` — the #3613 rationale in material_translate/core.rs \
         now overstates what BGSM carries"
    );
    let flags = include_str!("../../../crates/nif/src/shader_flags.rs");
    for family in ["skyrim_slsf2", "fo4_slsf2"] {
        assert!(
            flags.contains(&format!("pub mod {family}")),
            "{family} must still exist for the #3613 rationale to hold"
        );
    }
    // The FO3/FNV collision is why an ungated read is unsafe; that warning
    // is only worth keeping while the bits really do alias.
    assert_eq!(
        byroredux_nif::shader_flags::fo3nv_f2::ALPHA_DECAL,
        byroredux_nif::shader_flags::skyrim_slsf2::ANISOTROPIC_LIGHTING,
        "the #3613 note warns that reading the anisotropy bit ungated would turn \
         every FO3/FNV decal anisotropic — that warning assumes this collision"
    );
}

/// Regression for #2490 (NIFAL-D6-04) — the blend/decal/facing marker
/// derivation lived copy-pasted at both spawn sites, so a rule added to
/// one silently rendered the same NIF differently depending on whether
/// it was loaded loose or placed by a REFR. These pin the consolidated
/// helper's behaviour; the source-scan test below pins the single
/// boundary itself.
fn markers_for(raw: &ImportedMaterial) -> (Option<(u8, u8)>, bool, bool) {
    let mut world = World::new();
    let entity = world.spawn();
    attach_blend_and_facing_markers(&mut world, entity, raw, 3, 9);
    let blend = world
        .get::<AlphaBlend>(entity)
        .map(|b| (b.src_blend, b.dst_blend));
    let is_decal = world.get::<IsDecalMesh>(entity).is_some();
    let two_sided = world.get::<TwoSided>(entity).is_some();
    (blend, is_decal, two_sided)
}

#[test]
fn authored_blend_keeps_the_canonical_factors() {
    let raw = ImportedMaterial {
        has_alpha: true,
        ..Default::default()
    };
    assert_eq!(markers_for(&raw).0, Some((3, 9)));
}

#[test]
fn low_threshold_alpha_tested_decal_gets_implicit_alpha_over() {
    let raw = ImportedMaterial {
        is_decal: true,
        has_alpha: false,
        alpha_test: true,
        alpha_threshold: 0.1,
        ..Default::default()
    };
    let (blend, is_decal, _) = markers_for(&raw);
    assert_eq!(blend, Some((6, 7)), "implicit decal blend is alpha-over");
    assert!(is_decal);
}

#[test]
fn high_threshold_cutout_decal_stays_opaque() {
    let raw = ImportedMaterial {
        is_decal: true,
        has_alpha: false,
        alpha_test: true,
        alpha_threshold: 0.5,
        ..Default::default()
    };
    let (blend, is_decal, _) = markers_for(&raw);
    assert_eq!(blend, None, "posters/signs must not get alpha-over");
    assert!(is_decal, "still an authored decal surface");
}

#[test]
fn opaque_single_sided_material_attaches_no_markers() {
    let (blend, is_decal, two_sided) = markers_for(&ImportedMaterial::default());
    assert_eq!(blend, None);
    assert!(!is_decal);
    assert!(!two_sided);
}

#[test]
fn two_sided_flag_attaches_the_facing_marker() {
    let raw = ImportedMaterial {
        two_sided: true,
        ..Default::default()
    };
    assert!(markers_for(&raw).2);
}

/// #3797 — `ImportedMaterial::no_sorter` (from `NiAlphaProperty.flags`
/// bit 13) attaches the `NoSorter` marker, and only when authored.
#[test]
fn no_sorter_flag_attaches_the_no_sorter_marker() {
    let raw = ImportedMaterial {
        no_sorter: true,
        ..Default::default()
    };
    let mut world = World::new();
    let entity = world.spawn();
    attach_blend_and_facing_markers(&mut world, entity, &raw, 3, 9);
    assert!(world.get::<NoSorter>(entity).is_some());
}

#[test]
fn no_no_sorter_flag_attaches_no_marker() {
    let mut world = World::new();
    let entity = world.spawn();
    attach_blend_and_facing_markers(&mut world, entity, &ImportedMaterial::default(), 3, 9);
    assert!(world.get::<NoSorter>(entity).is_none());
}

#[test]
fn mesh_water_zero_normal_handle_uses_procedural_sentinel() {
    let material = Material::default();
    let water = water_material_from_mesh(&material, 0, 0);
    assert_eq!(water.normal_map_index, u32::MAX);
}

#[test]
fn mesh_water_preserves_real_normal_handle_and_optical_scalars() {
    let material = Material {
        water_shader_flags: 0xC4,
        env_map_scale: 0.42,
        alpha: 0.73,
        ..Default::default()
    };
    let water = water_material_from_mesh(&material, 17, 0);
    assert_eq!(water.normal_map_index, 17);
    assert!((water.reflectivity - 0.42).abs() < f32::EPSILON);
    assert!((water.opacity - 0.73).abs() < f32::EPSILON);
}

#[test]
fn skyrim_mesh_water_does_not_treat_generic_material_defaults_as_authored_optics() {
    // `Water1024.nif`'s exact shape: a Skyrim BSWaterShaderProperty with
    // nif.xml's 0xC4 flags and no scalar-bearing companion property.
    let material = Material {
        water_shader_flags: 0xC4,
        env_map_scale: 0.0,
        ..Default::default()
    };

    let water = water_material_from_mesh(&material, 0, 0);
    let defaults = WaterMaterial::default();
    assert_eq!(water.reflectivity, defaults.reflectivity);
    assert_eq!(water.opacity, defaults.opacity);
}

#[test]
fn mesh_water_preserves_authored_flow_map_handle() {
    let water = water_material_from_mesh(&Material::default(), 0, 23);
    assert_eq!(water.flow_map_index, 23);
    assert_eq!(
        water_material_from_mesh(&Material::default(), 0, 0).flow_map_index,
        u32::MAX
    );
}

#[test]
fn mesh_water_applies_authored_uv_scale_to_world_tiling() {
    let material = Material {
        uv_scale: [2.0, 0.5],
        uv_offset: [0.125, -0.25],
        ..Default::default()
    };
    let water = water_material_from_mesh(&material, 0, 0);
    assert!((water.uv_scale_a - 2.0 / 256.0).abs() < f32::EPSILON);
    assert!((water.uv_scale_b - 0.5 / 700.0).abs() < f32::EPSILON);
    assert_eq!(water.uv_offset, [0.125, -0.25]);
}

#[test]
fn mesh_water_honors_authored_optical_flag_gates() {
    // Real nif.xml default: DEPTH | REFLECTIONS | REFRACTIONS (0xC4).
    let mut material = Material {
        water_shader_flags: 0xC4,
        ..Default::default()
    };
    let water = water_material_from_mesh(&material, 9, 0);
    assert_eq!(water.shader_flags, 0xC4);
    assert!(water.effect_controls[0] >= 0.0);
    assert!(water.effect_controls[2] > 0.0);
    assert!(water.blend_normals);

    // A zero word is the compatibility sentinel for pre-Skyrim water.
    material.water_shader_flags = 0;
    let legacy = water_material_from_mesh(&material, 9, 0);
    assert_eq!(
        legacy.effect_controls,
        WaterMaterial::default().effect_controls
    );
}

#[test]
fn mesh_water_honors_authored_reflection_and_refraction_flags() {
    // Reflection only: keep reflection and explicitly suppress the
    // refraction ray through the compact negative sentinel.
    let mut material = Material {
        water_shader_flags: 1 << 6,
        ..Default::default()
    };
    let water = water_material_from_mesh(&material, 9, 0);
    assert!(water.effect_controls[2] > 0.0);
    assert!(water.effect_controls[0] < 0.0);
    assert!(water.blend_normals);

    // Both documented optical bits keep both responses enabled.
    material.water_shader_flags = (1 << 6) | (1 << 7);
    let authored = water_material_from_mesh(&material, 9, 0);
    assert!(authored.effect_controls[2] > 0.0);
    assert!(authored.effect_controls[0] >= 0.0);
    assert!(authored.blend_normals);
}

#[test]
fn named_horizontal_mesh_water_never_fabricates_world_axis_flow() {
    for name in ["River01", "WhiteRapids"] {
        let (kind, flow) = water_kind_from_mesh_name(Some(name));
        assert!(matches!(kind, WaterKind::River | WaterKind::Rapids));
        assert!(flow.is_none(), "{name} has no authored current axis");
    }
}

#[test]
fn mesh_and_cell_water_kinds_share_the_canonical_foam_profile() {
    for (kind, expected) in [
        (WaterKind::Calm, 0.65),
        (WaterKind::River, 0.20),
        (WaterKind::Rapids, 0.85),
        (WaterKind::Waterfall, 0.85),
        (WaterKind::Lava, 0.0),
    ] {
        assert_eq!(kind.canonical_foam_strength(), expected);
    }
}

#[test]
fn shared_mesh_attachment_applies_kind_foam_without_inventing_current() {
    let mut world = World::new();
    let entity = world.spawn();
    world.insert(entity, Material::default());
    let positions = [[-8.0, 0.0, -2.0], [8.0, 0.0, -2.0], [0.0, 0.0, 2.0]];
    attach_mesh_water(
        &mut world,
        entity,
        0,
        0,
        MeshWaterSource {
            name: Some("RiverSegment01"),
            positions: &positions,
            indices: &[0, 1, 2],
            position: Vec3::new(10.0, 20.0, 30.0),
            rotation: Quat::IDENTITY,
            scale: 1.0,
            local_bound_center: Vec3::ZERO,
            local_bound_radius: 8.0,
            phantom_bounds: None,
            root_transform: (Vec3::ZERO, Quat::IDENTITY, 1.0),
        },
    );
    let plane = world.get::<WaterPlane>(entity).expect("WaterPlane");
    assert_eq!(plane.kind, WaterKind::River);
    assert_eq!(plane.material.foam_strength, 0.20);
    assert!(world.get::<WaterFlow>(entity).is_none());
    assert!(world.get::<WaterVolume>(entity).is_some());
}

/// `water1024x512.nif`'s authored phantom: a 256×512 half-extent box
/// (3.6576 / 7.3152 havok units at ×69.99) hanging 1024 deep below its
/// surface. The authored volume must replace the 4×radius heuristic and
/// follow a rotated, scaled placement.
#[test]
fn authored_phantom_volume_replaces_the_radius_heuristic() {
    let mut world = World::new();
    let entity = world.spawn();
    world.insert(entity, Material::default());
    let positions = [[-256.0, 0.0, -512.0], [256.0, 0.0, 512.0], [0.0, 0.0, 0.0]];
    let placement = Vec3::new(100.0, 50.0, 200.0);
    attach_mesh_water(
        &mut world,
        entity,
        0,
        0,
        MeshWaterSource {
            name: None,
            positions: &positions,
            indices: &[0, 1, 2],
            position: placement,
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: 2.0,
            local_bound_center: Vec3::ZERO,
            local_bound_radius: 572.0,
            phantom_bounds: Some(([-256.0, -1024.0, -512.0], [256.0, 0.0, 512.0])),
            root_transform: (
                placement,
                Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                2.0,
            ),
        },
    );
    let volume = world.get::<WaterVolume>(entity).expect("WaterVolume");
    let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
    // 90° about Y swaps the X and Z extents; ×2 scale doubles them.
    assert!(
        close(volume.min, [-924.0, -1998.0, -312.0]),
        "{:?}",
        volume.min
    );
    assert!(close(volume.max, [1124.0, 50.0, 712.0]), "{:?}", volume.max);
}

#[test]
fn degenerate_phantom_bounds_fall_back_to_the_mesh_volume() {
    assert!(
        water_volume_from_phantom(
            ([0.0, -10.0, 0.0], [0.0, 0.0, 5.0]),
            (Vec3::ZERO, Quat::IDENTITY, 1.0)
        )
        .is_none()
    );
    assert!(
        water_volume_from_phantom(
            ([f32::NAN, -10.0, 0.0], [1.0, 0.0, 5.0]),
            (Vec3::ZERO, Quat::IDENTITY, 1.0)
        )
        .is_none()
    );
}

#[test]
fn mesh_water_without_triangles_falls_back_to_the_planar_slab() {
    let (volume, surface) = water_volume_from_mesh(
        &[],
        &[],
        (Vec3::new(10.0, 25.0, -4.0), Quat::IDENTITY, 2.0),
        (Vec3::new(1.0, 7.0, -2.0), 3.0),
    );
    assert!(surface.is_none());
    assert_eq!(volume.max[1], 25.0);
    assert_eq!(volume.min[1], 1.0);
    assert_eq!(volume.min[0], 6.0);
    assert_eq!(volume.max[2], -2.0);
}

/// The Markarth stream shape: a surface descending along X. The volume
/// is the tight vertex AABB (not the bound sphere), and the surface is
/// sampled from the placed triangles — a column beside the stream, inside
/// its AABB and below its highest point, is not water.
#[test]
fn sloped_mesh_water_surface_follows_the_placed_triangles() {
    let positions = [
        [0.0, 50.0, 0.0],
        [100.0, 0.0, 0.0],
        [100.0, 0.0, 10.0],
        [0.0, 50.0, 10.0],
    ];
    let indices = [0, 1, 2, 0, 2, 3];
    let (volume, surface) = water_volume_from_mesh(
        &positions,
        &indices,
        (Vec3::new(1000.0, -200.0, 500.0), Quat::IDENTITY, 1.0),
        (Vec3::new(50.0, 25.0, 5.0), 60.0),
    );
    let surface = surface.expect("triangle surface");
    assert_eq!(volume.max, [1100.0, -150.0, 510.0]);
    assert_eq!(volume.min[0], 1000.0);
    assert_eq!(volume.min[2], 500.0);
    assert_eq!(volume.min[1], -200.0 - 60.0 * 4.0);
    let y = volume
        .surface_y_at(Some(&surface), 1075.0, 505.0, -200.0)
        .expect("over the stream");
    assert!((y - (-187.5)).abs() < 1e-3, "{y}");
    // Out-of-range indices are dropped rather than panicking.
    let (_, partial) = water_volume_from_mesh(
        &positions,
        &[0, 1, 9],
        (Vec3::ZERO, Quat::IDENTITY, 1.0),
        (Vec3::ZERO, 60.0),
    );
    assert!(partial.is_none());
}

#[test]
fn mesh_water_name_classifier_only_promotes_explicit_flow_assets() {
    assert!(matches!(
        water_kind_from_mesh_name(Some("WaterfallSheet01")),
        (WaterKind::Waterfall, Some(_))
    ));
    assert!(matches!(
        water_kind_from_mesh_name(Some("RiverSegment01")),
        (WaterKind::River, None)
    ));
    assert!(matches!(
        water_kind_from_mesh_name(Some("LakeWater01")),
        (WaterKind::Calm, None)
    ));
}

#[test]
fn mesh_water_geometry_classifier_recognizes_localized_waterfall_sheet() {
    let vertical_sheet = [
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [-1.0, 96.0, 0.0],
        [1.0, 96.0, 0.0],
    ];
    assert!(matches!(
        water_kind_from_mesh_geometry(Some("Agua_01"), &vertical_sheet),
        (WaterKind::Waterfall, Some(_))
    ));
}

#[test]
fn mesh_water_geometry_classifier_keeps_flat_unnamed_water_calm() {
    let flat_surface = [
        [-96.0, 0.0, -48.0],
        [96.0, 0.0, -48.0],
        [-96.0, 0.5, 48.0],
        [96.0, 0.5, 48.0],
    ];
    assert!(matches!(
        water_kind_from_mesh_geometry(None, &flat_surface),
        (WaterKind::Calm, None)
    ));
}

// Inputs that pass the gate (lit Skyrim-era matte surface w/ normal map,
// no gloss map): material_kind 0, metalness 0, env_map_scale 0,
// normal_map_index 7, gloss_map_index 0.
const PASS: (u32, f32, f32, u32, u32) = (0, 0.0, 0.0, 7, 0);

/// Regression for #2296 / MAT-D1-NEW-01. `crates/nif` depends on
/// `byroredux-core` only — never `byroredux-renderer` — so the NIF
/// importer's `material_kind` assignments
/// (`crates/nif/src/import/material/dedicated_shader.rs` and
/// `legacy_properties.rs`) are raw `101`/`102`/`103` literals with no
/// compile-time link to `byroredux_renderer::MATERIAL_KIND_*`. This
/// binary is the one crate that depends on both, so it's the only
/// place a cross-crate assert can live. Pins the literals to the
/// named constants they must always agree with — a future renumber
/// of the renderer-side constants breaks this loudly instead of
/// silently misrouting shading for every effect/no-lighting/fire-haze
/// surface.
#[test]
fn nif_importer_material_kind_literals_match_renderer_constants() {
    // dedicated_shader.rs:536 (material_reference early-return guard)
    // and :663 (primary effect-shader detection; pinned in-crate by
    // `effect_shader_sets_material_kind_to_101`).
    assert_eq!(101u32, byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER);
    // legacy_properties.rs:545 (BSShaderNoLightingProperty branch).
    assert_eq!(102u32, byroredux_renderer::MATERIAL_KIND_NO_LIGHTING);
    // dedicated_shader.rs:481 / legacy_properties.rs:451 (FireRefraction
    // shader-flag detection, both dedicated + legacy property paths).
    assert_eq!(103u32, byroredux_renderer::MATERIAL_KIND_FIRE_REFRACTION);
}

/// #6816 — the env-mask rule is decided in two places that must agree: the
/// classifier (roughness ceiling, `classify_pbr_keyword`) and the fragment
/// shader (per-texel metalness blend). The shader keeps its own literals, so
/// pin each coupling: the `> 0.3` authored-scale threshold, the 0.9 conductor
/// value the metal keyword arm uses, and that the ceiling sits under the
/// shader's reflection gate (`roughness < 0.6`).
#[test]
fn env_mask_classifier_and_shader_literals_agree() {
    use byroredux_core::ecs::components::material::{
        classify_pbr_keyword, PbrClassifierInputs, ENV_MASK_ROUGHNESS_CEILING,
    };
    let frag = include_str!("../../../crates/renderer/shaders/triangle.frag");
    assert!(frag.contains("mat.multiLayerEnvmapStrength > 0.3"), "shader authored-scale threshold moved");
    assert!(frag.contains("legacyEnvMaskMetalness = 0.9"), "shader mask conductor value moved");
    assert!(frag.contains("roughness < 0.6"), "shader reflection gate moved");
    const { assert!(ENV_MASK_ROUGHNESS_CEILING < 0.6, "the ceiling must stay inside the reflection gate") };

    let base = PbrClassifierInputs {
        texture_path: Some("textures/clutter/office/typewriter01.dds"),
        glossiness: 70.0,
        env_map_scale: 0.3,
        has_normal_map: true,
        specular_color: [1.0; 3],
        specular_authored: false,
        has_gloss_map: false,
        has_env_mask: true,
    };
    // The Rust threshold is exclusive at 0.3, like the shader's.
    assert!(classify_pbr_keyword(base).roughness > ENV_MASK_ROUGHNESS_CEILING);
    let above = classify_pbr_keyword(PbrClassifierInputs { env_map_scale: 0.31, ..base });
    assert_eq!(above.roughness, ENV_MASK_ROUGHNESS_CEILING);
    // The metal keyword arm's conductor value is the shader's mask metalness.
    let metal = classify_pbr_keyword(PbrClassifierInputs {
        texture_path: Some("textures/weapons/iron/ironsword.dds"),
        has_env_mask: false,
        ..base
    });
    assert_eq!(metal.metalness, 0.9);
}

#[test]
fn fire_refraction_uses_sanitized_authored_strength_as_optical_payload() {
    let kind = byroredux_renderer::MATERIAL_KIND_FIRE_REFRACTION;
    assert_eq!(material_optical_scalar(kind, 0.1), 0.1);
    assert_eq!(material_optical_scalar(kind, -2.0), 0.0);
    assert_eq!(material_optical_scalar(kind, 4.0), 1.0);
    assert_eq!(material_optical_scalar(kind, f32::NAN), 0.0);
    assert_eq!(
        material_optical_scalar(0, 0.1),
        byroredux_core::ecs::components::material::DEFAULT_DIELECTRIC_IOR
    );
}

/// SKY-D7-02 / #2327 — pins the discard as a deliberate invariant, not
/// a bug to "fix" by making it fall through. `refraction_strength` is
/// nif.xml's 0-1 "amount of distortion" scalar, explicitly NOT a
/// physical index of refraction; letting it leak into `ior` for any
/// non-fire-refraction `material_kind` would hand the RT dielectric
/// refraction path a physically-nonsense value (e.g. `ior = 0.1`, below
/// vacuum) instead of the correct dielectric default. Every ordinary
/// `material_kind` — including glass (100) and effect-shader (101),
/// which have their own separate optical handling downstream — must
/// see `DEFAULT_DIELECTRIC_IOR` here regardless of how strongly
/// `refraction_strength` is authored.
#[test]
fn non_fire_refraction_kinds_never_leak_refraction_strength_into_ior() {
    let default_ior = byroredux_core::ecs::components::material::DEFAULT_DIELECTRIC_IOR;
    for kind in [
        0,                                               // ordinary lit material
        byroredux_renderer::MATERIAL_KIND_GLASS,         // 100
        byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER, // 101
    ] {
        for strength in [0.0, 0.3, 1.0] {
            assert_eq!(
                material_optical_scalar(kind, strength),
                default_ior,
                "material_kind {kind} with refraction_strength {strength} must fall \
                 back to DEFAULT_DIELECTRIC_IOR, not leak the distortion scalar into ior"
            );
        }
    }
}

#[test]
fn alpha_normal_preserves_translate_resolved_roughness() {
    // Normal alpha is specular intensity, never gloss/roughness.
    let r = normal_alpha_spec_roughness(
        PASS.0, PASS.1, PASS.2, 1.0, PASS.3, PASS.4, true, false,
    );
    assert_eq!(r, None);
}

#[test]
fn alphaless_normal_uses_specular_strength_when_above_neutral() {
    // specular_strength 2.0 → 0.85 - (1.0)*0.1 = 0.75.
    let r = normal_alpha_spec_roughness(
        PASS.0, PASS.1, PASS.2, 2.0, PASS.3, PASS.4, false, false,
    );
    assert!((r.unwrap() - 0.75).abs() < 1e-5, "{r:?}");
}

#[test]
fn alphaless_normal_with_neutral_specular_keeps_resolved_roughness() {
    // specular_strength 1.0 (<= 1.2) and no normal alpha → None (caller
    // keeps the translate-resolved roughness, no override).
    let r = normal_alpha_spec_roughness(
        PASS.0, PASS.1, PASS.2, 1.0, PASS.3, PASS.4, false, false,
    );
    assert_eq!(r, None);
}

/// Regression for #2606 (FO4-D7-01) — a BGSM that authored its own PBR
/// scalars must keep the roughness `merge_external_material` derived from
/// its `smoothness`, never have it replaced by this Skyrim-era fallback.
///
/// The inputs are the real trigger shape, not a contrived one:
/// `env_map_scale = 0.0` is `ImportedMaterial`'s DEFAULT (so the
/// `<= 0.3` gate was satisfied without anything authoring a low value —
/// which is what made this live rather than latent), plus a normal map,
/// no smooth/spec texture, and `specular_mult > 1.2`. Both arms are
/// asserted in one body: the `false` arm proves the overwrite still
/// happens for the legacy population this fallback exists to serve, so
/// the `true` arm cannot pass vacuously.
#[test]
fn authored_bgsm_scalars_survive_the_normal_alpha_spec_fallback() {
    const DEFAULT_ENV_MAP_SCALE: f32 = 0.0;
    let call = |authored: bool| {
        normal_alpha_spec_roughness(
            0,   // lit material kind
            0.0, // metalness < 0.3
            DEFAULT_ENV_MAP_SCALE,
            2.0, // specular_mult > 1.2
            7,   // normal map bound
            0,   // no dedicated gloss/spec map
            false,
            authored,
        )
    };

    assert_eq!(
        call(true),
        None,
        "BGSM-authored roughness must not be overwritten by the heuristic"
    );
    assert!(
        call(false).is_some(),
        "the same inputs without authored scalars must still take the \
         legacy fallback — otherwise the assertion above proves nothing"
    );
}

/// #2609 — the gate is specifically NOT `from_bgsm`/`BGSM_AUTHORED`.
/// A BGEM sets those while leaving both overrides `None`, so an effect
/// material has no authored roughness to protect and must keep taking the
/// fallback like any other non-BGSM content.
#[test]
fn bgem_provenance_alone_does_not_suppress_the_fallback() {
    let material = ImportedMaterial {
        from_bgsm: true,
        bgsm_pbr_scalars_authored: false,
        ..Default::default()
    };
    assert!(
        normal_alpha_spec_roughness(
            0,
            0.0,
            0.0,
            2.0,
            7,
            0,
            false,
            material.bgsm_pbr_scalars_authored,
        )
        .is_some(),
        "`from_bgsm` is provenance, not a scalar-authored signal"
    );
}

#[test]
fn gate_excludes_glass_glossmapped_and_normalless_but_keeps_envmapped() {
    // material_kind >= 100 (glass/effect — own roughness).
    assert!(!normal_alpha_spec_applies(100, 7, 0));
    // Metals and environment-mapped materials still need the authored
    // black=zero / white=full reflection mask — the gate takes neither
    // metalness nor env_map_scale, so they stay eligible.
    // no normal map.
    assert!(!normal_alpha_spec_applies(0, 0, 0));
    // dedicated gloss map present.
    assert!(!normal_alpha_spec_applies(0, 7, 5));
    // baseline passes.
    assert!(normal_alpha_spec_applies(0, 7, 0));
}

#[test]
fn roughness_clamps_to_renderer_ranges() {
    // huge specular_strength → 0.85 - big, clamped to 0.4 floor.
    assert_eq!(
        normal_alpha_spec_roughness(
            PASS.0, PASS.1, PASS.2, 99.0, PASS.3, PASS.4, false, false
        ),
        Some(0.4)
    );
}

#[test]
fn alpha_normal_ignores_even_non_finite_glossiness() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let r = normal_alpha_spec_roughness(
            PASS.0, PASS.1, PASS.2, 1.0, PASS.3, PASS.4, true, false,
        );
        assert_eq!(
            r, None,
            "normal-alpha spec intensity must not derive roughness from {bad}"
        );
    }
}

#[test]
fn derivation_is_idempotent_over_roughness() {
    // The fallback derives from specular_strength, so re-deriving after a
    // prior write is a no-op —
    // the property that makes the resolve-at-spawn relocation safe to run
    // more than once (#1480).
    let first = normal_alpha_spec_roughness(
        PASS.0, PASS.1, PASS.2, 2.0, PASS.3, PASS.4, false, false,
    );
    let second = normal_alpha_spec_roughness(
        PASS.0, PASS.1, PASS.2, 2.0, PASS.3, PASS.4, false, false,
    );
    assert_eq!(first, second);
    assert!((first.unwrap() - 0.75).abs() < 1e-5, "{first:?}");
}

/// Regression: #2284 (MAT-D1-NEW-04) — the 6 `BSLightingShaderProperty`
/// shading scalars (`lighting_effect_1/2`, `subsurface_rolloff`,
/// `rimlight_power`, `backlight_power`, `fresnel_power`) must survive
/// the NIFAL parser→`Material` boundary. Pre-fix they were captured on
/// `ImportedMaterial` at import time but `translate_material` had no
/// `Material` field to copy them into, so they silently dead-ended
/// here regardless of what the source NIF authored.
#[test]
fn translate_material_copies_bslsp_shading_scalars() {
    let source = ImportedMaterial {
        lighting_effect_1: 0.25,
        lighting_effect_2: 0.40,
        subsurface_rolloff: 0.35,
        rimlight_power: 2.50,
        backlight_power: 1.75,
        fresnel_power: 3.5,
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet::default(),
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, None, paths, 0);

    assert_eq!(material.lighting_effect_1, 0.25);
    assert_eq!(material.lighting_effect_2, 0.40);
    assert_eq!(material.subsurface_rolloff, 0.35);
    assert_eq!(material.rimlight_power, 2.50);
    assert_eq!(material.backlight_power, 1.75);
    assert_eq!(material.fresnel_power, 3.5);
}

/// #4282 — the FO4+/FO76+ wetness envelope and luminance quad cross
/// the canonical boundary with the other capture-only scalars.
#[test]
fn translate_material_copies_wetness_and_luminance_envelopes() {
    use byroredux_core::ecs::components::material::{LuminanceShading, WetnessShading};
    let source = ImportedMaterial {
        wetness: Some(WetnessShading {
            spec_scale: 1.5,
            spec_power: 24.0,
            min_var: 0.02,
            env_map_scale: 3.0,
            fresnel_power: 4.5,
        }),
        luminance: Some(LuminanceShading {
            lum_emittance: 100.0,
            exposure_offset: 13.5,
            final_exposure_min: 0.5,
            final_exposure_max: 2.0,
        }),
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet::default(),
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, None, paths, 0);
    assert_eq!(material.wetness, source.wetness);
    assert_eq!(material.luminance, source.luminance);
}

/// #4283 — the Starfield CDB shape: an external material WAS resolved
/// (`external_material_resolved`), but it is not a BGSM spec-glossiness
/// file (`from_bgsm` deliberately clear, per the CDB fallback's own
/// contract). Pre-split the glass keyword promotion read `from_bgsm`,
/// so this effect-shader glass carrier could never take the dielectric
/// path FO4's identical authoring does through the `.bgem` arm.
#[test]
fn cdb_resolved_effect_glass_is_promoted_without_the_bgsm_convention() {
    let source = ImportedMaterial {
        material_kind: byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER,
        external_material_resolved: true,
        from_bgsm: false,
        has_alpha: true,
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/glass/sf_displaycase_glass.dds".to_owned()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("SFDisplayGlass:0"), paths, 0);
    assert_eq!(
        material.material_kind,
        byroredux_renderer::MATERIAL_KIND_GLASS,
        "a keyword-matched effect carrier with ANY resolved external \
         material description is glass — the CDB is as corroborating \
         as a .bgem"
    );
}

#[test]
fn cdb_resolution_does_not_override_an_authored_lit_dispatch() {
    let source = ImportedMaterial {
        material_kind: 5, // Authored SkinTint dispatch
        external_material_resolved: true,
        from_bgsm: false,
        has_alpha: true,
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/glass/keyword_match.dds".to_owned()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("GlassMesh"), paths, 0);
    assert_eq!(
        material.material_kind, 5,
        "CDB scalar presence is not BGSM shader-dispatch provenance (#4855)"
    );
}

/// Regression for #4391 — the FO3/FNV window/eye environment-mapping
/// bit promotes a keyword-less surface to glass only with BLENDED
/// coverage. Drives the signal through `translate_material` itself (not
/// the classifier helper), so the call site's coverage pairing is pinned.
/// Mesh names are real census rows: an alpha-tested railing cutout that
/// the bit alone used to promote, and a blended lighthouse bulb.
#[test]
fn window_env_mapping_promotes_to_glass_only_with_blended_coverage() {
    let paths = || ResolvedPaths {
        textures: MaterialTextureSet::default(),
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let cutout = ImportedMaterial {
        window_env_mapping: true,
        alpha_test: true,
        ..ImportedMaterial::default()
    };
    let railing = translate_material(&cutout, Some("Railings04:16"), paths(), 0);
    assert_ne!(
        railing.material_kind,
        byroredux_renderer::MATERIAL_KIND_GLASS,
        "an alpha-tested cutout carrying the window bit is not glass (#4391)"
    );

    let blended = ImportedMaterial {
        window_env_mapping: true,
        has_alpha: true,
        ..ImportedMaterial::default()
    };
    let bulb = translate_material(&blended, Some("DLC04LighthouseBulb:5"), paths(), 0);
    assert_eq!(
        bulb.material_kind,
        byroredux_renderer::MATERIAL_KIND_GLASS,
        "a blend-covered surface carrying the window bit stays glass (#4237)"
    );
}

/// Regression for #4256 — the authored `BSLightingShaderType` must cross
/// the boundary in its own canonical field. `material_kind` is an
/// engine-dispatch union: an Environment Map (1) pane with a glass keyword
/// is reassigned to `MATERIAL_KIND_GLASS` (#4392), after which nothing in
/// the canonical tier recorded that the source was shader type 1.
#[test]
fn source_shader_type_survives_the_glass_reassignment_of_material_kind() {
    let source = ImportedMaterial {
        material_kind: 1,
        shader_type: 1,
        has_alpha: true,
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/clutter/plainglasstile01.dds".to_owned()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("OuterGlass02"), paths, 0);
    assert_eq!(
        material.material_kind,
        byroredux_renderer::MATERIAL_KIND_GLASS,
        "fixture must exercise the reassignment"
    );
    assert_eq!(
        material.source_shader_type, 1,
        "the authored shader type survives the reassignment (#4256)"
    );

    let plain = translate_material(
        &ImportedMaterial::default(),
        None,
        ResolvedPaths {
            textures: MaterialTextureSet::default(),
            material_path: None,
            source_base_color: None,
            texture_set_flags: 0,
        },
        0,
    );
    assert_eq!(plain.source_shader_type, 0, "no dedicated shader reads as Default");
}

/// Regression: #2443 (MAT-D3-01) — the palette-remap strength must
/// survive the boundary. Both producers (the inline BSVER>=130 shader
/// block and the BGSM/BGEM merge) captured it on `ImportedMaterial`, but
/// `translate_material` dropped it because `Material` had no such field —
/// the same shape as #2284 above, one tier earlier. Because
/// `EFFECT_PALETTE_COLOR`/`ALPHA` is a replace rather than a blend, an
/// authored 0.5 that should soften a shared greyscale ramp rendered as
/// the full palette colour.
#[test]
fn translate_material_copies_grayscale_to_palette_scale() {
    let source = ImportedMaterial {
        grayscale_to_palette_scale: 0.5,
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet::default(),
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, None, paths, 0);
    assert_eq!(material.grayscale_to_palette_scale, 0.5);

    // The format default must also arrive verbatim rather than being
    // re-derived — 1.0 is "full-strength remap", the pre-fix behaviour.
    let default_material = translate_material(
        &ImportedMaterial::default(),
        None,
        ResolvedPaths {
            textures: MaterialTextureSet::default(),
            material_path: None,
            source_base_color: None,
            texture_set_flags: 0,
        },
        0,
    );
    assert_eq!(default_material.grayscale_to_palette_scale, 1.0);
}

/// #2444 (MAT-D3-02) — the texture-path-only boundary helper must
/// produce classifier-resolved PBR scalars, not the render path's
/// hardcoded `roughness 0.5` fallback. The three exterior populations
/// that use it (LAND terrain, terrain LOD, object LOD) have no source
/// material record, only the texture they sample.
#[test]
fn texture_only_material_classifies_from_its_texture_path() {
    // Landscape dirt: no classifier keyword → the matte default that
    // ordinary architecture also lands on. This is the value the
    // hardcoded 0.5 was visibly mismatching at ground/architecture
    // seams.
    let land =
        translate_texture_only_material(Some("textures\\landscape\\dirt02.dds".to_string()));
    assert_eq!(land.roughness, 0.85);
    assert_eq!(land.metalness, 0.0);

    // Same classifier as every other surface — a rock landscape texture
    // resolves through the stone/rock arm, not a terrain-special case.
    let rock =
        translate_texture_only_material(Some("textures\\landscape\\rock01.dds".to_string()));
    assert_eq!(rock.roughness, 0.85);

    // No path at all (unresolved LTEX / untextured LOD atlas) still
    // exits with explicit, in-range canonical scalars — never NaN, which
    // is what the NaN seed would leave if `resolve_pbr` were skipped.
    let untextured = translate_texture_only_material(None);
    assert!(untextured.roughness.is_finite() && untextured.metalness.is_finite());
    assert!((0.04..=1.0).contains(&untextured.roughness));

    // `env_map_scale` stays 0.0 rather than inheriting
    // `Material::default()`'s neutral 1.0. `render/static_meshes.rs`
    // forwards it to `GpuMaterial` as the cubemap reflection strength
    // and read 0.0 for these draws while they had no `Material` at all,
    // so a 1.0 here would turn distant terrain and LOD imposters
    // reflective as a side effect of a PBR-scalar fix.
    for m in [&land, &rock, &untextured] {
        assert_eq!(m.env_map_scale, 0.0);
    }
}

/// #4632 — the `.btr` distant-terrain population's source NIFs author
/// `Model_Space_Normals` on every normal-mapped shape (census, zero
/// exceptions), so the texture-only boundary must carry the flag into
/// the canonical `Material` when the spawner forwards it — and the
/// plain wrapper (no source material record at all) must keep the bit
/// unset. This is the CANONICAL-BOUNDARY half of the fix: the
/// classification lives here, never re-derived at render time.
#[test]
fn btr_texture_only_material_carries_the_authored_msn_flag() {
    use byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS;

    let terrain = translate_texture_only_material_with_authored_msn(
        Some("textures\\terrain\\tamriel\\tamriel.4.88.8.dds".to_string()),
        true,
        // #4912 — every imported land shape authors CLAMP_S_CLAMP_T.
        0,
    );
    assert_eq!(
        terrain.effect_shader_flags & MODEL_SPACE_NORMALS,
        MODEL_SPACE_NORMALS,
        "an authored model-space `.btr` must lower with the MSN bit set"
    );
    assert_eq!(
        terrain.texture_clamp_mode, 0,
        "#4912 — the authored clamp rides with the MSN bit"
    );

    let unflagged = translate_texture_only_material_with_authored_msn(
        Some("textures\\terrain\\tamriel\\tamriel.4.88.8.dds".to_string()),
        false,
        0,
    );
    assert_eq!(
        unflagged.effect_shader_flags & MODEL_SPACE_NORMALS,
        0,
        "a shape that did not author the bit must not gain it"
    );

    // The plain wrapper serves populations with no source record —
    // no flag there either.
    let plain =
        translate_texture_only_material(Some("textures\\landscape\\dirt02.dds".to_string()));
    assert_eq!(plain.effect_shader_flags & MODEL_SPACE_NORMALS, 0);
}

/// #2444 (MAT-D3-02) — every exterior draw population must spawn with a
/// canonical `Material`, produced at this boundary. The spawners need a
/// live `VulkanContext` (mesh upload + texture resolve), so this pins the
/// wiring at the source level: what regressed before was not a wrong
/// value but a missing `world.insert`, which silently rerouted the draw
/// into `render/static_meshes.rs`'s hardcoded-literal arm.
///
/// #3733 (NIFAL-2026-08-30-D1-02) — this used to be a hand-maintained
/// table of file names, and its own comment said to "keep this table in
/// step with `cell_loader`'s spawners". It wasn't: `terrain_lod_btr.rs`
/// (#3336) and `water.rs` (#3733) both spawned a `MeshHandle` with no
/// canonical `Material` and stayed invisible to this guard for as long
/// as each took to notice — the exact "a seventh spawner would recur
/// otherwise" failure mode. Re-derived from the actual spawner set
/// instead, so adding a spawner with no boundary call fails this test on
/// its own, without anyone remembering to extend a list.
///
/// #4302 (REN-2026-09-14-D6-03) — that re-derivation was still a
/// **non-recursive** `read_dir(cell_loader/)`, and its own `continue`
/// justified skipping `spawn/` and `references/` as "a different,
/// already-covered path". Covered by inspection, which is the thing this
/// test exists to replace: the Dimension 6 checklist tells auditors to
/// trust this guard instead of hand-verifying callers, so the two biggest
/// spawn paths in the tree — `spawn/mesh_instance.rs`, every REFR the
/// engine places, and `scene/nif_loader.rs`, every loose-NIF draw — were
/// outside the only thing standing behind that instruction. Both route
/// correctly today; neither was guarded. (#6690 — both now spawn through
/// `scene/mesh_entity.rs`, which holds the one insert this scan sees.)
///
/// Now walks [`SPAWNER_ROOTS`] recursively. Two scan rules earn their
/// keep, and both were derived by running the scan rather than assumed:
///
/// - It matches the **insert** idiom `, MeshHandle(`, not any mention.
///   `render/water.rs` destructures a `MeshHandle` to re-emit a draw and
///   would be a false positive under the looser match.
/// - It strips inline `#[cfg(test)] mod …` blocks, not just `_tests.rs`
///   siblings. `npc_spawn/resumable/mod.rs` builds mock `MeshHandle`s in
///   its test module and is not a spawner at all; meanwhile `nif_loader.rs`
///   carries production code *after* its test module and
///   `terrain_lod.rs` a `#[cfg(test)]` helper *before* its own, so
///   truncating at the first or last `#[cfg(test)]` silently drops a real
///   spawner — re-creating this bug while looking fixed.
///
/// Scope — what the scan leaves out, and why (#4964):
///
/// - `cornell/` is outside [`SPAWNER_ROOTS`] by choice. Its Cornell
///   room (`cornell/builders.rs`) is a synthetic RT fixture with
///   hand-built `Material`s, not a draw population from game content,
///   which is what the NIFAL boundary invariant is about.
/// - `scene.rs` is a root (#4856) and is scanned like any other file, so a
///   real spawner added there fails this test. Only its four
///   material-free demo primitives — `cube`, `quad`, `red_tri`,
///   `blue_tri` — are exempt, by entity name.
/// - `cell_loader/water.rs`'s `plane.entity` re-insert is exempt by
///   entity name: `rebuild_lod_water_mesh` swaps the mesh of the LOD
///   water entity whose material `spawn_lod_water_plane` already
///   translated, and never removes that `Material` (#5243).
/// - Two drawn surfaces are recorded exemptions that no insert scan here
///   can reach. Save `restore_world` (`crates/save`) reinserts saved
///   `Material`s through the save registry. EXAL ground-cover blades are
///   GPU-generated, shade from `GroundCoverPalette` with no `Material`,
///   and insert no `MeshHandle`. `docs/engine/nifal.md` §3 ("Drawn-surface
///   exemptions, recorded", #4304) lists them with Cornell.
#[test]
fn every_exterior_spawner_inserts_a_boundary_material() {
    let crate_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // #4632 — the `.btr` spawner lowers through the authored-MSN
    // texture-only variant, so the needle list carries it too.
    let boundary_fns = [
        "translate_texture_only_material(",
        "translate_texture_only_material_with_clamp(",
        "translate_texture_only_material_with_authored_msn(",
        "translate_material(",
        // #5230 — the provenance twin of `translate_material(`; same
        // canonical lowering, plus the mirror-pane bit for the resolvers.
        "translate_material_with_provenance(",
        // `.bto` sub-meshes delegate to this wrapper, which translates
        // their ImportedMaterial and attaches the canonical result.
        "insert_object_lod_submesh_material(",
    ];

    let mut checked_files: Vec<String> = Vec::new();
    for root in SPAWNER_ROOTS {
        let mut pending = vec![crate_src.join(root)];
        while let Some(path) = pending.pop() {
            if path.is_dir() {
                for entry in std::fs::read_dir(&path)
                    .unwrap_or_else(|e| panic!("read_dir {}: {e}", path.display()))
                {
                    pending.push(entry.expect("readable dir entry").path());
                }
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let name = path
                .strip_prefix(&crate_src)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            if name.ends_with("_tests.rs") {
                continue; // test-only siblings — mock MeshHandles, not spawners
            }
            let src = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            let production = strip_inline_test_modules(&src);
            let inserts: Vec<usize> = production
                .match_indices(", MeshHandle(")
                .map(|(at, _)| at)
                .collect();
            if inserts.is_empty() {
                continue;
            }

            let mut function_starts = Vec::new();
            let mut line_at = 0;
            for line in production.lines() {
                let trimmed = line.trim_start();
                let is_function_signature = trimmed.starts_with("fn ")
                    || trimmed.starts_with("pub ") && trimmed.contains(" fn ")
                    || trimmed.starts_with("pub(") && trimmed.contains(" fn ")
                    || trimmed.starts_with("async fn ")
                    || trimmed.starts_with("unsafe fn ");
                if is_function_signature {
                    function_starts.push(line_at);
                }
                line_at += line.len() + 1;
            }

            for &insert_at in &inserts {
                let entity = production[..insert_at]
                    .rfind("insert(")
                    .map(|at| production[at + "insert(".len()..insert_at].trim())
                    .unwrap_or_default()
                    .trim_end_matches(',')
                    .trim();
                // `scene.rs`'s cube/quad/triangle demo primitives are
                // intentionally material-free. Keep the file in the
                // scan, but exempt those four inserts by entity name.
                if name == "scene.rs"
                    && ["cube", "quad", "red_tri", "blue_tri"].contains(&entity)
                {
                    continue;
                }
                // `rebuild_lod_water_mesh` swaps the mesh on the LOD
                // water entity `spawn_lod_water_plane` already gave its
                // boundary material; the `Material` is never removed, so
                // the re-insert is not a new draw (#5243).
                if name.replace('\\', "/") == "cell_loader/water.rs"
                    && entity == "plane.entity"
                {
                    continue;
                }

                // Count boundary calls against inserts in their enclosing
                // function, not the whole file: a healthy first spawner
                // cannot mask a second one in a sibling function (#4856).
                let start = function_starts
                    .iter()
                    .copied()
                    .take_while(|start| *start <= insert_at)
                    .last()
                    .unwrap_or(0);
                let end = function_starts
                    .iter()
                    .copied()
                    .find(|start| *start > insert_at)
                    .unwrap_or(production.len());
                let region = &production[start..end];
                let mesh_insert_count = inserts
                    .iter()
                    .filter(|&&at| at >= start && at < end)
                    .count();
                let boundary_count: usize = boundary_fns
                    .iter()
                    .map(|needle| region.matches(needle).count())
                    .sum();
                assert!(
                    boundary_count >= mesh_insert_count,
                    "{name}: function containing MeshHandle insert for `{entity}` has \
                     {mesh_insert_count} mesh inserts but only {boundary_count} canonical \
                     material translations ({boundary_fns:?}); every spawned draw needs \
                     its own boundary material (#2444, #4856)."
                );
                checked_files.push(name.clone());
            }
        }
    }
    checked_files.sort();

    // Sanity: the scan must not be silently matching nothing (a wrong
    // path, a renamed extension check, a test-strip that ate the file).
    // Named individually rather than counted, because #4302 was a scan
    // that found a healthy-looking six while missing the two largest
    // spawn paths in the tree — a bare count cannot tell those apart.
    for required in [
        "cell_loader/object_lod.rs",
        "cell_loader/placement_lod.rs",
        "cell_loader/terrain.rs",
        "cell_loader/terrain_lod.rs",
        "cell_loader/terrain_lod_btr.rs",
        "cell_loader/water.rs",
        // #6690 — the one insert behind `cell_loader/spawn/mesh_instance.rs`
        // (every REFR the engine places) and `scene/nif_loader.rs` (every
        // loose-NIF draw).
        "scene/mesh_entity.rs",
    ] {
        assert!(
            checked_files
                .iter()
                .any(|f| f.replace('\\', "/") == required),
            "the scan did not reach {required} — it found {checked_files:?}. The scan \
             itself is broken, not the spawners; a guard that silently stops covering a \
             spawn path is exactly #4302."
        );
    }
}

/// #4917 — an out-of-line `#[cfg(test)] mod x;` declaration must not be
/// treated as a block start: the stripper has to keep the production
/// code after the `;`, or a real spawner placed below one silently
/// leaves [`every_exterior_spawner_inserts_a_boundary_material`]'s
/// coverage (the #4302/#4856 mode, live in 34 declarations across the
/// spawner roots).
#[test]
fn stripper_keeps_production_after_out_of_line_test_module_declarations() {
    // Needles assembled at run time: this file's own completeness
    // harnesses scan the raw source for `#[cfg(test)]\nmod` text, and a
    // literal sample here would feed the scan synthetic module bodies
    // (the same self-match rule the static pins follow).
    let attr = concat!("\n#[cfg(", "test)]\nmod ");
    let src = format!(
        "\nfn first_spawner() {{\n    insert(MeshHandle);\n}}\n\
         {attr}first_spawner_tests;\n\
         \nfn later_spawner() {{\n    insert(MeshHandle);\n}}\n"
    );
    let production = strip_inline_test_modules(&src);
    assert!(
        production.contains("fn first_spawner()"),
        "production before the declaration is untouched"
    );
    assert!(
        production.contains("fn later_spawner()"),
        "production after an out-of-line `mod x;` must survive the strip — \
         the old shape swallowed it up to the next column-0 `}}`"
    );

    // The inline form still strips as a block.
    let inline = format!(
        "\nfn a() {{}}\n\
         {attr}a_tests {{\n    fn helper() {{}}\n}}\n\
         \nfn b() {{}}\n"
    );
    let stripped = strip_inline_test_modules(&inline);
    assert!(!stripped.contains("mod a_tests"));
    assert!(!stripped.contains("helper"));
    assert!(stripped.contains("fn b() {}"));
}

/// Directory and sibling-file roots under `byroredux/src` that own
/// mesh-spawning code, walked by
/// [`every_exterior_spawner_inserts_a_boundary_material`].
///
/// A list rather than the whole crate so `cornell/`'s synthetic fixture
/// stays out; `scene.rs` is in, with its demo primitives exempted by
/// name. See that test's doc for the full scope and the exemptions
/// recorded elsewhere.
const SPAWNER_ROOTS: [&str; 5] = [
    "cell_loader",
    "cell_loader.rs",
    "scene",
    "scene.rs",
    "npc_spawn",
];

/// Remove every top-level `#[cfg(test)] mod … { … }` block from `src`,
/// leaving the production half.
///
/// The block ends at the first `}` in column 0 after it, which holds for
/// rustfmt-formatted code because a top-level item's closing brace is
/// unindented. Truncating at the first or last `#[cfg(test)]` instead
/// does not work on this tree — `nif_loader.rs` has production code after
/// its test module and `terrain_lod.rs` a `#[cfg(test)]` helper before
/// its own — and either mistake silently drops a real spawner from the
/// scan.
///
/// #4917 — only INLINE blocks (`mod foo { … }`) are stripped as blocks.
/// An out-of-line declaration (`#[cfg(test)] mod foo_tests;`) ends at
/// its own `;`; treating it as a block start swallowed every production
/// line up to the next column-0 `}` — exactly the silent-coverage-loss
/// mode of #4302/#4856, live in 34 declarations across the spawner
/// roots.
/// `pub(super)`: also used by the `canonical_completeness_harness`
/// module's pin guard (#4411).
pub(super) fn strip_inline_test_modules(src: &str) -> String {
    // #6149 — the one home of the cut (brace-matched, `mod x;` kept).
    byroredux_core::source_scan::strip_test_modules(src)
}

/// Blank out `//`-line, `///`-doc and `/*…*/` comments plus the contents
/// of string, raw-string and char literals, leaving code only (#4411).
///
/// Prose used to satisfy the pin scan below: the scan's own rationale
/// comment contained both `material.alpha` needles and the substring
/// "assert", so those two fields were pinned by a comment for two audit
/// cycles — deleting both real assertions left the guard green (the
/// audit's scratch-copy evidence). Byte-level scanning is safe here
/// because every delimiter (`"`, `/`, `'`) is ASCII and no ASCII byte
/// occurs inside a multi-byte UTF-8 sequence.
pub(super) fn strip_comments_and_literals(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < text.len() {
        let b = bytes[i];
        // Raw strings `r"…"`, `r#"…"#`. A lone `r` identifier falls
        // through to the copy arm.
        if b == b'r' {
            let mut j = i + 1;
            while bytes.get(j) == Some(&b'#') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'"') {
                let hashes = j - i - 1;
                let closing = format!("\"{}", "#".repeat(hashes));
                let mut k = j + 1;
                let mut end = text.len();
                while k < text.len() {
                    if text[k..].starts_with(&closing) {
                        end = (k + closing.len()).min(text.len());
                        break;
                    }
                    k += 1;
                }
                for _ in i..end {
                    out.push(' ');
                }
                i = end;
                continue;
            }
        }
        if b == b'"' {
            let mut j = i + 1;
            while j < text.len() {
                match bytes[j] {
                    b'\\' => j += 2,
                    b'"' => break,
                    _ => j += 1,
                }
            }
            let end = (j + 1).min(text.len());
            for _ in i..end {
                out.push(' ');
            }
            i = end;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let end = text[i..].find('\n').map(|p| i + p).unwrap_or(text.len());
            for _ in i..end {
                out.push(' ');
            }
            i = end;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let mut j = i + 2;
            while j + 1 < text.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                j += 1;
            }
            let end = (j + 2).min(text.len());
            for _ in i..end {
                out.push(' ');
            }
            i = end;
            continue;
        }
        // Char literals `'x'`, `'\n'`, `'\u{…}'` (byte literals arrive
        // at their quote too). A lifetime `'a` has no closing quote on
        // the short scan and falls through untouched.
        if b == b'\'' {
            let mut j = i + 1;
            let mut closed = None;
            while j < text.len() && j <= i + 10 {
                if bytes[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if bytes[j] == b'\'' {
                    closed = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(close) = closed {
                let end = close + 1;
                for _ in i..end {
                    out.push(' ');
                }
                i = end;
                continue;
            }
        }
        let ch = text[i..].chars().next().expect("i is on a char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// #4411's scanner: does some `;`-terminated statement in `tests_code`
/// (already comment- and literal-stripped) read `material.<field>` and
/// carry an `assert*!` or `.expect(` that can fail?
pub(super) fn pins_field(tests_code: &str, field: &str) -> bool {
    let needle = format!("material.{field}");
    tests_code.split(';').any(|stmt| {
        stmt.match_indices(&needle).any(|(i, _)| {
            let after = stmt[i + needle.len()..].bytes().next();
            // Word boundary, so a check on `alpha_threshold` does not
            // count as one on `alpha`. This rule is stated on a code
            // needle and cannot self-match now that comments are
            // stripped before matching.
            !matches!(after, Some(b) if b.is_ascii_alphanumeric() || b == b'_')
        }) && (stmt.contains("assert") || stmt.contains(".expect("))
    })
}

/// Concatenate only the bodies of functions carrying a `#[test]`
/// attribute (#4411 closing facet, NIFAL-D6 supplement): the guard must
/// count assertions that RUN, not assertion text that exists. A pin
/// inside a never-called test-module helper (or a `#[cfg(disabled)]`
/// experiment) is exactly the dead-`assert!` class #4579 exposed — the
/// structural companion catches the orphaned-attribute shape; this
/// scopes the scan itself to registered test bodies so the remaining
/// helper-fn shape cannot satisfy it either.
pub(super) fn test_fn_bodies(bodies: &str) -> String {
    let mut out = String::with_capacity(bodies.len());
    let mut rest = bodies;
    while let Some(at) = rest.find("\n#[test]") {
        let after = &rest[at..];
        // The signature may carry doc comments / other attributes
        // between the marker and `fn`; skip to the fn keyword.
        let Some(fn_at) = after.find("fn ") else {
            break;
        };
        let Some(brace) = after[fn_at..].find('{') else {
            break;
        };
        let open = fn_at + brace;
        let mut depth = 0i32;
        let mut end = None;
        for (i, ch) in after[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { break };
        out.push_str(&after[open + 1..end]);
        out.push(';');
        rest = &after[end + 1..];
    }
    out
}

/// #3465 — keep the two hand-written texture-role lists in the docs
/// honest against the struct they describe.
///
/// `MaterialTextureSet`'s role vocabulary is documented in prose twice
/// (`docs/engine/nifal.md` and `.claude/commands/audit-nifal/SKILL.md`),
/// and the SKILL text is the checklist an auditor diffs `values()` against
/// — the one role walk the compiler does not protect. Both said "18 named
/// roles" long after the struct reached 22, so the checklist was missing
/// four roles for anyone auditing against it.
///
/// Scanning the docs from a test makes that self-maintaining: add a role
/// and forget the prose, and this fails with the count that is now true.
#[test]
fn documented_texture_role_list_matches_the_struct() {
    // Source of truth: the struct's own field list. Counted from the
    // declaration rather than a hardcoded number so this test cannot
    // drift the same way the prose did.
    const TYPES_SRC: &str = include_str!("../../../crates/nif/src/import/types/material.rs");
    let struct_body = TYPES_SRC
        .split_once("pub struct MaterialTextureSet<T> {")
        .expect("MaterialTextureSet must still be declared here")
        .1
        .split_once("\n}")
        .expect("unterminated struct")
        .0;
    let named_roles = struct_body
        .lines()
        .filter(|l| {
            let l = l.trim();
            l.starts_with("pub ") && l.ends_with(": T,")
        })
        .count();

    assert!(
        named_roles > 0,
        "field-scan found no roles — the struct's shape changed and this \
         test's parse needs updating, not silencing"
    );

    for (name, src) in [
        (
            "docs/engine/nifal.md",
            include_str!("../../../docs/engine/nifal.md"),
        ),
        (
            ".claude/commands/audit-nifal/SKILL.md",
            include_str!("../../../.claude/commands/audit-nifal/SKILL.md"),
        ),
        // #3904 — the original #3465 scan covered only the two copies
        // above, so these two drifted anyway and still said "18" once the
        // struct reached 22. `_audit-common.md` is the worse of the pair:
        // it is the layout authority every audit skill loads first, so a
        // wrong count there propagates into every future audit.
        (
            ".claude/commands/_audit-common.md",
            include_str!("../../../.claude/commands/_audit-common.md"),
        ),
        (
            ".claude/commands/audit-fo4/SKILL.md",
            include_str!("../../../.claude/commands/audit-fo4/SKILL.md"),
        ),
    ] {
        assert!(
            src.contains(&format!("{named_roles} named roles")),
            "{name} does not say \"{named_roles} named roles\" — \
             `MaterialTextureSet` has {named_roles}, and this prose is the \
             checklist the Dimension-8 role walk is audited against (#3465)"
        );
    }

    // The SKILL list is enumerated, so also pin every role by name: a
    // correct count with a wrong member is the failure mode that made
    // #3465 worth a test rather than a one-line edit.
    const SKILL_SRC: &str = include_str!("../../../.claude/commands/audit-nifal/SKILL.md");
    for line in struct_body.lines() {
        let line = line.trim();
        let Some(field) = line
            .strip_prefix("pub ")
            .and_then(|rest| rest.strip_suffix(": T,"))
        else {
            continue;
        };
        assert!(
            SKILL_SRC.contains(&format!("`{field}`")),
            "audit-nifal SKILL.md's role list omits `{field}` — an auditor \
             diffing `values()` against it would not notice that role \
             going missing (#3465)"
        );
    }
}

/// #2445 (MAT-D3-03) — a `Material`-less entity must not pass the
/// render-side gloss-slot gate. The spawn-side write-back early-returns
/// for such an entity, so if the render side binds anyway the two halves
/// of a pair documented as "cannot diverge" have done exactly that.
#[test]
fn normal_alpha_spec_binding_requires_a_material() {
    // Inputs that satisfy the shared predicate outright: lit kind, a
    // normal map bound, no dedicated gloss map, alpha-bearing normal.
    const KIND: u32 = 0;
    const NORMAL: u32 = 7;
    const GLOSS: u32 = 0;

    let material = Material {
        env_map_scale: 0.0,
        ..Material::default()
    };
    assert!(
        normal_alpha_spec_binding_applies(Some(&material), true, KIND, NORMAL, GLOSS),
        "the population this binding exists for must still bind"
    );
    assert!(
        !normal_alpha_spec_binding_applies(None, true, KIND, NORMAL, GLOSS),
        "a Material-less draw must not bind the gloss slot — its spawn-side \
         roughness counterpart never ran (#2445)"
    );

    // The pre-existing gates are untouched by the new guard.
    assert!(
        !normal_alpha_spec_binding_applies(Some(&material), false, KIND, NORMAL, GLOSS),
        "an alpha-less normal carries no per-pixel spec mask"
    );
    assert!(
        !normal_alpha_spec_binding_applies(Some(&material), true, 100, NORMAL, GLOSS),
        "glass/effect kinds own their optics"
    );
    assert!(
        !normal_alpha_spec_binding_applies(Some(&material), true, KIND, NORMAL, 9),
        "a dedicated gloss map wins over the normal-alpha fallback"
    );

    // #3567 — the same channel cannot be height AND a spec mask. Every
    // other input here is the binding population's own shape, so this
    // isolates the new term.
    let height_in_alpha = Material {
        env_map_scale: 0.0,
        parallax_height_in_alpha: true,
        ..Material::default()
    };
    assert!(
        !normal_alpha_spec_binding_applies(
            Some(&height_in_alpha),
            true,
            KIND,
            NORMAL,
            GLOSS
        ),
        "a normal alpha already claimed as parallax height (Oblivion's \
         APPLY_HILIGHT2 route, #3530) must not also be bound as the \
         per-pixel specular mask — the shader would multiply specular \
         strength by the height field (#3567)"
    );
}

/// #2826 (REN-D19-02) — `MAT_FLAG_MSN_HAS_AUTHORED_Z` must only be
/// asserted when the material is model-space-normal-mapped AND the
/// bound normal map's format carries alpha (the BC3 signal for a
/// three-channel `_msn`). Neither condition alone is sufficient: a
/// tangent-space alpha-carrying normal map (BC3 `_n`, not `_msn`)
/// must not set it, and a model-space map without alpha (BC1
/// `_msn`, the genuinely two-channel case) must keep reconstructing.
#[test]
fn msn_authored_z_requires_both_model_space_and_alpha() {
    assert!(msn_has_authored_z(true, true));
    assert!(!msn_has_authored_z(true, false));
    assert!(!msn_has_authored_z(false, true));
    assert!(!msn_has_authored_z(false, false));
}

/// #3198 — before the shared table existed, the CELL-side token set was
/// Skyrim vocabulary only (`rapid` / `waterfall` / `falls` / `river` /
/// `stream`), and **all 78 vanilla `FalloutNV.esm` WATR records classified
/// `Calm`**: FNV names its moving water `Creek*`. With `NAM0` and `NAM5`
/// absent from the FO3/FNV record set entirely, no signal could fire, so
/// `WaterFlow`, `foam_strength` and the flow-biased scroll — the whole
/// WATAL current half — were unreachable on the reference title.
#[test]
fn fnv_creek_records_classify_as_river_on_both_producers() {
    for edid in [
        "CreekWater01",
        "CreekWater02nv",
        "CreekWater02AVGnv",
        "CreekWater02nvbetter",
        "RockCreekEstatesWater",
    ] {
        assert_eq!(
            water_kind_from_cell_record_name(edid),
            WaterKind::River,
            "CELL producer: {edid}"
        );
        assert_eq!(
            water_kind_from_mesh_name(Some(edid)).0,
            WaterKind::River,
            "mesh producer: {edid}"
        );
    }
}

/// The arm must not be able to go dark again: at least one record from the
/// vanilla FNV roster has to classify non-`Calm`.
#[test]
fn some_vanilla_fnv_water_record_classifies_as_flowing() {
    // Verbatim EditorIDs from a byte-level GRUP walk of FalloutNV.esm.
    let roster = [
        "NVCleanWater",
        "WaterTypeUtility",
        "PPurityWater01Murky",
        "CreekWater02AVGnv",
        "Potomac",
        "ToxicSpillPuddle",
        "TenPenWaterFountain",
        "WaterTypeIrradiated",
    ];
    assert!(
        roster
            .iter()
            .any(|edid| water_kind_from_cell_record_name(edid) != WaterKind::Calm),
        "no vanilla FNV WATR EditorID classifies as flowing — the WATAL \
         current half is unreachable on the reference title again (#3198)"
    );
}

/// Tokens considered and rejected against the same census. These must stay
/// `Calm`: promoting standing water is the failure mode the conservative
/// default exists to prevent.
#[test]
fn rejected_tokens_stay_calm() {
    for edid in [
        "ToxicSpillPuddle",          // a puddle, not a spillway
        "WaterTypeQuantumColaSpill", // ditto
        "TenPenWaterFountain",       // a basin
        "VStripULFountain",
        "Potomac", // WRLD NAM2 default for 10 worldspaces
        "PotomacNRShallow",
        "WaterTypeUtility",
        "PPurityWater01Murky",
    ] {
        assert_eq!(
            water_kind_from_cell_record_name(edid),
            WaterKind::Calm,
            "{edid}"
        );
    }
}

/// The two producers disagreed on `canal` while they were two tables
/// (#3154). Any token must now resolve identically on both, except for the
/// deliberate `Waterfall` → `River` demotion the CELL path applies because
/// its planes are always horizontal.
#[test]
fn both_producers_share_one_token_table() {
    for name in [
        "canal",
        "creek",
        "river",
        "stream",
        "rapids",
        "MyCanalWater",
        "DefaultCreekWater",
    ] {
        assert_eq!(
            water_kind_from_cell_record_name(name),
            water_kind_from_mesh_name(Some(name)).0,
            "{name}"
        );
    }
    // The one intended divergence.
    assert_eq!(
        water_kind_from_mesh_name(Some("WaterfallSheet01")).0,
        WaterKind::Waterfall
    );
    assert_eq!(
        water_kind_from_cell_record_name("DLC2WaterFallingStream"),
        WaterKind::River
    );
}
