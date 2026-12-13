//! NIFAL (NIF Abstraction Layer) — the **material** translation boundary.
//!
//! [`crate::material_translate::core::translate_material`] is the **single base-material** site that turns a raw,
//! per-game [`byroredux_nif::import::ImportedMaterial`] (with BGSM/BGEM already merged into it by
//! `asset_provider`'s `merge_external_material`) into the engine's
//! canonical [`byroredux_core::ecs::components::material::Material`] ECS component. Every consumer downstream of
//! `Material` reads game-agnostic, fully-resolved data — the per-game
//! quirks are resolved here, exactly once. This is the material slice of
//! NIFAL, the engine's cross-game canonical translation tier.
//!
//! "Exactly once" is a claim about the base-material lowering; two
//! texture-dependent fields are finished in a second, equally canonical
//! pass — see **The boundary is two-phase** below (#2330).
//!
//! Before this module existed, the `Material` struct literal was built
//! verbatim at two sites — `cell_loader`'s `spawn` (REFR cell
//! placement) and [`crate::scene`]'s `nif_loader` (loose-NIF load) —
//! ~110 near-identical lines each, kept in sync by hand. That
//! duplication was itself a translation leak: a field added to one site
//! and not the other silently diverged the two load paths. Both sites
//! now call this boundary. Mesh water then passes through the second, explicit
//! canonical producer [`crate::material_translate::water::attach_mesh_water`], which translates that resolved
//! [`Material`] plus placement/bounds into [`WaterPlane`] / [`WaterFlow`] /
//! [`WaterVolume`]. ESM WATR water uses `crate::env_translate::resolve_water_material`;
//! the two producers deliberately share [`WaterKind`] classification and foam
//! semantics rather than pretending unlike source formats are one record.
//!
//! ## The boundary is two-phase (#2330)
//!
//! "Exactly once" above is true of the **base-material** lowering, and that
//! is the whole of the boundary for most fields — but it is not the whole
//! story for the handful that cannot be resolved until texture handles
//! exist. [`crate::material_translate::core::translate_material`] runs before `MaterialTextureHandles` is
//! attached, so any field whose value depends on *which textures actually
//! resolved* is necessarily written in a second pass:
//!
//! | Phase | Site | Writes |
//! |---|---|---|
//! | 1 — base lowering | [`crate::material_translate::core::translate_material`] | the `Material` literal: scalars, colours, flags, glass classification, `resolve_pbr` clamping |
//! | 2 — post-texture-resolution | [`crate::material_translate::normal_alpha_spec::resolve_normal_alpha_spec_roughness`] | `Material::roughness`, for the Skyrim/Gamebryo normal-alpha-as-spec convention (#1480) |
//! | 2 — post-texture-resolution | [`crate::material_translate::msn_z_source::resolve_msn_z_source`] | `MAT_FLAG_MSN_HAS_AUTHORED_Z`, for model-space normal maps (#2826) |
//! | 2 — post-texture-resolution | [`crate::material_translate::mirror_gloss::resolve_unresolved_gloss_neutral_roughness`] | `Material::roughness`, when authored BGSM PBR scalars sit at the near-mirror floor and no gloss map *resolved* to modulate them (#3905; the glass classifier's forced mirror panes are exempt, #5230) |
//!
//! All three Phase-2 resolvers are called from **every [`crate::material_translate::core::translate_material`]
//! caller that attaches `MaterialTextureHandles`**, immediately after that
//! attachment (`crate::scene::mesh_entity.rs`, the shared spawn step, #6690).
//!
//! #3465 — this used to say "both spawn sites", which stopped identifying the
//! set when a third production caller landed. `crate::cell_loader::placement_lod.rs`
//! is that third one and is exempt: it attaches no `MaterialTextureHandles`
//! and runs no BGSM merge. That is **not** "every resolver early-returns
//! without the component" (#4246): the first two do, but
//! [`crate::material_translate::mirror_gloss::resolve_unresolved_gloss_neutral_roughness`] defaults an absent
//! component's gloss-map handle to `0` — exactly the value that satisfies its
//! "no gloss map resolved" predicate — so it is inert there only because its
//! `bgsm_pbr_scalars_authored` gate is false without a BGSM merge. Wiring it at
//! a handle-less site that *does* merge a BGSM would silently neutralize
//! near-mirror roughness. If placement LOD ever gains texture handles or a BGSM
//! merge, it gains the resolvers with them.
//!
//! The texture-only boundary ([`crate::material_translate::texture_only::translate_texture_only_material`]) has one
//! Phase-2 caller too: `crate::cell_loader::terrain_lod_btr.rs` calls
//! [`crate::material_translate::msn_z_source::resolve_msn_z_source`] (#4632). Why the terrain spawners skip the other
//! two is on [`crate::material_translate::texture_only::translate_texture_only_material`] and in `nifal.md`.
//!
//! All three are idempotent and read only canonical components, so re-running them
//! cannot change a value — this is a staging constraint, not a mutable-state
//! leak, and it is why the render path carries no heuristic of its own.
//!
//! Which phase actually *owns* `Material::roughness` for a given draw is
//! worth stating precisely, because the two Skyrim populations split
//! (#3370 — the paragraph that used to sit here had it backwards):
//!
//! * **Alpha-bearing normal map** — most Skyrim architecture, since Skyrim
//!   has no dedicated gloss map and puts its spec mask in the normal
//!   alpha. [`crate::material_translate::normal_alpha_spec::normal_alpha_spec_roughness`] returns `None` for exactly this
//!   case (that alpha is a per-pixel specular-*intensity* mask, never a
//!   smoothness signal), so **Phase 1's literal is what ships**. Phase 2's
//!   contribution here is not a roughness write at all: it is the per-draw
//!   gloss-slot rebind ([`crate::material_translate::normal_alpha_spec::normal_alpha_spec_binding_applies`], render-side).
//!   That rebind excludes Oblivion's `APPLY_HILIGHT2` route, whose normal
//!   alpha the parser already claimed as parallax height
//!   (`Material::parallax_height_in_alpha`, #3530/#3567) — one channel, one
//!   meaning, arbitrated in the predicate rather than per call site.
//! * **Alpha-less normal map with high `specular_strength`** — the matte,
//!   non-env-mapped legacy fallback. This is the only population whose
//!   roughness Phase 2 writes.
//!
//! Anyone adding per-game material logic still needs to know both write
//! sites exist — but a Phase-1-only change *does* stick for the alpha-
//! bearing majority, and a Phase-2 change to it is a no-op.
//!
//! Architecture: see `docs/engine/nifal.md`. The canonical tier is the
//! ECS `Material` component itself (it already lives in `byroredux_core`,
//! is game-agnostic, and is what the renderer reads) — this boundary is
//! the `translate()` step, not a new type.

pub mod blend;
pub mod clamp_mode;
pub mod constants;
pub mod core;
pub mod mirror_gloss;
pub mod msn_z_source;
pub mod normal_alpha_spec;
pub mod provenance;
pub mod texture_only;
pub mod water;

/// Spawn-resolved texture-slot paths the caller computes before
/// translation: the REFR texture overlay (cell loader) has
/// already been applied and each populated [`byroredux_core::string::
/// FixedString`] handle resolved to an owned `String`.
///
/// The complete common semantic set stays intact at this boundary. The
/// canonical [`Material`] consumes the path-bearing roles it exposes, while
/// [`MaterialTextureHandles`] carries every role to the renderer.
pub struct ResolvedPaths {
    pub textures: byroredux_nif::import::MaterialTextureSet<Option<String>>,
    pub material_path: Option<String>,
    /// #4229 / FNV-D2-02 — the mesh's own, un-overlaid base-color path
    /// (`source.textures.base_color`, resolved to an owned string by the
    /// caller, which already holds the pool lock needed for that). `None`
    /// when the caller has no cheap way to resolve it (loose-NIF load has
    /// no overlay at all, so it's always identical to `textures.base_color`
    /// there and this field is redundant — see call sites).
    ///
    /// Lets [`translate_material`] detect when a REFR texture-slot overlay
    /// actually swapped the base-color texture, without
    /// needing a `StringPool` reference itself: `source.metalness_override`/
    /// `roughness_override` were pre-computed at NIF-import time from this
    /// same un-overlaid path (`classify_legacy_pbr`), so an overlay swap
    /// that changes the *effective* path leaves the PBR classification
    /// stale — carrying the original texture's metalness/roughness onto a
    /// materially different surface. When this differs from
    /// `textures.base_color`, `translate_material` recomputes the
    /// keyword-classified scalars from the overlay path instead of trusting
    /// the stale precomputed ones.
    pub source_base_color: Option<String>,
    /// Texture set flags (from TXST DNAM sub-record). Bit 0 = NoSpecular.
    pub texture_set_flags: u16,
}

// Re-exports for convenience
pub(crate) use self::blend::attach_blend_and_facing_markers;
pub(crate) use self::clamp_mode::translate_texture_clamp_mode;
pub(crate) use self::constants::{
    has_own_optics, NORMAL_ALPHA_SPEC_BIT, PARALLAX_ALPHA_HEIGHT_BIT, TINT_ALPHA_WEIGHT_BIT,
};
pub(crate) use self::core::{translate_material, translate_material_with_provenance};
pub(crate) use self::mirror_gloss::{
    resolve_unresolved_gloss_neutral_roughness, NEAR_MIRROR_NEUTRAL_ROUGHNESS,
    NEAR_MIRROR_ROUGHNESS_FLOOR,
};
pub(crate) use self::msn_z_source::resolve_msn_z_source;
pub(crate) use self::normal_alpha_spec::{
    normal_alpha_spec_binding_applies, resolve_normal_alpha_spec_roughness,
};
pub(crate) use self::texture_only::{
    translate_texture_only_material, translate_texture_only_material_with_authored_msn,
};
pub(crate) use self::water::{
    apply_water_shader_flag_gates, attach_mesh_water, water_kind_from_cell_record_name,
    MeshWaterSource,
};

/// `(name, source)` of every non-test file in this module, for the guards
/// that assert what the boundary does *not* do. Read from disk so a file
/// added here cannot fall outside them.
#[cfg(test)]
pub(crate) fn production_sources() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/material_translate");
    let sources: Vec<(String, String)> = std::fs::read_dir(&dir)
        .expect("the material_translate directory")
        .map(|entry| entry.expect("readable dir entry").path())
        .filter_map(|path| {
            let file = path.file_name()?.to_str()?.to_owned();
            (file.ends_with(".rs") && !file.ends_with("_tests.rs")).then(|| {
                let source = std::fs::read_to_string(&path).expect("readable source");
                (format!("material_translate/{file}"), source)
            })
        })
        .collect();
    assert!(
        sources.iter().any(|(file, _)| file == "material_translate/core.rs"),
        "the scan did not reach the base-material lowering"
    );
    sources
}

#[cfg(test)]
#[path = "translate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "completeness_tests.rs"]
mod canonical_completeness_harness;

#[cfg(test)]
#[path = "overlay_pbr_divergence_tests.rs"]
mod overlay_pbr_divergence_tests;

#[cfg(test)]
#[path = "unresolved_gloss_neutral_tests.rs"]
mod unresolved_gloss_neutral_tests;

#[cfg(test)]
#[path = "hair_class_tests.rs"]
mod hair_class;
