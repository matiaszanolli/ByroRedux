use super::mirror_gloss::unresolved_gloss_neutral_roughness;
use super::*;
use byroredux_core::ecs::components::material::PbrMaterial;
use byroredux_nif::import::{ImportedMaterial, MaterialTextureSet};

/// #3905 — the population the #3639 boundary check structurally cannot
/// see: a gloss map WAS authored (so `smooth_spec.is_none()` is false and
/// the merge left the floor in place) but did not resolve, so the shader's
/// `mat.glossMapIndex != 0u` escape never runs and the material renders
/// over-dark instead of neutral.
#[test]
fn an_authored_but_unresolved_gloss_map_takes_the_neutral_fallback() {
    assert_eq!(
        unresolved_gloss_neutral_roughness(true, false, NEAR_MIRROR_ROUGHNESS_FLOOR, 0),
        Some(PbrMaterial::NO_SIGNAL_NEUTRAL.roughness),
        "handle 0 means no gloss map is bound — whether none was authored \
         or the authored one failed to resolve. Both leave the material \
         pinned at the floor with no per-pixel escape (#3905 / #3639)"
    );
}

/// The sibling the boundary already gets right, re-checked through the
/// resolved predicate: a gloss map that DID resolve gives the shader
/// per-pixel information, so the authored floor must survive.
#[test]
fn a_resolved_gloss_map_keeps_the_near_mirror_floor() {
    assert_eq!(
        unresolved_gloss_neutral_roughness(true, false, NEAR_MIRROR_ROUGHNESS_FLOOR, 7),
        None,
        "a bound gloss map is exactly the per-pixel escape the floor \
         assumes — overriding it here would undo authored near-mirror \
         materials that work today (#3905)"
    );
}

/// Idempotent: the value this writes fails its own floor test, so a rerun
/// (or running after the merge boundary already neutralised the material)
/// is a no-op rather than a second, compounding override.
#[test]
fn the_neutral_is_a_fixed_point() {
    assert_eq!(
        unresolved_gloss_neutral_roughness(true, false, NEAR_MIRROR_NEUTRAL_ROUGHNESS, 0),
        None,
        "the material the #3639 boundary arm already neutralised sits at \
         the neutral, not the floor, so this must not fire again (#3905)"
    );
}

/// Scoped to BGSM content. Keyword-classified legacy material can reach a
/// low roughness by its own route; second-guessing it here would be the
/// #2606 clobber class, one field over.
#[test]
fn non_bgsm_material_is_never_second_guessed() {
    assert_eq!(
        unresolved_gloss_neutral_roughness(false, false, NEAR_MIRROR_ROUGHNESS_FLOOR, 0),
        None,
        "only BGSM-authored scalars reach the clamp floor via \
         `(1.0 - smoothness)`; legacy content must keep whatever \
         classify_pbr_keyword resolved (#3905 / #2606)"
    );
}

/// A material that is merely glossy — not pinned at the floor — keeps its
/// authored roughness. Without this bound the fallback would flatten every
/// gloss-map-less BGSM toward the no-signal roughness.
#[test]
fn an_authored_roughness_above_the_floor_is_left_alone() {
    for roughness in [0.05_f32, 0.2, 0.6, 1.0] {
        assert_eq!(
            unresolved_gloss_neutral_roughness(true, false, roughness, 0),
            None,
            "roughness {roughness} is authored, not the clamp floor — \
             #3639 is about the near-mirror pin specifically (#3905)"
        );
    }
}

/// #5230 — the glass classifier's mirror-pane branch writes exactly the
/// floor's value (0.04) with metalness 1.0. The value-based floor test
/// cannot tell that deliberate mirror from a BGSM stuck at the clamp, so
/// the neutralisation fired and left metalness 1.0 / roughness 0.5: a
/// blurred chrome sheet that is neither authored nor the classifier's
/// mirror. The forced-mirror provenance bit is the exemption.
#[test]
fn a_forced_mirror_pane_is_exempt_even_sitting_at_the_floor() {
    assert_eq!(
        unresolved_gloss_neutral_roughness(true, true, NEAR_MIRROR_ROUGHNESS_FLOOR, 0),
        None,
        "the classifier's mirror 0.04 is a deliberate opaque-conductor \
         finish, not a clamp-floor pin with a missing per-pixel escape — \
         it must survive the spawn pass (#5230)"
    );
}

/// #5230 end-to-end through the translate boundary: a BGSM-authored
/// kind-0 pane named `*mirror*` on a glass-keyword texture takes the
/// classifier's mirror state, reports it in the provenance, and the
/// resolver — fed that provenance the way both spawn sites now feed it —
/// leaves the mirror alone even though every value-level precondition of
/// the #3905 pass holds.
#[test]
fn a_bgsm_mirror_pane_keeps_its_mirror_through_the_spawn_pass_gate() {
    let source = ImportedMaterial {
        // The post-#3639 merge outcome for a spec-on pane with no gloss
        // authored anywhere: neutral roughness with BGSM scalar provenance.
        bgsm_pbr_scalars_authored: true,
        from_bgsm: true,
        metalness_override: Some(0.0),
        roughness_override: Some(NEAR_MIRROR_NEUTRAL_ROUGHNESS),
        has_alpha: true,
        ..ImportedMaterial::default()
    };
    let paths = ResolvedPaths {
        textures: MaterialTextureSet {
            base_color: Some("textures/glass/mirrorpane.dds".to_string()),
            ..MaterialTextureSet::default()
        },
        material_path: Some("materials/tests/mirror.bgsm".to_string()),
        texture_set_flags: 0,
        source_base_color: None,
    };
    let (material, provenance) =
        translate_material_with_provenance(&source, Some("bathroommirror01"), paths, 0);

    assert!(provenance.mirror_pane_forced, "the classifier must report the forced mirror");
    assert_eq!(material.metalness, 1.0);
    assert!(
        (material.roughness - NEAR_MIRROR_ROUGHNESS_FLOOR).abs() < 1e-6,
        "the classifier's mirror floor, got {}",
        material.roughness
    );
    // The spawn pass gate, fed exactly what the spawn sites feed it: the
    // authored flag, the provenance, the Material's own roughness and a
    // gloss handle of 0 (no map resolved).
    assert_eq!(
        unresolved_gloss_neutral_roughness(true, provenance.mirror_pane_forced, material.roughness, 0),
        None,
        "pre-#5230 this returned Some(0.5) — metalness 1.0 with a 0.5 \
         roughness is the blurred-chrome collision (#5230)"
    );
}

/// The two halves of the rule must agree on the value, or a material would
/// render differently depending on which site caught it.
#[test]
fn both_halves_of_the_rule_share_one_neutral() {
    let boundary = crate::asset_provider::material::SOURCES;
    assert!(
        boundary.contains("material.roughness_override = Some(NEAR_MIRROR_NEUTRAL_ROUGHNESS);"),
        "the merge boundary's #3639 arm must use the shared constant, not a \
         second roughness value — the two sites cover disjoint populations of \
         one rule and must not drift apart (#3905)"
    );
}
