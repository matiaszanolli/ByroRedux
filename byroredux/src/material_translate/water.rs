//! Water material translation — shared by mesh water (NIF) and placed water (CELL/WATR).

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