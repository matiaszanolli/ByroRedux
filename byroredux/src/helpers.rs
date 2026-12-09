//! Small utility functions used across the application.

use byroredux_core::ecs::components::material::{is_glass_keyword_path, GLASS_SURFACE_BEHAVIOR};
use byroredux_core::ecs::components::Material;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{Children, World};

/// Polished metal backing used for legacy mirror panes. A mirror is an
/// opaque conductor, not a transmissive dielectric: alpha test only cuts
/// away the broken portions of the sheet.
const MIRROR_ROUGHNESS: f32 = 0.04;
const MIRROR_METALNESS: f32 = 1.0;

/// Linear interpolation in `a + (b - a) * t` form. Deliberately NOT
/// `FloatExt::lerp`: glam 0.33.11 changed that formula to
/// `a * (1 - t) + b * t`, which is not bitwise-identical in floating point,
/// and every consumer here feeds deterministic output (TOD sky/weather slots,
/// fog volumes, water day/night colors, golden-frame captures). The bin's
/// scalar and per-component copies (`components.rs`, `weather.rs`,
/// `water.rs`, `fog.rs`) were character-for-character this math.
pub(crate) fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Per-component [`lerp_f32`] of an `[f32; 3]`.
pub(crate) fn lerp_f32x3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [lerp_f32(a[0], b[0], t), lerp_f32(a[1], b[1], t), lerp_f32(a[2], b[2], t)]
}

fn is_mirror_pane(
    mesh_name: Option<&str>,
    texture_path: Option<&str>,
    has_transparent_coverage: bool,
) -> bool {
    has_transparent_coverage
        && mesh_name.is_some_and(|name| name.to_ascii_lowercase().contains("mirror"))
        && texture_path.is_some_and(is_glass_keyword_path)
}

/// Canonical glass classification at material-insert (spawn) time — the
/// single alpha-aware glass decision (canonical-material pass step 3).
///
/// Glass is the conjunction of an authoritative transparency signal
/// (`has_alpha` = the mesh authored `NiAlphaProperty` blend), a
/// dielectric (`metalness < 0.3`), not-a-decal, and EITHER:
///
/// 1. A glass keyword in the texture path, or in the mesh name of a
///    **blended** mesh (the legacy path that covers Oblivion / FO3 / FNV /
///    Skyrim content). #7810 — exporters name every shape after its model, so
///    a name alone does not outrank alpha test: `NVGSRmWallGlass:3` is a
///    ceiling, `FacRmWindowAMid:0` a wall.
/// 2. **`bgem_glass = true`** — the FO4+ BGEM `glass_enabled` flag set by
///    `merge_external_material`. This is an authoritative authored signal
///    that catches FO4 BGEM glass bottles whose atlas texture (e.g.
///    `clutter01.dds`) and node name (e.g. `Bottle:0`) match nothing in
///    the keyword list. Pre-#1280 sub-step 3b those bottles rendered as
///    opaque plastic (`material_kind = 0`, default roughness 0.80).
///
/// The mesh-name source on path 1 is what catches texture-less glass:
/// FNV `ShotGlass` / `DrinkingGlass` share the atlas texture
/// `kitchenutensils01.dds` (no keyword) but their NIF node name carries
/// "glass". The alpha gate is what keeps an opaque `PawnShopWindow`
/// (name has "window", but no blend) OUT of the glass path — pane vs.
/// frame is disambiguated by blend state, never by the keyword alone.
/// Alpha-tested glass is deliberately allowed: broken-pane sheets use alpha
/// test for shard coverage but still need dielectric shading on surviving
/// fragments. Mirror panes are the exception: their mesh name identifies an
/// opaque reflective backing even when the shared cutout texture contains a
/// `glass` keyword.
///
/// On a match, `material_kind` becomes `MATERIAL_KIND_GLASS` and the shared
/// [`GLASS_SURFACE_BEHAVIOR`] supplies metalness, roughness, and IOR. Authored
/// texture-map paths and their parameters remain untouched overlays.
///
/// Existing engine-synthesized kinds are preserved unless the material is an
/// effect-shader carrier authoring an explicit glass surface — either through
/// the authoritative FO4+ `bgem_glass` flag, or through a glass keyword on
/// content that resolved an external material file (`from_bgsm`). A keyword
/// alone, with no external material, cannot override an authored shader type:
/// Skyrim's alchemy workbench intentionally maps its emissive `InnerHaze`
/// effect layers to `plainglasstile01.dds`, and promoting those layers to
/// glass erases their emission and turns the enclosing apparatus black.
/// `from_bgsm` is the provenance signal that separates the two — `.bgem` does
/// not exist pre-FO4, so Skyrim's inline effect shaders never set it. See
/// #2710 for why the keyword arm is gated rather than absent.
/// Call AFTER `Material::resolve_pbr` so the behavior write wins over
/// source-derived PBR scalars.
#[allow(clippy::too_many_arguments)] // One flag per independent glass signal (#4391).
#[cfg(test)]
fn classify_glass_into_material(
    material: &mut Material,
    mesh_name: Option<&str>,
    texture_path: Option<&str>,
    has_transparent_coverage: bool,
    is_decal: bool,
    bgem_glass: bool,
    external_material_resolved: bool,
    window_env_mapping: bool,
) {
    classify_glass_into_material_with_provenance(
        material,
        mesh_name,
        texture_path,
        has_transparent_coverage,
        // This test wrapper's coverage is blended; the alpha-test-only cases
        // call the provenance form.
        has_transparent_coverage,
        is_decal,
        bgem_glass,
        external_material_resolved,
        false,
        window_env_mapping,
    );
}

/// Returns whether the **mirror-pane branch fired** — the classifier forced
/// its opaque-conductor mirror state (`material_kind = 0`, metalness 1.0,
/// roughness 0.04) onto the material. That state is deliberate, so the
/// spawn-time #3905 pass (`resolve_unresolved_gloss_neutral_roughness`)
/// exempts it: the forced 0.04 is not "a BGSM stuck at the clamp floor" and
/// must not be neutralised to 0.5 (#5230 — the rewrite left metalness 1.0 /
/// roughness 0.5, a blurred chrome sheet that is neither authored nor the
/// classifier's mirror).
#[allow(clippy::too_many_arguments)] // Same signal set as classify_glass_into_material, plus the provenance tuple it returns.
pub(crate) fn classify_glass_into_material_with_provenance(
    material: &mut Material,
    mesh_name: Option<&str>,
    texture_path: Option<&str>,
    has_transparent_coverage: bool,
    has_blend: bool,
    is_decal: bool,
    bgem_glass: bool,
    external_material_resolved: bool,
    from_bgsm: bool,
    window_env_mapping: bool,
) -> bool {
    let keyword_match = texture_path.is_some_and(is_glass_keyword_path)
        || (has_blend && mesh_name.is_some_and(is_glass_keyword_path));
    // #2710 / #4283 — the effect-shader carrier is promoted to glass by an
    // authored BGEM glass flag, or by a glass keyword **on external-material
    // content only**. `external_material_resolved` is the provenance
    // discriminator ("an external material description was resolved",
    // whatever its format: `.bgsm`/`.bgem` merge, Starfield CDB), not a
    // game check. Pre-#4283 this read `from_bgsm`, which the CDB fallback
    // deliberately leaves clear (that flag is the FO4 spec-glossiness
    // convention), so Starfield's 748 effect-shader glass blocks could
    // never take the dielectric path FO4's identical authoring does.
    // That is what separates the two real cases, both of which are
    // effect-shader carriers with a glass keyword:
    //
    //   * FO4+ authors ordinary glass on `BSEffectShaderProperty` with a
    //     `.bgem` beside it (Nuka-Cola `nukacola_glass.dds`), sometimes
    //     without setting the BGEM glass flag. That should be glass.
    //   * Skyrim's alchemy bench authors emissive `InnerHaze` layers on the
    //     same carrier and shares `plainglasstile01.dds` with the
    //     surrounding shells — with no `.bgem`, because the format does not
    //     exist pre-FO4. Promoting those erases their emission and turns the
    //     apparatus black (`322f33a8`).
    //
    // `322f33a8` fixed the second case by deleting the keyword arm outright,
    // which made the first structurally unreachable for any effect material
    // whose BGEM misses `bgem_uses_glass_behavior`'s heuristic.
    let effect_glass_carrier = material.material_kind
        == byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
        && (bgem_glass || (keyword_match && external_material_resolved));

    // #4255 (SKY-D7-2026-09-11-01) — `material_kind` is an overloaded union:
    // `0..=20` is the verbatim authored Skyrim `BSLightingShaderProperty.
    // shader_type` (0 = Default, no specific dispatch); `>= 100` is
    // engine-synthesized. The guard below already protects the synthesized
    // range; a NON-DEFAULT authored lit shader type needs the identical
    // protection, or a bare keyword match silently discards a real, specific
    // dispatch with no way back. This gate asks specifically "did a BGSM
    // re-specify the shader type",
    // which the CDB fallback does not (it patches scalars, and effect
    // carriers sit at kind 0/101 outside this 2..=20 range anyway, so
    // #4283's split changes nothing for this gate); a keyword alone on
    // inline NIF data cannot. `material_kind == 0` (Default)
    // is deliberately NOT protected — that is the intended keyword-glass path
    // every ordinary Skyrim glass window/bottle takes, and always has.
    //
    // #4392 — Environment Map (1) is equally NOT protected, and must stay
    // that way: it is how Skyrim authors ordinary glass apparatus. The
    // pre-fix `1..=20` range split one physical surface by shader variant —
    // the alchemy labs' `InnerGlass02`/`OuterGlass02`/`Liquid02` shells on
    // `plainglasstile01.dds` are authored kind 1 and lost GLASS, while
    // `alchemytolfdirsalembic01.nif` authors the same sub-meshes on the same
    // texture as kind 0 and kept it. Census (Skyrim SE Meshes0/1, 22,047
    // NIFs, glass-keyword population): kinds 0 (29), 1 (80 — the alchemy
    // labs, load-screen/Hearthfire variants, `winterholdbookcase01`), 2 (1),
    // 11 (7). Kinds 2..=20 stay guarded — their dispatches (Glow, Hair,
    // Parallax, MultiLayerParallax, …) are specific rendering modes a
    // keyword must not clobber, and only 2 and 11 actually co-occur with
    // glass keywords in vanilla. The ice false positives that kind 1 shared
    // (ice wraith, `dragon_snow`, ice floes — and the kind-0 twins
    // `dragon_icelake`, `icevine01*`) are handled at the keyword list
    // (`is_glass_keyword_path` no longer treats ice as glass), not by
    // shader-type partition.
    //
    // `external_material_resolved` is too broad here: Starfield's CDB
    // fallback supplies scalars but does not author the shader dispatch.
    let lit_carrier_authored_dispatch = (2..=20).contains(&material.material_kind) && !from_bgsm;

    // Engine-synthesized behavior already selected — preserve it unless this
    // is the source-format effect carrier used to author an explicit glass
    // surface. The transparency/dielectric/decal gates below still apply.
    if (material.material_kind >= 100
        && material.material_kind != byroredux_renderer::MATERIAL_KIND_GLASS
        && !effect_glass_carrier)
        || lit_carrier_authored_dispatch
    {
        return false;
    }
    if is_mirror_pane(mesh_name, texture_path, has_transparent_coverage) {
        // #4255 — an authored non-default lit dispatch that survived the
        // guard above (i.e. `from_bgsm` was true) must not be clobbered
        // here either. In particular an authored EnvironmentMap (1)
        // material IS already the mirror dispatch; forcing it to the
        // generic `material_kind = 0` path is a downgrade, not a fix.
        if (1..=20).contains(&material.material_kind) {
            return false;
        }
        material.material_kind = 0;
        material.metalness = MIRROR_METALNESS;
        material.roughness = MIRROR_ROUGHNESS;
        return true;
    }
    if !has_transparent_coverage || is_decal {
        return false;
    }
    // Conductors are never inferred as glass from a keyword. An authored
    // BGEM glass signal is stronger than the source carrier's fallback PBR
    // values, however: legacy BSEffect defaults to metalness 0.4 even for
    // clear shells such as Port-A-Diner. The shared behavior overwrites that
    // placeholder metalness below.
    let bgem_effect_fallback =
        bgem_glass && material.material_kind == byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
    if material.metalness >= 0.3 && !bgem_effect_fallback {
        return false;
    }
    // #4237 / FO3-D1-2026-09-11-02 — an authored FO3/FNV
    // `Window_Environment_Mapping`/`Eye_Environment_Mapping` shader-flag
    // bit is an independent positive glass signal: it comes from the shader
    // property itself, not a filename rescan. Unlike `bgem_glass` it is NOT
    // self-sufficient — the caller must pass it only for blend-covered
    // surfaces (#4391, measured in `translate_material`), because vanilla
    // sets these bits on alpha-tested cutout atlases that are not glass.
    if !keyword_match && !bgem_glass && !window_env_mapping {
        return false;
    }
    material.material_kind = byroredux_renderer::MATERIAL_KIND_GLASS;
    material.apply_surface_behavior(GLASS_SURFACE_BEHAVIOR);
    false
}

/// Add a child entity to a parent's Children component, creating it if needed.
pub(crate) fn add_child(world: &mut World, parent: EntityId, child: EntityId) {
    let has_children = world
        .query::<Children>()
        .map(|q| q.get(parent).is_some())
        .unwrap_or(false);

    if has_children {
        let mut cq = world.query_mut::<Children>().unwrap();
        cq.get_mut(parent).unwrap().0.push(child);
    } else {
        world.insert(parent, Children(vec![child]));
    }
}

pub(crate) fn world_resource_set<R: byroredux_core::ecs::Resource>(
    world: &World,
    f: impl FnOnce(&mut R),
) {
    let mut guard = world.resource_mut::<R>();
    f(&mut guard);
}

#[cfg(test)]
mod glass_classification_tests {
    use super::*;

    const GLASS: u32 = byroredux_renderer::MATERIAL_KIND_GLASS;
    // Not re-exported at the renderer crate root (only the >= 100
    // engine-synthesized kinds are) — see `shader_constants_data.rs`.
    const MULTI_LAYER_PARALLAX: u32 = 11;

    fn mat() -> Material {
        Material::default()
    }

    #[test]
    fn texture_keyword_glass_with_alpha_is_classified_and_smoothed() {
        // FNV whiskey bottle: texture path carries "bottle", alpha-blend.
        let mut m = mat();
        m.roughness = 0.40; // post-resolve_pbr glossiness value
        classify_glass_into_material(
            &mut m,
            Some("WhiskeyBottle01:0"),
            Some("textures/clutter/liquorbottles/whiskeybottle01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, GLASS);
        assert!(m.roughness <= 0.11, "forced glass-smooth");
    }

    #[test]
    fn mesh_name_glass_catches_keywordless_texture() {
        // FNV ShotGlass / DrinkingGlass: atlas texture has NO keyword,
        // but the NIF node name does. Alpha-blended → glass.
        let mut m = mat();
        m.roughness = 0.60;
        classify_glass_into_material(
            &mut m,
            Some("DrinkingGlass:0"),
            Some("textures/clutter/junk/kitchenutensils01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, GLASS);
        assert!(m.roughness <= 0.11);
    }

    #[test]
    fn alpha_tested_restroom_mirror_is_opaque_reflective() {
        // FNV restroom mirrors use a shared broken-glass alpha-test texture
        // to cut holes in a silver-backed pane. The surviving coverage must
        // reflect, not refract the room behind the wall.
        let mut m = mat();
        m.alpha_test = true;
        m.roughness = 0.80;
        classify_glass_into_material(
            &mut m,
            Some("RestroomMirror01:1"),
            Some("textures/clutter/junk/brokenglasssheet01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, 0);
        assert_eq!(m.metalness, MIRROR_METALNESS);
        assert_eq!(m.roughness, MIRROR_ROUGHNESS);
    }

    #[test]
    fn alpha_tested_broken_pane_without_mirror_name_is_glass() {
        let mut m = mat();
        m.alpha_test = true;
        m.roughness = 0.80;
        classify_glass_into_material(
            &mut m,
            Some("BrokenWindowPane:1"),
            Some("textures/clutter/junk/brokenglasssheet01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, GLASS);
        assert!(m.roughness <= 0.11);
    }

    #[test]
    fn opaque_window_name_is_not_glass() {
        // PawnShopWindow: name has "window" but NO alpha-blend → the pane
        // is baked / separate; this opaque mesh must NOT become glass and
        // its roughness must be left untouched (no over-shine).
        let mut m = mat();
        m.roughness = 0.80;
        classify_glass_into_material(
            &mut m,
            Some("PawnShopWindow:0"),
            Some("textures/architecture/westside/pawnshop_d.dds"),
            false, // no alpha blend
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, 0, "opaque window stays non-glass");
        assert_eq!(m.roughness, 0.80, "roughness untouched");
    }

    #[test]
    fn conductor_with_glass_keyword_is_not_glass() {
        // A metal-classified surface (metalness override ≥ 0.3) is never
        // glass even if a keyword matches.
        let mut m = mat();
        m.metalness = 0.90;
        m.roughness = 0.30;
        classify_glass_into_material(
            &mut m,
            Some("glasscasing"),
            Some("metalglass.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, 0);
    }

    #[test]
    fn unrelated_effect_shader_kind_is_preserved() {
        // Engine-synthesized kinds (≥ 100) win when there is no explicit
        // glass signal — never demote an ordinary fire plane.
        let mut m = mat();
        m.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
        classify_glass_into_material(
            &mut m,
            Some("fireplane"),
            Some("textures/effects/fire.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(
            m.material_kind,
            byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
        );
    }

    #[test]
    fn glass_keyword_does_not_override_effect_shader_semantics() {
        // Skyrim's alchemy workbench authors InnerHaze as BSEffectShader but
        // shares plainglasstile01.dds with the surrounding glass shells. The
        // explicit shader role outranks this ambiguous texture keyword.
        //
        // `from_bgsm = false` is the load-bearing input (#2710): Skyrim has
        // no `.bgem`, so nothing external corroborates the keyword. The FO4
        // twin of this test is
        // `glass_keyword_promotes_effect_shader_carrier_with_external_material`
        // below — the two directions must be pinned together, which is what
        // `322f33a8` lost when it rewrote this test in place.
        let mut m = mat();
        m.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
        m.texture_path = Some("textures/clutter/plainglasstile01.dds".into());
        let texture_path = m.texture_path.clone();

        classify_glass_into_material(
            &mut m,
            Some("InnerHaze01:8"),
            texture_path.as_deref(),
            true,
            false,
            false,
            false,
            false,
        );

        assert_eq!(
            m.material_kind,
            byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
        );
        assert_eq!(
            m.texture_path.as_deref(),
            Some("textures/clutter/plainglasstile01.dds")
        );
    }

    /// #2710 — the FO4 direction, restored beside the Skyrim one rather
    /// than replacing it. FO4 commonly authors ordinary glass on a
    /// `BSEffectShaderProperty` whose `.bgem` does not set the glass flag
    /// (`bgem_uses_glass_behavior` is a heuristic bundle, see #2626), and
    /// the explicit semantic name/texture is then the only signal there is.
    /// The external material is what makes that signal trustworthy here.
    #[test]
    fn glass_keyword_promotes_effect_shader_carrier_with_external_material() {
        let mut m = mat();
        m.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
        m.texture_path = Some("textures/clutter/nukacola_glass.dds".into());
        let texture_path = m.texture_path.clone();

        classify_glass_into_material(
            &mut m,
            Some("NukaCola_Glass:3"),
            texture_path.as_deref(),
            true,
            false,
            false, // BGEM resolved, but its glass flag is NOT set
            true,  // …and that resolution is the provenance signal
            false,
        );

        assert_eq!(m.material_kind, GLASS);
        assert_eq!(m.roughness, GLASS_SURFACE_BEHAVIOR.roughness);
        assert_eq!(m.ior, GLASS_SURFACE_BEHAVIOR.ior);
        assert_eq!(
            m.texture_path.as_deref(),
            Some("textures/clutter/nukacola_glass.dds"),
            "promotion must not disturb the authored texture overlay"
        );
    }

    /// #2710 — the discriminator is provenance, not game. The same FO4-shaped
    /// carrier and keyword with no external material resolved stays an effect
    /// surface, so a future refactor can't quietly turn `from_bgsm` back into
    /// "is this FO4" and get the Skyrim case right by accident.
    #[test]
    fn glass_keyword_alone_does_not_promote_an_inline_effect_carrier() {
        let mut m = mat();
        m.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
        m.texture_path = Some("textures/clutter/nukacola_glass.dds".into());
        let texture_path = m.texture_path.clone();

        classify_glass_into_material(
            &mut m,
            Some("NukaCola_Glass:3"),
            texture_path.as_deref(),
            true,
            false,
            false,
            false, // no `.bgem` resolved for this mesh
            false,
        );

        assert_eq!(
            m.material_kind,
            byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER,
            "an uncorroborated keyword must not outrank the authored carrier"
        );
    }

    #[test]
    fn decal_and_opaque_non_keyword_are_not_glass() {
        // Decal with glass keyword + alpha → excluded by the decal gate.
        let mut m = mat();
        classify_glass_into_material(
            &mut m,
            Some("glassdecal"),
            Some("glass.dds"),
            true,
            true,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, 0);
        // Plain alpha-blend wood (no keyword) stays non-glass — guards the
        // historical FNV-wood-table / Markarth-banner false positives.
        let mut w = mat();
        classify_glass_into_material(
            &mut w,
            Some("WoodTable01"),
            Some("textures/furniture/woodtable01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(w.material_kind, 0);
    }

    // ── #1280 sub-step 3b — BGEM glass_enabled as authoritative trigger ──

    #[test]
    fn bgem_glass_classifies_keywordless_bottle() {
        // FO4 BGEM glass bottle: atlas texture `clutter01.dds` (no
        // keyword), node name `Bottle:0` (no glass keyword), but the
        // referenced .bgem file authored `glass_enabled = true`.
        // `merge_external_material` forwarded the bit; this assertion
        // pins that we honour it as an authoritative glass signal.
        let mut m = mat();
        m.roughness = 0.80; // post-BGSM-merge non-glass roughness
        classify_glass_into_material(
            &mut m,
            Some("Bottle:0"),
            Some("textures/clutter/clutter01.dds"),
            true,
            false,
            true, // bgem_glass
            false,
            false,
        );
        assert_eq!(
            m.material_kind, GLASS,
            "BGEM glass_enabled must classify even without keyword in path/name"
        );
        assert!(
            m.roughness <= 0.11,
            "BGEM glass must still be forced glass-smooth"
        );
    }

    #[test]
    fn bgem_glass_promotes_effect_carrier_and_preserves_texture_overlays() {
        // Real FO4 path: the NIF's BSEffectShaderProperty first selects kind
        // 101, then the referenced BGEM supplies glass_enabled plus its map
        // set. The carrier kind must not prevent the shared glass behavior.
        let mut m = mat();
        m.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
        // Real BSEffect fallback before shared glass behavior is applied.
        m.metalness = 0.40;
        m.texture_path = Some("textures/clutter/clutter01.dds".into());
        m.normal_map = Some("textures/clutter/clutter01_n.dds".into());
        m.glow_map = Some("textures/clutter/clutter01_g.dds".into());
        let texture_path = m.texture_path.clone();

        classify_glass_into_material(
            &mut m,
            Some("Bottle:0"),
            texture_path.as_deref(),
            true,
            false,
            true,
            true,
            false,
        );

        assert_eq!(m.material_kind, GLASS);
        assert_eq!(m.roughness, GLASS_SURFACE_BEHAVIOR.roughness);
        assert_eq!(m.metalness, GLASS_SURFACE_BEHAVIOR.metalness);
        assert_eq!(m.ior, GLASS_SURFACE_BEHAVIOR.ior);
        assert_eq!(
            m.texture_path.as_deref(),
            Some("textures/clutter/clutter01.dds")
        );
        assert_eq!(
            m.normal_map.as_deref(),
            Some("textures/clutter/clutter01_n.dds")
        );
        assert_eq!(
            m.glow_map.as_deref(),
            Some("textures/clutter/clutter01_g.dds")
        );
    }

    #[test]
    fn bgem_glass_without_alpha_is_not_classified() {
        // Even when BGEM authored `glass_enabled = true`, an opaque
        // mesh (`has_alpha = false`) is left alone — the alpha gate is
        // the authoritative transparency check and applies to both
        // legacy keyword and BGEM signal paths. A modder's BGEM with a
        // stuck glass_enabled flag on an opaque architecture piece
        // must NOT silently become a glass surface.
        let mut m = mat();
        classify_glass_into_material(
            &mut m,
            Some("OpaqueFloor"),
            Some("textures/opaque.dds"),
            false, // no alpha
            false,
            true, // bgem_glass
            false,
            false,
        );
        assert_eq!(m.material_kind, 0);
    }

    #[test]
    fn bgem_glass_on_decal_is_not_classified() {
        // Decals are excluded from glass classification even with
        // bgem_glass set — the decal gate is upstream of the trigger
        // check.
        let mut m = mat();
        classify_glass_into_material(
            &mut m,
            Some("BgemDecal"),
            Some("textures/decal.dds"),
            true,
            true, // is_decal
            true, // bgem_glass
            false,
            false,
        );
        assert_eq!(m.material_kind, 0);
    }

    #[test]
    fn bgem_glass_on_conductor_is_not_classified() {
        // A material the keyword classifier marked as metal (e.g.
        // chromed surface that the BGEM author also flagged
        // glass-style for refraction) is still NOT classified as glass
        // — metalness >= 0.3 is the dielectric gate, and glass is
        // dielectric by definition. Mod conflict / mis-authoring stays
        // visible rather than being silently mis-classified.
        let mut m = mat();
        m.metalness = 0.85;
        classify_glass_into_material(
            &mut m,
            Some("ChromedGlassyTrim"),
            Some("textures/trim.dds"),
            true,
            false,
            true, // bgem_glass
            false,
            false,
        );
        assert_eq!(m.material_kind, 0);
    }

    /// Regression for #4255 (SKY-D7-2026-09-11-01) — a real vanilla Skyrim
    /// population: `MultiLayerParallax` (11) ice surfaces (`icefrozen01`,
    /// widened into keyword reachability by #3359) must keep their
    /// inner-layer-parallax dispatch, not fall to flat glass refraction. No
    /// external material is involved (inline NIF authoring), so `from_bgsm`
    /// is false — exactly the case the guard must protect.
    #[test]
    fn multi_layer_parallax_ice_surface_survives_glass_keyword() {
        let mut m = mat();
        m.material_kind = MULTI_LAYER_PARALLAX;
        classify_glass_into_material(
            &mut m,
            Some("IceWall01"),
            Some("textures/dungeons/icefrozen01.dds"),
            true,
            false,
            false,
            false, // no external material — inline NIF authoring
            false,
        );
        assert_eq!(
            m.material_kind, MULTI_LAYER_PARALLAX,
            "an authored MultiLayerParallax ice surface must not be demoted to flat glass"
        );
    }

    /// Regression for #4392 — Skyrim authors ordinary glass apparatus as
    /// Environment Map (authored kind 1): the alchemy labs' `InnerGlass02` /
    /// `OuterGlass02` / `Liquid02` shells on `plainglasstile01.dds`
    /// (`alchemyworkstation.nif`, `alchemyworkbench.nif`, the workbench
    /// variants, `winterholdbookcase01.nif` — 80 meshes in the census). The
    /// pre-fix `1..=20` guard returned before the glass gates, so every
    /// player-usable alchemy lab rendered its apparatus as an alpha-blended
    /// env-mapped shell while `alchemytolfdirsalembic01.nif` — the same
    /// sub-meshes on the same texture, authored kind 0 — classified as
    /// refractive glass.
    #[test]
    fn environment_map_alchemy_glass_classifies_as_glass() {
        let mut m = mat();
        m.material_kind = 1; // authored Environment Map
        m.roughness = 0.5;
        classify_glass_into_material(
            &mut m,
            Some("InnerGlass02"),
            Some("textures/clutter/plainglasstile01.dds"),
            true,
            false,
            false,
            false, // no external material — inline NIF authoring
            false,
        );
        assert_eq!(
            m.material_kind, GLASS,
            "an authored Environment Map glass apparatus must classify as \
             glass, not stay an env-mapped shell (#4392)"
        );
    }

    /// #4392 parity case — the alembic: the same physical surface authored
    /// as Default (0) must keep reaching GLASS through the same keyword, so
    /// the two authoring variants of one asset family agree again.
    #[test]
    fn alembic_default_kind_matches_environment_map_glass() {
        let mut m = mat();
        m.material_kind = 0; // authored Default
        m.roughness = 0.5;
        classify_glass_into_material(
            &mut m,
            Some("InnerGlass02"),
            Some("textures/clutter/plainglasstile01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, GLASS);
    }

    /// #4392 — the ice false positives the kind-1 guard used to catch are
    /// handled at the keyword list instead: ice wraith / `dragon_snow` /
    /// ice floes are opaque frozen solids and must not take the refractive
    /// glass dispatch even when authored Environment Map with coverage.
    #[test]
    fn environment_map_ice_is_not_glass_kind() {
        let mut m = mat();
        m.material_kind = 1; // authored Environment Map
        classify_glass_into_material(
            &mut m,
            Some("IceWraithBody"),
            Some("textures/actors/icewraith/icewraith01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(
            m.material_kind, 1,
            "ice is smooth dielectric PBR, not glass kind — the keyword \
             list owns this false-positive class (#4392)"
        );
    }

    /// Regression for #4255 — a glowing soul gem (`gem` keyword, word-
    /// boundary matched) authoring a non-default lit shader type must keep
    /// its dispatch rather than losing it to glass. Uses SkinTint (5) as a
    /// stand-in non-default type distinct from both 0 (Default) and 11
    /// (already covered above) to widen the regression's coverage of the
    /// `1..=20` range.
    #[test]
    fn gem_keyword_on_non_default_shader_type_is_not_reclassified() {
        let mut m = mat();
        m.material_kind = 5; // SkinTint
        classify_glass_into_material(
            &mut m,
            Some("SoulGemGlow01"),
            Some("textures/clutter/soulgems/soulgem01.dds"),
            true,
            false,
            false,
            false, // no external material
            false,
        );
        assert_eq!(
            m.material_kind, 5,
            "a gem-keyword match must not override an authored non-default shader type"
        );
    }

    /// Regression for #4255 — `material_kind == 0` (Default, no specific
    /// dispatch) is deliberately NOT protected: this is the intended
    /// keyword-glass path every ordinary Skyrim glass window/bottle takes,
    /// and this fix must not change that.
    #[test]
    fn default_shader_type_still_classifies_as_glass_via_keyword() {
        let mut m = mat();
        m.material_kind = 0;
        m.roughness = 0.5;
        classify_glass_into_material(
            &mut m,
            Some("Window01"),
            Some("textures/architecture/windowglass01.dds"),
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(m.material_kind, GLASS);
    }

    /// A non-default authored shader type with an EXPLICIT external-material
    /// signal (`from_bgsm = true`) is the one case the guard must still
    /// allow through — mirrors `effect_glass_carrier`'s identical
    /// provenance discrimination for the effect-shader carrier.
    #[test]
    fn from_bgsm_still_allows_override_of_a_non_default_shader_type() {
        let mut m = mat();
        m.material_kind = 5; // SkinTint
        classify_glass_into_material_with_provenance(
            &mut m,
            Some("SomeMesh"),
            Some("textures/glass_override.dds"),
            true,
            true,
            false,
            false,
            true, // external material was resolved
            true, // from_bgsm — authoritative dispatch provenance
            false,
        );
        assert_eq!(
            m.material_kind, GLASS,
            "an external BGSM's authoritative signal must still be able to override"
        );
    }

    #[test]
    fn cdb_resolution_does_not_authorize_overriding_a_lit_dispatch() {
        let mut m = mat();
        m.material_kind = 5; // SkinTint
        classify_glass_into_material_with_provenance(
            &mut m,
            Some("SomeMesh"),
            Some("textures/glass_override.dds"),
            true,
            true,
            false,
            false,
            true,  // CDB resolved
            false, // no BGSM shader-dispatch authoring
            false,
        );
        assert_eq!(m.material_kind, 5);
    }

    /// #7810 — alpha test without blend is not enough for a name alone: the
    /// shapes of a window-wall kit are named after the model, not the surface.
    /// A glass *texture* still marks an alpha-tested broken pane.
    #[test]
    fn a_mesh_name_marks_glass_only_on_a_blended_mesh() {
        let classify = |name: &str, texture: &str, blended: bool| {
            let mut m = mat();
            classify_glass_into_material_with_provenance(
                &mut m,
                Some(name),
                Some(texture),
                true,
                blended,
                false,
                false,
                false,
                false,
                false,
            );
            m.material_kind
        };
        assert_ne!(classify("NVGSRmWallGlass:3", "textures/dungeons/nvsaloon_ceiling.dds", false), GLASS);
        assert_ne!(classify("StreetSignMDJarndyceWay:2", "textures/architecture/streetsign01.dds", false), GLASS);
        assert_eq!(classify("ShotGlass:0", "textures/clutter/kitchenutensils01.dds", true), GLASS);
        assert_eq!(classify("Pane:0", "textures/architecture/brokenglasssheet.dds", false), GLASS);
    }

    /// Sibling fix (SIBLING checklist item): `is_mirror_pane`'s unconditional
    /// zero of `material_kind` must not clobber an authored EnvironmentMap
    /// (1) dispatch either — that IS already the mirror-reflection dispatch,
    /// forcing it to the generic `material_kind = 0` path is a downgrade.
    #[test]
    fn mirror_pane_heuristic_does_not_clobber_authored_environment_map() {
        let mut m = mat();
        m.material_kind = 1; // EnvironmentMap
        classify_glass_into_material(
            &mut m,
            Some("MirrorFrame01"),
            Some("textures/architecture/mirrorglass01.dds"),
            true,
            false,
            false,
            false, // no external material
            false,
        );
        assert_eq!(
            m.material_kind, 1,
            "an authored EnvironmentMap dispatch must survive the mirror-pane heuristic"
        );
    }

    // #4237 / FO3-D1-2026-09-11-02 — an authored FO3/FNV
    // Window_Environment_Mapping/Eye_Environment_Mapping shader-flag bit is
    // an independent positive glass signal, same standing as `bgem_glass`.
    #[test]
    fn window_env_mapping_classifies_glass_on_a_non_keyword_filename() {
        // Atlas-shared texture with no glass keyword ("glass", "crystal",
        // "window", "bottle", "jar", "vial"), no keyword mesh name either —
        // the exact case a bare keyword scan misses.
        let mut m = mat();
        m.roughness = 0.60;
        classify_glass_into_material(
            &mut m,
            Some("StorefrontPane01:0"),
            Some("textures/architecture/office/officeatlas01.dds"),
            true,  // alpha-blended
            false, // not a decal
            false, // no BGEM glass flag (FO3/FNV predates BGEM)
            false, // no external material
            true,  // window_env_mapping
        );
        assert_eq!(
            m.material_kind, GLASS,
            "an authored window/eye env-mapping bit must classify glass even with no keyword match"
        );
    }

    #[test]
    fn window_env_mapping_false_does_not_promote_an_ordinary_opaque_surface() {
        // Same atlas texture, no window/eye env-mapping authored: must NOT
        // become glass on this signal alone (it still has no keyword match).
        let mut m = mat();
        classify_glass_into_material(
            &mut m,
            Some("OfficeDesk01:0"),
            Some("textures/architecture/office/officeatlas01.dds"),
            true,
            false,
            false,
            false,
            false, // window_env_mapping
        );
        assert_ne!(
            m.material_kind, GLASS,
            "no glass signal (keyword, BGEM, or window env-mapping) must not classify glass"
        );
    }

    #[test]
    fn window_env_mapping_does_not_override_the_conductor_gate() {
        // A reflective conductor (e.g. polished metal window frame) with the
        // env-mapping bit authored must still be rejected by the
        // metalness >= 0.3 dielectric gate — this signal is not stronger
        // than the physical material classification.
        let mut m = mat();
        m.metalness = 0.9;
        classify_glass_into_material(
            &mut m,
            Some("MetalFrame01:0"),
            Some("textures/architecture/office/officeatlas01.dds"),
            true,
            false,
            false,
            false,
            true, // window_env_mapping
        );
        assert_ne!(
            m.material_kind, GLASS,
            "a conductor must not be reclassified as glass by window_env_mapping alone"
        );
    }
}
