//! Normal-alpha-as-spec resolution — the Skyrim/Gamebryo convention where the normal map's
//! alpha channel carries the specular intensity mask.

use crate::components::MaterialTextureHandles;
use byroredux_core::ecs::components::material::Material;
use byroredux_core::ecs::{EntityId, World};

use crate::material_translate::constants::has_own_optics;

/// Does the normal-alpha-as-spec convention apply to this material?
///
/// True for ordinary surface (`material_kind < 100`) that ships a normal map but no dedicated
/// gloss/specular texture. Environment-mapped materials remain eligible:
/// when no environment mask is authored, normal alpha is also the fallback
/// reflection mask — except MultiLayerParallax (Skyrim ice, kind 11), whose
/// normal alpha is a local specular mask only and whose reflection is
/// unmasked (`triangle.frag`'s `environmentReflectionMask`; kind 1 keeps the
/// fallback). Excludes glass/effect kinds (>= 100, own optics). The
/// inputs are the exact values both the spawn write-back and the render
/// path read from the `Material` / [`MaterialTextureHandles`] components,
/// so the gate cannot diverge between the two call sites.
pub(crate) fn normal_alpha_spec_applies(
    material_kind: u32,
    normal_map_index: u32,
    gloss_map_index: u32,
) -> bool {
    !has_own_optics(material_kind) && normal_map_index != 0 && gloss_map_index == 0
}

/// Should the per-draw gloss slot be re-pointed at the normal map with the
/// [`crate::material_translate::NORMAL_ALPHA_SPEC_BIT`]? The render-side half of the pair whose spawn-side
/// half is [`resolve_normal_alpha_spec_roughness`].
///
/// #2445 (MAT-D3-03) — the `material.is_none()` arm is the point of this
/// function existing. The two halves were documented as unable to diverge
/// because they share [`normal_alpha_spec_applies`], which is necessary but
/// not sufficient: the spawn half *early-returns* on an entity with no
/// `Material` (it reads its inputs out of that component), while the render
/// half had no equivalent guard and simply substituted its no-`Material`
/// fallback scalars — which still pass the shared predicate. A `Material`-less
/// draw carrying a normal map therefore bound the gloss slot with nothing
/// having resolved the paired roughness. #2444 removed the only population in
/// that shape (exterior terrain / LOD, which do carry normal maps), so this
/// makes the invariant hold by construction rather than by the accident of no
/// such population existing.
pub(crate) fn normal_alpha_spec_binding_applies(
    material: Option<&Material>,
    normal_has_alpha: bool,
    material_kind: u32,
    normal_map_index: u32,
    gloss_map_index: u32,
) -> bool {
    let Some(material) = material else {
        return false;
    };
    // #3567 — a normal alpha already claimed as PARALLAX HEIGHT cannot also
    // be a specular mask. Oblivion ships no `_p.dds`, so #3530 has
    // `legacy_properties.rs` bind the *normal* map into
    // `MaterialTextureSet::height` for `APPLY_HILIGHT2` and record the
    // channel meaning canonically in `Material::parallax_height_in_alpha`.
    // For that population every precondition below is satisfied by
    // construction — `normal_has_alpha` must be true (that alpha IS the
    // height payload), `normal_map_index != 0` (the parallax slot was bound
    // from it), and ordinary architecture is `material_kind < 100` — so
    // without this term the same texel is read twice with two incompatible
    // meanings in one draw: `sampleParallaxHeight` takes `texel.a` as
    // displacement while `triangle.frag` multiplies `specStrength` by it.
    // Specular would track the height field: crevices matte, raised
    // brickwork glossy.
    //
    // Arbitrated here, at the render-side predicate, rather than in the draw
    // loop, so the two consumers cannot be made exclusive at one call site
    // and not another — the render-time channel-meaning re-derivation NIFAL
    // exists to eliminate. The parser-side field is the authority; this only
    // consults it.
    !material.parallax_height_in_alpha
        && normal_has_alpha
        && normal_alpha_spec_applies(material_kind, normal_map_index, gloss_map_index)
}

/// Canonical roughness for the normal-alpha-as-spec population, or `None`
/// when the gate does not apply (caller keeps the `resolve_pbr`-resolved
/// roughness). An alpha-bearing normal is deliberately a no-op here: its
/// alpha is the per-pixel specular-intensity mask consumed in the shader,
/// never a smoothness signal. The legacy alpha-less/high-specular fallback
/// remains restricted to matte, non-env-mapped materials and derives from
/// `specular_strength`, never from current roughness, so reruns cannot drift.
#[allow(clippy::too_many_arguments)]
pub(crate) fn normal_alpha_spec_roughness(
    material_kind: u32,
    metalness: f32,
    env_map_scale: f32,
    specular_strength: f32,
    normal_map_index: u32,
    gloss_map_index: u32,
    normal_has_alpha: bool,
    roughness_is_authored: bool,
) -> Option<f32> {
    // #2606 (FO4-D7-01) — never overwrite roughness a real material file
    // authored. This is a Skyrim/Gamebryo-era fallback for content that
    // supplies no smoothness signal at all; an FO4 BGSM supplies one
    // directly (`roughness = 1 - smoothness`), so for BGSM content the
    // heuristic has nothing to add and everything to lose.
    //
    // Live, not latent: `ImportedMaterial::default().env_map_scale` is 0.0,
    // so the `env_map_scale <= 0.3` gate below is satisfied by DEFAULT rather
    // than only when a low value was authored — and #2608 shows the BGSM merge
    // has no authored value to put there for a v>=10 material. Any BGSM with a
    // normal map, no smooth/spec texture and `specular_mult > 1.2` therefore
    // reached the overwrite. #1352 makes it bite: `MAT_FLAG_PBR_BSDF` is now
    // unconditional for BGSM content, so the Disney lobe consumes the
    // clobbered roughness directly.
    //
    // SMM-PBR-005 extends the same rule to a Starfield database Map or
    // Constant (`ImportedMaterial::roughness_is_authored`).
    //
    // Gated on that signal, NOT on `from_bgsm`/`BGSM_AUTHORED`
    // (which the BGEM arm sets while leaving both overrides `None` — #2609)
    // and NOT on `roughness_override.is_some()` (true for keyword-classified
    // legacy content too, which would disable this fallback for the very
    // population it exists to serve).
    if roughness_is_authored {
        return None;
    }
    if !normal_alpha_spec_applies(material_kind, normal_map_index, gloss_map_index) {
        return None;
    }
    if normal_has_alpha {
        None
    } else if metalness < 0.3 && env_map_scale <= 0.3 && specular_strength > 1.2 {
        Some((0.85 - (specular_strength - 1.0) * 0.1).clamp(0.4, 0.85))
    } else {
        None
    }
}

/// Resolve the normal-alpha-as-spec roughness ONCE at spawn and write it
/// into the canonical [`Material::roughness`], instead of recomputing it
/// per draw in the render path. This is the #1480 / REN-D22-NEW-01 contract
/// fix: the renderer reads the resolved scalar directly (NIFAL
/// resolve-once), with no render-time heuristic mutating canonical state.
///
/// Reads the SAME components the render path reads (`Material`,
/// `MaterialTextureHandles`), so the written value is
/// byte-identical to the legacy per-draw result — only its home (the
/// canonical field, now visible to `mat.*` / `material_dump` tooling) and
/// its timing (once at spawn, not every frame) change. Idempotent (see
/// [`normal_alpha_spec_roughness`]). Call after all three components are
/// attached to `entity`.
///
/// Scope (#4264): the loose-NIF and cell-reference spawn paths call this,
/// through `scene/mesh_entity.rs`; the three
/// exterior terrain spawners (`terrain.rs`, `terrain_lod.rs`,
/// `terrain_lod_btr.rs`) deliberately do not — see
/// [`crate::material_translate::texture_only::translate_texture_only_material`]'s Phase-2-coverage paragraph for
/// why that is inert by construction rather than an omission.
pub(crate) fn resolve_normal_alpha_spec_roughness(
    world: &mut World,
    entity: EntityId,
    roughness_is_authored: bool,
) {
    let Some((material_kind, metalness, env_map_scale, specular_strength)) =
        world.get::<Material>(entity).map(|m| {
            (
                m.material_kind,
                m.metalness,
                m.env_map_scale,
                m.specular_strength,
            )
        })
    else {
        return;
    };
    let (normal_map_index, gloss_map_index, normal_has_alpha) = world
        .get::<MaterialTextureHandles>(entity)
        .map(|handles| {
            (
                handles.textures.normal,
                handles.textures.smooth_spec,
                handles.normal_has_alpha,
            )
        })
        .unwrap_or((0, 0, false));
    if let Some(r) = normal_alpha_spec_roughness(
        material_kind,
        metalness,
        env_map_scale,
        specular_strength,
        normal_map_index,
        gloss_map_index,
        normal_has_alpha,
        roughness_is_authored,
    )
        && let Some(m) = world.get_mut::<Material>(entity) {
            m.roughness = r;
        }
}