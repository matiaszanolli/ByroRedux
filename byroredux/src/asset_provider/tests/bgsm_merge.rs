//! MaterialProvider / BGSM merge (#493).
//!
//! Extracted from the 2051-LOC `asset_provider/tests.rs` (#2411 / TD1-010)
//! at the topic-divider comments that file already carried. Contents
//! unchanged.

use super::super::*;
use super::imported_mesh_with_material_path;
use byroredux_nif::import::ImportedMaterial;
use std::sync::Arc;

// ── MaterialProvider / BGSM merge (#493) ──────────────────────────
//
// The merge logic in `merge_external_material` has three moving parts:
//   1. Dispatch on `material_path` extension (.bgsm / .bgem / other)
//   2. For BGSM: walk the template chain child-first, fill empties
//   3. For BGEM: single-file fill, no inheritance
//
// We test part 2 + 3 directly against synthetic `ResolvedMaterial` /
// `BgemFile` values (bypassing archive IO which the `bgsm` crate's
// own tests cover). Part 1 is covered through the resolve_bgsm
// failure-dedup test below.

use byroredux_bgsm::template::ResolvedMaterial;
use byroredux_bgsm::{BgemFile, BgsmFile};

/// Same fill closure as `merge_external_material` so the tests verify
/// the exact precedence rule the prod helper uses.
fn fill(slot: &mut Option<String>, value: &str) -> bool {
    if slot.is_none() && !value.is_empty() {
        *slot = Some(value.to_string());
        true
    } else {
        false
    }
}

/// Walks a ResolvedMaterial chain child-first, filling the 6 slots
/// the prod merge helper writes for BGSM files. The slot set mirrors
/// `merge_external_material` exactly; the closure is inlined in prod
/// for a single allocation-free pass. The env row carries the #4428
/// `environment_mapping` gate so the mirror tracks the prod rule.
fn apply_bgsm_chain(
    resolved: &ResolvedMaterial,
    texture_path: &mut Option<String>,
    normal_map: &mut Option<String>,
    glow_map: &mut Option<String>,
    gloss_map: &mut Option<String>,
    env_map: &mut Option<String>,
    parallax_map: &mut Option<String>,
) {
    for step in resolved.walk() {
        fill(texture_path, &step.file.diffuse_texture);
        fill(normal_map, &step.file.normal_texture);
        fill(glow_map, &step.file.glow_texture);
        fill(gloss_map, &step.file.smooth_spec_texture);
        if step.file.base.environment_mapping {
            fill(env_map, &step.file.envmap_texture);
        }
        fill(parallax_map, &step.file.displacement_texture);
    }
}

#[test]
fn bgsm_merge_fills_only_empty_slots() {
    // NIF already authored a diffuse; BGSM should NOT overwrite it.
    let mut texture_path: Option<String> = Some("nif_diffuse.dds".into());
    let mut normal_map: Option<String> = None;
    let mut glow_map: Option<String> = None;
    let mut gloss_map: Option<String> = None;
    let mut env_map: Option<String> = None;
    let mut parallax_map: Option<String> = None;

    let bgsm = BgsmFile {
        diffuse_texture: "bgsm_diffuse.dds".into(),
        normal_texture: "bgsm_normal.dds".into(),
        glow_texture: "bgsm_glow.dds".into(),
        ..Default::default()
    };
    let resolved = ResolvedMaterial {
        file: bgsm,
        parent: None,
    };

    apply_bgsm_chain(
        &resolved,
        &mut texture_path,
        &mut normal_map,
        &mut glow_map,
        &mut gloss_map,
        &mut env_map,
        &mut parallax_map,
    );

    // NIF-authored field preserved.
    assert_eq!(texture_path.as_deref(), Some("nif_diffuse.dds"));
    // Empty slots filled.
    assert_eq!(normal_map.as_deref(), Some("bgsm_normal.dds"));
    assert_eq!(glow_map.as_deref(), Some("bgsm_glow.dds"));
}

#[test]
fn bgsm_merge_child_wins_over_parent() {
    let mut texture_path: Option<String> = None;
    let mut normal_map: Option<String> = None;
    let mut glow_map: Option<String> = None;
    let mut gloss_map: Option<String> = None;
    let mut env_map: Option<String> = None;
    let mut parallax_map: Option<String> = None;

    let child = BgsmFile {
        diffuse_texture: "child_diffuse.dds".into(),
        // child leaves normal empty → parent fills it
        ..Default::default()
    };
    let parent = BgsmFile {
        diffuse_texture: "parent_diffuse.dds".into(),
        normal_texture: "parent_normal.dds".into(),
        ..Default::default()
    };
    let resolved = ResolvedMaterial {
        file: child,
        parent: Some(Arc::new(ResolvedMaterial {
            file: parent,
            parent: None,
        })),
    };

    apply_bgsm_chain(
        &resolved,
        &mut texture_path,
        &mut normal_map,
        &mut glow_map,
        &mut gloss_map,
        &mut env_map,
        &mut parallax_map,
    );

    assert_eq!(texture_path.as_deref(), Some("child_diffuse.dds"));
    assert_eq!(normal_map.as_deref(), Some("parent_normal.dds"));
}

#[test]
fn bgem_merge_fills_effect_slots() {
    // BGEM has no template inheritance — single file.
    let mut texture_path: Option<String> = None;
    let mut normal_map: Option<String> = None;
    let mut env_mask: Option<String> = None;

    let bgem = BgemFile {
        base_texture: "effect_base.dds".into(),
        normal_texture: "effect_normal.dds".into(),
        envmap_mask_texture: "effect_mask.dds".into(),
        ..Default::default()
    };

    fill(&mut texture_path, &bgem.base_texture);
    fill(&mut normal_map, &bgem.normal_texture);
    fill(&mut env_mask, &bgem.envmap_mask_texture);

    assert_eq!(texture_path.as_deref(), Some("effect_base.dds"));
    assert_eq!(normal_map.as_deref(), Some("effect_normal.dds"));
    assert_eq!(env_mask.as_deref(), Some("effect_mask.dds"));
}

/// Regression for #1076 / FO4-D6-002 — BGSM v>2 standalone slots
/// (`specular_texture`, `lighting_texture`, `flow_texture`,
/// `wrinkles_texture`) must forward to `ImportedMesh`'s
/// `specular_map` / `lighting_map` / `flow_map` / `wrinkle_map`.
/// Pre-fix the parser decoded all four fields and the merge
/// dropped them on the floor — FO4 water surfaces lost their
/// flow direction, NPC skin lost wrinkle blending, PBR specular
/// fell back to the gloss_map's .r-only path.
#[test]
fn bgsm_merge_forwards_v2_plus_standalone_slots() {
    // Use the in-test `fill` helper (`Option<String>` variant)
    // that mirrors the prod merge's intern-and-set semantic.
    let mut specular_map: Option<String> = None;
    let mut lighting_map: Option<String> = None;
    let mut flow_map: Option<String> = None;
    let mut wrinkle_map: Option<String> = None;

    let bgsm = BgsmFile {
        specular_texture: "armor_specular.dds".into(),
        lighting_texture: "armor_lighting.dds".into(),
        flow_texture: "water_flow.dds".into(),
        wrinkles_texture: "ncr_wrinkles.dds".into(),
        ..Default::default()
    };

    // Mirror the prod loop body for the four new slots.
    fill(&mut specular_map, &bgsm.specular_texture);
    fill(&mut lighting_map, &bgsm.lighting_texture);
    fill(&mut flow_map, &bgsm.flow_texture);
    fill(&mut wrinkle_map, &bgsm.wrinkles_texture);

    assert_eq!(specular_map.as_deref(), Some("armor_specular.dds"));
    assert_eq!(lighting_map.as_deref(), Some("armor_lighting.dds"));
    assert_eq!(flow_map.as_deref(), Some("water_flow.dds"));
    assert_eq!(wrinkle_map.as_deref(), Some("ncr_wrinkles.dds"));
}

/// Regression for #2627 (SF-D9-2026-08-07-02) — the BGSM v<=2 legacy
/// texture list (envmap, glow, inner_layer, wrinkles, displacement) had
/// one slot the merge never forwarded, even though the sink
/// (`MaterialTextureSet::inner_layer`) is a live, populated role via
/// the NIF `BSLightingShaderProperty` multi-layer-parallax path. A BGSM
/// authoring its inner layer externally (Skyrim SE ice/glass, FO4
/// layered panes) rendered with the layer silently absent. Exercises
/// the real `merge_external_material` path, not a mirror of its loop.
#[test]
fn bgsm_merge_forwards_inner_layer_texture() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/inner_layer.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                inner_layer_texture: "effects/glass/icelayer.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    let handle = mesh
        .material
        .textures
        .inner_layer
        .expect("inner_layer_texture must reach MaterialTextureSet::inner_layer");
    assert_eq!(pool.resolve(handle), Some("effects/glass/icelayer.dds"));
}

#[test]
fn external_merge_records_only_the_roles_it_filled() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/provenance.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                diffuse_texture: "bgsm_diffuse.dds".into(),
                normal_texture: "bgsm_normal.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    mesh.material.textures.base_color = Some(pool.intern("inline_diffuse.dds"));

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(
        mesh.material.texture_sources.base_color,
        byroredux_nif::import::ImportedTextureSource::NifTextureSet,
        "the inline NIF role wins and keeps its source"
    );
    assert_eq!(
        mesh.material.texture_sources.normal,
        byroredux_nif::import::ImportedTextureSource::Bgsm,
        "the role filled by the external chain records BGSM provenance"
    );
}

#[test]
fn bgem_merge_records_effect_texture_provenance() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/provenance.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            base_texture: "effect_base.dds".into(),
            glow_texture: "effect_glow.dds".into(),
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(
        mesh.material.texture_sources.base_color,
        byroredux_nif::import::ImportedTextureSource::Bgem
    );
    assert_eq!(
        mesh.material.texture_sources.emissive,
        byroredux_nif::import::ImportedTextureSource::Bgem
    );
}

/// Regression for #1077 / FO4-D6-003 Phase 1 — BGSM-only shader
/// flags (`translucency`, `model_space_normals`) must forward to
/// `ImportedMesh`'s matching sinks. Pre-fix the parser decoded both
/// and the merge dropped them on the floor.
///
/// `is_pbr` is deliberately NOT asserted here — it isn't driven by
/// `forward_bgsm_phase1_flags` at all (see `merge_external_material`'s
/// BGSM arm, and `vanilla_bgsm_resolve_promotes_imported_material_to_pbr`
/// for its dedicated coverage after #2700).
///
/// #2702 (FO4-D2-03) — calls the real production function
/// (`forward_bgsm_phase1_flags`) instead of a hand-copied mirror of
/// its gate, so this test can actually fail when `merge_external_material`
/// diverges from it.
#[test]
fn bgsm_merge_forwards_phase1_shader_flags() {
    let bgsm = BgsmFile {
        translucency: true,
        model_space_normals: true,
        ..Default::default()
    };

    let mut material = ImportedMaterial::default();
    let mut touched = false;
    forward_bgsm_phase1_flags(&mut material, &bgsm, &mut touched);

    assert!(material.has_translucency);
    assert!(material.model_space_normals);
    assert!(touched);
}

/// Regression for #2607 (FO4-D7-02) — BGSM's v<8 rim / backlight /
/// subsurface group reached `ImportedMaterial`'s long-existing sinks, which
/// `translate_material` already forwards onto the canonical `Material`. Before
/// this, every BGSM-authored surface fed the (now unconditionally live, #1352)
/// Disney subsurface/rimlight lobe hardcoded zeros no matter what the artist
/// wrote.
#[test]
fn bgsm_merge_forwards_rim_and_subsurface_when_enabled() {
    let bgsm = BgsmFile {
        rim_lighting: true,
        rim_power: 4.5,
        back_light_power: 1.25,
        subsurface_lighting: true,
        subsurface_lighting_rolloff: 0.75,
        ..Default::default()
    };

    let mut material = ImportedMaterial::default();
    let (mut set_rim, mut set_subsurface, mut touched) = (false, false, false);
    forward_bgsm_rim_subsurface(
        &mut material,
        &bgsm,
        &mut set_rim,
        &mut set_subsurface,
        &mut touched,
    );

    assert_eq!(material.rimlight_power, 4.5);
    assert_eq!(
        material.backlight_power, 1.25,
        "backlight rides the rim enable bit — the format gives it none of its own"
    );
    assert_eq!(material.subsurface_rolloff, 0.75);
    assert!(touched);
}

/// The gate half of #2607, and the load-bearing one. The parser reads this
/// whole group ONLY on the `version < 8` branch — v>=8 spends those bytes on
/// the translucency suite — so a modern BGSM arrives with `rim_power = 2.0`
/// and `subsurface_lighting_rolloff = 0.3` still at their struct defaults,
/// never having been read off disk. Forwarding those would be fabrication.
/// The enable bools are false in exactly that case.
#[test]
fn bgsm_merge_does_not_forward_never_parsed_rim_defaults() {
    // Exactly what `BgsmFile::parse` leaves behind for a v>=8 file: the
    // enables never read (so `false`), the payloads still holding the seed
    // values the parse initializer sets before the version branch — 2.0 and
    // 0.3, from `crates/bgsm/src/bgsm.rs`. Written out rather than taken from
    // `BgsmFile::default()`, which zeroes them and so would not model the
    // never-parsed case this gate exists for.
    let bgsm = BgsmFile {
        base: byroredux_bgsm::BaseMaterial {
            version: 8,
            ..Default::default()
        },
        rim_lighting: false,
        rim_power: 2.0,
        back_light_power: 0.0,
        subsurface_lighting: false,
        subsurface_lighting_rolloff: 0.3,
        ..Default::default()
    };

    let mut material = ImportedMaterial::default();
    let (mut set_rim, mut set_subsurface, mut touched) = (false, false, false);
    forward_bgsm_rim_subsurface(
        &mut material,
        &bgsm,
        &mut set_rim,
        &mut set_subsurface,
        &mut touched,
    );

    assert_eq!(material.rimlight_power, 0.0);
    assert_eq!(material.backlight_power, 0.0);
    assert_eq!(material.subsurface_rolloff, 0.0);
    assert!(
        !touched,
        "a disabled group must not count as merged authored data"
    );
}

/// Child-first precedence, matching every other payload field in the walk:
/// a closer BGSM that authored the group wins, and an ancestor cannot
/// overwrite it.
#[test]
fn bgsm_merge_rim_subsurface_honors_child_first_chain() {
    let child = BgsmFile {
        rim_lighting: true,
        rim_power: 4.0,
        subsurface_lighting: true,
        subsurface_lighting_rolloff: 0.9,
        ..Default::default()
    };
    let parent = BgsmFile {
        rim_lighting: true,
        rim_power: 99.0,
        subsurface_lighting: true,
        subsurface_lighting_rolloff: 99.0,
        ..Default::default()
    };

    let mut material = ImportedMaterial::default();
    let (mut set_rim, mut set_subsurface, mut touched) = (false, false, false);
    for bgsm in [&child, &parent] {
        forward_bgsm_rim_subsurface(
            &mut material,
            bgsm,
            &mut set_rim,
            &mut set_subsurface,
            &mut touched,
        );
    }

    assert_eq!(material.rimlight_power, 4.0, "child must win");
    assert_eq!(material.subsurface_rolloff, 0.9, "child must win");
}

/// Regression for #2608 (FO4-D7-03) — the authored env-map mask scale reaches
/// `ImportedMaterial.env_map_scale`, which `translate_material` already
/// forwards to the canonical `Material`.
#[test]
fn bgsm_merge_forwards_authored_env_map_mask_scale() {
    let bgsm = BgsmFile {
        base: byroredux_bgsm::BaseMaterial {
            version: 2,
            environment_mapping: true,
            environment_mapping_mask_scale: 2.5,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut material = ImportedMaterial::default();
    let (mut set_scale, mut touched) = (false, false);
    forward_bgsm_env_map_scale(&mut material, &bgsm, &mut set_scale, &mut touched);

    assert_eq!(material.env_map_scale, 2.5);
    assert!(touched);
}

/// The gate half of #2608. From version 10 the `(environment_mapping,
/// environment_mapping_mask_scale)` bytes became `depth_bias`, and the parser
/// substitutes a synthetic `(false, 1.0)`. That 1.0 is not authored data:
/// forwarding it would put every modern BGSM above `resolve_pbr`'s
/// `env_map_scale > 0.3` arm, fabricating reflection intent that then drives
/// real roughness on the bulk of FO4 content.
#[test]
fn bgsm_merge_does_not_forward_synthetic_v10_env_map_scale() {
    let bgsm = BgsmFile {
        base: byroredux_bgsm::BaseMaterial {
            version: 10,
            environment_mapping: false,
            // Exactly what `parse_after_magic` substitutes on the v>=10 path.
            environment_mapping_mask_scale: 1.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut material = ImportedMaterial::default();
    let before = material.env_map_scale;
    let (mut set_scale, mut touched) = (false, false);
    forward_bgsm_env_map_scale(&mut material, &bgsm, &mut set_scale, &mut touched);

    assert_eq!(
        material.env_map_scale, before,
        "a never-parsed 1.0 must not reach the canonical material"
    );
    assert!(!touched);
}

/// Companion: with both flags `false` on the BGSM, the translucency /
/// model-space-normal mesh fields must stay at their defaults (a
/// `false` author doesn't override).
///
/// `is_pbr` is out of scope here — since #2700 it is unconditional on
/// any successful BGSM resolve (`merge_external_material`'s
/// `material.is_pbr = true`, not gated on any per-file bit), so a
/// `bgsm.pbr` value has no bearing on this test's fixture at all. See
/// `vanilla_bgsm_resolve_promotes_imported_material_to_pbr` for its
/// dedicated coverage.
#[test]
fn bgsm_merge_does_not_set_phase1_flags_from_false() {
    let bgsm = BgsmFile {
        translucency: false,
        model_space_normals: false,
        ..Default::default()
    };

    let mut material = ImportedMaterial::default();
    let mut touched = false;
    forward_bgsm_phase1_flags(&mut material, &bgsm, &mut touched);

    assert!(!material.has_translucency);
    assert!(!material.model_space_normals);
    assert!(
        !touched,
        "no flag flipped → forward fn must report untouched"
    );
}

/// Child-first precedence for `forward_bgsm_phase1_flags` — first
/// authored `true` in the BGSM template chain wins, mirroring the
/// texture-slot precedence (which the parser walks child-first). A
/// `false` (unauthored) child followed by a `true` parent template
/// must still flip the flag; the child authoring `false` must not
/// permanently lock the flag off for the rest of the chain walk.
///
/// (Previously this test exercised `pbr`'s chain-walk precedence
/// instead — moot since #2700 made `is_pbr` unconditional on any
/// BGSM resolve, not walked per-field. Repurposed onto `translucency`,
/// which is still genuinely gated per-field and had no dedicated
/// precedence coverage of its own.)
#[test]
fn bgsm_merge_phase1_flags_honor_child_first_chain() {
    let child = BgsmFile {
        translucency: false, // child doesn't author it
        ..Default::default()
    };
    let parent = BgsmFile {
        translucency: true, // parent template enables it
        ..Default::default()
    };
    let resolved = ResolvedMaterial {
        file: child,
        parent: Some(Arc::new(ResolvedMaterial {
            file: parent,
            parent: None,
        })),
    };

    let mut material = ImportedMaterial::default();
    let mut touched = false;
    for step in resolved.walk() {
        forward_bgsm_phase1_flags(&mut material, &step.file, &mut touched);
    }
    assert!(
        material.has_translucency,
        "parent's translucency=true must flow down when the child doesn't author it"
    );
    assert!(!material.model_space_normals);
}

/// Regression for FO4 BGSM glass / alpha-blended decals. FO4
/// moved per-material blend state out of `NiAlphaProperty` into
/// BGSM's `base.alpha_blend_mode`. Pre-fix the merge dropped
/// that tuple, leaving `ImportedMaterial.has_alpha = false` on
/// every BGSM-only glass pane → no `AlphaBlend` component
/// attached → `INSTANCE_FLAG_ALPHA_BLEND` never set → the
/// `MATERIAL_KIND_GLASS` classifier in `static_meshes.rs`
/// short-circuited and the panel rendered fully opaque
/// (visible symptom: Institute Bioscience glass too opaque,
/// no refraction, wrong tint). Pins:
///   1. `function > 0` → `has_alpha = true` + blend factors copied
///   2. `function == 0` (None) → no override (NIF-side value wins)
///
/// The three real `(function, src, dst)` tuples below are taken
/// directly from the reference implementation's
/// `ConvertAlphaBlendMode` (`Material-Editor:BaseMaterialFile.cs:363-387`),
/// not invented — see #1823, which replaced this test's prior
/// synthetic `(function=2, src=1, dst=1)` Additive fixture (a tuple
/// the reference parser never actually emits) that had masked the
/// #1651 blend-swap regression.
#[test]
fn bgsm_merge_forwards_alpha_blend_mode() {
    use ash::vk;
    use byroredux_bgsm::AlphaBlendMode;
    use byroredux_renderer::vulkan::pipeline::gamebryo_to_vk_blend_factor;

    // Mirror the prod merge's three writes for the alpha-blend block.
    // `bgsm_blend_to_gamebryo` is a narrowing cast, not a translation
    // (#1823) — `src_blend`/`dst_blend` are already Gamebryo-native.
    fn apply(bgsm: &BgsmFile, has_alpha: &mut bool, src: &mut u8, dst: &mut u8) {
        if bgsm.base.alpha_blend_mode.function > 0 {
            *has_alpha = true;
            *src = bgsm_blend_to_gamebryo(bgsm.base.alpha_blend_mode.src_blend);
            *dst = bgsm_blend_to_gamebryo(bgsm.base.alpha_blend_mode.dst_blend);
        }
    }

    // Case 1: Standard (function=1, src=6, dst=7) — Institute glass
    // case. Must produce (SRC_ALPHA, ONE_MINUS_SRC_ALPHA).
    let mut has_alpha = false;
    let mut src = 0u8;
    let mut dst = 0u8;
    let mut bgsm = BgsmFile::default();
    bgsm.base.alpha_blend_mode = AlphaBlendMode {
        function: 1,
        src_blend: 6,
        dst_blend: 7,
    };
    apply(&bgsm, &mut has_alpha, &mut src, &mut dst);
    assert!(has_alpha, "function=1 (Standard) must set has_alpha");
    assert_eq!(src, 6);
    assert_eq!(dst, 7);
    assert_eq!(
        gamebryo_to_vk_blend_factor(src, vk::BlendFactor::SRC_ALPHA),
        vk::BlendFactor::SRC_ALPHA
    );
    assert_eq!(
        gamebryo_to_vk_blend_factor(dst, vk::BlendFactor::ONE_MINUS_SRC_ALPHA),
        vk::BlendFactor::ONE_MINUS_SRC_ALPHA
    );

    // Case 2: Additive (function=1, src=6, dst=0) — the real reference
    // tuple for FO4 effect/glow-card BGEMs. Must produce
    // (SRC_ALPHA, ONE) — additive accumulation. #1651's swap turned
    // dst=0 into 1 (ZERO), corrupting this to an alpha-weighted
    // opaque overwrite instead of additive.
    let mut has_alpha = false;
    let mut src = 0u8;
    let mut dst = 0u8;
    let mut bgsm = BgsmFile::default();
    bgsm.base.alpha_blend_mode = AlphaBlendMode {
        function: 1,
        src_blend: 6,
        dst_blend: 0,
    };
    apply(&bgsm, &mut has_alpha, &mut src, &mut dst);
    assert!(has_alpha);
    assert_eq!(src, 6);
    assert_eq!(dst, 0);
    assert_eq!(
        gamebryo_to_vk_blend_factor(src, vk::BlendFactor::SRC_ALPHA),
        vk::BlendFactor::SRC_ALPHA
    );
    assert_eq!(
        gamebryo_to_vk_blend_factor(dst, vk::BlendFactor::ONE_MINUS_SRC_ALPHA),
        vk::BlendFactor::ONE,
        "Additive dst must resolve to ONE for accumulation"
    );

    // Case 3: Multiplicative (function=1, src=4, dst=1) — the real
    // reference tuple. Must produce (DST_COLOR, ZERO) — dst *= src.
    // #1651's swap turned dst=1 into 0 (ONE), leaking the destination
    // through instead of multiplying it out.
    let mut has_alpha = false;
    let mut src = 0u8;
    let mut dst = 0u8;
    let mut bgsm = BgsmFile::default();
    bgsm.base.alpha_blend_mode = AlphaBlendMode {
        function: 1,
        src_blend: 4,
        dst_blend: 1,
    };
    apply(&bgsm, &mut has_alpha, &mut src, &mut dst);
    assert!(has_alpha);
    assert_eq!(src, 4);
    assert_eq!(dst, 1);
    assert_eq!(
        gamebryo_to_vk_blend_factor(src, vk::BlendFactor::SRC_ALPHA),
        vk::BlendFactor::DST_COLOR
    );
    assert_eq!(
        gamebryo_to_vk_blend_factor(dst, vk::BlendFactor::ONE_MINUS_SRC_ALPHA),
        vk::BlendFactor::ZERO,
        "Multiplicative dst must resolve to ZERO so it doesn't leak through"
    );

    // Case 4: function=0 (None) — the BGSM authors no blend. Don't
    // flip has_alpha. (The production merge's `set_blend` guard is only
    // set by a step with function > 0, so a parent can still supply the
    // blend — pinned by `bgsm_blend_is_taken_from_the_first_chain_step_
    // that_authors_one`.)
    let mut has_alpha = false;
    let mut src = 6u8;
    let mut dst = 7u8;
    let bgsm = BgsmFile::default();
    assert_eq!(bgsm.base.alpha_blend_mode.function, 0);
    apply(&bgsm, &mut has_alpha, &mut src, &mut dst);
    assert!(!has_alpha, "function=0 must NOT set has_alpha");
    assert_eq!(src, 6, "src untouched when function=0");
    assert_eq!(dst, 7);
}

/// #6846 — the three vanilla blend triples, driven through the PRODUCTION
/// merge (`merge_external_material`), not a local copy of its writes: Standard
/// (6,7) and the two tuples a 0 <-> 1 swap (#1651 / #1823) corrupts, Additive
/// (6,0) and Multiplicative (4,1). Vanilla authors 81 Additive BGEMs and 8
/// Multiplicative files (4 BGSM + 4 BGEM).
#[test]
fn bgsm_and_bgem_blend_triples_survive_the_production_merge() {
    use byroredux_bgsm::AlphaBlendMode;
    let triples: [(u32, u32, u8, u8); 3] = [(6, 7, 6, 7), (6, 0, 6, 0), (4, 1, 4, 1)];
    for (src, dst, want_src, want_dst) in triples {
        let blend = AlphaBlendMode {
            function: 1,
            src_blend: src,
            dst_blend: dst,
        };

        let mut pool = byroredux_core::string::StringPool::new();
        let mut provider = MaterialProvider::new();
        let mut bgsm = BgsmFile::default();
        bgsm.base.alpha_blend_mode = blend;
        provider.insert_bgsm_for_test(
            "materials/tests/blend.bgsm",
            ResolvedMaterial {
                file: bgsm,
                parent: None,
            },
        );
        let mut mesh = imported_mesh_with_material_path(&mut pool, "materials/tests/blend.bgsm");
        assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
        assert!(mesh.material.has_alpha, "BGSM ({src},{dst}) must set has_alpha");
        assert_eq!(
            (mesh.material.src_blend_mode, mesh.material.dst_blend_mode),
            (want_src, want_dst),
            "BGSM blend ({src},{dst}) must pass through the merge unchanged"
        );

        let mut pool = byroredux_core::string::StringPool::new();
        let mut provider = MaterialProvider::new();
        let mut bgem = BgemFile::default();
        bgem.base.alpha_blend_mode = blend;
        provider.insert_bgem_for_test("materials/tests/blend.bgem", bgem);
        let mut mesh = imported_mesh_with_material_path(&mut pool, "materials/tests/blend.bgem");
        assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
        assert!(mesh.material.has_alpha, "BGEM ({src},{dst}) must set has_alpha");
        assert_eq!(
            (mesh.material.src_blend_mode, mesh.material.dst_blend_mode),
            (want_src, want_dst),
            "BGEM blend ({src},{dst}) must pass through the merge unchanged"
        );
    }
}

/// #6846 — the chain rule for the blend block: the first step (child-first)
/// that authors a blend (`function > 0`) wins and a parent cannot override it,
/// and a `function == 0` leaf does not clear a parent's blend (it authors
/// nothing, so the walk goes on).
#[test]
fn bgsm_blend_is_taken_from_the_first_chain_step_that_authors_one() {
    use byroredux_bgsm::AlphaBlendMode;
    let step = |function, src_blend, dst_blend, parent: Option<Arc<ResolvedMaterial>>| {
        let mut file = BgsmFile::default();
        file.base.alpha_blend_mode = AlphaBlendMode {
            function,
            src_blend,
            dst_blend,
        };
        ResolvedMaterial { file, parent }
    };
    let run = |resolved: ResolvedMaterial| {
        let mut pool = byroredux_core::string::StringPool::new();
        let mut provider = MaterialProvider::new();
        provider.insert_bgsm_for_test("materials/tests/chain_blend.bgsm", resolved);
        let mut mesh =
            imported_mesh_with_material_path(&mut pool, "materials/tests/chain_blend.bgsm");
        let _ = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);
        (
            mesh.material.has_alpha,
            mesh.material.src_blend_mode,
            mesh.material.dst_blend_mode,
        )
    };

    // Leaf Additive over a Standard parent: the leaf wins.
    let parent = Arc::new(step(1, 6, 7, None));
    assert_eq!(run(step(1, 6, 0, Some(parent))), (true, 6, 0));

    // function == 0 leaf over an Additive parent: the parent's blend applies.
    let parent = Arc::new(step(1, 6, 0, None));
    assert_eq!(run(step(0, 0, 0, Some(parent))), (true, 6, 0));

    // No step authors a blend: nothing is set, the material keeps its default factors.
    let unauthored = ImportedMaterial::default();
    let parent = Arc::new(step(0, 0, 0, None));
    assert_eq!(
        run(step(0, 0, 0, Some(parent))),
        (false, unauthored.src_blend_mode, unauthored.dst_blend_mode)
    );
}

/// #1823 — `bgsm_blend_to_gamebryo` performs no translation, only a
/// `u32 -> u8` narrowing cast. Pins the identity contract across the
/// full valid range (0..=10), specifically including `0`/`1` — the
/// #1651 regression swapped exactly those two, which corrupted the
/// real Additive (`dst=0`) and Multiplicative (`dst=1`) blend modes
/// (see `bgsm_merge_forwards_alpha_blend_mode`). Shared by the BGSM
/// and BGEM merge branches, so this pins the contract for both.
#[test]
fn bgsm_blend_to_gamebryo_is_identity_narrowing() {
    for v in 0u32..=10 {
        assert_eq!(
            bgsm_blend_to_gamebryo(v),
            v as u8,
            "must pass {v} through unchanged, no 0/1 swap"
        );
    }
}

/// Companion regression for the SIBLING half of #1076 — BGEM also
/// authors `specular_texture` and `lighting_texture` (BGEM does
/// not author flow / wrinkles per `bgem.rs`). Pre-fix the BGEM
/// merge dropped both, leaving FO4 effect shaders that authored
/// a per-texel specular layer rendering on NIF-fallback specular.
#[test]
fn bgem_merge_forwards_specular_and_lighting_slots() {
    let mut specular_map: Option<String> = None;
    let mut lighting_map: Option<String> = None;

    let bgem = BgemFile {
        specular_texture: "fx_specular.dds".into(),
        lighting_texture: "fx_lighting.dds".into(),
        ..Default::default()
    };

    fill(&mut specular_map, &bgem.specular_texture);
    fill(&mut lighting_map, &bgem.lighting_texture);

    assert_eq!(specular_map.as_deref(), Some("fx_specular.dds"));
    assert_eq!(lighting_map.as_deref(), Some("fx_lighting.dds"));
}

#[test]
fn legacy_bgem_transmissive_feature_bundle_selects_shared_glass() {
    use byroredux_bgsm::{AlphaBlendMode, BaseMaterial};

    // Vanilla FO4 PortADiner02.bgem (v2) predates `glass_enabled` but
    // authors the dome as a hard transparent, environment-mapped shell.
    let bgem = BgemFile {
        base: BaseMaterial {
            version: 2,
            alpha: 0.9,
            alpha_blend_mode: AlphaBlendMode {
                function: 1,
                src_blend: 6,
                dst_blend: 7,
            },
            z_buffer_write: false,
            z_buffer_test: true,
            two_sided: true,
            non_occluder: true,
            environment_mapping: true,
            ..Default::default()
        },
        envmap_texture: "Shared/Cubemaps/mipblur_DefaultOutside1.dds".into(),
        envmap_mask_texture: "SetDressing/FoodVendingMachines/PortADiner02_s.dds".into(),
        normal_texture: "SetDressing/FoodVendingMachines/PortADiner02_n.dds".into(),
        effect_lighting_enabled: true,
        falloff_enabled: true,
        ..Default::default()
    };

    assert!(bgem_uses_glass_behavior(&bgem));
    assert!(
        bgem_uses_thin_glass_behavior(&bgem),
        "Port-A-Diner's non-occluding dome must select thin shared glass"
    );
}

/// Regression for #2358: BGEM v10-v20 moved environment mapping out of the
/// shared prefix and into the subclass section. The classifier must consume
/// that modern field instead of the shared copy, which parses as false.
#[test]
fn v20_bgem_transmissive_bundle_reads_subclass_environment_mapping() {
    use byroredux_bgsm::{AlphaBlendMode, BaseMaterial};

    let bgem = BgemFile {
        base: BaseMaterial {
            version: 20,
            alpha: 0.9,
            alpha_blend_mode: AlphaBlendMode {
                function: 1,
                src_blend: 6,
                dst_blend: 7,
            },
            z_buffer_write: false,
            z_buffer_test: true,
            two_sided: true,
            non_occluder: true,
            environment_mapping: false,
            ..Default::default()
        },
        environment_mapping: true,
        envmap_texture: "Shared/Cubemaps/mipblur_DefaultOutside1.dds".into(),
        envmap_mask_texture: "Effects/Glass/glassmask.dds".into(),
        normal_texture: "Effects/Glass/glass_n.dds".into(),
        effect_lighting_enabled: true,
        falloff_enabled: true,
        ..Default::default()
    };

    assert!(bgem_uses_glass_behavior(&bgem));
    assert!(bgem_uses_thin_glass_behavior(&bgem));
}

/// Regression for #2700 (FO4-D2-01) — any successful BGSM resolve must
/// promote `ImportedMaterial.is_pbr`, matching #1352's original,
/// still-documented contract. `a0f75fc5` narrowed this to an explicit
/// `pbr` bit walked across the resolved template chain — measured live
/// at 0 of 6,616 vanilla FO4 BGSMs, so every vanilla surface silently
/// reverted to the legacy Lambert diffuse lobe with a green test suite
/// (the two prior tests this replaced) pinning exactly that regressed
/// behaviour as correct. Exercises the real `merge_external_material`
/// path against a plain vanilla-shaped BGSM fixture — neither the leaf
/// nor its template parent sets `pbr` — not a mirror of the gate.
#[test]
fn vanilla_bgsm_resolve_promotes_imported_material_to_pbr() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/vanilla.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                pbr: false, // vanilla FO4 content never sets this
                ..Default::default()
            },
            parent: Some(Arc::new(ResolvedMaterial {
                file: BgsmFile {
                    pbr: false,
                    ..Default::default()
                },
                parent: None,
            })),
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    assert!(!mesh.material.is_pbr);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.is_pbr,
        "any successful BGSM resolve must promote is_pbr regardless of the bgsm.pbr bit \
         (#1352 / #2700) — vanilla FO4 content never sets that bit, so gating on it left \
         is_pbr false on 100% of vanilla surfaces"
    );
}

/// Regression for #2366: the parsed v20+ BGEM PBR opt-in must reach the
/// canonical imported-material flag through the real merge path.
#[test]
fn bgem_effect_pbr_specular_promotes_imported_material_to_pbr() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/effect_pbr.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            base: byroredux_bgsm::BaseMaterial {
                version: 20,
                ..Default::default()
            },
            effect_pbr_specular: true,
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    assert!(!mesh.material.is_pbr);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.is_pbr,
        "BGEM effect_pbr_specular=true must promote ImportedMaterial.is_pbr"
    );
}

/// Regression for #2108 (SF-D9-01), real merge path: a BGEM that fills the
/// greyscale LUT slot WITHOUT authoring either enable bit
/// (`grayscale_to_palette_color` / `grayscale_to_palette_alpha`) must leave
/// `bgsm_greyscale_lut_enabled = false` — the slot is a legal,
/// always-serialized field, not itself an enable signal. `material_flags.rs`'s
/// `pack_imported_material_flags` gates `EFFECT_PALETTE_COLOR`/`ALPHA` on
/// this bit, not on the texture's presence.
#[test]
fn bgem_merge_leaves_palette_disabled_when_neither_enable_bit_is_authored() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/disabled_palette.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            grayscale_texture: "textures\\effects\\gradients\\fire.dds".into(),
            grayscale_to_palette_alpha: false,
            base: byroredux_bgsm::BaseMaterial {
                grayscale_to_palette_color: false,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.textures.greyscale_lut.is_some(),
        "the LUT texture slot must still fill — this fix does not touch texture forwarding"
    );
    assert!(
        !mesh.material.bgsm_greyscale_lut_enabled,
        "neither grayscale_to_palette_color nor _alpha was authored — the \
         remap must stay disabled despite the filled LUT slot (#2108)"
    );
}

/// Regression for #2609 (FO4-D7-04) — `from_bgsm` and
/// `bgsm_pbr_scalars_authored` mean different things, and the BGEM arm is
/// where they diverge.
///
/// Pre-split, `from_bgsm` was set identically on both arms while only the
/// BGSM arm populated `metalness_override`/`roughness_override`, so any
/// consumer reading it as "PBR scalars authored" — which is precisely what
/// #2606's fix needed — would be wrong on every effect material. The BGEM arm
/// keeps `from_bgsm` (it is load-bearing for the FO4-vs-Skyrim glass-keyword
/// discriminator, #2710) and must leave the scalar flag clear.
#[test]
fn bgem_merge_sets_provenance_but_not_the_scalar_authored_flag() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/scalar_flag.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(path, BgemFile::default());
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    assert!(
        mesh.material.from_bgsm,
        "provenance stays set on the BGEM arm — #2710's glass discriminator \
         depends on it"
    );
    assert!(
        !mesh.material.bgsm_pbr_scalars_authored,
        "BGEM authors no smoothness/specular, so it must not claim to have \
         authored PBR scalars (#2609)"
    );
    assert_eq!(
        (
            mesh.material.metalness_override,
            mesh.material.roughness_override
        ),
        (None, None),
        "the flag's meaning must match what the arm actually populated"
    );
}

/// The other half of #2609, and the one that keeps #2606's fix from becoming
/// a silent no-op: the BGSM arm must SET `bgsm_pbr_scalars_authored`, right
/// where it populates the two overrides the flag describes. If that write went
/// missing, every FO4 BGSM would fall back through the #2606 gate again with
/// nothing to catch it.
///
/// Drives the real `merge_external_material` BGSM arm via the seeded template
/// cache — not a mirror of its loop.
#[test]
fn bgsm_merge_sets_the_scalar_authored_flag_alongside_the_overrides() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/scalar_flag.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                specular_enabled: true,
                smoothness: 0.8,
                specular_color: [1.0, 1.0, 1.0],
                specular_mult: 1.0,
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    assert!(mesh.material.from_bgsm, "provenance");
    assert!(
        mesh.material.bgsm_pbr_scalars_authored,
        "the BGSM arm authored metalness/roughness, so the flag gating \
         #2606's overwrite must be set"
    );
    assert!(mesh.material.metalness_override.is_some());
    assert!(
        mesh.material.roughness_override.is_some(),
        "roughness = 1 - smoothness is exactly what #2606 protects"
    );
    // 1 - 0.8, clamped to the renderer's [0.04, 1.0] band.
    let roughness = mesh.material.roughness_override.unwrap();
    assert!(
        (roughness - 0.2).abs() < 1e-5,
        "authored smoothness must drive roughness; got {roughness}"
    );
}

/// #3639 — `smoothness == 1.0` lowers `roughness` to the renderer's 0.04
/// clamp floor (near-mirror dielectric). `triangle.frag` only modulates that
/// back up via the per-texel gloss map; with no `smooth_spec_texture`
/// anywhere in the template chain there's nothing to modulate with, so the
/// merge must fall back to a neutral roughness instead of leaving the
/// material pinned at the floor with no per-pixel escape.
#[test]
fn bgsm_merge_falls_back_to_neutral_roughness_when_smoothness_is_one_with_no_gloss_map() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/mirror_no_gloss.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                // The fallback covers the enabled arm only (#5012); the
                // `Default` false would route this through spec-off.
                specular_enabled: true,
                smoothness: 1.0,
                specular_color: [1.0, 1.0, 1.0],
                specular_mult: 1.0,
                smooth_spec_texture: String::new(),
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    assert_eq!(
        mesh.material.roughness_override,
        Some(byroredux_core::ecs::components::material::PbrMaterial::NO_SIGNAL_NEUTRAL.roughness),
        "a near-mirror BGSM with no gloss map uses the classifier's no-signal roughness (#6818)"
    );
}

/// Sibling of the fallback test above: when a gloss map DOES resolve, the
/// shader has per-pixel information to modulate with, so the merge must NOT
/// override the authored 0.04 floor. The leaf-authored case is here; the
/// template-parent case below (#5234) is the one the #3639 fallback's
/// position after the chain walk actually exists for.
#[test]
fn bgsm_merge_keeps_the_floor_when_smoothness_is_one_and_a_gloss_map_resolves() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/mirror_with_gloss.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                // #4654 — a near-mirror finish is only authored when the
                // specular block is ON (vanilla: 6,149 of 6,616 FO4 BGSMs).
                specular_enabled: true,
                smoothness: 1.0,
                specular_color: [1.0, 1.0, 1.0],
                specular_mult: 1.0,
                smooth_spec_texture: "textures/tests/gloss.dds".to_string(),
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    let roughness = mesh
        .material
        .roughness_override
        .expect("BGSM arm must still author roughness");
    assert!(
        (roughness - 0.04).abs() < 1e-5,
        "a resolvable gloss map means the shader CAN modulate the floor back \
         up per-pixel — the merge must leave it at 0.04, got {roughness}"
    );
}

/// #5234 — the #3639 fallback's whole reason to sit AFTER the chain walk:
/// the gloss map that disarms it can arrive from the template parent alone
/// (the leaf authors `smooth_spec_texture` empty, the parent supplies it).
/// The sibling above cannot catch a fallback that runs inside the walk or
/// keys on the leaf's own path — its fixture has the gloss on the leaf, so
/// both wrong placements still see "a gloss map somewhere". This one would
/// take 0.5 from either regression.
#[test]
fn bgsm_merge_keeps_the_floor_when_the_gloss_map_comes_from_the_template_parent() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/mirror_parent_gloss.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                // The leaf authors the near-mirror finish but NOT the gloss
                // map — only the parent's smooth_spec fills the slot.
                specular_enabled: true,
                smoothness: 1.0,
                specular_color: [1.0, 1.0, 1.0],
                specular_mult: 1.0,
                smooth_spec_texture: String::new(),
                ..Default::default()
            },
            parent: Some(Arc::new(ResolvedMaterial {
                file: BgsmFile {
                    smooth_spec_texture: "textures/tests/parent_gloss.dds".to_string(),
                    ..Default::default()
                },
                parent: None,
            })),
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    // The chain walk, not the leaf, supplied the slot — if this fails the
    // fixture is no longer exercising the after-the-walk placement at all.
    assert_eq!(
        pool.resolve(mesh.material.textures.smooth_spec.expect("parent gloss must fill the slot")),
        Some("textures/tests/parent_gloss.dds")
    );

    let roughness = mesh
        .material
        .roughness_override
        .expect("BGSM arm must still author roughness");
    assert!(
        (roughness - 0.04).abs() < 1e-5,
        "a gloss map resolved from the template parent is still a resolvable \
         gloss map — the fallback must stay disarmed and leave the floor at \
         0.04, got {roughness}"
    );
}

/// End-to-end companion for #2607/#2608 through the real merge: an authored
/// v<10 BGSM carrying rim, subsurface and env-mask values lands all of them on
/// `ImportedMaterial`. The extracted-function tests above pin the gates; this
/// pins that the merge loop actually calls them.
#[test]
fn bgsm_merge_forwards_rim_subsurface_and_env_scale_end_to_end() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/rim_env.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                rim_lighting: true,
                rim_power: 3.5,
                back_light_power: 0.5,
                subsurface_lighting: true,
                subsurface_lighting_rolloff: 0.6,
                base: byroredux_bgsm::BaseMaterial {
                    version: 2,
                    environment_mapping: true,
                    environment_mapping_mask_scale: 1.75,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    assert_eq!(mesh.material.rimlight_power, 3.5);
    assert_eq!(mesh.material.backlight_power, 0.5);
    assert_eq!(mesh.material.subsurface_rolloff, 0.6);
    assert_eq!(mesh.material.env_map_scale, 1.75);
}

/// The `grayscale_to_palette_color` enable bit alone (no alpha variant)
/// must forward to `bgsm_greyscale_lut_enabled = true` via the real merge
/// path, matching `pack_imported_material_flags`'s color-default branch.
#[test]
fn bgem_merge_forwards_color_enable_bit_via_real_merge() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/color_palette.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            grayscale_texture: "textures\\effects\\gradients\\electricity.dds".into(),
            grayscale_to_palette_alpha: false,
            base: byroredux_bgsm::BaseMaterial {
                grayscale_to_palette_color: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.bgsm_greyscale_lut_enabled,
        "grayscale_to_palette_color=true must forward to bgsm_greyscale_lut_enabled"
    );
    assert!(
        !mesh.material.bgsm_greyscale_lut_is_alpha,
        "color-only enable must not also select the alpha variant"
    );
}

/// Regression for #2643 (SF-D9-2026-08-07-04), real merge path: a BGEM
/// authoring BOTH the shared `grayscale_to_palette_color` bit and its own
/// `grayscale_to_palette_alpha` bit at once (the format permits this) must
/// forward BOTH `bgsm_greyscale_lut_color` and `bgsm_greyscale_lut_is_alpha`
/// as true, so `pack_imported_material_flags` packs both
/// `EFFECT_PALETTE_COLOR` and `EFFECT_PALETTE_ALPHA` instead of losing the
/// color variant to a mutually-exclusive choice.
#[test]
fn bgem_merge_forwards_both_palette_bits_when_both_authored() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/both_palette_bits.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            grayscale_texture: "textures\\effects\\gradients\\fire.dds".into(),
            grayscale_to_palette_alpha: true,
            base: byroredux_bgsm::BaseMaterial {
                grayscale_to_palette_color: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.bgsm_greyscale_lut_enabled,
        "either enable bit alone must already enable the remap"
    );
    assert!(
        mesh.material.bgsm_greyscale_lut_color,
        "grayscale_to_palette_color=true must forward even when the alpha bit is also set (#2643)"
    );
    assert!(
        mesh.material.bgsm_greyscale_lut_is_alpha,
        "grayscale_to_palette_alpha=true must forward even when the color bit is also set (#2643)"
    );
}

/// Inline FO4 `BSEffectShaderProperty` fixture for #4425: the NIF already
/// filled `effect_shader` (palette bits + an env-map scale the BGEM does not
/// author) and won the `greyscale_lut` role from its own greyscale texture.
fn inline_effect_mesh_with_nif_palette(
    pool: &mut byroredux_core::string::StringPool,
    path: &str,
) -> byroredux_nif::import::ImportedMesh {
    let mut mesh = imported_mesh_with_material_path(pool, path);
    mesh.material.textures.greyscale_lut = Some(pool.intern("textures\\nif_effect_lut.dds"));
    mesh.material.effect_shader = Some(byroredux_nif::import::BsEffectShaderData {
        effect_palette_color: true,
        effect_palette_alpha: true,
        env_map_scale: 0.5,
        ..Default::default()
    });
    mesh
}

/// Regression for #4425 (FO4-D2-2026-09-16-01): the BGEM merge used to
/// rebuild `effect_shader` from `Default`, erasing the NIF's SLSF1 palette
/// bits — the only place an effect shader carries them — and then skipped its
/// own palette capture because the NIF had already filled the LUT. 362 vanilla
/// FO4 effect shapes (e.g. `bldglasschunk07.nif` → `glasstile01.bgem`) packed
/// no palette flag despite a bound LUT. The merge must keep the NIF payload,
/// overwrite only the BGEM-authored fields, and still pack the remap.
#[test]
fn bgem_merge_keeps_nif_effect_palette_bits_and_packs_the_remap() {
    use byroredux_renderer::vulkan::material::material_flag::{
        EFFECT_PALETTE_ALPHA, EFFECT_PALETTE_COLOR,
    };
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/glasstile_palette.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            grayscale_texture: "textures\\effects\\gradients\\bgem_lut.dds".into(),
            base: byroredux_bgsm::BaseMaterial {
                grayscale_to_palette_color: true,
                ..Default::default()
            },
            falloff_start_angle: 0.25,
            soft_enabled: true,
            soft_depth: 8.0,
            ..Default::default()
        },
    );
    let mut mesh = inline_effect_mesh_with_nif_palette(&mut pool, path);
    let nif_lut = mesh.material.textures.greyscale_lut;

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    let effect = mesh.material.effect_shader.as_ref().expect("effect payload kept");
    assert!(effect.effect_palette_color && effect.effect_palette_alpha);
    assert_eq!(effect.env_map_scale, 0.5, "NIF-only fields must survive the merge");
    assert_eq!(effect.falloff_start_angle, 0.25, "BGEM-authored fields still win");
    assert!(effect.effect_soft);
    assert_eq!(effect.soft_falloff_depth, 8.0);
    assert_eq!(
        mesh.material.textures.greyscale_lut, nif_lut,
        "texture precedence is unchanged — the NIF's LUT still wins the role"
    );
    assert!(
        mesh.material.bgsm_greyscale_lut_enabled && mesh.material.bgsm_greyscale_lut_color,
        "the BGEM's own enable bit must not be skipped when the NIF filled the LUT"
    );

    let flags = crate::material_flags::pack_effect_shader_flags(mesh.material.effect_shader.as_ref())
        | crate::material_flags::pack_imported_material_flags(&mesh.material);
    assert_ne!(flags & EFFECT_PALETTE_COLOR, 0);
    assert_ne!(flags & EFFECT_PALETTE_ALPHA, 0);
}

/// #4425 — the other half: a NIF-filled LUT with NO NIF palette bits must
/// still pick up the BGEM's authored alpha remap (the mirror of the BGSM
/// arm's #3898 `nif_supplied_greyscale_lut` branch).
#[test]
fn bgem_palette_bits_survive_a_nif_supplied_greyscale_lut() {
    use byroredux_renderer::vulkan::material::material_flag::{
        EFFECT_PALETTE_ALPHA, EFFECT_PALETTE_COLOR,
    };
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/mist_palette_alpha.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            grayscale_texture: "textures\\effects\\gradients\\bgem_lut.dds".into(),
            grayscale_to_palette_alpha: true,
            ..Default::default()
        },
    );
    let mut mesh = inline_effect_mesh_with_nif_palette(&mut pool, path);
    if let Some(effect) = mesh.material.effect_shader.as_mut() {
        effect.effect_palette_color = false;
        effect.effect_palette_alpha = false;
    }

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    let flags = crate::material_flags::pack_effect_shader_flags(mesh.material.effect_shader.as_ref())
        | crate::material_flags::pack_imported_material_flags(&mesh.material);
    assert_ne!(flags & EFFECT_PALETTE_ALPHA, 0);
    assert_eq!(flags & EFFECT_PALETTE_COLOR, 0, "only the alpha variant was authored");
}

/// A BGEM with no NIF effect payload still starts from the identity payload.
#[test]
fn bgem_merge_without_nif_effect_payload_builds_one() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/no_nif_payload.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            soft_enabled: true,
            soft_depth: 4.0,
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    assert!(mesh.material.effect_shader.is_none());

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    let effect = mesh.material.effect_shader.as_ref().expect("payload built");
    assert!(effect.effect_soft);
    assert_eq!(effect.soft_falloff_depth, 4.0);
    assert!(!effect.effect_palette_color && !effect.effect_palette_alpha);
}

/// Regression for #2643 (SF-D9-2026-08-07-04), real merge path: a BGEM
/// authoring `envmap_texture`/`envmap_mask_texture` but leaving the
/// version-appropriate `env_mapping_enabled()` bit off must NOT fill
/// `textures.environment`/`environment_mask`. Pre-fix these filled
/// unconditionally, ignoring the same enable bit
/// `bgem_uses_glass_behavior` already consults.
#[test]
fn bgem_merge_skips_envmap_fill_when_env_mapping_disabled() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/envmap_disabled.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            base: byroredux_bgsm::BaseMaterial {
                environment_mapping: false, // v2 default reads the shared bit
                ..Default::default()
            },
            envmap_texture: "Shared/Cubemaps/mipblur_DefaultOutside1.dds".into(),
            envmap_mask_texture: "Effects/Glass/glassmask.dds".into(),
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.textures.environment.is_none(),
        "env_mapping_enabled()==false must skip the environment texture fill (#2643)"
    );
    assert!(
        mesh.material.textures.environment_mask.is_none(),
        "env_mapping_enabled()==false must skip the environment mask fill (#2643)"
    );
}

/// Sibling of the above with the enable bit ON — the envmap textures must
/// still fill via the real merge path.
#[test]
fn bgem_merge_fills_envmap_when_env_mapping_enabled() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/envmap_enabled.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            base: byroredux_bgsm::BaseMaterial {
                environment_mapping: true,
                ..Default::default()
            },
            envmap_texture: "Shared/Cubemaps/mipblur_DefaultOutside1.dds".into(),
            envmap_mask_texture: "Effects/Glass/glassmask.dds".into(),
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.textures.environment.is_some(),
        "env_mapping_enabled()==true must fill the environment texture (#2643)"
    );
    assert!(
        mesh.material.textures.environment_mask.is_some(),
        "env_mapping_enabled()==true must fill the environment mask (#2643)"
    );
}

/// #4654 (PAR-D5-2026-09-21-02) — `specular_enabled = false` zeroes the
/// forwarded specular colour and strength, keeps smoothness from
/// deriving glossiness, and leaves roughness to the NIF side instead of
/// `1 - smoothness` — mirroring the NIF-side disabled-NiSpecularProperty
/// handling (#696). The audit measured 467 FO4 + 653 FO76 BGSMs authored
/// off, mostly paintings/signage whose specular fields sit at full-strength
/// defaults.
///
/// #5012 — pinned with a NIF-side sentinel and smoothness 1.0 with no gloss
/// map, the exact shape (247 FO4 / 619 FO76 files) that the ungated #3639
/// near-mirror fallback used to rewrite to 0.5.
#[test]
fn bgsm_specular_disabled_zeroes_specular_and_keeps_nif_roughness() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/specular_disabled.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                specular_enabled: false,
                specular_color: [1.0, 1.0, 1.0],
                specular_mult: 1.0,
                smoothness: 1.0,
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    const NIF_ROUGHNESS: f32 = 0.73;
    mesh.material.roughness_override = Some(NIF_ROUGHNESS);
    assert!(mesh.material.textures.smooth_spec.is_none());
    let glossiness_before = mesh.material.glossiness;

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(
        mesh.material.specular_color,
        [0.0, 0.0, 0.0],
        "specular colour must be zeroed, not the authored default white (#4654)"
    );
    assert_eq!(
        mesh.material.specular_strength, 0.0,
        "specular strength must be zeroed (#4654)"
    );
    assert_ne!(
        mesh.material.glossiness, 100.0,
        "smoothness 1.0 must not derive glossiness when specular is off"
    );
    assert_eq!(
        mesh.material.glossiness, glossiness_before,
        "glossiness must keep whatever the NIF side authored — the disabled \
         specular block contributes nothing"
    );
    // Neither the near-mirror `1 - smoothness` = 0.04 the disabled block's
    // left-in-place smoothness 1.0 used to fabricate (#4654), nor the #3639
    // neutral 0.5 that the ungated fallback substituted for it (#5012).
    assert_eq!(
        mesh.material.roughness_override,
        Some(NIF_ROUGHNESS),
        "a disabled specular block derives no roughness: the NIF-side value \
         must survive the merge, including the #3639 fallback (#4654, #5012)"
    );
}

/// Merge `bgsm` over a mesh whose NIF-side classification is the recognisable
/// sentinel `NIF_METALNESS`, and translate the result the way the cell loader
/// does. Returns the merged mesh, the diffuse colour it started with, and the
/// canonical `Material` the renderer would receive.
///
/// Shared by the #4836 tests so each asserts on the same end-to-end path the
/// audit reproduced through (`merge_external_material` → `translate_material`)
/// rather than on the merge's intermediate state alone.
const NIF_METALNESS: f32 = 0.2;

fn merge_and_translate(
    path: &str,
    bgsm: BgsmFile,
) -> (
    byroredux_nif::import::ImportedMesh,
    [f32; 3],
    byroredux_core::ecs::components::material::Material,
) {
    merge_and_translate_over(path, bgsm, NIF_METALNESS)
}

/// [`merge_and_translate`] over an explicit NIF-side metalness, for the
/// keyword-classified inputs (`0.9` metal / `0.95` precious-metal arms).
fn merge_and_translate_over(
    path: &str,
    bgsm: BgsmFile,
    nif_metalness: f32,
) -> (
    byroredux_nif::import::ImportedMesh,
    [f32; 3],
    byroredux_core::ecs::components::material::Material,
) {
    use crate::material_translate::{translate_material, ResolvedPaths};
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: bgsm,
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    mesh.material.metalness_override = Some(nif_metalness);
    // Not white: the conductor tint blends toward the specular colour, so on
    // the default white diffuse a white specular would leave it unchanged and
    // every "no tint" assertion below would pass vacuously.
    mesh.material.diffuse_color = [0.2, 0.4, 0.6];
    let diffuse_before = mesh.material.diffuse_color;

    assert!(
        merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged()
    );
    let material = translate_material(
        &mesh.material,
        None,
        ResolvedPaths {
            textures: byroredux_nif::import::MaterialTextureSet::default(),
            material_path: None,
            source_base_color: None,
        },
        0,
    );
    (mesh, diffuse_before, material)
}

/// #4836 (REN-D6-2026-09-24-01) — the metalness half of #4654. `metalness` is
/// derived from the same specular block `specular_enabled = false` disables,
/// and on the `pbr` branch the authoring defaults (white, mult 1) derive 1.0:
/// a full conductor whose specular colour and strength were just zeroed, which
/// the shader renders as an ambient-only metal with no direct light. The audit
/// counted 405 of FO76's 25,888 BGSMs in exactly that state (posters,
/// magazines, signage); before #4654 the same inputs gave near-mirror chrome.
///
/// A disabled block authors a dielectric (#4941): metalness resolves to 0.0
/// rather than the NIF-side classification, and nothing downstream sees a
/// conductor.
#[test]
fn bgsm_specular_disabled_pbr_does_not_derive_a_conductor() {
    let (mesh, diffuse_before, material) = merge_and_translate(
        "materials/tests/specular_disabled_pbr.bgsm",
        BgsmFile {
            pbr: true,
            specular_enabled: false,
            specular_color: [1.0, 1.0, 1.0],
            specular_mult: 1.0,
            smoothness: 1.0,
            ..Default::default()
        },
    );
    assert_ne!(
        mesh.material.metalness_override,
        Some(1.0),
        "pbr F0 luminance of the disabled block's white default must not \
         become a full conductor (#4836)"
    );
    assert_eq!(
        mesh.material.metalness_override,
        Some(0.0),
        "a disabled specular block authors a dielectric (#4836 / #4941)"
    );
    assert_eq!(
        mesh.material.diffuse_color, diffuse_before,
        "the conductor diffuse tint is a consequence of derived metalness and \
         must not fire without one (#4836 / #1591)"
    );
    // The value the renderer actually receives.
    assert_eq!(material.metalness, 0.0);
    assert_eq!(
        (material.specular_strength, material.specular_color),
        (0.0, [0.0, 0.0, 0.0]),
        "the #4654 half still holds: specular itself stays zeroed"
    );
}

/// The legacy (`pbr = false`) branch has the same defect through saturation
/// instead of luminance: a disabled block whose authoring-default colour is
/// tinted derives metalness > 0.5 and tints the diffuse toward it. No vanilla
/// FO4 file hits it (0 of 467 spec-off), but the gate is one condition, and a
/// fix that covered only the `pbr` branch would leave the sibling open.
#[test]
fn bgsm_specular_disabled_legacy_tinted_spec_does_not_derive_a_conductor() {
    let (mesh, diffuse_before, material) = merge_and_translate(
        "materials/tests/specular_disabled_legacy.bgsm",
        BgsmFile {
            pbr: false,
            specular_enabled: false,
            specular_color: [1.0, 0.5, 0.2],
            specular_mult: 1.0,
            smoothness: 0.5,
            ..Default::default()
        },
    );
    assert_eq!(mesh.material.metalness_override, Some(0.0));
    assert_eq!(
        mesh.material.diffuse_color, diffuse_before,
        "no diffuse tint toward a disabled specular colour (#4836)"
    );
    assert_eq!(material.metalness, 0.0);
}

/// #4941 (REN-D6-2026-09-27-01) — the input #4836's fixture never reached: an
/// FO4 NIF that inlines a metal-keyword diffuse (`trimmetalresidential01_d`,
/// `wroughtiron01_d`) arrives keyword-classified at metalness 0.9 (0.95 for the
/// gold/silver/bronze/copper arm), and its BGSM disables specular. Deferring to
/// the NIF side kept that conductor while #4654 zeroed its specular, so 33
/// vanilla shapes — Sanctuary and Concord residential trim, wrought-iron
/// fences and gates — shaded at 10% diffuse with no highlight.
#[test]
fn bgsm_specular_disabled_overrides_a_keyword_metal_classification() {
    for (nif_metalness, path) in [
        (0.9, "materials/tests/trimmetalresidential01.bgsm"),
        (0.95, "materials/tests/goldtrim_specoff.bgsm"),
    ] {
        let (mesh, diffuse_before, material) = merge_and_translate_over(
            path,
            BgsmFile {
                pbr: false,
                specular_enabled: false,
                specular_color: [1.0, 1.0, 1.0],
                specular_mult: 1.0,
                smoothness: 1.0,
                ..Default::default()
            },
            nif_metalness,
        );
        assert_eq!(
            mesh.material.metalness_override,
            Some(0.0),
            "a spec-off BGSM must not keep the keyword classifier's {nif_metalness} \
             conductor guess (#4941)"
        );
        assert!(mesh.material.bgsm_pbr_scalars_authored);
        assert_eq!(mesh.material.diffuse_color, diffuse_before);
        assert_eq!(material.metalness, 0.0, "the renderer must receive a dielectric");
        assert_eq!(
            (material.specular_strength, material.specular_color),
            (0.0, [0.0, 0.0, 0.0]),
            "specular stays disabled (#4654)"
        );
    }
}

/// The control: with `specular_enabled = true` the derivation still runs on
/// both branches, so the gate cannot be satisfied by deleting the derivation
/// or by inverting the condition.
#[test]
fn bgsm_specular_enabled_still_derives_metalness_and_tints_conductors() {
    let (mesh, diffuse_before, material) = merge_and_translate(
        "materials/tests/specular_enabled_pbr.bgsm",
        BgsmFile {
            pbr: true,
            specular_enabled: true,
            specular_color: [1.0, 1.0, 1.0],
            specular_mult: 1.0,
            smoothness: 0.8,
            ..Default::default()
        },
    );
    assert_eq!(
        mesh.material.metalness_override,
        Some(1.0),
        "pbr F0 luminance 1.0 → full conductor when specular is enabled"
    );
    assert_ne!(
        mesh.material.diffuse_color, diffuse_before,
        "a derived conductor still gets the #1591 diffuse tint"
    );
    assert_eq!(material.metalness, 1.0);

    let (legacy, _, _) = merge_and_translate(
        "materials/tests/specular_enabled_legacy.bgsm",
        BgsmFile {
            pbr: false,
            specular_enabled: true,
            specular_color: [1.0, 0.5, 0.2],
            specular_mult: 1.0,
            smoothness: 0.5,
            ..Default::default()
        },
    );
    assert!(
        legacy.material.metalness_override.unwrap() > 0.5,
        "tinted legacy spec derives a conductor when specular is enabled"
    );
}

/// Regression for #4428 (FO4-D2-2026-09-16-02), real merge path: a BGSM
/// authoring `envmap_texture` but leaving `environment_mapping` off must
/// NOT fill `textures.environment`. Pre-fix the fill was unconditional —
/// the BGSM sibling of #2643 — so `triangle.frag` saw a non-zero
/// `envMapIndex`, classified the surface as explicit-environment, traced
/// an RT reflection ray and scaled it by `env_map_scale` (0 for every
/// non-Envmap shader type): wasted rays on 6,130+ vanilla shapes,
/// conductors losing the implicit path, and 173 shapes gaining
/// reflections the material disabled.
#[test]
fn bgsm_merge_skips_envmap_fill_when_env_mapping_disabled() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/envmap_disabled.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                base: byroredux_bgsm::BaseMaterial {
                    environment_mapping: false,
                    ..Default::default()
                },
                envmap_texture: "Shared/Cubemaps/mipblur_DefaultOutside1.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.textures.environment.is_none(),
        "environment_mapping == false must skip the environment fill (#4428)"
    );
}

/// Sibling with the enable bit ON — the legacy v<=2 cubemap still binds.
#[test]
fn bgsm_merge_fills_envmap_when_env_mapping_enabled() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/envmap_enabled.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                base: byroredux_bgsm::BaseMaterial {
                    environment_mapping: true,
                    ..Default::default()
                },
                envmap_texture: "Shared/Cubemaps/mipblur_DefaultOutside1.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert!(
        mesh.material.textures.environment.is_some(),
        "environment_mapping == true must fill the environment texture (#4428)"
    );
}

#[test]
fn closed_bgem_glass_does_not_select_thin_surface_behavior() {
    let bgem = BgemFile {
        glass_enabled: true,
        base: byroredux_bgsm::BaseMaterial {
            non_occluder: false,
            ..Default::default()
        },
        ..Default::default()
    };

    assert!(bgem_uses_glass_behavior(&bgem));
    assert!(!bgem_uses_thin_glass_behavior(&bgem));
}

#[test]
fn bgem_glass_forwards_authored_optics_and_overlay_roles() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/authored_glass.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            glass_enabled: true,
            glass_fresnel_color: [0.2, 0.4, 0.8],
            glass_refraction_scale_base: 0.09,
            glass_blur_scale_base: 0.25,
            glass_blur_scale_factor: 1.75,
            glass_roughness_scratch: "Effects/Glass/scratches.dds".into(),
            glass_dirt_overlay: "Effects/Glass/dirt.dds".into(),
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(mesh.material.glass_fresnel_color, [0.2, 0.4, 0.8]);
    assert_eq!(mesh.material.glass_refraction_scale, 0.09);
    assert_eq!(mesh.material.glass_blur_scale, 0.25);
    assert_eq!(mesh.material.glass_blur_scale_factor, 1.75);
    assert_eq!(
        mesh.material
            .textures
            .glass_roughness_scratch
            .and_then(|value| pool.resolve(value)),
        Some("effects/glass/scratches.dds")
    );
    assert_eq!(
        mesh.material
            .textures
            .glass_dirt_overlay
            .and_then(|value| pool.resolve(value)),
        Some("effects/glass/dirt.dds")
    );
}

#[test]
fn legacy_bgem_effect_cards_do_not_become_glass() {
    use byroredux_bgsm::{AlphaBlendMode, BaseMaterial};

    let fire = BgemFile {
        base: BaseMaterial {
            version: 2,
            alpha: 0.8,
            alpha_blend_mode: AlphaBlendMode {
                function: 1,
                src_blend: 6,
                dst_blend: 0,
            },
            z_buffer_write: false,
            two_sided: true,
            non_occluder: true,
            ..Default::default()
        },
        grayscale_texture: "Effects/Gradients/FireGradient.dds".into(),
        soft_enabled: true,
        ..Default::default()
    };

    assert!(!bgem_uses_glass_behavior(&fire));
}

/// Regression for #2626 (SF-D9-2026-08-07-01) — `base.refraction` is a
/// shared `BaseMaterial` screen-distortion bit (heat shimmer, cloaking
/// shells, force-field ripple, fire/plasma distortion), not a glass
/// signal, and it isn't version-gated the way `glass_enabled` is.
/// Pre-fix `refraction=true` alone short-circuited straight to glass
/// regardless of everything else — the issue's own fixture shape: no
/// `glass_enabled`, no lit-fresnel-falloff signal, no envmap stack.
#[test]
fn refraction_alone_does_not_select_glass_behavior() {
    use byroredux_bgsm::BaseMaterial;

    let distortion_card = BgemFile {
        base: BaseMaterial {
            refraction: true,
            ..Default::default()
        },
        effect_lighting_enabled: false,
        ..Default::default()
    };

    assert!(
        !bgem_uses_glass_behavior(&distortion_card),
        "a bare refraction bit (heat shimmer / cloaking / fire distortion) \
         must not classify as glass"
    );
}

/// Regression for #1358 — BGEM `base_color` / `base_color_scale` must
/// forward to `mesh.material.emissive_color` / `mesh.material.emissive_mult` with
/// `emissive_source = EmissiveSource::Effect`. Pre-fix the BGEM merge
/// set `emissive_color = bgem.emittance_color` (a separate v≥11
/// additive glow) and left `emissive_mult = 0.0` and
/// `emissive_source = None`, causing all FO4 effect surfaces (fire,
/// electricity, plasma, neon signs) to render white instead of their
/// authored tint.
#[test]
fn bgem_merge_forwards_base_color_as_emissive() {
    use byroredux_bgsm::BgemFile;
    use byroredux_core::ecs::components::material::EmissiveSource;

    let bgem = BgemFile {
        base_color: [0.8, 0.2, 0.1],
        base_color_scale: 2.5,
        emittance_color: [0.0, 1.0, 0.0], // distinct — must NOT be forwarded
        ..Default::default()
    };

    // Mirror the prod assignment from the BGEM branch.
    let emissive_color = bgem.base_color;
    let emissive_mult = bgem.base_color_scale;
    let emissive_source = EmissiveSource::Effect;

    assert_eq!(emissive_color, [0.8, 0.2, 0.1]);
    assert!((emissive_mult - 2.5).abs() < f32::EPSILON);
    assert!(
        matches!(emissive_source, EmissiveSource::Effect),
        "BGEM emissive_source must be Effect, not Material or Lighting"
    );
    // emittance_color must NOT be used as the primary emissive
    assert_ne!(emissive_color, bgem.emittance_color);
}

/// Regression for the FO4 HalluciGen gas-lab white-out — BGEM
/// `soft`/`soft_depth` must forward to `mesh.material.effect_shader` so
/// `material_translate` builds `soft_falloff_depth` + MAT_FLAG_EFFECT_SOFT
/// for the soft-particle depth fade in triangle.frag. Pre-fix only the NIF
/// `BSEffectShaderProperty` path populated these, so every FO4 BGEM
/// mist / steam / beam volume (`soft = true` in the authored file)
/// rendered with no depth feather and stacked to an opaque white-out.
#[test]
fn bgem_merge_forwards_soft_particle_depth() {
    use byroredux_bgsm::BgemFile;
    use byroredux_nif::import::BsEffectShaderData;
    use byroredux_renderer::vulkan::material::material_flag::EFFECT_SOFT;

    let bgem = BgemFile {
        soft_enabled: true,
        soft_depth: 200.0,
        effect_lighting_enabled: true,
        lighting_influence: 1.0,
        falloff_start_angle: 0.5,
        falloff_stop_angle: 0.2,
        falloff_start_opacity: 0.9,
        falloff_stop_opacity: 0.1,
        ..Default::default()
    };

    // Mirror the prod assignment from the BGEM branch.
    let es = BsEffectShaderData {
        falloff_start_angle: bgem.falloff_start_angle,
        falloff_stop_angle: bgem.falloff_stop_angle,
        falloff_start_opacity: bgem.falloff_start_opacity,
        falloff_stop_opacity: bgem.falloff_stop_opacity,
        soft_falloff_depth: bgem.soft_depth,
        effect_soft: bgem.soft_enabled,
        effect_lit: bgem.effect_lighting_enabled,
        lighting_influence: (bgem.lighting_influence.clamp(0.0, 1.0) * 255.0).round() as u8,
        ..Default::default()
    };

    assert!(
        (es.soft_falloff_depth - 200.0).abs() < f32::EPSILON,
        "soft_depth must forward to soft_falloff_depth"
    );
    assert!(es.effect_soft, "soft_enabled must map to effect_soft");
    assert_eq!(
        es.lighting_influence, 255,
        "1.0 influence → 255 on u8 payload"
    );
    let flags = crate::material_flags::pack_effect_shader_flags(Some(&es));
    assert_ne!(
        flags & EFFECT_SOFT,
        0,
        "EFFECT_SOFT must be packed so the shader's soft-fade branch fires"
    );
}

/// Regression for #1585 / F6 — `geometry_csg` must open + resolve the
/// `<Plugin> - Geometry.csg` companion ONCE per plugin across N precombine
/// cell-loads, caching even the negative (no-CSG) result so a plugin
/// without a companion blob isn't re-stat'd on every cell. Pre-fix
/// `spawn_precombined_meshes` called `open_geometry_csg` unconditionally
/// per cell, re-parsing the chunk table and discarding the warm zlib cache.
#[test]
fn geometry_csg_caches_result_across_cell_loads() {
    let mut mp = MaterialProvider::new();
    // No companion `… - Geometry.csg` exists beside this path → None.
    let plugin = "/nonexistent/does-not-exist/Fallout4.esm";

    assert!(mp.geometry_csg(plugin).is_none());
    assert_eq!(
        mp.csg_cache.len(),
        1,
        "the negative result is cached under the plugin key"
    );
    // A second (and Nth) precombine cell-load is a pure cache hit — no
    // re-open, no re-stat, no chunk-table re-parse.
    assert!(mp.geometry_csg(plugin).is_none());
    assert_eq!(
        mp.csg_cache.len(),
        1,
        "second call hits cache; no new probe of the missing CSG"
    );
}

/// Regression for #1453 — BGEM `grayscale_texture` (palette/gradient LUT
/// for fire-gradient, electricity-gradient, magic VFX) must forward to
/// `mesh.bgsm_greyscale_lut_path`. Pre-fix the field was silently dropped,
/// so effect materials that relied on a colour-ramp palette rendered
/// without the LUT lookup.
#[test]
fn bgem_merge_forwards_grayscale_texture_as_lut_path() {
    use byroredux_bgsm::BgemFile;

    let bgem = BgemFile {
        grayscale_texture: "textures\\effects\\gradients\\fire_gradient.dds".into(),
        ..Default::default()
    };

    // Mirror the prod assignment from the BGEM branch.
    let mut lut_path: Option<String> = None;
    if lut_path.is_none() && !bgem.grayscale_texture.is_empty() {
        lut_path = Some(bgem.grayscale_texture.clone());
    }

    assert_eq!(
        lut_path.as_deref(),
        Some("textures\\effects\\gradients\\fire_gradient.dds"),
        "BGEM grayscale_texture must be forwarded to bgsm_greyscale_lut_path"
    );

    // An empty grayscale_texture must NOT overwrite an already-set path.
    let bgem_empty = BgemFile {
        grayscale_texture: String::new(),
        ..Default::default()
    };
    let original_path = lut_path.clone();
    if lut_path.is_none() && !bgem_empty.grayscale_texture.is_empty() {
        lut_path = Some(bgem_empty.grayscale_texture.clone());
    }
    assert_eq!(
        lut_path, original_path,
        "empty texture must not clobber existing path"
    );
}

/// Regression for #1580 — BGEM's `grayscale_to_palette_alpha` bool must
/// forward alongside the LUT path so `pack_imported_material_flags` (in
/// `material_flags.rs`) can pick `EFFECT_PALETTE_ALPHA` over the color
/// default. Pre-fix the bool had zero consumers outside the parser.
#[test]
fn bgem_merge_forwards_grayscale_to_palette_alpha_bool() {
    use byroredux_bgsm::BgemFile;

    let bgem = BgemFile {
        grayscale_texture: "textures\\effects\\gradients\\electricity.dds".into(),
        grayscale_to_palette_alpha: true,
        ..Default::default()
    };

    // Mirror the prod assignment from the BGEM branch.
    let mut lut_path: Option<String> = None;
    let mut lut_is_alpha = false;
    if lut_path.is_none() && !bgem.grayscale_texture.is_empty() {
        lut_path = Some(bgem.grayscale_texture.clone());
        lut_is_alpha = bgem.grayscale_to_palette_alpha;
    }

    assert_eq!(
        lut_path.as_deref(),
        Some("textures\\effects\\gradients\\electricity.dds")
    );
    assert!(
        lut_is_alpha,
        "grayscale_to_palette_alpha=true must forward to bgsm_greyscale_lut_is_alpha"
    );

    // BGSM never authors an alpha variant — a BGSM-only path stays color.
    let bgem_color_only = BgemFile {
        grayscale_texture: "textures\\effects\\gradients\\fire.dds".into(),
        grayscale_to_palette_alpha: false,
        ..Default::default()
    };
    let mut lut_path2: Option<String> = None;
    let mut lut_is_alpha2 = false;
    if lut_path2.is_none() && !bgem_color_only.grayscale_texture.is_empty() {
        lut_path2 = Some(bgem_color_only.grayscale_texture.clone());
        lut_is_alpha2 = bgem_color_only.grayscale_to_palette_alpha;
    }
    assert!(lut_path2.is_some());
    assert!(
        !lut_is_alpha2,
        "default BGEM/BGSM path must stay the color variant"
    );
}

/// Every failing-to-resolve path logs at most once, so a broken
/// material in a 1000-REFR cell doesn't spam the log.
#[test]
fn failed_path_set_dedups_warnings() {
    let mut provider = MaterialProvider::new();
    // No archives registered → every resolve_bgsm fails at the
    // archive read step. The failed_paths set grows on the first
    // call only.
    let before = provider.failed_paths.len();
    let _ = provider.resolve_bgsm("materials/absent.bgsm");
    let _ = provider.resolve_bgsm("materials/absent.bgsm");
    let _ = provider.resolve_bgsm("materials/absent.bgsm");
    let after = provider.failed_paths.len();
    assert_eq!(after, before + 1);
}

/// Regression for #2601 — a BGSM resolve failure reached through the
/// real `merge_external_material` path (not `resolve_bgsm` called
/// directly, as the sibling test above does) must be diagnosably
/// distinct from "material is authored non-PBR": both silently return
/// `MergeOutcome::Unresolved` and leave the mesh at its NIF-native
/// keyword-classified fallback, but only a genuine resolve failure
/// should populate `MaterialProvider::failed_paths` — the queryable,
/// deduplicated record a developer can inspect (via a future debug
/// surface, or directly in-process) to confirm "this mesh's chrome
/// look is a broken BGSM reference, not intentional legacy authoring".
#[test]
fn merge_external_material_records_bgsm_resolve_failure() {
    let mut pool = byroredux_core::string::StringPool::new();
    // No archives registered on this provider — the path is dispatched
    // as BGSM (by extension) but can never resolve.
    let path = "materials/tests/broken.bgsm";
    let mut provider = MaterialProvider::new();
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(provider.failed_paths.is_empty());
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);
    assert_eq!(outcome, MergeOutcome::Unresolved);
    assert!(
        !provider.failed_paths.is_empty(),
        "a genuine BGSM resolve failure through the real merge path must be \
         recorded in failed_paths — the diagnostic signal distinguishing it \
         from a mesh that legitimately has no material_path at all"
    );
}

/// BGEM sibling of the above — same silent-Unresolved shape, same fix.
#[test]
fn merge_external_material_records_bgem_resolve_failure() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/broken.bgem";
    let mut provider = MaterialProvider::new();
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(provider.failed_paths.is_empty());
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);
    assert_eq!(outcome, MergeOutcome::Unresolved);
    assert!(
        !provider.failed_paths.is_empty(),
        "a genuine BGEM resolve failure through the real merge path must be \
         recorded in failed_paths, same as the BGSM arm"
    );
}

/// A mesh with NO `material_path` at all is the legitimate case this
/// diagnostic must NOT fire for — it is not a failure, it's a mesh
/// that was never routed through BGSM/BGEM in the first place.
#[test]
fn merge_external_material_no_material_path_does_not_record_a_failure() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    let mut material = ImportedMaterial::default();
    assert!(material.material_path.is_none());

    let outcome = merge_external_material(&mut material, &mut provider, &mut pool, &|_| false);
    assert_eq!(outcome, MergeOutcome::Unresolved);
    assert!(
        provider.failed_paths.is_empty(),
        "no material_path is not a resolve failure — must not be conflated \
         with a broken BGSM/BGEM reference"
    );
}

/// `build_material_provider` on CLI args without `--materials-ba2`
/// returns an empty provider — the merge helper short-circuits
/// when the archive lookup fails, so pre-FO4 content pays zero cost.
#[test]
fn build_material_provider_without_args_is_empty() {
    let provider = build_material_provider(&[]);
    assert!(provider.archives.is_empty());
}

/// `build_script_provider` without `--scripts-bsa` yields an empty
/// provider whose every `.pex` lookup misses — the attach path then
/// skips the VMAD branch (the `is_empty` fast-out) and falls through
/// exactly like an unregistered SCPT. No game data needed.
#[test]
fn build_script_provider_without_args_is_empty_and_misses() {
    let provider = build_script_provider(&[]);
    assert!(provider.is_empty());
    assert!(provider.extract_pex("DA10MainDoorScript").is_none());
}

#[test]
fn legacy_script_principal_is_portable_and_archive_scoped() {
    let first = legacy_script_principal("/games/Data/My Mod - Scripts.bsa");
    let relocated = legacy_script_principal("D:\\Portable\\Data\\MY MOD - SCRIPTS.BSA");
    let other = legacy_script_principal("/games/Data/Other Mod - Scripts.bsa");

    assert_eq!(first, relocated);
    assert_ne!(first, other);
    assert!(first.as_str().starts_with("legacy.scripts.my-mod-scripts."));
}

/// The `.pex` archive-key normalisation: a bare VMAD-authored script
/// name resolves to `scripts\<lower>.pex`, and names that already
/// carry the folder / extension / forward-slashes are idempotent.
#[test]
fn pex_archive_path_normalises_every_authored_form() {
    // Bare name (the common VMAD case).
    assert_eq!(
        pex_archive_path("DA10MainDoorScript"),
        "scripts\\da10maindoorscript.pex"
    );
    // Already lowercase + folder + extension → unchanged.
    assert_eq!(
        pex_archive_path("scripts\\da10maindoorscript.pex"),
        "scripts\\da10maindoorscript.pex"
    );
    // Extension present, folder missing.
    assert_eq!(pex_archive_path("MyScript.pex"), "scripts\\myscript.pex");
    // Forward slashes are converted to the archive's backslashes.
    assert_eq!(
        pex_archive_path("scripts/Sub/MyScript"),
        "scripts\\sub\\myscript.pex"
    );
    // Mixed case folded.
    assert_eq!(pex_archive_path("FXShader"), "scripts\\fxshader.pex");
}

/// Regression for #583 / #1454 / #1455 — synthetic BGSM template chain
/// exercises child-first scalar precedence inline with the prod helper
/// body. Child authors `emit_enabled=true` + distinct emissive, specular,
/// glossiness, alpha, UV, fresnel_power, grayscale_to_palette_scale, and
/// two_sided; parent authors different values. The child's scalar values
/// must win; parent must contribute only fields the child left at its
/// default.
///
/// This mirrors the prod `merge_external_material` scalar body (minus the
/// archive-read step); any future drift between the two surfaces here.
#[test]
fn bgsm_merge_forwards_scalars_child_first() {
    use byroredux_bgsm::template::ResolvedMaterial;
    use byroredux_bgsm::{BaseMaterial, BgsmFile};
    use std::sync::Arc;

    let child = BgsmFile {
        base: BaseMaterial {
            alpha: 0.25,
            u_offset: 0.1,
            v_offset: 0.2,
            u_scale: 2.0,
            v_scale: 3.0,
            two_sided: true,
            ..Default::default()
        },
        emit_enabled: true,
        emittance_color: [1.0, 0.5, 0.25],
        emittance_mult: 7.0,
        specular_color: [0.9, 0.8, 0.7],
        specular_mult: 3.5,
        smoothness: 0.85,
        fresnel_power: 3.5, // non-default; must win over parent's 9.0
        grayscale_to_palette_scale: 0.75, // non-default; must win over parent's 2.5
        ..Default::default()
    };
    let parent = BgsmFile {
        base: BaseMaterial {
            alpha: 0.5,
            u_offset: 99.0, // must NOT win
            ..Default::default()
        },
        emit_enabled: true,
        emittance_color: [0.0, 0.0, 0.0],
        emittance_mult: 0.0,
        specular_mult: 0.01,             // must NOT win
        smoothness: 0.01,                // must NOT win
        fresnel_power: 9.0,              // must NOT win
        grayscale_to_palette_scale: 2.5, // must NOT win
        ..Default::default()
    };
    let resolved = ResolvedMaterial {
        file: child,
        parent: Some(Arc::new(ResolvedMaterial {
            file: parent,
            parent: None,
        })),
    };

    // Replicate the scalar-forwarding half of merge_external_material
    // inline. Mesh starts with engine defaults so every write below
    // is the BGSM path overriding a fallback.
    let mut emissive_color = [0.0f32; 3];
    let mut emissive_mult = 0.0f32;
    let mut specular_color = [1.0f32; 3];
    let mut specular_strength = 1.0f32;
    let mut glossiness = 0.0f32;
    let mut mat_alpha = 1.0f32;
    let mut uv_offset = [0.0f32; 2];
    let mut uv_scale = [1.0f32; 2];
    let mut two_sided = false;
    let mut is_decal = false;
    let mut fresnel_power = 5.0f32;
    let mut grayscale_to_palette_scale = 1.0f32;

    let mut set_emissive = false;
    let mut set_specular = false;
    let mut set_glossiness = false;
    let mut set_alpha = false;
    let mut set_uv = false;
    let mut set_fresnel = false;
    let mut set_palette_scale = false;
    for step in resolved.walk() {
        let bgsm = &step.file;
        if !set_emissive && bgsm.emit_enabled {
            emissive_color = bgsm.emittance_color;
            emissive_mult = bgsm.emittance_mult;
            set_emissive = true;
        }
        if !set_specular {
            specular_color = bgsm.specular_color;
            specular_strength = bgsm.specular_mult;
            set_specular = true;
        }
        if !set_glossiness {
            // Mirror of the production conversion (`bgsm.smoothness * 100.0`)
            // — 0–1 smoothness on the BGSM side becomes 0–100 glossiness
            // on the Material side.
            glossiness = bgsm.smoothness * 100.0;
            set_glossiness = true;
        }
        if !set_fresnel {
            fresnel_power = bgsm.fresnel_power;
            set_fresnel = true;
        }
        if !set_palette_scale {
            grayscale_to_palette_scale = bgsm.grayscale_to_palette_scale;
            set_palette_scale = true;
        }
        if !set_alpha {
            mat_alpha = bgsm.base.alpha;
            set_alpha = true;
        }
        if !set_uv {
            uv_offset = [bgsm.base.u_offset, bgsm.base.v_offset];
            uv_scale = [bgsm.base.u_scale, bgsm.base.v_scale];
            set_uv = true;
        }
        if bgsm.base.two_sided {
            two_sided = true;
        }
        if bgsm.base.decal {
            is_decal = true;
        }
    }

    // Child values must win.
    assert_eq!(emissive_color, [1.0, 0.5, 0.25]);
    assert_eq!(emissive_mult, 7.0);
    assert_eq!(specular_color, [0.9, 0.8, 0.7]);
    assert_eq!(specular_strength, 3.5);
    // BGSM smoothness 0.85 → 85.0 on the Material 0–100 scale.
    assert_eq!(glossiness, 85.0);
    assert_eq!(mat_alpha, 0.25);
    assert_eq!(uv_offset, [0.1, 0.2]);
    assert_eq!(uv_scale, [2.0, 3.0]);
    // #1454 — child's non-default fresnel wins over parent's 9.0.
    assert!((fresnel_power - 3.5).abs() < f32::EPSILON);
    // #1455 — child's non-default palette scale wins over parent's 2.5.
    assert!((grayscale_to_palette_scale - 0.75).abs() < f32::EPSILON);
    // Boolean OR across the chain — child authored true.
    assert!(two_sided);
    assert!(!is_decal);
}

/// Regression for #2212 (NIFAL-D8-01): the synthesized NIF F4SF2 bit-25
/// alpha-test threshold (128/255, #1985) must NOT outrank an authored BGSM
/// `alpha_test_ref`. Pre-fix, `material.alpha_test` (already `true` from the
/// NIF flag, set before the BGSM merge loop runs) gated the threshold
/// write — so a BGSM authoring a non-128 `alpha_test_ref` never landed.
///
/// Mirrors the prod `merge_external_material` alpha-test body (minus the
/// archive-read step), same convention as
/// `bgsm_merge_forwards_scalars_child_first` above.
#[test]
fn bgsm_alpha_test_threshold_wins_over_nif_presynthesized_default() {
    use byroredux_bgsm::template::ResolvedMaterial;
    use byroredux_bgsm::{BaseMaterial, BgsmFile};

    let bgsm = BgsmFile {
        base: BaseMaterial {
            alpha_test: true,
            alpha_test_ref: 200, // non-128; must win over the NIF-synthesized default
            ..Default::default()
        },
        ..Default::default()
    };
    let resolved = ResolvedMaterial {
        file: bgsm,
        parent: None,
    };

    // `material.alpha_test` starts `true` with the #1985-synthesized 128/255
    // threshold, simulating the NIF F4SF2 bit-25 path having already run.
    let mut alpha_test = true;
    let mut alpha_threshold = 128.0 / 255.0;
    let mut set_alpha_test = false;
    for step in resolved.walk() {
        let bgsm = &step.file;
        if bgsm.base.alpha_test {
            alpha_test = true;
            if !set_alpha_test {
                alpha_threshold = f32::from(bgsm.base.alpha_test_ref) / 255.0;
                set_alpha_test = true;
            }
        }
    }

    assert!(alpha_test);
    assert!(
        (alpha_threshold - 200.0 / 255.0).abs() < f32::EPSILON,
        "authored BGSM alpha_test_ref (200) must win over the NIF-synthesized \
         default (128), got threshold {alpha_threshold}"
    );
}

/// `detect_kind` returns `Bgem` for a buffer with BGEM magic even
/// when the caller intended BGSM dispatch. This is the unit
/// foundation for the wrong-extension footgun guard (#758): a forged
/// `.bgsm`-named file carrying BGEM magic is correctly identified.
#[test]
fn detect_kind_returns_bgem_for_bgem_magic_in_bgsm_named_file() {
    use byroredux_bgsm::{detect_kind, MaterialKind};
    // Minimal BGEM header (just the 4-byte magic) — enough for detect_kind.
    let bgem_magic_bytes: &[u8] = b"BGEM";
    assert_eq!(
        detect_kind(bgem_magic_bytes),
        Some(MaterialKind::Bgem),
        "detect_kind must return Bgem even when the caller opened a .bgsm-named file"
    );

    let bgsm_magic_bytes: &[u8] = b"BGSM";
    assert_eq!(
        detect_kind(bgsm_magic_bytes),
        Some(MaterialKind::Bgsm),
        "detect_kind must return Bgsm for genuine BGSM magic"
    );

    // A mismatched extension is detected by comparing ext_kind vs magic_kind
    // as done in merge_external_material. Simulate the comparison logic.
    let ext_kind = Some(MaterialKind::Bgsm); // extension says .bgsm
    let magic_kind = detect_kind(bgem_magic_bytes); // magic says BGEM
    assert_ne!(
        ext_kind, magic_kind,
        "extension (.bgsm) and magic (BGEM) must disagree — this is the mismatch case"
    );
}

/// #3371 (SKY-2026-08-27-D7-03) — the BGEM merge is the fourth writer of
/// `EmissiveSource`, and #2591 gated only the three NIF-side ones. An
/// unauthored BGEM (default `base_color` / `base_color_scale`) was still
/// tagged `Effect`, degenerating the discriminator to "has an effect
/// shader" rather than "authored a contribution" — the exact regression
/// #2591 removed everywhere else.
///
/// Both directions matter: the gate must not also swallow a genuinely
/// authored tint, or the fix trades one wrong tag for another.
#[test]
fn bgem_merge_gates_emissive_source_on_authored_contribution() {
    use byroredux_core::ecs::components::material::EmissiveSource;

    // Unauthored: `BgemFile::default()` ships base_color [0,0,0] with
    // scale 0.0 — nothing to attribute, so the tag must stay `None`.
    let mut pool = byroredux_core::string::StringPool::new();
    let unauthored = "materials/tests/emissive_gate_off.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(unauthored, BgemFile::default());
    let mut mesh = imported_mesh_with_material_path(&mut pool, unauthored);
    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(
        mesh.material.emissive_source,
        EmissiveSource::None,
        "#3371: a BGEM authoring no tint must not claim EmissiveSource::Effect"
    );

    // Authored: non-zero colour AND non-zero scale — the tag must land.
    let authored = "materials/tests/emissive_gate_on.bgem";
    provider.insert_bgem_for_test(
        authored,
        BgemFile {
            base_color: [0.2, 0.6, 1.0],
            base_color_scale: 2.5,
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, authored);
    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(
        mesh.material.emissive_source,
        EmissiveSource::Effect,
        "#3371: the gate must still tag a genuinely authored BGEM tint"
    );
    assert_eq!(mesh.material.emissive_mult, 2.5);
}

/// Regression for #3507 (FO4-2026-08-27-D5-01), real merge path: BGSM's
/// `tile_u`/`tile_v` pair is its own texture-address-mode authoring
/// channel, separate from the NIF shader property's `texture_clamp_mode`
/// field — and was never mapped onto `ImportedMaterial::texture_clamp_mode`
/// at all. `tile_u = false, tile_v = true` must resolve to
/// CLAMP_S_WRAP_T (1): bit 1 (S) clear, bit 0 (T) set — the same bit
/// packing `crates/bgsm/src/base.rs` decodes the wire byte with.
#[test]
fn bgsm_merge_forwards_tile_flags_to_texture_clamp_mode() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/clamp_s_wrap_t.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                base: byroredux_bgsm::BaseMaterial {
                    tile_u: false,
                    tile_v: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    // #3515 — this precondition is the point of the test: the merged value
    // below (1) must differ from the unmerged default, so the assertion
    // cannot pass by accident. The default itself moved 0 -> 3 when
    // `ImportedMaterial` was brought into line with `MaterialInfo` and
    // `resolve_texture`'s own hardcoded WRAP_S_WRAP_T; what matters here is
    // only that it is not the value BGSM authors.
    assert_eq!(
        mesh.material.texture_clamp_mode, 3,
        "sanity: ImportedMaterial's own default is WRAP_S_WRAP_T (the Gamebryo \
         default, #610 / #3515) — distinct from the CLAMP_S_WRAP_T the BGSM authors"
    );

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(
        mesh.material.texture_clamp_mode, 1,
        "tile_u=false (S clamped), tile_v=true (T wraps) must map to \
         CLAMP_S_WRAP_T (1)"
    );
}

/// BGEM sibling of the above — same field, same mapping, no inheritance
/// chain to walk (single unconditional write, matching the neighbouring
/// `uv_offset`/`uv_scale` forwarding).
#[test]
fn bgem_merge_forwards_tile_flags_to_texture_clamp_mode() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/clamp_wrap_s_clamp_t.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            base: byroredux_bgsm::BaseMaterial {
                tile_u: true,
                tile_v: false,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());
    assert_eq!(
        mesh.material.texture_clamp_mode, 2,
        "tile_u=true (S wraps), tile_v=false (T clamped) must map to \
         WRAP_S_CLAMP_T (2)"
    );
}

/// #2642 (SF-D9-2026-08-07-03) — `distance_field_alpha_texture` (BGSM
/// v>=17, FO76/Starfield-era) is deliberately unforwarded: no
/// `MaterialTextureSet` role exists for it. Pins the deferral marker at
/// both the field declaration (`bgsm.rs`) and the merge site
/// (`material.rs`, this crate) so a future editor who adds a role
/// without wiring it — or removes the note while "cleaning up" — doesn't
/// leave the gap undocumented again.
#[test]
fn distance_field_alpha_texture_deferral_is_documented_at_both_sites() {
    let bgsm_rs = include_str!("../../../../crates/bgsm/src/bgsm.rs");
    let material_rs = crate::asset_provider::material::SOURCES;

    assert!(
        bgsm_rs.contains("#2642") && bgsm_rs.contains("distance_field_alpha_texture"),
        "bgsm.rs's field declaration must carry the #2642 deferral marker"
    );
    assert!(
        material_rs.contains("#2642") && material_rs.contains("distance_field_alpha_texture"),
        "material.rs's merge site must carry the #2642 deferral marker too, \
         not just the field declaration"
    );
}

// ---------------------------------------------------------------------------
// #3898 — the BGSM palette-enable bit when the NIF already filled the role.
//
// #2108 captured the enable bit only at the chain step that WON the
// `greyscale_lut` slot, gating on `greyscale_lut.is_none()`. #2997 then made
// the NIF's own slot 3 fill that role on FO4, so on exactly the meshes that
// matter the gate was permanently false and the BGSM's authored
// `grayscale_to_palette_color` was discarded — a second, independent gate on
// the same dead remap as #3897. 239 of the 246 BGSMs referenced by slot-3
// meshes author that bit.
// ---------------------------------------------------------------------------

/// A NIF-supplied greyscale LUT (slot 3, #2997) must not swallow the BGSM's
/// palette-enable bit. The LUT sampled stays the NIF's — `fill` is
/// first-non-empty-wins and is unchanged — but the enable bit is a statement
/// about the material, not about which texture resource won.
#[test]
fn bgsm_palette_enable_survives_a_nif_supplied_greyscale_lut() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/nif_lut_plus_bgsm_enable.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                greyscale_texture: "textures\\bgsm_palette.dds".into(),
                base: byroredux_bgsm::BaseMaterial {
                    grayscale_to_palette_color: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    // The NIF got there first, exactly as #2997 makes it on FO4 slot 3.
    let nif_lut = pool.intern("textures\\nif_slot3_palette.dds");
    mesh.material.textures.greyscale_lut = Some(nif_lut);

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    assert!(
        mesh.material.bgsm_greyscale_lut_enabled,
        "the BGSM authored grayscale_to_palette_color; a NIF-filled role slot \
         must not discard the enable bit (#3898)"
    );
    assert!(mesh.material.bgsm_greyscale_lut_color);
    assert_eq!(
        mesh.material.textures.greyscale_lut,
        Some(nif_lut),
        "texture precedence is unchanged — the NIF's LUT still wins the role"
    );
}

/// The OR is one-way: a BGSM that does NOT ask for the remap must not turn off
/// one the NIF's own SLSF1 bit already enabled (#3897). Neither source may
/// silently disable the other.
#[test]
fn bgsm_without_palette_bit_does_not_disable_a_nif_enabled_remap() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/nif_enabled_bgsm_silent.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                greyscale_texture: "textures\\bgsm_palette.dds".into(),
                base: byroredux_bgsm::BaseMaterial {
                    grayscale_to_palette_color: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    mesh.material.textures.greyscale_lut = Some(pool.intern("textures\\nif_slot3_palette.dds"));
    // As forwarded by `into_imported_material` from SLSF1 (#3897).
    mesh.material.bgsm_greyscale_lut_enabled = true;
    mesh.material.bgsm_greyscale_lut_color = true;

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    assert!(
        mesh.material.bgsm_greyscale_lut_enabled,
        "a silent BGSM must not clear the NIF's own SLSF1 palette enable (#3898)"
    );
    assert!(mesh.material.bgsm_greyscale_lut_color);
}

/// #2108 precedence among BGSMs is unchanged: when a BGSM wins the slot it is
/// authoritative for the enable bit, including authoring it OFF. The #3898
/// OR-path keys on the NIF having supplied the LUT, not on `is_some()`, so it
/// must not resurrect this case.
///
/// #4402 — the fixture now ALSO forwards the NIF's SLSF1 bit first (as
/// `into_imported_material` does, #3897): pre-#4402 the merge OR'd in this
/// branch, so this was exactly the content whose winning-slot BGSM could no
/// longer turn the remap off. #4286's OR was justified by a Skyrim-layout
/// scenario that cannot reach this arm (Skyrim's palette bit is
/// EffectShader-only per nif.xml, and the effect path merges BGEM, not
/// BGSM); on FO4 the named material file is the material, so the winner
/// takes the bit.
#[test]
fn bgsm_winning_the_slot_still_authors_the_enable_bit_off() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/bgsm_wins_disabled.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                greyscale_texture: "textures\\bgsm_palette.dds".into(),
                base: byroredux_bgsm::BaseMaterial {
                    grayscale_to_palette_color: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: None,
        },
    );
    // No NIF-supplied LUT — the BGSM wins the role outright.
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    // As forwarded by `into_imported_material` from SLSF1 (#3897) before
    // this merge runs — the precondition #4286 was protecting, which after
    // #4402 loses to the winning-slot BGSM's authored OFF.
    mesh.material.bgsm_greyscale_lut_enabled = true;
    mesh.material.bgsm_greyscale_lut_color = true;

    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false).merged());

    assert!(
        !mesh.material.bgsm_greyscale_lut_enabled,
        "a BGSM that wins the slot and authors the bit OFF keeps the remap off (#2108), \
         even over a NIF-forwarded SLSF1 enable (#4402)"
    );
    assert!(
        !mesh.material.bgsm_greyscale_lut_color,
        "the color-channel bit follows the same rule (#4402)"
    );
}

// #4286's `bgsm_winning_the_slot_does_not_clear_a_nif_enabled_remap` pin was
// removed by #4402: it asserted the OR behaviour in the winning-slot branch
// that #4402 reversed back to #2108's assignment (see the strengthened
// `bgsm_winning_the_slot_still_authors_the_enable_bit_off` above, which now
// covers the same fixture with the NIF-forwarded bit set). The NIF-won-slot
// OR behaviour #4286 also touched survives unchanged in
// `bgsm_without_palette_bit_does_not_disable_a_nif_enabled_remap`.

/// #5106 — #4636's dead-path repair and the #4402 enable-bit rule used to
/// disagree about who won the greyscale-LUT slot. The bit block ran BEFORE
/// the fill, so when the NIF's LUT resolved in no archive and the BGSM's
/// did, `fill` handed the slot to the BGSM while the bit rule had already
/// taken the NIF-won OR branch: the material sampled the BGSM's texture
/// under an enable the winning material authored OFF. The fill now runs
/// first and assign-vs-OR keys on whether THIS BGSM's path took the slot.
///
/// The NIF's SLSF1 bit arrives pre-set (`into_imported_material`, #3897) —
/// the retexture scenario: a mod swaps in a BGSM that authors the remap off
/// while the stale NIF word still says on.
#[test]
fn dead_nif_lut_hands_the_bgsm_both_the_slot_and_the_enable_bit() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/dead_nif_lut_live_bgsm_lut.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                greyscale_texture: "textures\\bgsm_palette.dds".into(),
                base: byroredux_bgsm::BaseMaterial {
                    grayscale_to_palette_color: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    // The NIF supplied slot 3 (#2997) with a path no archive carries, and
    // its SLSF1 word already enabled the remap (#3897).
    mesh.material.textures.greyscale_lut = Some(pool.intern("textures\\missing_nif_lut.dds"));
    mesh.material.bgsm_greyscale_lut_enabled = true;
    mesh.material.bgsm_greyscale_lut_color = true;

    let probe = |p: &str| p.eq_ignore_ascii_case("textures\\bgsm_palette.dds");
    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &probe).merged());

    assert_eq!(
        pool.resolve(mesh.material.textures.greyscale_lut.expect("slot stays populated")),
        Some("textures\\bgsm_palette.dds"),
        "the dead NIF LUT yields to the resolvable BGSM path (#4636)"
    );
    assert!(
        !mesh.material.bgsm_greyscale_lut_enabled,
        "the BGSM's path took the slot, so it is authoritative for the enable \
         bit too — authored OFF means off (#2108/#4402), not OR'd against the \
         NIF's stale SLSF1 word (#5106)"
    );
    assert!(
        !mesh.material.bgsm_greyscale_lut_color,
        "the color-channel bit follows the same winner-takes-the-bit rule"
    );
}

/// #5106 chain half — once a BGSM's path has taken the slot (here: by the
/// dead-path repair), `nif_supplied_greyscale_lut` is cleared, so an
/// ancestor BGSM that authors the bit ON no longer ORs itself back in
/// against a NIF that no longer owns the slot. Child-first precedence says
/// the winner is the leaf; the bit follows the texture's owner.
#[test]
fn a_bgsm_that_takes_the_lut_slot_shields_it_from_ancestor_or_bits() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/dead_nif_lut_live_child.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                greyscale_texture: "textures\\child_palette.dds".into(),
                base: byroredux_bgsm::BaseMaterial {
                    grayscale_to_palette_color: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: Some(std::sync::Arc::new(ResolvedMaterial {
                file: BgsmFile {
                    greyscale_texture: "textures\\parent_palette.dds".into(),
                    base: byroredux_bgsm::BaseMaterial {
                        grayscale_to_palette_color: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                parent: None,
            })),
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    mesh.material.textures.greyscale_lut = Some(pool.intern("textures\\missing_nif_lut.dds"));
    mesh.material.bgsm_greyscale_lut_enabled = false;

    let probe = |p: &str| p.eq_ignore_ascii_case("textures\\child_palette.dds");
    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &probe).merged());

    assert_eq!(
        pool.resolve(mesh.material.textures.greyscale_lut.expect("slot stays populated")),
        Some("textures\\child_palette.dds"),
        "the dead NIF LUT yields to the leaf BGSM's resolvable path, not the \
         parent's (child-first, and only the child's path resolves here)"
    );
    assert!(
        !mesh.material.bgsm_greyscale_lut_enabled,
        "the leaf owns the slot and authored the bit OFF; the parent's ON must \
         not OR back in against it (#5106)"
    );
}

// ── #3899 (FO4-2026-09-05-D2-02) — peek_magic cache tiers ──────────
//
// `peek_magic` used to go straight to `extract_from_archives`, i.e. a full
// archive extract plus zlib inflate of the whole material file, on every
// merge, purely to read four magic bytes. It consulted neither material cache,
// so a material already parsed and cached was re-extracted and re-inflated on
// every subsequent REFR referencing it — redundant work proportional to REFR
// count rather than distinct-material count, on the cell-streaming hot path.
//
// These tests exploit a property that makes "did it extract?" directly
// observable with no instrumentation: a `MaterialProvider` with NO archives
// loaded can only answer from a cache. Any answer other than `None` proves the
// extract path was not taken.

/// Tier 1, BGSM: a resolved chain in `bgsm_cache` implies the kind, because
/// that cache is populated by the BGSM parse the magic dispatched in the first
/// place. With no archives loaded, an extract could only return `None`.
#[test]
fn peek_magic_answers_bgsm_from_the_cache_without_touching_archives() {
    let path = "materials/tests/cached.bgsm";
    let mut provider = MaterialProvider::new();
    assert!(
        provider.archives.is_empty(),
        "fixture precondition: no archive is loaded, so any non-None answer \
         below can only have come from a cache"
    );
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile::default(),
            parent: None,
        },
    );

    assert_eq!(
        provider.peek_magic(path),
        Some(byroredux_bgsm::MaterialKind::Bgsm),
        "a cached BGSM must resolve its kind from bgsm_cache — re-extracting \
         and re-inflating the file to read four bytes it already parsed is the \
         #3899 waste"
    );
}

/// Tier 1, BGEM sibling.
#[test]
fn peek_magic_answers_bgem_from_the_cache_without_touching_archives() {
    let path = "materials/tests/cached.bgem";
    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(path, BgemFile::default());

    assert_eq!(
        provider.peek_magic(path),
        Some(byroredux_bgsm::MaterialKind::Bgem),
        "a cached BGEM must resolve its kind from bgem_cache (#3899)"
    );
}

/// The cache lookup must use the same normalisation the caches are keyed by,
/// or a hit becomes a miss and the extract runs anyway — the bug would survive
/// the two tests above while being invisible on real content, whose authored
/// paths carry build prefixes and `/` separators.
#[test]
fn peek_magic_cache_lookup_normalises_the_path_like_the_caches_do() {
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        "materials/tests/normalised.bgsm",
        ResolvedMaterial {
            file: BgsmFile::default(),
            parent: None,
        },
    );

    for variant in [
        r"materials\tests\normalised.bgsm",
        r"MATERIALS\TESTS\NORMALISED.BGSM",
        r"data\materials\tests\normalised.bgsm",
        r"c:\projects\fallout4\build\pc\data\materials\tests\normalised.bgsm",
        "tests/normalised.bgsm",
    ] {
        assert_eq!(
            provider.peek_magic(variant),
            Some(byroredux_bgsm::MaterialKind::Bgsm),
            "'{variant}' must hit the same cache entry the canonical form did — \
             `normalize_material_path` is what makes these one material (#3899)"
        );
    }
}

/// Tier 2: a path no material cache can answer for is memoised, so the second
/// reference is free. This is the case tier 1 structurally cannot cover — a
/// material present in an archive but unparseable never populates either
/// material cache, so without the memo it would re-extract on every REFR
/// forever.
///
/// The insertion-order tracker is what makes "did tier 3 run again?"
/// observable: re-inserting the same key would leave the map length
/// unchanged, but tier 3 pushes to `magic_cache_order` every time it runs.
#[test]
fn peek_magic_memoises_an_uncached_path_so_the_second_reference_is_free() {
    let mut provider = MaterialProvider::new();
    let path = "materials/tests/uncached.bgsm";

    assert_eq!(
        provider.peek_magic(path),
        None,
        "no archive holds it, so there is no magic to report"
    );
    assert_eq!(
        (provider.magic_cache_len(), provider.magic_cache_order_len()),
        (1, 1),
        "the miss must be memoised — 'present but unparseable' and 'in no \
         archive' both land here, and neither ever reaches a material cache, \
         so without the memo every REFR re-extracts (#3899)"
    );

    assert_eq!(provider.peek_magic(path), None);
    assert_eq!(
        (provider.magic_cache_len(), provider.magic_cache_order_len()),
        (1, 1),
        "the second reference must be served from the memo — a second push to \
         magic_cache_order means tier 3 (extract + inflate) ran again (#3899)"
    );
}

/// The memo caches NEGATIVE answers, so a newly loaded archive can invalidate
/// it: a path that was in no archive may now be in one. `push_archive` needs a
/// real `Archive` (and therefore a real file), so pin the clear by source
/// inspection — the crate's established convention for a site a unit test
/// cannot reach.
#[test]
fn push_archive_drops_the_magic_memo() {
    let src = crate::asset_provider::material::SOURCES;
    let start = src
        .find("fn push_archive(&mut self, archive: Archive) {")
        .expect("push_archive must still exist");
    let body = &src[start..start + src[start..].find("\n    }\n").expect("closing brace")];

    assert!(
        body.contains("self.magic_cache.clear();")
            && body.contains("self.magic_cache_order.clear();"),
        "push_archive must drop the magic memo: it caches negative answers \
         (\"in no loaded archive\" memoises as None), and a new archive can turn \
         one into a real kind. Both the map and its order tracker must be \
         cleared or the eviction bookkeeping drifts (#3899)"
    );
}

/// #4636 — a NIF-authored texture slot whose path resolves in no loaded
/// archive yields to the sidecar chain's resolvable path at the merge.
/// The real sub-case: FO4 first-person body meshes bind
/// `femalebody_msn.dds` (absent from all 52 vanilla BA2s) while their
/// `basehumanfemaleskin.bgsm` names `FemaleBody_n.DDS` (present) — the
/// NIF-first rule kept the dead path and the shape rendered with no
/// normal map at all.
#[test]
fn dead_nif_texture_path_yields_to_resolvable_bgsm_chain_path() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/basehumanfemaleskin.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                normal_texture: "FemaleBody_n.DDS".into(),
                ..Default::default()
            },
            parent: None,
        },
    );
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    let dead_nif_path = r"textures\actors\character\basehumanfemale\femalebody_msn.dds";
    mesh.material.textures.normal = Some(pool.intern(dead_nif_path));

    // Probe: only the BGSM's path resolves (case-insensitively, as
    // `TextureProvider::has_texture` normalizes).
    let probe = |p: &str| p.eq_ignore_ascii_case("FemaleBody_n.DDS");
    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &probe).merged());
    let handle = mesh
        .material
        .textures
        .normal
        .expect("the normal slot must stay populated");
    assert_eq!(
        pool.resolve(handle),
        Some("femalebody_n.dds"),
        "the dead NIF path must have yielded to the resolvable BGSM path"
    );
    assert_eq!(
        mesh.material.texture_sources.normal,
        byroredux_nif::import::ImportedTextureSource::Bgsm,
        "a repaired slot reports the sidecar that supplied the texture (#4636)"
    );
}

/// #4636 — the repair needs *positive* evidence on both sides. When both
/// paths resolve, the NIF-first precedence stands unchanged (the 637
/// disagreeing-but-resolvable FO4 shapes keep today's behaviour); when
/// neither resolves (an empty probe — e.g. no texture archives loaded),
/// the NIF slot is kept rather than swapped on no evidence.
#[test]
fn nif_first_precedence_stands_when_the_probe_cannot_flip_it() {
    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/tests/disagreeing_normal.bgsm";
    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                normal_texture: "concrete01a_n.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );

    // Both resolvable → NIF wins.
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    mesh.material.textures.normal = Some(pool.intern("default_n.dds"));
    let both_alive = |_: &str| true;
    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &both_alive).merged());
    let handle = mesh.material.textures.normal.unwrap();
    assert_eq!(
        pool.resolve(handle),
        Some("default_n.dds"),
        "a resolvable NIF path keeps precedence over a disagreeing BGSM path"
    );
    assert_eq!(
        mesh.material.texture_sources.normal,
        byroredux_nif::import::ImportedTextureSource::NifTextureSet
    );

    // Neither resolvable (empty provider) → NIF still wins: the repair
    // never fires on absence of evidence.
    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    mesh.material.textures.normal = Some(pool.intern("default_n.dds"));
    let none_alive = |_: &str| false;
    assert!(merge_external_material(&mut mesh.material, &mut provider, &mut pool, &none_alive).merged());
    let handle = mesh.material.textures.normal.unwrap();
    assert_eq!(
        pool.resolve(handle),
        Some("default_n.dds"),
        "no probe evidence → keep the NIF-authored path"
    );
}

/// #7140 — every public field of the parsed sidecar structs (`BaseMaterial`, `BgsmFile`,
/// `BgemFile`) is either read by the material code or named in the merge ledger, so a field the
/// parser adds cannot land with no sink and no record (#2704, #4667, #6848, #7140). Scans
/// production text, so a test's own mention does not count.
///
/// #7165 — a read counts only through its own struct's receiver, in code, and a ledger entry only
/// inside the ledger block. #7178 — the code (and the template resolver's) is comment-stripped by
/// `source_scan::strip_comments`, not a per-line `"` tracker; a `BaseMaterial` read is one
/// through a known receiver's `.base.`; and a field both `BgsmFile` and `BgemFile` declare is
/// credited by the ledger only where it names the struct (`BGSM \`f\`` / `BGEM \`f\``), since one
/// plain mention used to clear both. A field the ledger records as deliberately ignored ("Correctly
/// NOT in this ledger: `receive_shadows=false` …") is recorded, which is the point: no field is
/// dropped without a written decision.
#[test]
fn every_parsed_sidecar_field_is_merged_or_in_the_ledger() {
    use byroredux_core::source_scan::{strip_comments, strip_test_modules};
    let merge = strip_test_modules(include_str!("../material/merge.rs"));
    let material = [
        merge.clone(),
        strip_test_modules(include_str!("../material/provider.rs")),
        strip_test_modules(include_str!("../material/mod.rs")),
    ]
    .concat();
    let code = strip_comments(&material);
    let start = merge.find("#2704 (FO4-D7-02) — Deferred: no consumer").expect("the ledger opens");
    let end = start + merge[start..].find("neither read here nor named in this").expect("the ledger closes");
    // The ledger's comment lines as one text, so a mention wrapped across a line still reads
    // "BGEM `f`".
    let ledger: String = merge[start..end]
        .lines()
        .map(|line| line.trim_start().trim_start_matches('/').trim())
        .collect::<Vec<_>>()
        .join(" ");
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    // `needle` in `text`, not continuing an identifier on either side.
    let mentions = |text: &str, needle: &str| {
        text.match_indices(needle).any(|(at, _)| {
            !text[..at].chars().next_back().is_some_and(ident)
                && !text[at + needle.len()..].chars().next().is_some_and(ident)
        })
    };
    let struct_fields = |src: &str, name: &str| -> Vec<String> {
        let start = src.find(&format!("pub struct {name} {{")).unwrap_or_else(|| panic!("{name} is declared"));
        let body = &src[start..start + src[start..].find("\n}").expect("the struct closes")];
        body.lines()
            .filter_map(|line| line.trim().strip_prefix("pub ")?.split_once(':').map(|(field, _)| field.to_owned()))
            .collect()
    };
    let base_src = include_str!("../../../../crates/bgsm/src/base.rs");
    let bgsm_src = include_str!("../../../../crates/bgsm/src/bgsm.rs");
    let bgem_src = include_str!("../../../../crates/bgsm/src/bgem.rs");
    let bgsm_fields = struct_fields(bgsm_src, "BgsmFile");
    let bgem_fields = struct_fields(bgem_src, "BgemFile");
    // Each struct's receivers in the material code (`leaf` is the resolved chain's leaf BGSM) and
    // the word the ledger names it by when a field name is shared.
    let parsed = [
        ("BaseMaterial", struct_fields(base_src, "BaseMaterial"), &["bgsm.base.", "bgem.base.", "leaf.base."][..], ""),
        ("BgsmFile", bgsm_fields.clone(), &["bgsm.", "leaf."][..], "BGSM"),
        ("BgemFile", bgem_fields.clone(), &["bgem."][..], "BGEM"),
    ];
    // Fields read somewhere other than as a field of their receiver, each with the call that reads
    // it, which must be present in code: a version-aware accessor, or the template resolver.
    let template = strip_comments(&strip_test_modules(include_str!("../../../../crates/bgsm/src/template.rs")));
    let read_elsewhere = [
        ("BgemFile", "environment_mapping", code.as_str(), "bgem.env_mapping_enabled()"),
        ("BgsmFile", "root_material_path", template.as_str(), "file.root_material_path"),
    ];
    for (name, field, text, call) in read_elsewhere {
        assert!(text.contains(call), "{name}::{field} is listed as read by `{call}`, which is gone");
    }
    let mut unlisted = Vec::new();
    for (name, fields, receivers, word) in parsed {
        assert!(fields.len() > 20, "{name}: {} fields read; the scan lost the struct", fields.len());
        for field in &fields {
            let read = receivers.iter().any(|receiver| mentions(&code, &format!("{receiver}{field}")))
                || read_elsewhere.iter().any(|&(n, f, ..)| n == name && f == field);
            let shared = !word.is_empty() && bgsm_fields.contains(field) && bgem_fields.contains(field);
            let ledgered = if shared {
                ledger.contains(&format!("{word} `{field}"))
            } else {
                mentions(&ledger, &format!("`{field}")) || mentions(&ledger, &format!("`base.{field}"))
            };
            if !read && !ledgered {
                unlisted.push(format!("{name}::{field}"));
            }
        }
    }
    assert!(
        unlisted.is_empty(),
        "parsed but neither merged nor named in the ledger in `material/merge.rs` (#7140): {unlisted:?}"
    );
}

/// HAIR-CLS-011 — the merge records the named file's own `bHair`, which the
/// hair class reads; a material with no `.bgsm` records none.
#[test]
fn bgsm_merge_records_the_files_hair_flag() {
    for authored in [false, true] {
        let mut pool = byroredux_core::string::StringPool::new();
        let path = "materials/tests/hair_flag.bgsm";
        let mut provider = MaterialProvider::new();
        provider.insert_bgsm_for_test(
            path,
            ResolvedMaterial {
                file: BgsmFile {
                    hair: authored,
                    ..Default::default()
                },
                parent: None,
            },
        );
        let mut mesh = imported_mesh_with_material_path(&mut pool, path);
        assert_eq!(mesh.material.material_file_hair, None);
        let _ = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| true);
        assert_eq!(mesh.material.material_file_hair, Some(authored));
    }
}
