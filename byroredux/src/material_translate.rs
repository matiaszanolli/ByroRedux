//! NIFAL (NIF Abstraction Layer) — the **material** translation boundary.
//!
//! [`translate_material`] is the **single base-material** site that turns a raw,
//! per-game [`ImportedMaterial`] (with BGSM/BGEM already merged into it by
//! `asset_provider`'s `merge_external_material`) into the engine's
//! canonical [`Material`] ECS component. Every consumer downstream of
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
//! canonical producer [`attach_mesh_water`], which translates that resolved
//! [`Material`] plus placement/bounds into [`WaterPlane`] / [`WaterFlow`] /
//! [`WaterVolume`]. ESM WATR water uses `env_translate::resolve_water_material`;
//! the two producers deliberately share [`WaterKind`] classification and foam
//! semantics rather than pretending unlike source formats are one record.
//!
//! ## The boundary is two-phase (#2330)
//!
//! "Exactly once" above is true of the **base-material** lowering, and that
//! is the whole of the boundary for most fields — but it is not the whole
//! story for the handful that cannot be resolved until texture handles
//! exist. [`translate_material`] runs before `MaterialTextureHandles` is
//! attached, so any field whose value depends on *which textures actually
//! resolved* is necessarily written in a second pass:
//!
//! | Phase | Site | Writes |
//! |---|---|---|
//! | 1 — base lowering | [`translate_material`] | the `Material` literal: scalars, colours, flags, glass classification, `resolve_pbr` clamping |
//! | 2 — post-texture-resolution | [`resolve_normal_alpha_spec_roughness`] | `Material::roughness`, for the Skyrim/Gamebryo normal-alpha-as-spec convention (#1480) |
//! | 2 — post-texture-resolution | [`resolve_msn_z_source`] | `MAT_FLAG_MSN_HAS_AUTHORED_Z`, for model-space normal maps (#2826) |
//! | 2 — post-texture-resolution | [`resolve_unresolved_gloss_neutral_roughness`] | `Material::roughness`, when authored BGSM PBR scalars sit at the near-mirror floor and no gloss map *resolved* to modulate them (#3905; the glass classifier's forced mirror panes are exempt, #5230) |
//!
//! All three Phase-2 resolvers are called from **every [`translate_material`]
//! caller that attaches `MaterialTextureHandles`**, immediately after that
//! attachment (`scene/mesh_entity.rs`, the shared spawn step, #6690).
//!
//! #3465 — this used to say "both spawn sites", which stopped identifying the
//! set when a third production caller landed. `cell_loader/placement_lod.rs`
//! is that third one and is exempt: it attaches no `MaterialTextureHandles`
//! and runs no BGSM merge. That is **not** "every resolver early-returns
//! without the component" (#4246): the first two do, but
//! [`resolve_unresolved_gloss_neutral_roughness`] defaults an absent
//! component's gloss-map handle to `0` — exactly the value that satisfies its
//! "no gloss map resolved" predicate — so it is inert there only because its
//! `bgsm_pbr_scalars_authored` gate is false without a BGSM merge. Wiring it at
//! a handle-less site that *does* merge a BGSM would silently neutralize
//! near-mirror roughness. If placement LOD ever gains texture handles or a BGSM
//! merge, it gains the resolvers with them.
//!
//! The texture-only boundary ([`translate_texture_only_material`]) has one
//! Phase-2 caller too: `cell_loader/terrain_lod_btr.rs` calls
//! [`resolve_msn_z_source`] (#4632). Why the terrain spawners skip the other
//! two is on [`translate_texture_only_material`] and in `nifal.md`.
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
//!   alpha. [`normal_alpha_spec_roughness`] returns `None` for exactly this
//!   case (that alpha is a per-pixel specular-*intensity* mask, never a
//!   smoothness signal), so **Phase 1's literal is what ships**. Phase 2's
//!   contribution here is not a roughness write at all: it is the per-draw
//!   gloss-slot rebind ([`normal_alpha_spec_binding_applies`], render-side).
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

use crate::components::{
    AlphaBlend, IsDecalMesh, MaterialTextureHandles, NoSorter, TwoSided,
    decal_uses_implicit_alpha_blend,
};
use byroredux_core::ecs::components::material::{EffectFalloff, Material, PbrMaterial};
use byroredux_core::ecs::components::water::{
    WaterFlow, WaterKind, WaterMaterial, WaterPlane, WaterSurfaceMesh, WaterVolume,
};
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_nif::import::{ImportedMaterial, MaterialTextureSet, PbrSource};

/// `GpuMaterial.ior` is a discriminated optical scalar. For ordinary
/// materials it remains the canonical dielectric index of refraction. A
/// fire-refraction proxy instead stores the authored heat-haze distortion
/// strength there; the material kind makes the two meanings unambiguous
/// without adding another field to the hot GPU material record. That
/// record's size is pinned by `gpu_material_size_is_448_bytes`
/// (`crates/renderer/src/vulkan/material.rs`) — cited rather than restated
/// here because the literal has already drifted once: this doc said
/// "348-byte" through the 348 → 364 → 396 → 432 → 428 B size chain, and #3240's
/// sweep of that same stale figure out of `bindings.glsl` missed this site
/// (#3414).
///
/// **SKY-D7-02 / #2327 — the non-`FIRE_REFRACTION` discard below is
/// deliberate, not an oversight.** `refraction_strength` (`BSLightingShaderProperty`'s
/// SLSF1 `Refraction`-gated scalar, captured for every Skyrim+ material at
/// `dedicated_shader.rs`'s `apply_bs_lighting_shader` — shared code, so
/// this covers FO4/FO76/Starfield identically, not just Skyrim) is NOT a
/// physical index of refraction: nif.xml's own field spec for "Refraction
/// Strength" states verbatim "**Not based on physically accurate
/// refractive index**" (range 0-1, "the amount of distortion"). Reusing
/// its authored value as `ior` for an ordinary dielectric — a real 1.0+
/// physical IOR the RT refraction path traces against — would be a
/// category error, not a fix: a surface authored with e.g.
/// `refraction_strength = 0.3` would get `ior = 0.3`, physically nonsense
/// (below vacuum) and worse than the `DEFAULT_DIELECTRIC_IOR` fallback it
/// would replace.
///
/// What IS a real, undone gap: ordinary Skyrim+ content that authors the
/// standalone SLSF1 `Refraction` bit (normal-map-driven distortion,
/// without `Fire_Refraction`) has zero engine consumer for that authored
/// intent — building one would mean a new screen-space distortion shader
/// path for non-fire refractive materials (own canonical field, own
/// `MAT_FLAG_*` bit, new `triangle.frag` consumer), not a change to this
/// function. Tracked as future work, not silently fixed here. See
/// `docs/engine/nifal.md`'s Shader flags section for the canonical-tier
/// framing.
fn material_optical_scalar(material_kind: u32, refraction_strength: f32) -> f32 {
    if material_kind == byroredux_renderer::MATERIAL_KIND_FIRE_REFRACTION {
        if refraction_strength.is_finite() {
            refraction_strength.clamp(0.0, 1.0)
        } else {
            0.0
        }
    } else {
        byroredux_core::ecs::components::material::DEFAULT_DIELECTRIC_IOR
    }
}

/// Spawn-resolved texture-slot paths the caller computes before
/// translation: the REFR texture overlay (cell loader) has
/// already been applied and each populated [`byroredux_core::string::
/// FixedString`] handle resolved to an owned `String`.
///
/// The complete common semantic set stays intact at this boundary. The
/// canonical [`Material`] consumes the path-bearing roles it exposes, while
/// [`MaterialTextureHandles`] carries every role to the renderer.
pub(crate) struct ResolvedPaths {
    pub textures: MaterialTextureSet<Option<String>>,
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

/// Apply the authored `BSWaterShaderProperty` optical gates carried in
/// `water.shader_flags` to the compact canonical material. Shared by mesh
/// water built from the NIF alone and by placed water whose optics come from
/// a WATR record (`ACTI.WNAM`) but whose NIF still decides which lobes exist.
///
/// `BSWaterShaderProperty::WaterFlag` uses nif.xml's dedicated
/// WaterShaderPropertyFlags vocabulary (bits 0..=13), not generic shader
/// flags. The zero word remains the compatibility sentinel for the older
/// field-less `WaterShaderProperty`. Reflection/refraction are the only
/// optical gates this compact material currently exposes; other bits stay
/// preserved in `shader_flags` for future consumers (#3152).
pub(crate) fn apply_water_shader_flag_gates(water: &mut WaterMaterial) {
    if water.shader_flags != 0 {
        const REFLECTIONS: u32 = 1 << 6;
        const REFRACTIONS: u32 = 1 << 7;
        if water.shader_flags & REFLECTIONS == 0 {
            water.effect_controls[2] = 0.0;
        }
        if water.shader_flags & REFRACTIONS == 0 {
            // Positive/zero is the authored/default refraction-magnitude
            // domain. A negative value is the compact canonical sentinel
            // consumed by water.frag to skip the refraction ray entirely.
            water.effect_controls[0] = -1.0;
        }
    }
}

/// Build the canonical water payload for a mesh-bound water shader. Legacy
/// NIF water properties do not carry a WATR record, so they cannot use the
/// cell-loader's full per-record translation; they still author optical
/// response through the shared material property chain.
pub(crate) fn water_material_from_mesh(
    material: &Material,
    normal_map_index: u32,
    flow_map_index: u32,
) -> WaterMaterial {
    // Texture handle 0 is the registry's diagnostic placeholder; the water
    // shader reserves `u32::MAX` for its procedural normal fallback.
    let mut water = WaterMaterial {
        shader_flags: material.water_shader_flags,
        normal_map_index: if normal_map_index == 0 {
            u32::MAX
        } else {
            normal_map_index
        },
        flow_map_index: if flow_map_index == 0 {
            u32::MAX
        } else {
            flow_map_index
        },
        ..Default::default()
    };
    // Skyrim's `BSWaterShaderProperty` has no opacity or environment-scale
    // scalars. Its translated `Material` therefore carries the generic
    // defaults (`alpha = 1`, `env_map_scale = 0`), which are absence
    // sentinels here rather than authored water optics. Applying them made
    // vanilla mesh water (for example `Water1024.nif`) fully opaque and
    // disabled reflection, producing a white sheet over the river bed.
    //
    // A zero water-flag word identifies the older field-less
    // `WaterShaderProperty` compatibility path, where env-map scale and alpha
    // can come from the legacy property chain and retain their old behavior.
    // On Skyrim+ mesh water, only non-default values can be genuine companion
    // property data; otherwise keep `WaterMaterial`'s calibrated defaults.
    let legacy_water_property = water.shader_flags == 0;
    if material.env_map_scale.is_finite() && (legacy_water_property || material.env_map_scale > 0.0)
    {
        water.reflectivity = material.env_map_scale.clamp(0.0, 1.0);
    }
    if material.alpha.is_finite() && (legacy_water_property || material.alpha != 1.0) {
        water.opacity = material.alpha.clamp(0.0, 1.0);
    }
    // `BSWaterShaderProperty.uv_scale` is preserved by the NIF material
    // importer as the canonical Material UV scale. Mesh-bound water does not
    // have a WATR record, so apply that authored multiplier to the renderer's
    // world-space tiling defaults instead of silently reverting to generic
    // lake scales. The unit scale is the compatibility sentinel; malformed
    // or non-positive values keep the default tiling.
    if material
        .uv_scale
        .iter()
        .all(|value| value.is_finite() && *value > 0.0)
    {
        water.uv_scale_a = (water.uv_scale_a * material.uv_scale[0]).clamp(1.0 / 4096.0, 1.0 / 8.0);
        water.uv_scale_b = (water.uv_scale_b * material.uv_scale[1]).clamp(1.0 / 4096.0, 1.0 / 8.0);
    }
    if material.uv_offset.iter().all(|value| value.is_finite()) {
        water.uv_offset = material.uv_offset;
    }
    apply_water_shader_flag_gates(&mut water);
    water
}

/// The **single** name-token → [`WaterKind`] table, shared by both water
/// producers: WATR `EditorID`s on the CELL path
/// ([`crate::env_translate::resolve_water_material`]) and mesh/asset names on
/// the loose-NIF path ([`water_kind_from_mesh_name`]).
///
/// It is one function because the two token sets drifted apart while they were
/// two (#3154, #3198): the mesh side knew `canal` and the CELL side did not,
/// and neither knew `creek`. A token added for one producer must reach both.
///
/// Vocabulary coverage is verified against shipped masters, not guessed:
///
/// - `creek` — 5 records in `FalloutNV.esm`, 2 in `Fallout3.esm`, and Skyrim's
///   `CreekWaterFlow` / `DefaultCreekWater` / `CreekWaterFlowSW|SE`. Without it
///   **all 78 vanilla FNV records classified `Calm`** and the whole WATAL flow
///   arm was unreachable on the reference title (#3198).
/// - `canal` — no vanilla FNV/FO3 hits; retained from the mesh-side set.
///
/// Deliberately **not** tokens, checked and rejected against the same census:
///
/// - `spill` — its only two FNV records are `ToxicSpillPuddle` and
///   `WaterTypeQuantumColaSpill`. Both are static puddles; the token would
///   classify standing water as flowing, which is the error this table's
///   conservative default exists to avoid.
/// - `fountain`, `potomac` — `TenPenWaterFountain` / `VStripULFountain` are
///   basins, and while the Potomac is genuinely a river, `Potomac`
///   (`00030009`) is the `WRLD` `NAM2` default water for **10 worldspaces**.
///   Promoting it would add foam and a current to every un-overridden body in
///   all of them — a blast radius that needs its own evidence, not a token.
fn water_kind_from_name(name: &str) -> WaterKind {
    let lowered = name.to_ascii_lowercase();
    if lowered.contains("rapid") {
        WaterKind::Rapids
    } else if lowered.contains("waterfall") || lowered.contains("falls") {
        WaterKind::Waterfall
    } else if lowered.contains("river")
        || lowered.contains("stream")
        || lowered.contains("canal")
        || lowered.contains("creek")
    {
        WaterKind::River
    } else {
        WaterKind::Calm
    }
}

/// Classify WATR `EditorID`s on the CELL path. Cell-level water planes are
/// **always horizontal** (XCLW gives a Y height; the mesh is a flat quad), so a
/// `Waterfall` name is demoted to `River`: the horizontal plane below a
/// waterfall is a fast turbulent pool, not a falling sheet, and Skyrim applies
/// `fall`-named records to horizontal bodies (`DLC2WaterFallingStream`,
/// `WaterFallingPool`, `WaterRiverFallingSlow`). The `Waterfall` shader mode is
/// for vertical sheet geometry, which the cell loader never spawns.
pub(crate) fn water_kind_from_cell_record_name(editor_id: &str) -> WaterKind {
    match water_kind_from_name(editor_id) {
        WaterKind::Waterfall => WaterKind::River,
        other => other,
    }
}

/// Classify a dedicated water mesh when no CELL/WATR record exists. The NIF
/// water shader properties carry optics but no semantic kind, so only explicit
/// asset-name tokens promote the default `Calm` path; ordinary meshes remain
/// conservative rather than becoming fast-flowing water by accident.
pub(crate) fn water_kind_from_mesh_name(name: Option<&str>) -> (WaterKind, Option<WaterFlow>) {
    let kind = water_kind_from_name(name.unwrap_or_default());
    let flow = match kind {
        WaterKind::Calm | WaterKind::Lava => None,
        WaterKind::Waterfall => Some(WaterFlow::for_kind(kind, [0.0, -1.0, 0.0])),
        // A name can establish the semantic kind but cannot establish the
        // sign or axis of a horizontal current. Emit no physics flow rather
        // than fabricating a world-+X push for rotated/localized assets
        // (#3185). Authored cell/WATR vectors still produce WaterFlow.
        WaterKind::River | WaterKind::Rapids => None,
    };
    (kind, flow)
}

/// Classify mesh water with a geometry fallback for localized/unnamed assets.
///
/// The legacy name heuristic remains authoritative when it identifies a kind.
/// Otherwise, a tall, narrow finite mesh is the characteristic shape of a
/// waterfall sheet (horizontal rivers/lakes have their largest span in X/Z).
/// This keeps non-English water assets from falling into the calm-water path
/// without changing ordinary flat water or malformed geometry.
pub(crate) fn water_kind_from_mesh_geometry(
    name: Option<&str>,
    positions: &[[f32; 3]],
) -> (WaterKind, Option<WaterFlow>) {
    let named = water_kind_from_mesh_name(name);
    if !matches!(named.0, WaterKind::Calm) || positions.len() < 3 {
        return named;
    }

    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for position in positions {
        if !position.iter().all(|value| value.is_finite()) {
            continue;
        }
        for axis in 0..3 {
            min[axis] = min[axis].min(position[axis]);
            max[axis] = max[axis].max(position[axis]);
        }
    }
    if !min.iter().all(|value| value.is_finite()) {
        return named;
    }
    let spans = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let horizontal = spans[0].max(spans[2]).max(1.0);
    // Conservative, explicitly unmeasured compatibility heuristic. These
    // named thresholds isolate a geometry fallback that shipped-mesh census
    // work can replace without mistaking them for source-format constants.
    const MIN_WATERFALL_VERTICAL_SPAN: f32 = 16.0;
    const MIN_WATERFALL_VERTICAL_ASPECT: f32 = 1.5;
    if spans[1] > MIN_WATERFALL_VERTICAL_SPAN
        && spans[1] > horizontal * MIN_WATERFALL_VERTICAL_ASPECT
    {
        (
            WaterKind::Waterfall,
            Some(WaterFlow::for_kind(WaterKind::Waterfall, [0.0, -1.0, 0.0])),
        )
    } else {
        named
    }
}

/// Place an authored phantom volume (`(min, max)` in NIF-root Y-up
/// space, see `collision::extract_phantom_bounds`) under the placement
/// root's transform. Rotated placements get the enclosing world AABB, which
/// is what `WaterVolume` models. `None` for a non-finite or degenerate box.
pub(crate) fn water_volume_from_phantom(
    (min, max): ([f32; 3], [f32; 3]),
    (position, rotation, scale): (Vec3, Quat, f32),
) -> Option<WaterVolume> {
    let (min, max) = (Vec3::from_array(min), Vec3::from_array(max));
    let mut world_min = Vec3::splat(f32::INFINITY);
    let mut world_max = Vec3::splat(f32::NEG_INFINITY);
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        );
        let world = position + rotation * (corner * scale);
        world_min = world_min.min(world);
        world_max = world_max.max(world);
    }
    let valid = world_min.is_finite() && world_max.is_finite() && world_max.cmpgt(world_min).all();
    valid.then(|| WaterVolume {
        min: world_min.to_array(),
        max: world_max.to_array(),
    })
}

/// Derive the physics volume + surface for a mesh-bound water body that
/// authors no phantom (`water_volume_from_phantom` takes precedence).
///
/// The surface is the placed triangles themselves ([`WaterSurfaceMesh`]):
/// mesh water need not be planar (Skyrim's Markarth stream drops ~1800 BU
/// across the city), so neither the placement origin nor any single height
/// is its surface. The volume is the tight world AABB of those vertices,
/// extended below the lowest one for coverage/depth. A mesh with no usable
/// triangles falls back to the planar bound-sphere slab at the placement
/// origin with no surface mesh.
pub(crate) fn water_volume_from_mesh(
    positions: &[[f32; 3]],
    indices: &[u32],
    (position, rotation, scale): (Vec3, Quat, f32),
    (local_center, local_radius): (Vec3, f32),
) -> (WaterVolume, Option<WaterSurfaceMesh>) {
    let radius = (local_radius * scale.abs()).max(1.0);
    // Conservative, unmeasured gameplay volume depth used only when a NIF
    // water surface has no CELL/XCLW bounds. Named so a future mesh census or
    // authored volume source can replace it without ABI churn (#3185).
    const MESH_WATER_VOLUME_DEPTH_RADII: f32 = 4.0;
    let depth = radius * MESH_WATER_VOLUME_DEPTH_RADII;

    let to_world = |p: [f32; 3]| position + rotation * (Vec3::from_array(p) * scale);
    let triangles: Vec<[[f32; 3]; 3]> = indices
        .as_chunks::<3>().0.iter()
        .filter_map(|tri| {
            let corner = |i: u32| positions.get(i as usize).copied().map(to_world);
            let (a, b, c) = (corner(tri[0])?, corner(tri[1])?, corner(tri[2])?);
            (a.is_finite() && b.is_finite() && c.is_finite())
                .then(|| [a.to_array(), b.to_array(), c.to_array()])
        })
        .collect();
    if !triangles.is_empty() {
        let mut world_min = Vec3::splat(f32::INFINITY);
        let mut world_max = Vec3::splat(f32::NEG_INFINITY);
        for corner in triangles.iter().flatten() {
            world_min = world_min.min(Vec3::from_array(*corner));
            world_max = world_max.max(Vec3::from_array(*corner));
        }
        let volume = WaterVolume {
            min: [world_min.x, world_min.y - depth, world_min.z],
            max: world_max.to_array(),
        };
        let surface = WaterSurfaceMesh::new(triangles);
        return (volume, Some(surface));
    }

    let center = position + rotation * (local_center * scale);
    let volume = WaterVolume {
        min: [center.x - radius, position.y - depth, center.z - radius],
        max: [center.x + radius, position.y, center.z + radius],
    };
    (volume, None)
}

/// Placement data needed to translate and attach one mesh-bound water
/// surface. Both loose-NIF loading and placed-cell meshes feed this exact
/// boundary so classification, optics, foam, current, and gameplay volume
/// cannot drift between the two spawn paths (#3182).
pub(crate) struct MeshWaterSource<'a> {
    pub name: Option<&'a str>,
    pub positions: &'a [[f32; 3]],
    pub indices: &'a [u32],
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: f32,
    pub local_bound_center: Vec3,
    pub local_bound_radius: f32,
    /// The NIF's authored phantom volume, NIF-root space.
    pub phantom_bounds: Option<([f32; 3], [f32; 3])>,
    /// World transform of the NIF root the phantom bounds are relative to
    /// (the REFR placement on the cell path).
    pub root_transform: (Vec3, Quat, f32),
}

pub(crate) fn attach_mesh_water(
    world: &mut World,
    entity: EntityId,
    normal_map_index: u32,
    flow_map_index: u32,
    source: MeshWaterSource<'_>,
) {
    let mut water_material = {
        let material = world
            .get::<Material>(entity)
            .expect("mesh water attachment requires canonical Material");
        water_material_from_mesh(&material, normal_map_index, flow_map_index)
    };
    let (kind, flow) = water_kind_from_mesh_geometry(source.name, source.positions);
    water_material.foam_strength = kind.canonical_foam_strength();
    world.insert(
        entity,
        WaterPlane {
            kind,
            material: water_material,
            damage_per_second: 0.0,
        },
    );
    if let Some(flow) = flow {
        world.insert(entity, flow);
    }
    if kind != WaterKind::Waterfall {
        let authored = source
            .phantom_bounds
            .and_then(|bounds| water_volume_from_phantom(bounds, source.root_transform));
        let (volume, surface) = match authored {
            Some(volume) => (volume, None),
            None => water_volume_from_mesh(
                source.positions,
                source.indices,
                (source.position, source.rotation, source.scale),
                (source.local_bound_center, source.local_bound_radius),
            ),
        };
        world.insert(entity, volume);
        if let Some(surface) = surface {
            world.insert(entity, surface);
        }
    }
}

/// The canonical `Material::texture_clamp_mode` for `source` — what
/// [`translate_material`] stores. Exposed for the one spawn path that must
/// resolve its base texture *before* the `Material` exists (object-LOD, whose
/// translate takes the resolved path as input), so it samples with the same
/// clamp the component will carry instead of the hardcoded WRAP of
/// `resolve_texture` (#4553 / #610).
pub(crate) fn translate_texture_clamp_mode(source: &ImportedMaterial) -> u8 {
    // #2571 (OBL-D5-01) — copied verbatim; spawn sites read the canonical
    // value instead of re-reading `ImportedMaterial` independently.
    source.texture_clamp_mode
}

/// #5230 — what [`translate_material_with_provenance`] decided about a
/// material beyond its lowered [`Material`] fields. Spawn-time passes that
/// would second-guess a scalar from its value alone must exempt deliberate
/// classifier states, and this is the channel for that exemption.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MaterialTranslateProvenance {
    /// The glass classifier's mirror-pane branch fired: an opaque-conductor
    /// mirror (`*mirror*` mesh on a glass-keyword texture, kind-0) forced
    /// metalness 1.0 / roughness 0.04 onto the material. The forced floor is
    /// NOT "a BGSM stuck at the clamp floor", so
    /// [`unresolved_gloss_neutral_roughness`] must leave it alone — the
    /// value-based inference read exactly 0.04 as #3639's clamp and
    /// neutralised it to 0.5, producing metalness 1.0 / roughness 0.5: a
    /// blurred chrome sheet that is neither the authored values nor the
    /// classifier's mirror (#5230).
    pub mirror_pane_forced: bool,
}

/// Translate a source-normalized [`ImportedMaterial`] + caller-resolved
/// paths into the
/// canonical [`Material`] component.
///
/// Resolution performed here (the "single source of truth"):
///   - all material scalars / colors / flags copied across;
///   - `effect_shader_flags` packed as the union of the BSEffectShader
///     SLSF bits ([`crate::material_flags::pack_effect_shader_flags`]), the
///     BGSM v>2 PBR/translucency/model-space-normals bits
///     ([`crate::material_flags::pack_imported_material_flags`]), any
///     `extra_material_flags` the caller supplies (the cell loader's
///     daylight-backdrop shell bit; `0` for loose-NIF loads),
///     and the `_msn`-name classifier (#4548): a normal slot whose
///     resolved path ends `_msn.dds` sets `MODEL_SPACE_NORMALS` here at
///     the boundary — Bethesda's FaceGen pipeline swaps the generated
///     head's normal texture to the per-NPC `_msn` without touching the
///     shared skin material's authored bool, so the texture *name* is
///     authoritative where the BGSM bit is stale;
///   - PBR scalars resolved: for NIF-imported content the keyword
///     classifier already ran at import time (`classify_legacy_pbr` in the
///     NIF mesh extractors) and populated `source.metalness_override/
///     roughness_override` as `Some(…)`, so [`Material::resolve_pbr`] here
///     only clamps. BGSM content also arrives pre-classified as `Some`.
///     **BGEM and the Starfield material-reference stubs do not**: BGEM
///     leaves the overrides unset (`merge_bgem_arm`'s NaN sentinels), and
///     a Starfield stub does too **only when its `.mat` misses the CDB**
///     (or no CDB is loaded) — #5197 stamps a CDB hit's unset overrides
///     with `PbrMaterial::NO_SIGNAL_NEUTRAL` in `apply_cdb_material`
///     (#2707's stub case), so the classifier arm is a live path for BGEM
///     and CDB misses but never for a CDB hit — exactly the correction
///     #4284 applied to `resolve_pbr`'s own doc.
///     Either way every material exits with explicit `(metalness,
///     roughness)` scalars; no render-time fallback.
///     `feedback_format_translation.md` Stage 1.
///     (Structure: classify-at-import + clamp-at-translate. See #1346.)
///   - glass classified once, alpha-aware
///     ([`crate::helpers::classify_glass_into_material_with_provenance`]), after the PBR
///     resolve so the forced glass roughness wins.
///
/// Lower an [`ImportedMaterial`] to the canonical [`Material`] (see
/// [`translate_material_with_provenance`]). Spawn sites that also run the
/// post-attachment resolvers should call the provenance variant instead, so
/// deliberate classifier states can exempt themselves from those passes.
pub(crate) fn translate_material(
    source: &ImportedMaterial,
    mesh_name: Option<&str>,
    paths: ResolvedPaths,
    extra_material_flags: u32,
) -> Material {
    translate_material_with_provenance(source, mesh_name, paths, extra_material_flags).0
}

/// [`translate_material`] plus the decisions that only become load-bearing
/// after the material is attached (see [`MaterialTranslateProvenance`]).
pub(crate) fn translate_material_with_provenance(
    source: &ImportedMaterial,
    mesh_name: Option<&str>,
    paths: ResolvedPaths,
    extra_material_flags: u32,
) -> (Material, MaterialTranslateProvenance) {
    let ResolvedPaths {
        textures,
        material_path,
        source_base_color,
        texture_set_flags,
    } = paths;
    let texture_path = textures.base_color.clone();
    // #4229 / FNV-D2-02 — an overlay-resolved base-color path that
    // actually differs from the un-overlaid path the PBR classifier ran
    // against at NIF-import time. Only meaningful for the keyword-classified
    // legacy path (`!bgsm_pbr_scalars_authored`) — BGSM-authored scalars are
    // an explicit external-file signal, not a keyword classification, and
    // are never re-derived here. The provenance flag distinguishes the NIF
    // keyword classifier from other producers that set deliberate overrides.
    // SMM-PBR-005 — nor is a database Map or Constant the classifier's.
    let database_authored =
        |decided: Option<PbrSource>| decided.is_some_and(PbrSource::is_database_authored);
    let overlay_changed_base_color =
        source_base_color.is_some() && source_base_color != texture_path;
    let recomputed_pbr = if overlay_changed_base_color
        && !source.bgsm_pbr_scalars_authored
        && source.pbr_classified_at_import
    {
        Some(
            byroredux_core::ecs::components::material::classify_pbr_keyword(
                byroredux_core::ecs::components::material::PbrClassifierInputs {
                    texture_path: texture_path.as_deref(),
                    glossiness: source.glossiness,
                    env_map_scale: source.env_map_scale,
                    has_normal_map: textures.normal.is_some(),
                    specular_color: source.specular_color,
                    specular_authored: source.specular_authored,
                    has_gloss_map: textures.smooth_spec.is_some(),
                    // Match the import-time gate and the shader's per-texel weighting (#6816).
                    has_env_mask: source.material_kind == 0 && textures.environment_mask.is_some(),
                },
            ),
        )
    } else {
        None
    };
    // #4548 — Bethesda's FaceGen pipeline swaps a generated head's normal
    // slot to the per-NPC `<formid>_msn.dds` WITHOUT propagating the
    // material's model-space-normals bool (verified: FO4 facegeom NIFs
    // bind `FaceCustomization/.../<id>_msn.dds` in the normal slot while
    // `basehumanskinhead.bgsm` authors the bool false). The `_msn`
    // suffix IS the convention — Skyrim's `_msn` maps carry both — so a
    // normal slot named `_msn` declares a model-space map at this
    // canonical boundary, exactly where every spawn path resolves its
    // effective textures.
    let normal_names_a_model_space_map = textures
        .normal
        .as_deref()
        .is_some_and(|path| path.to_ascii_lowercase().ends_with("_msn.dds"));
    let msn_name_flag = if normal_names_a_model_space_map {
        byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS
    } else {
        0
    };
    let mut material = Material {
        water_shader_flags: source.water_shader_flags,
        is_water_shader: source.is_water_shader,
        emissive_color: source.emissive_color,
        emissive_mult: source.emissive_mult,
        emissive_source: source.emissive_source,
        specular_color: source.specular_color,
        // #2573 — forwarded so `resolve_pbr`'s classifier backstop below
        // can distinguish a genuinely authored specular color from the
        // unauthored `[1.0; 3]` struct default instead of assuming "never
        // authored".
        specular_authored: source.specular_authored,
        specular_strength: source.specular_strength,
        diffuse_color: source.diffuse_color,
        ambient_color: source.ambient_color,
        glossiness: source.glossiness,
        uv_offset: source.uv_offset,
        uv_scale: source.uv_scale,
        alpha: source.mat_alpha,
        env_map_scale: source.env_map_scale,
        normal_map: textures.normal,
        texture_path: texture_path.clone(),
        material_path,
        glow_map: textures.emissive,
        detail_map: textures.detail,
        // #4422 — producer-declared detail-combine neutral, forwarded
        // verbatim; the shader divides by it.
        detail_neutral: source.detail_neutral,
        gloss_map: textures.smooth_spec,
        dark_map: textures.dark,
        vertex_color_mode: source.vertex_color_mode,
        alpha_test: source.alpha_test,
        alpha_threshold: source.alpha_threshold,
        alpha_test_func: source.alpha_test_func,
        material_kind: source.material_kind,
        // #4256 — the authored discriminator, forwarded before the glass
        // classifier below may reassign `material_kind`.
        source_shader_type: source.shader_type,
        // HAIR-CLS-001 — decided here once, from the authored signals and the
        // effective base-colour path.
        hair: source.hair_class(texture_path.as_deref()),
        wireframe: source.wireframe,
        flat_shading: source.flat_shading,
        z_test: source.z_test,
        z_write: source.z_write,
        z_function: source.z_function,
        // #4282 — FO4+/FO76+ wetness/luminance envelopes cross here,
        // capture-only (no GpuMaterial consumer yet).
        wetness: source.wetness,
        luminance: source.luminance,
        shader_type_fields: if source.shader_type_fields.is_empty() {
            None
        } else {
            Some(Box::new(source.shader_type_fields.clone()))
        },
        // #620 / #451 — BSEffectShaderProperty falloff cone (Skyrim+) OR
        // BSShaderNoLightingProperty falloff cone (FO3/FNV sibling).
        // BSShaderNoLighting fills `soft_falloff_depth = 0.0` (no
        // soft-depth field on that block).
        effect_falloff: source
            .effect_shader
            .as_ref()
            .map(|es| EffectFalloff {
                start_angle: es.falloff_start_angle,
                stop_angle: es.falloff_stop_angle,
                start_opacity: es.falloff_start_opacity,
                stop_opacity: es.falloff_stop_opacity,
                soft_falloff_depth: es.soft_falloff_depth,
            })
            .or_else(|| {
                source.no_lighting_falloff.as_ref().map(|nl| EffectFalloff {
                    start_angle: nl.start_angle,
                    stop_angle: nl.stop_angle,
                    start_opacity: nl.start_opacity,
                    stop_opacity: nl.stop_opacity,
                    soft_falloff_depth: 0.0,
                })
            }),
        // #890 Stage 2 / #1077 Phase 2a — union of the BSEffect SLSF
        // bits, the BGSM v>2 bits, the caller's extra bits (REFR
        // overlay model-space-normals on the cell path), and the
        // `_msn`-name classifier (#4548). All four contributors target
        // the same `material_flag::*` layout so a single OR yields the
        // word `GpuMaterial.material_flags` consumes.
        effect_shader_flags: crate::material_flags::pack_effect_shader_flags(
            source.effect_shader.as_ref(),
        ) | crate::material_flags::pack_imported_material_flags(source)
            | extra_material_flags
            | msn_name_flag
            | if texture_set_flags & 0x1 != 0 {
                byroredux_renderer::vulkan::material::material_flag::TEXSET_NO_SPECULAR
            } else {
                0
            },
        // #1147 Phase 2b — BGSM v>=8 translucency suite; only meaningful
        // when `pack_imported_material_flags` set MAT_FLAG_BGSM_TRANSLUCENCY.
        translucency_subsurface_color: source.translucency_subsurface_color,
        translucency_transmissive_scale: source.translucency_transmissive_scale,
        translucency_turbulence: source.translucency_turbulence,
        // #2284 (MAT-D1-NEW-04) — Skyrim+/FO4 BSLightingShaderProperty
        // shading scalars. Captured, not yet shaded (no GpuMaterial /
        // triangle.frag consumer) — see the field docs on `Material`.
        lighting_effect_1: source.lighting_effect_1,
        lighting_effect_2: source.lighting_effect_2,
        subsurface_rolloff: source.subsurface_rolloff,
        rimlight_power: source.rimlight_power,
        backlight_power: source.backlight_power,
        fresnel_power: source.fresnel_power,
        // #890 Stage 2c — BSEffectShaderProperty greyscale LUT path;
        // resolved to a bindless handle at draw-build time.
        greyscale_texture: textures.greyscale_lut,
        // #2443 (MAT-D3-01) — the LUT's strength modulator. Captured by both
        // producers (inline BSVER>=130 shader block, BGSM/BGEM merge) but
        // dropped here until now, because no canonical field existed to copy
        // into — the palette *LUT* crossed the boundary while its *scale* did
        // not. Captured, not yet shaded (see the field doc on `Material`).
        grayscale_to_palette_scale: source.grayscale_to_palette_scale,
        // Canonical PBR — seed authored BGSM/BGEM scalars
        // (`merge_external_material`) or a NaN sentinel for legacy
        // inline-shader content; `resolve_pbr` below fills any sentinel
        // from the keyword classifier and clamps to the renderer ranges.
        //
        // #4229 / FNV-D2-02 — `recomputed_pbr` overrides the stale
        // NIF-import-time classification when a REFR texture-slot overlay
        // actually swapped the base-color texture (see above); `None` in
        // every other case, so behavior is byte-identical to before this
        // fix whenever no overlay divergence exists.
        metalness: recomputed_pbr
            .as_ref()
            .filter(|_| !database_authored(source.metalness_source))
            .map(|p| p.metalness)
            .or(source.metalness_override)
            .unwrap_or(f32::NAN),
        roughness: recomputed_pbr
            .as_ref()
            .filter(|_| !database_authored(source.roughness_source))
            .map(|p| p.roughness)
            .or(source.roughness_override)
            .unwrap_or(f32::NAN),
        // Generic dielectric for ordinary materials; fire-refraction uses
        // this discriminated scalar as its authored distortion strength.
        // Glass promotion below replaces the ordinary value with the shared
        // glass IOR while preserving source texture overlays.
        ior: material_optical_scalar(source.material_kind, source.refraction_strength),
        glass_fresnel_color: source.glass_fresnel_color,
        glass_refraction_scale: source.glass_refraction_scale,
        glass_blur_scale: source.glass_blur_scale,
        glass_blur_scale_factor: source.glass_blur_scale_factor,
        // #2514 — Disney-BSDF-only parameters with no source-format
        // equivalent (no BGSM/BGEM/inline-NIF field maps to them); zero
        // matches `Material::default()`'s Burley/isotropic-only fallback.
        // Reachable only via `mat.set` (Cornell harness).
        subsurface: 0.0,
        sheen: 0.0,
        sheen_tint: 0.0,
        // #3613 — `anisotropic` is the one exception to the line above, and
        // the distinction matters to anyone deciding whether to wire it. The
        // source formats DO carry an anisotropy ENABLE bit:
        // `BgsmFile::aniso_lighting` is parsed (`crates/bgsm/src/bgsm.rs`),
        // and both `skyrim_slsf2::ANISOTROPIC_LIGHTING` and
        // `fo4_slsf2::ANISOTROPIC_LIGHTING` are defined
        // (`crates/nif/src/shader_flags.rs`). What no format supplies is the
        // STRENGTH scalar this field wants, so zero here is the no-guessing
        // policy, not an absence of source data. `aniso_lighting` is already
        // listed in `asset_provider/material/merge.rs`'s inventory of BGSM fields
        // that decode but have no `ImportedMaterial` sink.
        //
        // Consequence for audits: the Disney anisotropic lobe
        // (`distributionGGXAniso` / `deriveAxAy` in `include/pbr.glsl`, the
        // `mat.anisotropic > 0.0` branch in `include/lighting.glsl`) and its
        // #1250 / #1254 regression guards are green but cover no shipping
        // content — they execute only in the Cornell harness.
        //
        // If the lobe is ever driven from content, the enable bit MUST be read
        // through the `TextureSlotLayout` gate `dedicated_shader.rs` already
        // uses for the sibling SLSF2 bits: bit 21 (`0x0020_0000`) is
        // `Alpha_Decal` on FO3/FNV, an equality `shader_flags.rs` asserts
        // deliberately, so an ungated read would turn every FNV decal into an
        // anisotropic surface.
        anisotropic: 0.0,
        // #2571 (OBL-D5-01) — see `translate_texture_clamp_mode` and the
        // field docs on `Material`.
        texture_clamp_mode: translate_texture_clamp_mode(source),
        parallax_height_in_alpha: source.parallax_height_in_alpha,
        src_blend_mode: source.src_blend_mode,
        dst_blend_mode: source.dst_blend_mode,
        // #3073 (NIFAL-D1) — resolved once here instead of at each spawn
        // site (`scene/nif_loader.rs`, `cell_loader/spawn/mesh_instance.rs`
        // used to each carry their own `.unwrap_or(0.04)` /
        // `.unwrap_or(4.0)` reading straight off `ImportedMaterial`).
        parallax_height_scale: source
            .parallax_height_scale
            .unwrap_or(byroredux_core::ecs::components::material::DEFAULT_PARALLAX_HEIGHT_SCALE),
        parallax_max_passes: source
            .parallax_max_passes
            .unwrap_or(byroredux_core::ecs::components::material::DEFAULT_PARALLAX_MAX_PASSES),
    };
    material.resolve_pbr();
    // SMM-PBR-005 — kept across the glass classifier, which forces its own
    // scalars from names and flags.
    let (resolved_roughness, resolved_metalness) = (material.roughness, material.metalness);
    let mirror_pane_forced = crate::helpers::classify_glass_into_material_with_provenance(
        &mut material,
        mesh_name,
        texture_path.as_deref(),
        // `has_alpha` tracks blended transparency, while broken panes and
        // mirrors commonly express their transparent coverage exclusively
        // through NiAlphaProperty's alpha-test bit.  Both are valid glass
        // coverage; alpha-test must not make an otherwise explicit glass
        // texture look like an opaque wall.
        source.has_alpha || source.alpha_test,
        // #7810 — the mesh-name keyword counts only with blend.
        source.has_alpha,
        source.is_decal,
        source.bgem_glass,
        // #2710 / #4283 — external-material provenance, whatever the
        // format: the `.bgsm`/`.bgem` merge arms and Starfield's CDB
        // fallback all set `external_material_resolved`. Gates the
        // glass-keyword promotion of an effect-shader carrier to
        // external-material content (FO4+ `.bgem` beside the mesh,
        // Starfield's CDB record); Skyrim's inline effect shaders never
        // set it, so their keyword-sharing haze layers stay effects.
        source.external_material_resolved,
        // #4855 — only BGSM provenance authorizes replacing a non-default
        // lit dispatch; a Starfield CDB material only supplies scalars.
        source.from_bgsm,
        // #4237 / FO3-D1-2026-09-11-02 — authored FO3/FNV window/eye
        // environment-mapping bit: a positive glass signal independent of
        // the keyword/mesh-name match, for windows whose filename doesn't
        // happen to contain a glass keyword.
        //
        // #4391 — only with BLENDED coverage. Vanilla authors these bits on
        // alpha-TESTED cutout atlases far more than on panes: the bit alone
        // promoted 458 FNV / 182 FO3 non-keyword meshes, of which 448 / 178
        // were alpha-test-only (Big MT `mz03.dds` room shells, `rowhousetrim01`
        // railings, office/storefront facade atlases). The blend-covered
        // remainder (10 / 4) is transparent content — lighthouse bulbs,
        // recharger bulbs/tubes, bottles, camera lenses. Alpha-test stays
        // valid coverage for the keyword/BGEM arms above, not this one.
        source.window_env_mapping && source.has_alpha,
    );
    if database_authored(source.roughness_source) {
        material.roughness = resolved_roughness;
    }
    if database_authored(source.metalness_source) {
        material.metalness = resolved_metalness;
    }
    (
        material,
        MaterialTranslateProvenance { mirror_pane_forced },
    )
}

/// Derive the blend / decal / facing **marker components** from the raw
/// [`ImportedMaterial`] — the marker-component counterpart to
/// [`translate_material`]'s `Material` lowering (#2490 / NIFAL-D6-04).
///
/// Both spawn sites ran a byte-identical copy of this block:
/// `scene::nif_loader` (loose-NIF load) and
/// `cell_loader::spawn::mesh_instance` (REFR cell placement) — the same
/// duplicated-construction shape that silently diverged the `Material`
/// literal before this module existed, just for the marker subset. A
/// blend/decal rule added to one site and not the other renders the same
/// NIF differently depending on how it was loaded, with no test that can
/// see the difference.
///
/// The canonical blend factors are passed in rather than re-read from
/// `raw`: the authored pair reaches this helper only after
/// [`translate_material`] has lowered it, so the explicit branch stays on
/// the canonical side of the boundary while the fallback pair stays a
/// property of the decal rule.
pub(crate) fn attach_blend_and_facing_markers(
    world: &mut World,
    entity: EntityId,
    raw: &ImportedMaterial,
    canonical_src_blend_mode: u8,
    canonical_dst_blend_mode: u8,
) {
    let implicit_decal_blend = decal_uses_implicit_alpha_blend(
        raw.is_decal,
        raw.has_alpha,
        raw.alpha_test,
        raw.alpha_threshold,
    );
    if raw.has_alpha || implicit_decal_blend {
        // FO4's dedicated decal pass composites texture alpha even when the
        // BGSM generic blend function is `None` for low-threshold soft
        // decals. Preserve explicit factors; otherwise use alpha-over.
        let (src_blend, dst_blend) = if raw.has_alpha {
            (canonical_src_blend_mode, canonical_dst_blend_mode)
        } else {
            (6, 7)
        };
        world.insert(
            entity,
            AlphaBlend {
                src_blend,
                dst_blend,
            },
        );
    }
    if raw.is_decal {
        world.insert(entity, IsDecalMesh);
    }
    if raw.two_sided {
        world.insert(entity, TwoSided);
    }
    // #3797 — NiAlphaProperty.flags bit 13 ("No Sorter"). Consumed by
    // the alpha-over sort key's slot 3 (render/mod.rs::draw_sort_key);
    // harmless on opaque/additive draws where the flag doesn't affect
    // ordering.
    if raw.no_sorter {
        world.insert(entity, NoSorter);
    }
}

/// Canonical `Material` for a drawn surface that has **no source material
/// record** — only a bound diffuse texture path.
///
/// **Corrected (#4043):** originally documented as three exterior draw
/// populations; measured at five caller files / six call sites —
/// `cell_loader/terrain.rs`, `cell_loader/object_lod.rs`,
/// `cell_loader/terrain_lod.rs`, `cell_loader/terrain_lod_btr.rs` (#3336),
/// and `cell_loader/water.rs` twice (#3733). #4245 moved
/// `cell_loader/object_lod.rs` to [`translate_material`]: its `.bto`
/// sub-meshes carry a real `ImportedMaterial`, so they never belonged in
/// this population. See
/// [`every_exterior_spawner_inserts_a_boundary_material`] for the guard
/// that owns the current set — it is the source of truth for the count,
/// not this doc. None of them comes from a NIF shader property or a
/// BGSM/BGEM, so [`translate_material`] — which takes an
/// `ImportedMaterial` — has nothing to translate. What they *do* have is
/// the real texture they sample, which is exactly the input
/// [`Material::resolve_pbr`]'s keyword classifier consumes.
///
/// #2444 (MAT-D3-02) — before this, all three spawned without any `Material`
/// component at all, so their draws fell into `render/static_meshes.rs`'s
/// no-`Material` arm and picked up an 11-tuple of hardcoded literals
/// (`roughness 0.5`, `metalness 0.0`, …). That was a second materialization
/// site living in the render path, outside the documented single source of
/// truth, and it made the NIFAL invariant "every drawn surface's canonical
/// material is produced at one boundary" false for the entire outdoors. It
/// also shaded landscape with a markedly tighter GGX lobe (0.5) than the
/// stone/dirt statics standing on it (the classifier's 0.85), a visible
/// mismatch at every ground-meets-architecture seam, and gave object-LOD
/// imposters a shading pop on top of their geometric one.
///
/// This is deliberately *not* an ad hoc materialization site with scalar
/// literals of its own choosing: it owns exactly **one** deviation from
/// `Material::default()` — `env_map_scale = 0.0`, documented at its
/// assignment below, the deviation this whole fix is about getting right.
/// Every other canonical value it produces comes from `Material::default()`
/// or from `resolve_pbr`'s classifier, the same one `translate_material`
/// calls, so terrain now classifies by the same rules as the architecture
/// standing on it.
///
/// **Phase-2 resolver coverage (#4264):** `resolve_normal_alpha_spec_roughness`
/// — the spawn-time write-back of the normal-alpha-as-spec roughness
/// scalar — is invoked only on the two spawn paths that carry a source
/// `ImportedMaterial` (the loose-NIF and cell-reference paths, through
/// `scene/mesh_entity.rs`). The three
/// exterior terrain spawners that use this boundary
/// (`cell_loader/terrain.rs`, `cell_loader/terrain_lod.rs`,
/// `cell_loader/terrain_lod_btr.rs`) deliberately do NOT call it: the
/// heuristic is a fallback for content with no smoothness signal of its
/// own, and its overwrite arm cannot fire on this boundary's output —
/// `Material::default()` seeds `specular_strength = 1.0` (the arm requires
/// `> 1.2`), `env_map_scale` is hardcoded 0.0, and when the bound terrain
/// normal is alpha-bearing (`terrain.rs` reads the flag off the DDS) the
/// resolver is a documented no-op because the shader consumes that alpha
/// per-pixel as the specular mask. If a future change widens the
/// resolver's gates, these three spawners are where the new reach must be
/// re-audited before it can touch terrain.
///
/// #4304 — for completeness: the one *drawn* surface family that
/// legitimately bypasses this whole boundary is EXAL ground-cover **blades**
/// (no `Material` at all; shaded from `GroundCoverPalette`). That exemption is
/// recorded in `nifal.md` §3. The Phase C authored-model tier is not part of
/// it: its instanced models resolve a NIFAL `Material` exactly as a placed
/// reference does (`exal-groundcover.md`, Phase C).
pub(crate) fn translate_texture_only_material(texture_path: Option<String>) -> Material {
    translate_texture_only_material_with_clamp(texture_path, 3)
}

/// #4912 — the clamp-carrying wrapper for texture-only populations whose
/// sampled art authors an address mode: the terrain-LOD families' baked
/// quads author `0 = CLAMP_S_CLAMP_T`, and the `Material` must agree with
/// the handle's sampler or the seam fix only moves.
pub(crate) fn translate_texture_only_material_with_clamp(
    texture_path: Option<String>,
    texture_clamp_mode: u8,
) -> Material {
    translate_texture_only_material_with_authored_msn(texture_path, false, texture_clamp_mode)
}

/// #4632 — the texture-only variant for populations whose *source data*
/// still authors a model-space-normals bit: `.btr` distant-terrain NIFs
/// carry `Model_Space_Normals` on every normal-mapped shape (census,
/// zero exceptions: SE 9,584/9,584, LE 4,416/4,416, FO4 8,271/8,271), and
/// their per-quad `_n`/`_msn` maps are model-space. The classification
/// happens HERE, at the parser→`Material` boundary — never re-derived at
/// render time — and the Phase-2
/// `resolve_msn_z_source` decides the z channel from the bound DDS at the
/// spawn path. `false` (the [`translate_texture_only_material`] wrapper)
/// stays honest for populations with no source material record at all
/// (near terrain, water plates).
pub(crate) fn translate_texture_only_material_with_authored_msn(
    texture_path: Option<String>,
    model_space_normals: bool,
    texture_clamp_mode: u8,
) -> Material {
    // #5281 — this is the single three-argument body of the texture-only
    // boundary; `_with_clamp` and the bare wrapper below are the two- and
    // one-argument spellings of it. It had a pure-forward twin
    // (`…_and_clamp`, 235a90ba2) whose only difference was the name the
    // spawner guard's needle list had to track.
    let msn_flag = if model_space_normals {
        byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS
    } else {
        0
    };
    let mut material = translate_texture_only_material_inner(texture_path);
    // #4912 — the clamp rides with the MSN bit: both are authored sampler
    // facts about the texture-only population, carried at the boundary so
    // the Material cannot disagree with the resolved handle.
    material.texture_clamp_mode = texture_clamp_mode;
    material.effect_shader_flags |= msn_flag;
    material
}

fn translate_texture_only_material_inner(texture_path: Option<String>) -> Material {
    let mut material = Material {
        texture_path,
        // NaN sentinel = "no authored override" — exactly what
        // `translate_material` seeds for inline-shader content, and what
        // makes `resolve_pbr` run its keyword classifier rather than just
        // clamping the `Material::default()` values through unchanged.
        metalness: f32::NAN,
        roughness: f32::NAN,
        // `Material::default()`'s `env_map_scale` is 1.0 — the raw
        // on-disk `BSShaderPPLighting` field value before #2315 gated its
        // forwarding on an authored environment-mapping flag (see
        // `classify_pbr_keyword`'s env-map arm, #2555, for the current
        // reachability). That default doesn't apply here regardless:
        // these populations have no shader property at all, so nothing
        // authored environment mapping for them and 0.0 is the honest
        // input.
        //
        // Load-bearing twice over. It steers the classifier: a non-zero
        // scale takes `classify_pbr_keyword`'s env_map_scale arm (roughness
        // 0.8) instead of the matte default (0.85) that ordinary
        // architecture lands on, which is the number this whole fix is about
        // matching. And `render/static_meshes.rs` forwards `env_map_scale`
        // to `GpuMaterial` as the cubemap reflection strength — reading
        // `0.0` for these draws before they had a `Material` at all — so
        // inheriting the 1.0 default would have switched distant terrain and
        // LOD imposters into full-strength environment reflections as a side
        // effect of a PBR-scalar fix.
        env_map_scale: 0.0,
        ..Material::default()
    };
    material.resolve_pbr();
    material
}

/// High bit OR'd into the gloss texture slot to tell the fragment shader
/// "sample the per-pixel spec/smoothness mask from the NORMAL map's alpha
/// channel" — the Skyrim/Gamebryo normal-alpha-as-spec convention. The
/// gloss slot then points at the normal map's bindless handle. This bit is
/// applied per-draw in `render::static_meshes` because it is a transient
/// texture-binding instruction, not canonical material state; the matching
/// *roughness* scalar is resolved once at spawn by
/// [`resolve_normal_alpha_spec_roughness`] (#1480 / REN-D22-NEW-01).
///
/// #1500 / REN2-15 — re-exported from the renderer's shader-constants single
/// source of truth (which also generates the `triangle.frag` `#define`),
/// rather than re-declaring the literal here. A value flip now changes both
/// sides in lockstep and is impossible to desync.
pub(crate) const NORMAL_ALPHA_SPEC_BIT: u32 =
    byroredux_renderer::shader_constants::NORMAL_ALPHA_SPEC_BIT;

/// Same re-export discipline as [`NORMAL_ALPHA_SPEC_BIT`] above (#4423): the
/// high bit OR'd into `GpuMaterial.tintMapIndex` when the bound tint texture
/// carries a real alpha channel. Set in `render/static_meshes`; the shaders
/// mask it off for the bindless index.
pub(crate) const TINT_ALPHA_WEIGHT_BIT: u32 =
    byroredux_renderer::shader_constants::TINT_ALPHA_WEIGHT_BIT;

/// High bit OR'd into `GpuMaterial.parallaxMapIndex` to tell the shader the
/// height values live in the bound texture's **alpha** channel (#3530).
///
/// Same re-export discipline as [`NORMAL_ALPHA_SPEC_BIT`] above: the value
/// comes from the renderer's shader-constants single source of truth, which
/// also generates the GLSL `#define`, so the two sides cannot desync.
///
/// Unlike `NORMAL_ALPHA_SPEC_BIT`, this is **not** a render-time predicate —
/// it transports a decision already made at the parser→`Material` boundary
/// (`Material::parallax_height_in_alpha`). Oblivion's `APPLY_HILIGHT2` rule
/// lives in the NIF importer; this side only moves the answer to the GPU.
pub(crate) const PARALLAX_ALPHA_HEIGHT_BIT: u32 =
    byroredux_renderer::shader_constants::PARALLAX_ALPHA_HEIGHT_BIT;

/// A glass or effect kind (>= 100) carries its own optics (roughness, transmission), which a pass that runs
/// after the textures resolve must not rewrite: the normal-alpha specular gate below and the legacy
/// specular-mask maps (`legacy_mask`, #7839) both ask.
pub(crate) const fn has_own_optics(material_kind: u32) -> bool {
    material_kind >= 100
}

/// The normal-alpha-as-spec population gate (Skyrim/Gamebryo era): a lit
/// surface (`material_kind < 100`) that ships a normal map but no dedicated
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
/// [`NORMAL_ALPHA_SPEC_BIT`]? The render-side half of the pair whose spawn-side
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
/// [`translate_texture_only_material`]'s Phase-2-coverage paragraph for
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

/// Use the classifier's no-signal roughness when a near-mirror BGSM has no
/// bound gloss map to modulate its clamp floor (#3639, #3905, #6818).
/// This keeps missing gloss bindings above the renderer's reflection cutoff.
/// `near_mirror_gloss_census` found 4,378 specular-enabled, full-smoothness
/// BGSMs in Fallout4 - Materials.ba2: 4,261 gloss bindings extracted,
/// 56 had no gloss slot, and 61 referenced a path absent from both the
/// base and standard DLC texture archives. Three of 6,616 BGSMs failed
/// to resolve. Counts are per sidecar before inline NIF overrides.
pub(crate) const NEAR_MIRROR_NEUTRAL_ROUGHNESS: f32 = PbrMaterial::NO_SIGNAL_NEUTRAL.roughness;

/// The floor `(1.0 - smoothness).clamp(..)` pins a near-mirror BGSM to. A
/// material still sitting exactly here at spawn has had no gloss map recover
/// it, which is what [`NEAR_MIRROR_NEUTRAL_ROUGHNESS`] exists to fix (#3905).
pub(crate) const NEAR_MIRROR_ROUGHNESS_FLOOR: f32 = 0.04;

/// #3905 (NIFAL-2026-09-05-D1-01) — the resolved-state half of #3639's
/// near-mirror fallback. Returns the neutral roughness when a BGSM material
/// is still pinned at the clamp floor and no gloss map RESOLVED to modulate
/// it per-texel; `None` leaves the caller's roughness alone.
///
/// #3639 put the whole rule at the merge boundary, gated on
/// `textures.smooth_spec.is_none()` — was a gloss map *authored*. The shader
/// escape it exists to restore is gated on `mat.glossMapIndex != 0u` — did a
/// gloss map *resolve*. An authored-but-unresolvable gloss map (missing from
/// the archive, failed load) satisfies the first and fails the second, so it
/// stayed pinned at the over-dark 0.04 floor instead of taking the neutral.
/// The boundary cannot close that itself: it holds the MATERIALS archive pool
/// while textures resolve out of `TextureProvider`'s separate pool, so it has
/// no way to ask whether a path will resolve. This runs where the answer
/// exists — at spawn, off `MaterialTextureHandles`, using the shader's own
/// predicate — and is the same "resolve once into canonical state, never
/// re-derive per draw" shape as [`normal_alpha_spec_roughness`] beside it.
///
/// The floor test is what keeps this a no-op on everything else, including
/// the population the boundary already neutralised and every material whose
/// authored smoothness was not near-mirror.
///
/// `mirror_pane_forced` (#5230) exempts the glass classifier's forced mirror
/// state: its 0.04 has exactly the floor's value but not the floor's meaning,
/// and rewriting it would erase the classifier's deliberate mirror finish.
pub(crate) fn unresolved_gloss_neutral_roughness(
    bgsm_pbr_scalars_authored: bool,
    mirror_pane_forced: bool,
    roughness: f32,
    gloss_map_index: u32,
) -> Option<f32> {
    // Scoped to BGSM content: the floor is reached by
    // `(1.0 - smoothness).clamp(..)` in the BGSM merge, and #3639 is a
    // statement about authored BGSM smoothness. Keyword-classified legacy
    // content never lands here and must not be second-guessed.
    if !bgsm_pbr_scalars_authored {
        return None;
    }
    // #5230 — the classifier's mirror wrote this 0.04 deliberately; the
    // value alone cannot tell the two apart.
    if mirror_pane_forced {
        return None;
    }
    // The shader's own predicate, verbatim: a handle of 0 is "no gloss map
    // bound", whether none was authored or the authored one failed to resolve.
    if gloss_map_index != 0 {
        return None;
    }
    (roughness <= NEAR_MIRROR_ROUGHNESS_FLOOR).then_some(NEAR_MIRROR_NEUTRAL_ROUGHNESS)
}

/// Apply [`unresolved_gloss_neutral_roughness`] once at spawn, after
/// `MaterialTextureHandles` is attached. Sibling of
/// [`resolve_normal_alpha_spec_roughness`]; idempotent, since the value it
/// writes fails its own floor test on a rerun.
pub(crate) fn resolve_unresolved_gloss_neutral_roughness(
    world: &mut World,
    entity: EntityId,
    bgsm_pbr_scalars_authored: bool,
    mirror_pane_forced: bool,
) {
    let Some(roughness) = world.get::<Material>(entity).map(|m| m.roughness) else {
        return;
    };
    let gloss_map_index = world
        .get::<MaterialTextureHandles>(entity)
        .map(|handles| handles.textures.smooth_spec)
        .unwrap_or(0);
    if let Some(r) = unresolved_gloss_neutral_roughness(
        bgsm_pbr_scalars_authored,
        mirror_pane_forced,
        roughness,
        gloss_map_index,
    )
        && let Some(m) = world.get_mut::<Material>(entity) {
            m.roughness = r;
        }
}

/// Pure decision function backing [`resolve_msn_z_source`]: whether the
/// bound model-space normal map's blue channel carries authored Z, i.e.
/// whether `MAT_FLAG_MSN_HAS_AUTHORED_Z` should be set. Only meaningful
/// when `model_space_normals` is set — see [`resolve_msn_z_source`] for
/// the DXGI-format rationale behind reusing `normal_has_alpha` as the
/// authored-Z signal.
fn msn_has_authored_z(model_space_normals: bool, normal_has_alpha: bool) -> bool {
    model_space_normals && normal_has_alpha
}

/// #2826 (REN-D19-02) — resolves `MAT_FLAG_MSN_HAS_AUTHORED_Z` the same way
/// [`resolve_normal_alpha_spec_roughness`] resolves normal-alpha-as-spec:
/// once at spawn time, after `MaterialTextureHandles` has been attached,
/// into the canonical `Material.effect_shader_flags` — never re-derived
/// per-fragment in the shader.
///
/// Only meaningful when `MAT_FLAG_MODEL_SPACE_NORMALS` is set. Reuses the
/// texture registry's alpha classification (`MaterialTextureHandles::
/// normal_has_alpha`, itself `dds::format_has_alpha` on the bound normal
/// map's DDS format) as the authored-Z signal: in the surveyed FO4
/// archives, three-channel `_msn` maps with real signed Z are BC3 (has
/// alpha), and the genuinely two-channel `_msn` set (FaceCustomization,
/// constant zero blue) is BC1 (no alpha) — see the audit's DXGI survey
/// (docs/audits/AUDIT_RENDERER_2026-08-12b.md REN-D19-02). This is an
/// empirical correlation over the corpus, not a hard format guarantee; a
/// source that authors a three-channel `_msn` in an alpha-less format (or
/// vice versa) would need its own signal.
pub(crate) fn resolve_msn_z_source(world: &mut World, entity: EntityId) {
    let model_space_normals = world
        .get::<Material>(entity)
        .map(|m| {
            m.effect_shader_flags
                & byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS
                != 0
        })
        .unwrap_or(false);
    let normal_has_alpha = world
        .get::<MaterialTextureHandles>(entity)
        .map(|handles| handles.normal_has_alpha)
        .unwrap_or(false);
    if msn_has_authored_z(model_space_normals, normal_has_alpha)
        && let Some(m) = world.get_mut::<Material>(entity) {
            m.effect_shader_flags |=
                byroredux_renderer::vulkan::material::material_flag::MSN_HAS_AUTHORED_Z;
        }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let src = include_str!("material_translate.rs");
        let prod = byroredux_core::source_scan::production_text(src);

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
            include_str!("../../crates/bgsm/src/bgsm.rs").contains("pub aniso_lighting: bool"),
            "BgsmFile lost `aniso_lighting` — the #3613 rationale in material_translate.rs \
             now overstates what BGSM carries"
        );
        let flags = include_str!("../../crates/nif/src/shader_flags.rs");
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
        let frag = include_str!("../../crates/renderer/shaders/triangle.frag");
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

    /// The inverse of [`strip_inline_test_modules`] (#4411): every top-level
    /// test module's body, from `core::source_scan` (#6149).
    pub(super) fn test_module_bodies(src: &str) -> String {
        byroredux_core::source_scan::test_module_text(src)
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
        while let Some(at) = rest.find("\n    #[test]") {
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
        const TYPES_SRC: &str = include_str!("../../crates/nif/src/import/types/material.rs");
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
                include_str!("../../docs/engine/nifal.md"),
            ),
            (
                ".claude/commands/audit-nifal/SKILL.md",
                include_str!("../../.claude/commands/audit-nifal/SKILL.md"),
            ),
            // #3904 — the original #3465 scan covered only the two copies
            // above, so these two drifted anyway and still said "18" once the
            // struct reached 22. `_audit-common.md` is the worse of the pair:
            // it is the layout authority every audit skill loads first, so a
            // wrong count there propagates into every future audit.
            (
                ".claude/commands/_audit-common.md",
                include_str!("../../.claude/commands/_audit-common.md"),
            ),
            (
                ".claude/commands/audit-fo4/SKILL.md",
                include_str!("../../.claude/commands/audit-fo4/SKILL.md"),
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
        const SKILL_SRC: &str = include_str!("../../.claude/commands/audit-nifal/SKILL.md");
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
}

/// #2214 (NIFAL-D9-02) — canonical-tier completeness harness.
///
/// `crates/nif/tests/translation_completeness.rs` walks real per-game
/// corpora but only ever constructs `ImportedMesh`/`ImportedMaterial` (the
/// RAW, pre-boundary tier) — `translate_material`, the actual NIFAL
/// parser→canonical boundary this whole abstraction layer exists to
/// enforce, lives in `byroredux` and is never called from `crates/nif` at
/// all. That's a crate-graph constraint, not an oversight: `crates/nif`
/// sits below `byroredux` in the dependency graph, so a raw-tier harness
/// there physically cannot reach up to call this crate's function. A
/// translation regression here — a `Material` field silently stopping
/// receiving its `ImportedMaterial` source value — would sail through the
/// raw-tier harness untouched (it never inspects `Material` at all) and
/// through every other test in this file (each pins one specific field or
/// finding, not the boundary as a whole).
///
/// This harness is that missing canonical-tier check, kept in the same
/// crate specifically because that is the only place `translate_material`
/// (`pub(crate)`) is callable at all — `byroredux` has no `[lib]` target,
/// so an external `byroredux/tests/*.rs` integration test cannot see it
/// either (confirmed: every existing file under `byroredux/tests/` only
/// imports OTHER workspace crates, e.g. `byroredux_nif`/`byroredux_core`,
/// never `byroredux` itself).
///
/// Scope: material only, and the reason is a crate boundary, not an absence
/// of other boundaries. This module previously claimed "collision/animation
/// have no `translate_*` boundary yet to test", which contradicted
/// `docs/engine/nifal.md`'s own "converged"/"audited" verdicts for both
/// (#2532). What those categories lack is not a boundary but a *reachable*
/// one: `resolve_shape_inner` and `EmitterKind` resolution both live in
/// `crates/nif`, below this crate in the dependency graph, so their guards
/// cannot live here and this harness cannot be extended to cover them.
///
/// They are guarded in their own crate instead, and structurally rather than
/// by kitchen-sink value comparison — for these two the property that rots is
/// "every dispatched type still reaches the boundary", which a per-field value
/// harness would not catch:
/// - Collision: `import::collision`'s `dispatch_coverage_tests`
///   (`every_dispatched_bhk_shape_has_resolve_arm`, from #1360/#1361).
/// - Lights: `import::walk`'s `light_dispatch_coverage_tests` (#2532).
///
/// #4167 closed the last two: every declared NIFAL boundary now has a
/// guard, each shaped to the failure mode that boundary actually has.
/// - Animation: `anim_convert::canonical_animation_completeness_harness`
///   (`convert_nif_clip`) and `asset_provider::animation`'s
///   `every_hkx_sample_field_survives_convert_hkx_clip` (`convert_hkx_clip`).
///   Both are kitchen-sink value harnesses like this one, because both
///   produce the same canonical `AnimationClip` by per-field copy.
/// - Particles: `systems::particle`'s
///   `every_overlay_parameter_reaches_the_preset`, plus a structural
///   `every_declared_overlay_parameter_is_read_by_the_body`. The second is
///   there because `apply_emitter_overlays` takes its overlays as function
///   *parameters*, and an unread parameter draws no `unused_variables`
///   warning — so an overlay added to the signature and never wired in is
///   invisible to both the compiler and a value harness.
///
/// Extend the matching module alongside each new canonical boundary.
///
/// Every assertion reads `Material` (canonical), never `ImportedMaterial`
/// fill rates — the #2214 complaint about the raw-tier harness.
#[cfg(test)]
mod canonical_completeness_harness {
    use super::tests::{
        pins_field, strip_comments_and_literals, strip_inline_test_modules, test_fn_bodies,
        test_module_bodies,
    };
    use super::*;
    use byroredux_core::ecs::components::material::EmissiveSource;
    use byroredux_nif::import::{BsEffectShaderData, MaterialTextureSet, NoLightingFalloff};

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
        let src = include_str!("material_translate.rs");
        // #4411 — split by *stripping* the test modules rather than
        // truncating at the first `#[cfg(test)]`: this file carries four of
        // them, so the old split both cut production short (anything after
        // the first module) and fed mid-file production to the pin scan as
        // "test code".
        let prod = strip_inline_test_modules(src);
        let bodies = test_module_bodies(src);
        assert!(
            !bodies.is_empty(),
            "material_translate.rs must have a test module"
        );
        // Comments and string literals are blanked before any needle is
        // matched (#4411): this guard's own rationale comment used to pin
        // `alpha` and `alpha_threshold` on its own prose. And only
        // `#[test]`-registered fn bodies feed the scan (#4411 closing
        // facet): a pin inside an uncalled helper is the dead-`assert!`
        // class #4579 exposed, in helper form.
        let tests_code = strip_comments_and_literals(&test_fn_bodies(&bodies));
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
        let needle = "\n    #[test]";
        let test_attrs: Vec<usize> = bodies.match_indices(needle).map(|(i, _)| i).collect();
        for at in &test_attrs {
            let mut probe = &bodies[at + needle.len()..];
            while probe.starts_with("    ///") || probe.starts_with("    //") {
                probe = &probe[probe
                    .find(char::from(10))
                    .map(|i| i + 1)
                    .unwrap_or(probe.len())..];
            }
            let t = probe.trim_start();
            assert!(
                t.starts_with("fn ") || t.starts_with("pub fn "),
                "a #[test] in material_translate's test module is not bound to a fn -- an orphaned attribute shadowing the next test's, the #4579 shape"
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
        let real = strip_comments_and_literals(
            "assert_eq!(material.alpha, 0.65, \"msg\");\nassert_eq!(material.alpha_threshold, 0.72);",
        );
        assert!(pins_field(&real, "alpha"));
        assert!(pins_field(&real, "alpha_threshold"));

        // The pre-#4411 rationale comment, verbatim in shape, plus a string
        // message carrying the needle: neither prose vector may pin.
        let prose = strip_comments_and_literals(concat!(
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
}

/// Regression for #4229 / FNV-D2-02 — glass classification keys off the
/// caller's overlay-resolved texture path, but PBR scalars used to arrive
/// pre-computed at NIF-import time from the mesh's own un-overlaid path.
/// An overlay swap could carry the original texture's PBR classification
/// onto a materially different surface. `ResolvedPaths::source_base_color`
/// lets `translate_material` detect the divergence and recompute.
#[cfg(test)]
mod overlay_pbr_divergence_tests {
    use super::*;

    fn metal_wall_source() -> ImportedMaterial {
        ImportedMaterial {
            material_kind: 0, // lit surface, not glass/effect
            // As if `classify_legacy_pbr` already ran against the mesh's
            // own un-overlaid "metal_wall01.dds" path at NIF-import time
            // (metal keyword arm: roughness 0.55, metalness 0.9).
            metalness_override: Some(0.9),
            roughness_override: Some(0.55),
            bgsm_pbr_scalars_authored: false, // legacy keyword-classified path
            pbr_classified_at_import: true,
            ..ImportedMaterial::default()
        }
    }

    /// The overlay swaps the effective base-color texture to a
    /// keyword-distinct surface (wood, not metal). Pre-fix,
    /// `translate_material` would carry the stale metal classification
    /// (0.9 metalness / 0.55 roughness) through unchanged; post-fix it
    /// must recompute from the overlay's actual path (wood keyword arm:
    /// roughness 0.7, metalness 0.0).
    #[test]
    fn overlay_swap_recomputes_pbr_from_the_effective_path() {
        let source = metal_wall_source();
        let paths = ResolvedPaths {
            textures: MaterialTextureSet {
                base_color: Some("textures/furniture/wood/plank01.dds".to_string()),
                ..MaterialTextureSet::default()
            },
            material_path: None,
            source_base_color: Some("textures/architecture/metal_wall01.dds".to_string()),
            texture_set_flags: 0,
        };
        let material = translate_material(&source, Some("Plank01"), paths, 0);
        assert_eq!(
            material.metalness, 0.0,
            "an overlay swap to a wood-keyword texture must recompute metalness \
             from the new path, not carry over the stale metal classification"
        );
        assert_eq!(
            material.roughness, 0.7,
            "an overlay swap to a wood-keyword texture must recompute roughness \
             from the new path, not carry over the stale metal classification"
        );
    }

    /// #6816 — the overlay-recompute arm of `translate_material_with_provenance`
    /// feeds `has_env_mask` from the resolved `environment_mask` role. Same
    /// inputs as the classifier's own unit test, so only the mask wire differs.
    #[test]
    fn overlay_recompute_forwards_the_environment_mask_role() {
        use byroredux_core::ecs::components::material::ENV_MASK_ROUGHNESS_CEILING;
        let source = ImportedMaterial {
            material_kind: 0,
            glossiness: 70.0,
            env_map_scale: 1.0,
            specular_authored: false,
            metalness_override: Some(0.9),
            roughness_override: Some(0.55),
            bgsm_pbr_scalars_authored: false,
            pbr_classified_at_import: true,
            ..ImportedMaterial::default()
        };
        let paths = |mask: Option<&str>| ResolvedPaths {
            textures: MaterialTextureSet {
                base_color: Some("textures/clutter/office/typewriter01.dds".to_string()),
                normal: Some("textures/clutter/office/typewriter01_n.dds".to_string()),
                environment_mask: mask.map(str::to_string),
                ..MaterialTextureSet::default()
            },
            material_path: None,
            source_base_color: Some("textures/architecture/metal_wall01.dds".to_string()),
            texture_set_flags: 0,
        };
        let unmasked = translate_material(&source, Some("Typewriter"), paths(None), 0);
        assert_eq!(unmasked.roughness, 0.8, "no mask role: the unmasked env-map roughness");
        let masked = translate_material(
            &source,
            Some("Typewriter"),
            paths(Some("textures/clutter/office/typewriter01_em.dds")),
            0,
        );
        assert_eq!(
            masked.roughness, ENV_MASK_ROUGHNESS_CEILING,
            "the recompute arm must forward a resolved environment_mask role"
        );
        let non_default = ImportedMaterial {
            material_kind: 1,
            ..source
        };
        let masked_non_default = translate_material(
            &non_default,
            Some("Typewriter"),
            paths(Some("textures/clutter/office/typewriter01_em.dds")),
            0,
        );
        assert_eq!(masked_non_default.roughness, 0.8);
    }

    #[test]
    fn overlay_swap_preserves_direct_non_keyword_pbr_overrides() {
        let source = ImportedMaterial {
            metalness_override: Some(0.0),
            roughness_override: Some(0.85),
            // SpeedTree's placeholder values are authored directly, not by
            // the texture keyword classifier.
            pbr_classified_at_import: false,
            ..ImportedMaterial::default()
        };
        let paths = ResolvedPaths {
            textures: MaterialTextureSet {
                base_color: Some("textures/glass/replacement.dds".to_string()),
                ..MaterialTextureSet::default()
            },
            material_path: None,
            source_base_color: Some(
                "textures/foliage/ShrubGenericElderberryLeaves.dds".to_string(),
            ),
            texture_set_flags: 0,
        };
        let material = translate_material(&source, Some("Elderberry"), paths, 0);
        assert_eq!(material.metalness, 0.0);
        assert_eq!(material.roughness, 0.85);
    }

    /// No overlay divergence (`source_base_color == textures.base_color`,
    /// the common case for every mesh with no REFR texture-slot override):
    /// the pre-computed classification must pass through completely
    /// unchanged — this fix must not alter behavior when there is nothing
    /// to reconcile.
    #[test]
    fn no_overlay_divergence_keeps_the_precomputed_classification() {
        let source = metal_wall_source();
        let same_path = "textures/architecture/metal_wall01.dds".to_string();
        let paths = ResolvedPaths {
            textures: MaterialTextureSet {
                base_color: Some(same_path.clone()),
                ..MaterialTextureSet::default()
            },
            material_path: None,
            source_base_color: Some(same_path),
            texture_set_flags: 0,
        };
        let material = translate_material(&source, Some("MetalWall01"), paths, 0);
        assert_eq!(material.metalness, 0.9);
        assert_eq!(material.roughness, 0.55);
    }

    /// SMM-PBR-005 (#7422) — a database Constant, and the neutral under a
    /// database Map, come through every pass that otherwise rewrites roughness
    /// or metalness: the overlay re-classification, both glass-classifier arms
    /// and both post-texture passes. Each case first shows that the pass would
    /// have rewritten the same material without the database source.
    #[test]
    fn authored_database_pbr_survives_every_resolver() {
        const AUTHORED: (f32, f32) = (0.62, 0.2);
        // (name, imported material, mesh name, base path, overlaid-from path)
        let overlay = (
            "overlay re-classification",
            ImportedMaterial { pbr_classified_at_import: true, ..ImportedMaterial::default() },
            "Plank01",
            "textures/furniture/wood/plank01.dds",
            Some("textures/architecture/metal_wall01.dds"),
        );
        let glass = (
            "glass behaviour",
            ImportedMaterial { has_alpha: true, bgem_glass: true, ..ImportedMaterial::default() },
            "Bottle",
            "textures/clutter/glass/bottle01.dds",
            None,
        );
        let mirror = (
            "mirror pane",
            ImportedMaterial { has_alpha: true, ..ImportedMaterial::default() },
            "MirrorPane01",
            "textures/clutter/glass/mirrorglass01.dds",
            None,
        );
        for (pass, base, mesh_name, path, overlaid_from) in [overlay, glass, mirror] {
            let translate = |sources: Option<PbrSource>| {
                let source = ImportedMaterial {
                    roughness_override: Some(AUTHORED.0),
                    metalness_override: Some(AUTHORED.1),
                    roughness_source: sources,
                    metalness_source: sources,
                    ..base.clone()
                };
                let paths = ResolvedPaths {
                    textures: MaterialTextureSet {
                        base_color: Some(path.to_string()),
                        ..MaterialTextureSet::default()
                    },
                    material_path: None,
                    source_base_color: overlaid_from.map(str::to_string),
                    texture_set_flags: 0,
                };
                let material = translate_material(&source, Some(mesh_name), paths, 0);
                (material.roughness, material.metalness)
            };
            assert_ne!(translate(None), AUTHORED, "{pass}: the case does not reach the pass");
            for decided in [PbrSource::Constant(AUTHORED.0), PbrSource::Map] {
                assert_eq!(translate(Some(decided)), AUTHORED, "{pass}: {decided:?}");
            }
        }

        // The two post-texture passes, run as the spawn path runs them.
        let spawned = |source: &ImportedMaterial| {
            let paths = ResolvedPaths {
                textures: MaterialTextureSet {
                    normal: Some("textures/smm/wall_normal.dds".to_string()),
                    ..MaterialTextureSet::default()
                },
                material_path: None,
                source_base_color: None,
                texture_set_flags: 0,
            };
            let mut world = World::new();
            let entity = world.spawn();
            world.insert(entity, translate_material(source, Some("Wall01"), paths, 0));
            world.insert(
                entity,
                MaterialTextureHandles {
                    textures: MaterialTextureSet { normal: 42, ..MaterialTextureSet::default() },
                    normal_has_alpha: false,
                    tint_has_alpha: false,
                    parallax_height_scale: 0.04,
                    parallax_max_passes: 4.0,
                },
            );
            resolve_normal_alpha_spec_roughness(&mut world, entity, source.roughness_is_authored());
            resolve_unresolved_gloss_neutral_roughness(
                &mut world,
                entity,
                source.bgsm_pbr_scalars_authored,
                false,
            );
            world.get::<Material>(entity).expect("material").roughness
        };
        // 0.04 is the floor the BGSM-only near-mirror pass keys on.
        for authored in [AUTHORED.0, NEAR_MIRROR_ROUGHNESS_FLOOR] {
            let source = |decided| ImportedMaterial {
                roughness_override: Some(authored),
                metalness_override: Some(AUTHORED.1),
                specular_strength: 2.5,
                roughness_source: decided,
                ..ImportedMaterial::default()
            };
            assert_ne!(spawned(&source(None)), authored, "the normal-alpha pass is idle");
            for decided in [PbrSource::Constant(authored), PbrSource::Map] {
                assert_eq!(spawned(&source(Some(decided))), authored, "{decided:?}");
            }
        }
    }

    /// A BGSM-authored material (`bgsm_pbr_scalars_authored = true`) is an
    /// explicit external-file signal, not a keyword classification — an
    /// overlay-path divergence must NOT trigger a keyword re-classification
    /// that would silently discard the authored BGSM scalars.
    ///
    /// Scope: a texture-only overlay. An MSWP material swap
    /// never reaches this boundary with the SOURCE sidecar's scalars —
    /// `resolve_mesh_paths_with_pre_merge` merges the swap target onto the
    /// pre-merge snapshot first, so `source` already carries the target's
    /// authored values (#4290).
    #[test]
    fn bgsm_authored_scalars_are_never_reclassified_by_an_overlay_swap() {
        let mut source = metal_wall_source();
        source.bgsm_pbr_scalars_authored = true;
        let paths = ResolvedPaths {
            textures: MaterialTextureSet {
                base_color: Some("textures/furniture/wood/plank01.dds".to_string()),
                ..MaterialTextureSet::default()
            },
            material_path: None,
            source_base_color: Some("textures/architecture/metal_wall01.dds".to_string()),
            texture_set_flags: 0,
        };
        let material = translate_material(&source, Some("Plank01"), paths, 0);
        assert_eq!(
            material.metalness, 0.9,
            "a BGSM-authored scalar must survive an overlay path swap unchanged"
        );
        assert_eq!(
            material.roughness, 0.55,
            "a BGSM-authored scalar must survive an overlay path swap unchanged"
        );
    }
}

#[cfg(test)]
mod unresolved_gloss_neutral_tests {
    use super::*;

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
}

/// M57 classification (PRD `hair-shading` §5.1, A1, #7775). One test per
/// signal and per rule that overrules one.
#[cfg(test)]
mod hair_class {
    use super::*;
    use byroredux_core::ecs::components::hair::{HairClass, HairSignal, HairWithheld};
    use byroredux_nif::import::{TextureSlotLayout, bs_lighting};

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
}
