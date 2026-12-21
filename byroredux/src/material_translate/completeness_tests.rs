//! #2214 (NIFAL-D9-02) — canonical-tier completeness harness.
//!
//! `crates/nif/tests/translation_completeness.rs` walks real per-game
//! corpora but only ever constructs `ImportedMesh`/`ImportedMaterial` (the
//! RAW, pre-boundary tier) — `translate_material`, the actual NIFAL
//! parser→canonical boundary this whole abstraction layer exists to
//! enforce, lives in `byroredux` and is never called from `crates/nif` at
//! all. That's a crate-graph constraint, not an oversight: `crates/nif`
//! sits below `byroredux` in the dependency graph, so a raw-tier harness
//! there physically cannot reach up to call this crate's function. A
//! translation regression here — a `Material` field silently stopping
//! receiving its `ImportedMaterial` source value — would sail through the
//! raw-tier harness untouched (it never inspects `Material` at all) and
//! through every other test in this file (each pins one specific field or
//! finding, not the boundary as a whole).
//!
//! This harness is that missing canonical-tier check, kept in the same
//! crate specifically because that is the only place `translate_material`
//! (`pub(crate)`) is callable at all — `byroredux` has no `[lib]` target,
//! so an external `byroredux/tests/*.rs` integration test cannot see it
//! either (confirmed: every existing file under `byroredux/tests/` only
//! imports OTHER workspace crates, e.g. `byroredux_nif`/`byroredux_core`,
//! never `byroredux` itself).
//!
//! Scope: material only, and the reason is a crate boundary, not an absence
//! of other boundaries. This module previously claimed "collision/animation
//! have no `translate_*` boundary yet to test", which contradicted
//! `docs/engine/nifal.md`'s own "converged"/"audited" verdicts for both
//! (#2532). What those categories lack is not a boundary but a *reachable*
//! one: `resolve_shape_inner` and `EmitterKind` resolution both live in
//! `crates/nif`, below this crate in the dependency graph, so their guards
//! cannot live here and this harness cannot be extended to cover them.
//!
//! They are guarded in their own crate instead, and structurally rather than
//! by kitchen-sink value comparison — for these two the property that rots is
//! "every dispatched type still reaches the boundary", which a per-field value
//! harness would not catch:
//! - Collision: `import::collision`'s `dispatch_coverage_tests`
//!   (`every_dispatched_bhk_shape_has_resolve_arm`, from #1360/#1361).
//! - Lights: `import::walk`'s `light_dispatch_coverage_tests` (#2532).
//!
//! #4167 closed the last two: every declared NIFAL boundary now has a
//! guard, each shaped to the failure mode that boundary actually has.
//! - Animation: `anim_convert::canonical_animation_completeness_harness`
//!   (`convert_nif_clip`) and `asset_provider::animation`'s
//!   `every_hkx_sample_field_survives_convert_hkx_clip` (`convert_hkx_clip`).
//!   Both are kitchen-sink value harnesses like this one, because both
//!   produce the same canonical `AnimationClip` by per-field copy.
//! - Particles: `systems::particle`'s
//!   `every_overlay_parameter_reaches_the_preset`, plus a structural
//!   `every_declared_overlay_parameter_is_read_by_the_body`. The second is
//!   there because `apply_emitter_overlays` takes its overlays as function
//!   *parameters*, and an unread parameter draws no `unused_variables`
//!   warning — so an overlay added to the signature and never wired in is
//!   invisible to both the compiler and a value harness.
//!
//! Extend the matching module alongside each new canonical boundary.
//!
//! Every assertion reads `Material` (canonical), never `ImportedMaterial`
//! fill rates — the #2214 complaint about the raw-tier harness.

use super::tests::{pins_field, test_fn_bodies};
use super::*;
use crate::components::MaterialTextureHandles;
use byroredux_core::ecs::World;
use byroredux_core::source_scan::blank_comments_and_literals;
use byroredux_core::ecs::components::material::{EmissiveSource, Material};
use byroredux_nif::import::{
    BsEffectShaderData, ImportedMaterial, MaterialTextureSet, NoLightingFalloff,
};

/// One `ImportedMaterial` with every field the translation boundary
/// copies set to a distinctive, non-default value, so a dropped
/// field is a wrong-value assertion failure, not a false-pass against
/// an already-zero default. Deliberately NOT glass/decal/effect-carrier
/// (`material_kind = 0`, `metalness_override = Some(0.42)` which is
/// `>= 0.3`) so `classify_glass_into_material_with_provenance` is a no-op and every
/// field below survives `translate_material` untouched — this harness
/// tests the copy boundary, not the glass/PBR classifiers (those have
/// their own dedicated tests elsewhere in this file and in
/// `crates/core`).
fn kitchen_sink_source() -> ImportedMaterial {
    ImportedMaterial {
        fallout_hair: true,
        // #3462 — the NIFAL↔WATAL seam marker. `is_water_shader` is the
        // sole gate the shared spawn step reads to decide whether to call
        // `attach_mesh_water` (`scene/mesh_entity.rs`), so a copy silently
        // changed to `false` deletes every mesh-authored water plane in
        // every game. It is a plain copy at *this* boundary (nothing in
        // `translate_material` or `classify_glass_into_material_with_provenance` branches
        // on it), which is why setting it here does not disturb the
        // no-op-classifier property the rest of the fixture depends on.
        water_shader_flags: 0x5A,
        is_water_shader: true,
        emissive_color: [0.11, 0.22, 0.33],
        emissive_mult: 1.5,
        emissive_source: EmissiveSource::Lighting,
        specular_color: [0.44, 0.55, 0.66],
        // #2573 — `true` because the struct default is `false`, so the
        // round-trip assertion below cannot false-pass against the
        // default.
        specular_authored: true,
        specular_strength: 2.5,
        // #4422 — a non-default neutral so the forwarding pin below
        // cannot false-pass against `Material::default`.
        detail_neutral: 65.0 / 255.0,
        diffuse_color: [0.77, 0.88, 0.99],
        ambient_color: [0.12, 0.34, 0.56],
        glossiness: 62.0,
        uv_offset: [0.1, 0.2],
        uv_scale: [1.3, 1.4],
        mat_alpha: 0.65,
        env_map_scale: 0.2, // < 0.3 so it can't itself gate anything below
        vertex_color_mode: 1,
        alpha_test: true,
        alpha_threshold: 0.72,
        alpha_test_func: 4,
        material_kind: 0,
        wireframe: true,
        flat_shading: true,
        z_test: false,
        z_write: false,
        z_function: 2,
        metalness_override: Some(0.42), // >= 0.3: keeps classify_glass_into_material a no-op
        roughness_override: Some(0.58), // in-range: resolve_pbr's clamp is a no-op
        glass_fresnel_color: [0.17, 0.27, 0.37],
        glass_refraction_scale: 0.07,
        glass_blur_scale: 0.33,
        glass_blur_scale_factor: 1.25,
        translucency_subsurface_color: [0.21, 0.22, 0.23],
        translucency_transmissive_scale: 0.31,
        translucency_turbulence: 0.41,
        lighting_effect_1: 0.51,
        lighting_effect_2: 0.61,
        subsurface_rolloff: 0.71,
        rimlight_power: 0.81,
        backlight_power: 0.91,
        fresnel_power: 4.5,
        soft_lighting: true,
        rim_lighting: true,
        back_lighting: true,
        // #2571 — non-default values so the round-trip assertion below
        // actually exercises the copy (the struct default is 0/6/7).
        texture_clamp_mode: 1, // CLAMP_S_WRAP_T
        src_blend_mode: 2,     // SRC_COLOR
        dst_blend_mode: 3,     // INV_SRC_COLOR
        // #3462 — `true` because the struct default is `false`, so the
        // assertion below cannot false-pass against the default.
        parallax_height_in_alpha: true,
        // #3073 — non-default values (struct default is 0.04/4.0) so
        // the round-trip assertion below can't false-pass against the
        // fallback the `None` arm would also produce.
        parallax_height_scale: Some(0.06),
        parallax_max_passes: Some(9.0),
        no_lighting_falloff: Some(NoLightingFalloff {
            start_angle: 0.1,
            stop_angle: 0.9,
            start_opacity: 0.2,
            stop_opacity: 0.8,
        }),
        shader_type_fields: byroredux_core::ecs::components::material::ShaderTypeFields {
            eye_cubemap_scale: Some(1.23),
            ..Default::default()
        },
        ..ImportedMaterial::default()
    }
}

fn kitchen_sink_paths() -> ResolvedPaths {
    ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("Textures/Test/diffuse.dds".to_string()),
            normal: Some("Textures/Test/normal.dds".to_string()),
            emissive: Some("Textures/Test/glow.dds".to_string()),
            detail: Some("Textures/Test/detail.dds".to_string()),
            smooth_spec: Some("Textures/Test/gloss.dds".to_string()),
            dark: Some("Textures/Test/dark.dds".to_string()),
            greyscale_lut: Some("Textures/Test/lut.dds".to_string()),
            ..MaterialTextureSet::default()
        },
        material_path: Some("Materials/Test/test.bgsm".to_string()),
        source_base_color: None,
        texture_set_flags: 0,
    }
}

/// The core regression: every canonical-tier field the boundary is
/// documented to copy must carry its source value through unchanged.
/// Deliberately reverting any single `source.X` → `material.X` line in
/// `translate_material` to a constant fails the corresponding assertion
/// below — this is the "fails on a deliberately reintroduced boundary
/// drop" contract #2214 asked for.
///
/// #3462 — that contract used to be a claim rather than a fact: five
/// copies had no assertion here at all (`water_shader_flags`,
/// `is_water_shader`, `ior`, `parallax_height_in_alpha`, and two of
/// `effect_shader_flags`' then-three contributors — the union is
/// four-way since #4548), the first two of which
/// gate the NIFAL↔WATAL seam. The assertions are below now, and
/// [`every_source_derived_material_field_is_pinned_by_a_test`] derives
/// the list from the literal itself so the next added copy cannot slip
/// through the same way. `ior` and the flag union are pinned by
/// dedicated siblings, because reaching their interesting arms requires
/// a fixture this one deliberately is not.
/// #4548 (NIFAL-D7-2026-09-21-01 family / FO4 facegeom finding) — a
/// material whose BGSM authors `model_space_normals = false` but whose
/// normal slot names a `<...>_msn.dds` map is model-space: Bethesda's
/// FaceGen pipeline swaps the generated head's normal texture to the
/// per-NPC `_msn` without touching the shared skin material's bool.
/// Verified against the live install: `fallout4.esm\000f246a.nif`
/// binds `FaceCustomization/Fallout4.esm/000F246A_msn.dds` in its
/// normal slot while `basehumanskinhead.bgsm` authors the flag false.
#[test]
fn an_msn_named_normal_slot_declares_model_space_normals() {
    let source = kitchen_sink_source();
    let mut paths = kitchen_sink_paths();
    paths.textures.normal = Some(
        r"Data\Textures\Actors\Character\FaceCustomization\Fallout4.esm\000F246A_msn.dds"
            .to_string(),
    );
    let material = translate_material(&source, None, paths, 0);
    assert_ne!(
        material.effect_shader_flags
            & byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS,
        0,
        "a `_msn` normal slot must set MODEL_SPACE_NORMALS at the boundary (#4548)"
    );

    // The control: the same material with a tangent-space `_n` normal
    // gains nothing from the name rule.
    let mut paths = kitchen_sink_paths();
    paths.textures.normal = Some(r"Textures\Test\normal_n.dds".to_string());
    let material = translate_material(&source, None, paths, 0);
    assert_eq!(
        material.effect_shader_flags
            & byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS,
        0,
        "a `_n` normal must not trip the name rule"
    );
}

/// (#4579 restored this test's `#[test]`: c0b740ce7's insert landed
/// between the attribute and this fn's signature, orphaning the
/// attribute onto the #4548 test below-turned-above and leaving this
/// body a plain fn that never ran for two audit cycles.)
#[test]
fn translate_material_copies_every_canonical_field() {
    let source = kitchen_sink_source();
    let material = translate_material(&source, Some("TestMesh"), kitchen_sink_paths(), 0);

    // #3462 — the NIFAL↔WATAL seam. Asserted first because it is the
    // one copy in this literal whose silent loss is invisible in every
    // other test in the repository: `is_water_shader == false` simply
    // means no `attach_mesh_water` call, i.e. no water, no error.
    assert_eq!(material.water_shader_flags, 0x5A);
    assert!(material.is_water_shader);
    assert!(material.hair.is_fibre(), "HAIR-CLS-001");
    assert_eq!(material.emissive_color, [0.11, 0.22, 0.33]);
    assert_eq!(material.emissive_mult, 1.5);
    assert_eq!(material.emissive_source, EmissiveSource::Lighting);
    assert_eq!(material.specular_color, [0.44, 0.55, 0.66]);
    assert!(material.specular_authored, "#2573");
    assert_eq!(material.specular_strength, 2.5);
    assert_eq!(material.diffuse_color, [0.77, 0.88, 0.99]);
    assert_eq!(material.ambient_color, [0.12, 0.34, 0.56]);
    assert_eq!(material.glossiness, 62.0);
    assert_eq!(material.uv_offset, [0.1, 0.2]);
    assert_eq!(material.uv_scale, [1.3, 1.4]);
    assert_eq!(material.alpha, 0.65, "Material::alpha ← source.mat_alpha");
    assert_eq!(material.env_map_scale, 0.2);
    assert_eq!(material.vertex_color_mode, 1);
    assert!(material.alpha_test);
    assert_eq!(material.alpha_threshold, 0.72);
    assert_eq!(material.alpha_test_func, 4);
    assert_eq!(material.material_kind, 0);
    assert!(material.wireframe);
    assert!(material.flat_shading);
    assert!(!material.z_test);
    assert!(!material.z_write);
    assert_eq!(material.z_function, 2);
    assert_eq!(material.metalness, 0.42);
    assert_eq!(material.roughness, 0.58);
    assert_eq!(material.glass_fresnel_color, [0.17, 0.27, 0.37]);
    assert_eq!(material.glass_refraction_scale, 0.07);
    assert_eq!(material.glass_blur_scale, 0.33);
    assert_eq!(material.glass_blur_scale_factor, 1.25);
    assert_eq!(material.translucency_subsurface_color, [0.21, 0.22, 0.23]);
    assert_eq!(material.translucency_transmissive_scale, 0.31);
    assert_eq!(material.translucency_turbulence, 0.41);
    assert_eq!(material.lighting_effect_1, 0.51);
    assert_eq!(material.lighting_effect_2, 0.61);
    assert_eq!(material.subsurface_rolloff, 0.71);
    assert_eq!(material.rimlight_power, 0.81);
    assert_eq!(material.backlight_power, 0.91);
    assert_eq!(material.fresnel_power, 4.5);
    // #3460 — assert the packed word, which is the single canonical
    // representation and the only one the shader reads. Asserting the
    // former duplicate bools proved nothing about what renders.
    use byroredux_renderer::vulkan::material::material_flag::{
        BACK_LIGHTING, RIM_LIGHTING, SOFT_LIGHTING,
    };
    assert_ne!(material.effect_shader_flags & SOFT_LIGHTING, 0);
    assert_ne!(material.effect_shader_flags & RIM_LIGHTING, 0);
    assert_ne!(material.effect_shader_flags & BACK_LIGHTING, 0);
    // #2571 (OBL-D5-01)
    assert_eq!(material.texture_clamp_mode, 1);
    // #4553 — object-LOD resolves its base texture through this helper
    // before the Material exists; it must agree with what translate
    // stores.
    assert_eq!(
        translate_texture_clamp_mode(&source),
        material.texture_clamp_mode
    );
    assert_eq!(material.src_blend_mode, 2);
    assert_eq!(material.dst_blend_mode, 3);
    assert!(material.parallax_height_in_alpha, "#3462");
    assert_eq!(material.parallax_height_scale, 0.06, "#3073");
    assert_eq!(material.parallax_max_passes, 9.0, "#3073");
    // The ordinary-dielectric arm of `material_optical_scalar`: this
    // fixture is `material_kind = 0`, so `ior` must be the shared
    // dielectric constant. The discriminated fire-refraction arm — the
    // half that actually carries a source value — is pinned by
    // `translate_material_copies_the_fire_refraction_distortion_into_ior`.
    assert_eq!(
        material.ior,
        byroredux_core::ecs::components::material::DEFAULT_DIELECTRIC_IOR,
        "#3462"
    );

    // Texture handles.
    assert_eq!(
        material.texture_path.as_deref(),
        Some("Textures/Test/diffuse.dds")
    );
    assert_eq!(
        material.normal_map.as_deref(),
        Some("Textures/Test/normal.dds")
    );
    assert_eq!(material.glow_map.as_deref(), Some("Textures/Test/glow.dds"));
    assert_eq!(
        material.detail_map.as_deref(),
        Some("Textures/Test/detail.dds")
    );
    // #4422 — the producer-declared detail-combine neutral forwards
    // verbatim (fixture value differs from the `Material::default`
    // MODULATE2X neutral on purpose).
    assert!((material.detail_neutral - 65.0f32 / 255.0).abs() < 1e-6);
    assert_eq!(
        material.gloss_map.as_deref(),
        Some("Textures/Test/gloss.dds")
    );
    assert_eq!(material.dark_map.as_deref(), Some("Textures/Test/dark.dds"));
    assert_eq!(
        material.greyscale_texture.as_deref(),
        Some("Textures/Test/lut.dds")
    );
    assert_eq!(
        material.material_path.as_deref(),
        Some("Materials/Test/test.bgsm")
    );

    // Falloff cone — `no_lighting_falloff` fallback arm (no
    // `effect_shader` on this fixture, so `.or_else` must be reached).
    let falloff = material
        .effect_falloff
        .expect("no_lighting_falloff must translate to Some(EffectFalloff)");
    assert_eq!(falloff.start_angle, 0.1);
    assert_eq!(falloff.stop_angle, 0.9);
    assert_eq!(falloff.start_opacity, 0.2);
    assert_eq!(falloff.stop_opacity, 0.8);

    // Non-empty ShaderTypeFields must survive as `Some(Box<..>)`, not
    // silently dropped to `None`.
    let stf = material
        .shader_type_fields
        .expect("non-empty ShaderTypeFields must translate to Some");
    assert_eq!(stf.eye_cubemap_scale, Some(1.23));
}

/// #3462 — `ior` is the one field in the literal whose value is a
/// *function* of two source fields rather than a copy
/// (`material_optical_scalar(material_kind, refraction_strength)`), and
/// the kitchen-sink fixture can only reach its constant arm. This pins
/// the discriminated arm: for `MATERIAL_KIND_FIRE_REFRACTION` the slot
/// carries the authored distortion strength, not an index of refraction.
///
/// `material_kind = 103` is `>= 100` and not `MATERIAL_KIND_GLASS`, so
/// `classify_glass_into_material_with_provenance` returns early and the value survives —
/// which is the behaviour under test, not an accident of the fixture.
#[test]
fn translate_material_copies_the_fire_refraction_distortion_into_ior() {
    let source = ImportedMaterial {
        material_kind: byroredux_renderer::MATERIAL_KIND_FIRE_REFRACTION,
        refraction_strength: 0.63,
        ..ImportedMaterial::default()
    };
    let material = translate_material(&source, None, kitchen_sink_paths(), 0);
    assert_eq!(material.material_kind, 103);
    assert_eq!(
        material.ior, 0.63,
        "the fire-refraction arm must carry `refraction_strength` through"
    );

    // …and the discrimination itself: the same strength on any other
    // kind must NOT reach `ior`, or an ordinary surface would be shaded
    // with a bogus index of refraction.
    let ordinary = translate_material(
        &ImportedMaterial {
            material_kind: 0,
            refraction_strength: 0.63,
            metalness_override: Some(0.42),
            ..ImportedMaterial::default()
        },
        None,
        kitchen_sink_paths(),
        0,
    );
    assert_eq!(
        ordinary.ior,
        byroredux_core::ecs::components::material::DEFAULT_DIELECTRIC_IOR
    );
}

/// #3462 — `effect_shader_flags` is a four-way OR (#4548 added the
/// fourth), and the harness above only ever exercises the second
/// contributor (`pack_imported_material_flags`, via the fixture's
/// soft/rim/back lighting bools) with `extra_material_flags = 0`, no
/// `effect_shader`, and a tangent-space normal slot. A copy reduced to
/// any single contributor keeps that assertion green. Pin all four at
/// once — the `_msn` name rule needs its own call, because it and
/// `extra_material_flags` set the *same* bit (`MODEL_SPACE_NORMALS`)
/// and one fixture cannot attribute it.
#[test]
fn translate_material_unions_all_four_effect_shader_flag_contributors() {
    use byroredux_renderer::vulkan::material::material_flag::{
        EFFECT_SOFT, MODEL_SPACE_NORMALS, SOFT_LIGHTING,
    };
    let source = ImportedMaterial {
        // Contributor 1 — `pack_effect_shader_flags(source.effect_shader)`.
        effect_shader: Some(BsEffectShaderData {
            effect_soft: true,
            ..BsEffectShaderData::default()
        }),
        // Contributor 2 — `pack_imported_material_flags(source)`.
        soft_lighting: true,
        metalness_override: Some(0.42),
        ..ImportedMaterial::default()
    };
    // Contributor 3 — the caller's extra bits (any bit the caller
    // passes is ORed in; `0` for loose-NIF loads). The normal slot here
    // is tangent-space (`normal.dds`), so contributor 4 contributes
    // nothing in this call.
    let material = translate_material(&source, None, kitchen_sink_paths(), MODEL_SPACE_NORMALS);

    for (bit, who) in [
        (EFFECT_SOFT, "pack_effect_shader_flags"),
        (SOFT_LIGHTING, "pack_imported_material_flags"),
        (MODEL_SPACE_NORMALS, "extra_material_flags"),
    ] {
        assert_ne!(
            material.effect_shader_flags & bit,
            0,
            "{who}'s contribution is missing from the union (#3462)"
        );
    }

    // Contributor 4 — the `_msn`-name classifier alone: no extra
    // bits, and a normal slot naming a `_msn.dds` map.
    let mut paths = kitchen_sink_paths();
    paths.textures.normal = Some("Textures/Test/head_msn.dds".to_string());
    let material = translate_material(&source, None, paths, 0);
    assert_ne!(
        material.effect_shader_flags & MODEL_SPACE_NORMALS,
        0,
        "the `_msn`-name classifier's contribution is missing from \
         the union (#4548)"
    );
}

/// #3462 (NIFAL-2026-08-27-04) — the mechanised completeness check that
/// makes the harness's contract above *true* rather than asserted.
///
/// `translate_material_copies_every_canonical_field` claims that
/// "deliberately reverting any single `source.X` → `material.X` line
/// fails exactly the corresponding assertion below". That claim was
/// false for five copies (`water_shader_flags`, `is_water_shader`,
/// `ior`, `parallax_height_in_alpha`, and the two unexercised
/// `effect_shader_flags` contributors) — and it was false in the only
/// way that matters, silently: the `Material` literal has no
/// `..Default::default()` tail, so a *deleted* line is a compile error
/// and the reachable regression is a line *changed* to a constant, which
/// is exactly what a missing assertion cannot see.
///
/// Re-deriving the field list from the source text is the same
/// instrument `anisotropic_rationale_matches_what_the_source_formats_carry`
/// (this file), `crates/renderer/src/shader_constants.rs` and
/// `crates/renderer/src/vulkan/context/skinned_blas_refit.rs` already
/// use, and it is the half a hand-written list can never provide: a
/// field added to the literal without an assertion is added by the same
/// omission that skips the assertion (the sibling defect
/// `#3438` raises for `sanitize_finite`).
///
/// Alphabet, stated precisely: every top-level entry of the
/// `let mut material = Material {` literal whose value mentions
/// `source.` — i.e. every value the *source material* can influence.
/// Entries fed by `paths`/`textures` (already covered by the harness's
/// texture-handle block) and the four Disney-BSDF constants
/// (`subsurface`/`sheen`/`sheen_tint`/`anisotropic`, which have no
/// source at all — see the rationale beside them) are outside it. The
/// check is that *some* test reads the field off the canonical
/// `Material` inside an asserting statement; it does not verify what
/// that assertion claims.
#[test]
fn every_source_derived_material_field_is_pinned_by_a_test() {
    // The literal lives in `core.rs`; the pins live in this boundary's test
    // files. Every `material_translate/*_tests.rs` file belongs in this list.
    // #4411 — keeping them apart is what stops production code being fed to
    // the pin scan as "test code".
    let prod = include_str!("core.rs");
    let bodies = concat!(
        "\n",
        include_str!("translate_tests.rs"),
        "\n",
        include_str!("completeness_tests.rs"),
        "\n",
        include_str!("overlay_pbr_divergence_tests.rs"),
        "\n",
        include_str!("unresolved_gloss_neutral_tests.rs"),
        "\n",
        include_str!("hair_class_tests.rs"),
    );
    // Comments and string literals are blanked before any needle is
    // matched (#4411): this guard's own rationale comment used to pin
    // `alpha` and `alpha_threshold` on its own prose. And only
    // `#[test]`-registered fn bodies feed the scan (#4411 closing
    // facet): a pin inside an uncalled helper is the dead-`assert!`
    // class #4579 exposed, in helper form.
    let tests_code = blank_comments_and_literals(&test_fn_bodies(bodies));
    assert!(
        tests_code.contains("assert"),
        "the #[test] body extraction found no assertions — the scan's \
         parse broke, not the tests"
    );

    let start = prod
        .find("let mut material = Material {")
        .expect("translate_material's canonical `Material` literal moved");
    let literal = &prod[start..];
    let literal = &literal[..literal
        .find("\n    };")
        .expect("no terminator for the `Material` literal")];

    // Split the literal into top-level `field: value` entries. Brace /
    // bracket / paren depth is tracked because several values span
    // multiple lines (`shader_type_fields`'s `if`, `effect_falloff`'s
    // `map`/`or_else` chain, `effect_shader_flags`' four-way OR).
    let mut fields: Vec<String> = Vec::new();
    let mut depth = 0i32;
    let mut name: Option<String> = None;
    let mut value = String::new();
    for line in literal.lines().skip(1) {
        let trimmed = line.trim();
        if depth == 0 && name.is_none() {
            // Between entries: comments and blank lines only.
            let Some((n, rest)) = trimmed.split_once(':') else {
                continue;
            };
            if n.is_empty() || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            name = Some(n.to_string());
            value.clear();
            value.push_str(rest);
        } else {
            value.push_str(trimmed);
        }
        depth += trimmed.bytes().filter(|b| b"([{".contains(b)).count() as i32;
        depth -= trimmed.bytes().filter(|b| b")]}".contains(b)).count() as i32;
        if depth <= 0 && trimmed.ends_with(',') {
            let field = name.take().expect("entry closed without a name");
            if value.contains("source.") {
                fields.push(field);
            }
            value.clear();
            depth = 0;
        }
    }

    assert!(
        fields.len() >= 40,
        "the literal scan found only {} source-derived fields — the \
         `Material` literal or its formatting moved and this guard is no \
         longer guarding anything: {fields:?}",
        fields.len()
    );

    // A field counts as pinned when some `;`-terminated statement in the
    // file's test code both reads it off `material` and can fail:
    // `assert*!` or a panicking `.expect(` (the shape the `Option`
    // fields — `effect_falloff`, `shader_type_fields` — are read with).
    // `pins_field` is the shared scanner so #4411's prose test can drive
    // it directly on synthetic input.
    let pinned = |field: &str| pins_field(&tests_code, field);

    // #4579 -- the pin counts ASSERTIONS, and an assertion that never
    // RUNS still counts: c0b740ce7 orphaned translate_material_copies_
    // every_canonical_field's #[test] onto the #4548 test above it
    // (which then carried two #[test] attributes and ran twice) while
    // this guard stayed green over a test that had become a plain fn.
    // Structural companion: no #[test] in this module may sit above a
    // doc-comment chain that ends at ANOTHER attribute (the orphan shape).
    let needle = "\n#[test]";
    let test_attrs: Vec<usize> = bodies.match_indices(needle).map(|(i, _)| i).collect();
    for at in &test_attrs {
        let mut probe = &bodies[at + needle.len()..];
        while probe.starts_with("//") {
            probe = &probe[probe
                .find(char::from(10))
                .map(|i| i + 1)
                .unwrap_or(probe.len())..];
        }
        let t = probe.trim_start();
        assert!(
            t.starts_with("fn ") || t.starts_with("pub fn "),
            "a #[test] in material_translate's test files is not bound to a fn -- an orphaned attribute shadowing the next test's, the #4579 shape"
        );
    }
    assert!(test_attrs.len() >= 10);

    let unpinned: Vec<&String> = fields.iter().filter(|f| !pinned(f)).collect();
    assert!(
        unpinned.is_empty(),
        "`translate_material` copies {unpinned:?} out of `ImportedMaterial`, but no \
         test asserts on `material.<field>` — reverting those copies to a constant \
         leaves the whole suite green, which is exactly the contract \
         `translate_material_copies_every_canonical_field` claims to hold (#3462)"
    );
}

/// #4411 — the pin scan must see code, not prose. Before the comment and
/// literal stripping, this file's own rationale comment ("…`material.alpha`
/// is not satisfied by an assertion on `material.alpha_threshold`…")
/// contained both needles plus the substring "assert", so both fields
/// were pinned by a comment: the audit's scratch-copy run deleted the two
/// real assertions and the guard still passed.
#[test]
fn pin_scan_requires_code_not_prose() {
    let real = blank_comments_and_literals(
        "assert_eq!(material.alpha, 0.65, \"msg\");\nassert_eq!(material.alpha_threshold, 0.72);",
    );
    assert!(pins_field(&real, "alpha"));
    assert!(pins_field(&real, "alpha_threshold"));

    // The pre-#4411 rationale comment, verbatim in shape, plus a string
    // message carrying the needle: neither prose vector may pin.
    let prose = blank_comments_and_literals(concat!(
        "// Word boundary, so `material.alpha` is not satisfied by an assertion\n",
        "// on `material.alpha_threshold`.\n",
        "assert_eq!(material.roughness, 0.58, \"material.alpha pinned elsewhere\");\n",
    ));
    assert!(!pins_field(&prose, "alpha"), "comment prose must not pin");
    assert!(
        !pins_field(&prose, "alpha_threshold"),
        "string-literal prose must not pin"
    );
    assert!(
        pins_field(&prose, "roughness"),
        "the real assertion still pins"
    );
}

/// A `BsEffectShaderData` falloff must win over `no_lighting_falloff`
/// when both are present — pins the `.or_else` precedence order in
/// `translate_material` (`effect_shader` first) rather than just its
/// presence.
#[test]
fn effect_shader_falloff_takes_precedence_over_no_lighting_falloff() {
    let source = ImportedMaterial {
        effect_shader: Some(BsEffectShaderData {
            falloff_start_angle: 0.15,
            falloff_stop_angle: 0.85,
            falloff_start_opacity: 0.25,
            falloff_stop_opacity: 0.75,
            soft_falloff_depth: 0.05,
            ..Default::default()
        }),
        no_lighting_falloff: Some(NoLightingFalloff {
            start_angle: 0.0,
            stop_angle: 1.0,
            start_opacity: 0.0,
            stop_opacity: 1.0,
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

    let falloff = material.effect_falloff.expect("must translate to Some");
    assert_eq!(falloff.start_angle, 0.15, "effect_shader falloff must win");
    assert_eq!(falloff.soft_falloff_depth, 0.05);
}

/// An empty `ShaderTypeFields` (the common case — no shader variant
/// authored an additional payload) must translate to `None`, not
/// `Some(Box::new(Default))`, so downstream `Option` checks stay a
/// cheap `is_some()` rather than needing to inspect contents.
#[test]
fn empty_shader_type_fields_translates_to_none() {
    let source = ImportedMaterial::default();
    let paths = ResolvedPaths {
        textures: MaterialTextureSet::default(),
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, None, paths, 0);
    assert!(material.shader_type_fields.is_none());
}

/// #3073 (NIFAL-D1) — the other half of the `parallax_height_scale`
/// / `parallax_max_passes` copy: unauthored NIF content
/// (`ImportedMaterial::default()`, both fields `None`) must resolve
/// to the shared named defaults, not `0.0` (`Material`'s own struct
/// default would silently disable POM raymarching entirely if these
/// were ever copied with a bare `unwrap_or_default()`).
#[test]
fn translate_material_falls_back_to_shared_parallax_defaults_when_unauthored() {
    use byroredux_core::ecs::components::material::{
        DEFAULT_PARALLAX_HEIGHT_SCALE, DEFAULT_PARALLAX_MAX_PASSES,
    };

    let source = ImportedMaterial::default();
    let paths = ResolvedPaths {
        textures: MaterialTextureSet::default(),
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, None, paths, 0);
    assert_eq!(
        material.parallax_height_scale,
        DEFAULT_PARALLAX_HEIGHT_SCALE
    );
    assert_eq!(material.parallax_max_passes, DEFAULT_PARALLAX_MAX_PASSES);
}

/// #2572 (OBL-D5-02) — `resolve_normal_alpha_spec_roughness` post-mutates
/// canonical `Material::roughness` *after* `translate_material` has
/// already run, at both real call sites (`cell_loader/spawn.rs`,
/// `scene/nif_loader.rs`). Every existing coverage of that resolver
/// either drives the pure `normal_alpha_spec_roughness` function in
/// isolation, or drives `translate_material` alone through this
/// harness — nothing exercised the two stages back-to-back the way a
/// real spawn does, so a boundary drift between them (e.g. a field the
/// resolver reads that `translate_material` populates differently than
/// expected) had no test that could catch it.
///
/// Representative Oblivion shape per the issue: a non-metal, non-glass
/// material (`material_kind = 0`, `metalness_override` well under the
/// 0.3 gate) whose keyword classifier already resolved a matte default
/// roughness at import time (`roughness_override`), carrying a normal
/// map with no dedicated gloss texture and no authored alpha channel
/// (a DXT1-compressed Oblivion normal map, common in practice) and no
/// authored environment map scale — every input the gate
/// (`normal_alpha_spec_applies`) and the `!normal_has_alpha` overwrite
/// branch require. This does NOT establish that the resulting scalar is
/// visually correct against real Oblivion content (unmeasured, per the
/// issue — the `_tmp_obl_d5_nifal.rs` census harness needs real BSA
/// data this environment doesn't have); it pins that the two-stage
/// pipeline actually wires together and silently overwrites the
/// classifier's roughness the way the issue describes, so a future
/// change to either stage can't quietly stop doing that unnoticed.
#[test]
fn resolve_normal_alpha_spec_roughness_overwrites_classifier_roughness_after_translate() {
    let source = ImportedMaterial {
        material_kind: 0,              // lit surface, not glass/effect
        metalness_override: Some(0.1), // < 0.3 — non-metal
        roughness_override: Some(0.6), // the keyword classifier's matte default
        specular_strength: 2.5,        // NiMaterialProperty.shininess-derived, > 1.2
        env_map_scale: 0.0,            // Oblivion default — no SLSF1-equivalent bit authored
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            normal: Some("Textures/Architecture/Wall01_n.dds".to_string()),
            ..MaterialTextureSet::default()
        },
        material_path: None,
        source_base_color: None,
        texture_set_flags: 0,
    };
    let material = translate_material(&source, Some("Wall01"), paths, 0);
    assert_eq!(
        material.roughness, 0.6,
        "translate_material alone must still carry the classifier's \
         roughness through — the overwrite is the resolver's job, not \
         translate_material's"
    );

    let mut world = World::new();
    let entity = world.spawn();
    world.insert(entity, material);
    world.insert(
        entity,
        MaterialTextureHandles {
            textures: MaterialTextureSet {
                normal: 42,     // non-zero handle — the gate's `normal_map_index != 0`
                smooth_spec: 0, // no dedicated gloss texture (Oblivion convention)
                ..MaterialTextureSet::default()
            },
            normal_has_alpha: false, // no authored alpha channel — the overwrite arm
            // #4423 — this fixture exercises the normal-alpha route; no tint.
            tint_has_alpha: false,
            parallax_height_scale: 0.04,
            parallax_max_passes: 4.0,
        },
    );

    // `bgsm_pbr_scalars_authored = false` — Oblivion has no BGSM.
    resolve_normal_alpha_spec_roughness(&mut world, entity, false);

    let resolved = world.get::<Material>(entity).unwrap();
    assert!(
        (resolved.roughness - 0.70).abs() < 1e-5,
        "the alpha-normal-as-spec fallback must have overwritten the \
         classifier's 0.6 matte default, per normal_alpha_spec_roughness's \
         formula: (0.85 - (2.5 - 1.0) * 0.1).clamp(0.4, 0.85) = 0.70, got {}",
        resolved.roughness
    );
}
