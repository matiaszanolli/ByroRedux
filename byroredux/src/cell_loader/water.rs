//! Cell-load water-plane spawn.
//!
//! Translates a cell's `XCLW` (water height) + `XCWT` (water-type
//! WATR FormID, Skyrim+) into a `WaterPlane` ECS entity backed by a
//! flat quad mesh and a derived [`WaterMaterial`].
//!
//! Coordinate convention matches the rest of the cell loader: the
//! engine renders in Y-up; Bethesda's Z-up `water_height` therefore
//! becomes the Y coordinate of the water plane.
//!
//! Scope (initial cut):
//!
//! - One `WaterPlane` per cell — interior cells get a centred quad
//!   sized to their reference bounds; exterior cells use the LAND 33×33
//!   height field to omit fully dry triangles and bound the matching
//!   `WaterVolume`, while neighboring wet tiles still share world-XZ UVs.
//! - `WaterKind` is resolved at the canonical WATR boundary. Authored
//!   linear flow (NAM0), flow-normal textures, and the cross-generation
//!   EDID compatibility tokens classify rivers/rapids; horizontal cell
//!   planes deliberately demote waterfall names to river water. Dedicated
//!   vertical waterfall meshes use geometry classification in the NIF path.
//! - TLAS exclusion: water planes are spawned with no `in_tlas`
//!   semantics because the renderer skips this entity in the regular
//!   draw path (`DrawCommand.is_water == true`), and the water
//!   pipeline doesn't read its own surface from TLAS.
//!
//! Returns the number of water-plane entities spawned (0 or 1 today).

use byroredux_core::ecs::components::water::{
    WaterBedField, WaterBedSample, WaterFlow, WaterKind, WaterMaterial, WaterPlane, WaterVolume,
};
use byroredux_core::ecs::components::ParticleEmitter;
use byroredux_core::ecs::components::RenderLayer;
use byroredux_core::ecs::{EntityId, GlobalTransform, MeshHandle, Transform, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm;
use byroredux_renderer::shader_constants::{WATER_BED_DEPTH_MAX, WATER_BED_VALID_ALPHA};
use byroredux_renderer::{SceneMeshUpload, Vertex, VulkanContext};
use std::collections::HashMap;

use crate::asset_provider::{resolve_linear_texture, TextureProvider};
use crate::components::{NormalMapHandle, WaterLodInfo, WaterNoiseMapHandles};
use crate::streaming::LodWaterPlane;
use byroredux_core::math::coord::{zup_to_yup_pos, EXTERIOR_CELL_UNITS};

/// Default interior water-plane half-extent in Bethesda units when
/// the cell loader has not yet computed the cell's reference bounds.
///
/// Was 1024 before the first live-engine smoke test surfaced the
/// "everything underwater" failure mode: a 1024-unit plane centred
/// at world origin covered every camera-reachable position in a
/// typical interior, and any cell with a non-zero XCLW height
/// (sewer, flooded ruin, pool) flagged the camera as submerged
/// even when standing on dry floor. 256 wu is the typical
/// Bethesda interior-pool diameter — tighter than the worst case,
/// but the right side of the trade-off until WorldBound
/// aggregation lands.
const DEFAULT_INTERIOR_HALF_EXTENT: f32 = 256.0;

/// Default interior water-volume depth below the surface, in
/// Bethesda units. Most interior pools / baths / sewer channels are
/// well under 200 wu deep; the pre-fix value (4096) was a copy of
/// the exterior open-ocean default and was the second contributor
/// to the spurious-submerged regression — the volume column reached
/// far enough down to engulf any camera that happened to share the
/// interior plane's XZ extent.
const DEFAULT_INTERIOR_VOLUME_DEPTH: f32 = 200.0;

/// How far below its surface a cell's water volume reaches (#6135): a tight
/// pool-sized column for an interior, the full cell width for an exterior so
/// deep ocean cells stay detectable. The caller says which it is; the plane's
/// half-extent cannot, because a large interior's placement clamps up to
/// 2048 wu, the same as an exterior cell's.
fn water_volume_depth(interior: bool) -> f32 {
    if interior {
        DEFAULT_INTERIOR_VOLUME_DEPTH
    } else {
        EXTERIOR_CELL_UNITS
    }
}

/// Full-detail water needs enough vertices for the authored vertex waves to
/// affect the silhouette. A four-vertex quad turns the whole 256–4096 wu
/// surface into one broad saddle, so the displacement is effectively absent
/// at the shoreline. Sixteen cells per side puts a vertex every 256 world
/// units across a 4096-unit exterior cell, avoiding the visible 512-unit
/// wave facets of the former 8×8 grid while keeping the mesh bounded; the
/// fragment normal path still supplies the fine ripples.
const FULL_DETAIL_WATER_GRID_SEGMENTS: usize = 16;

/// Whether a cell's authored `XCLW` height is a real interior water surface.
///
/// #3548 — an `XCLW` of exactly `0.0` is Skyrim+/FO4's inert Creation-Kit
/// default, not a water plane. Interior `XCLW` census over the five shipped
/// masters, counting every interior cell that authors the sub-record:
///
/// | Game | authored | `== 0.0` | `!= 0.0` |
/// |---|---:|---:|---:|
/// | Skyrim | 240 | **240** | 0 |
/// | FO4 | 324 | **324** | 0 |
/// | FNV | 39 | 0 | **39** |
/// | FO3 | 1 | 0 | **1** |
/// | Oblivion | 118 | 0 | **118** |
///
/// The split is total and falls on the engine generation, so this is one
/// data-derived rule rather than a per-game branch: on the titles that author
/// `0.0` it is *always* inert, and on the titles that author real interior
/// water `0.0` never occurs — so nothing real is lost.
///
/// Without this gate every such cell got a plane at renderer `y = 0`, above an
/// interior floor that sits below it: 240 of Skyrim's 590 interiors (40.7%)
/// and 324 of FO4's 1,195 (27.1%) rendered underwater. `WhiterunDragonsreach`
/// logged `submersion: ENTER underwater — depth=253.1` inside its own throne
/// hall.
///
/// Deliberately scoped to the interior route. The exterior path has its own
/// `water_height_is_explicit` sentinel handling, and an exterior cell at sea
/// level can legitimately sit at `0.0`.
///
/// #7843 — the rule is for an *authored* `0.0`. Oblivion omits `XCLW` when
/// the surface sits at `0.0` and sets only the DATA Has Water bit; the parse
/// gives such a cell `Some(0.0)` that is not explicit (20 flooded interiors of
/// `Oblivion.esm`), and that one is a surface.
pub(super) fn interior_water_height(height: Option<f32>, authored: bool) -> Option<f32> {
    height.filter(|h| *h != 0.0 || !authored)
}

/// Derive a conservative horizontal placement for an interior water plane
/// from the cell's authored REFR positions. Interior references are stored in
/// Bethesda Z-up coordinates; the renderer's horizontal axes are X/Z after
/// the shared coordinate conversion, so source Y becomes renderer -Z.
///
/// The cell format does not provide a shoreline polygon. This is therefore a
/// bounded coverage estimate rather than a claim that every interior room is
/// water-filled: it fixes the much worse historical `(0, 0)` placement while
/// retaining the legacy 256-unit minimum for sparse pool cells and capping
/// pathological marker spread at one room-scale extent.
pub(super) fn interior_water_placement<I>(positions: I) -> ((f32, f32), f32)
where
    I: IntoIterator<Item = [f32; 3]>,
{
    const MIN_HALF_EXTENT: f32 = DEFAULT_INTERIOR_HALF_EXTENT;
    const MAX_HALF_EXTENT: f32 = 2048.0;
    const EDGE_MARGIN: f32 = 32.0;

    let mut min_x = f32::INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for p in positions {
        if !p.iter().all(|v| v.is_finite()) {
            continue;
        }
        let converted = zup_to_yup_pos(p);
        min_x = min_x.min(converted[0]);
        min_z = min_z.min(converted[2]);
        max_x = max_x.max(converted[0]);
        max_z = max_z.max(converted[2]);
    }

    if !min_x.is_finite() {
        return ((0.0, 0.0), MIN_HALF_EXTENT);
    }

    let center = ((min_x + max_x) * 0.5, (min_z + max_z) * 0.5);
    let span = (max_x - min_x).max(max_z - min_z);
    let half_extent = ((span * 0.5) + EDGE_MARGIN).clamp(MIN_HALF_EXTENT, MAX_HALF_EXTENT);
    (center, half_extent)
}

/// LAND is 32 segments (33 vertices) per exterior cell side.
const LAND_BED_SEGMENTS: usize = 32;
/// How close to the plane's `±1` edge a normalized vertex counts as on it. Only the tests ask: the
/// bake's border rule is `WaterBedField::sample_baked`'s (#6420).
#[cfg(test)]
const BORDER_EPSILON: f32 = 1.0e-4;

/// The bed under a water plane, sampled from the cell's LAND heightfield.
///
/// `origin_xz` is the renderer X/Z of the field's minimum corner and
/// `half_extent` the plane's half width, so a plane spawned at `position` with
/// `half_extent` passes `[position.x - half_extent, position.z - half_extent]`.
/// LAND rows run south-first and the renderer's Z is `-world_y`, so LAND row 0
/// is the field's *last* row (largest Z); the same orientation
/// `build_full_detail_water_grid` samples the wet mask with.
///
/// The one place the bed is derived: the mesh bake (`bed_vertex_color`) and the
/// physics component read the same field, so the visible swell and the
/// buoyancy crest agree about how deep the water is.
pub(crate) fn bed_field_from_land(
    land: &esm::cell::LandscapeData,
    water_height_zup: f32,
    origin_xz: [f32; 2],
    half_extent: f32,
) -> Option<WaterBedField> {
    let side = LAND_BED_SEGMENTS + 1;
    if land.heights.len() < side * side || !(half_extent.is_finite() && half_extent > 0.0) {
        return None;
    }
    let mut depth = Vec::with_capacity(side * side);
    for row in 0..side {
        let land_row = LAND_BED_SEGMENTS - row;
        for col in 0..side {
            // Signed: negative where the bed is above the surface, so the
            // field interpolates across the waterline correctly.
            depth.push(water_height_zup - land.heights[land_row * side + col]);
        }
    }
    WaterBedField::new(
        origin_xz,
        2.0 * half_extent / LAND_BED_SEGMENTS as f32,
        side,
        depth,
    )
}

/// A water vertex's colour: the bed baked for `water.vert` / `water.frag`
/// (`r` = depth / `WATER_BED_DEPTH_MAX`, `gb` = the shoreward direction mapped
/// to 0..1, `a` = `WATER_BED_VALID_ALPHA`), or the opaque white of a vertex
/// that carries none (interior water, no LAND under it).
pub(crate) fn bed_vertex_color(sample: Option<WaterBedSample>) -> [f32; 4] {
    match sample {
        Some(sample) => [
            (sample.depth / WATER_BED_DEPTH_MAX).clamp(0.0, 1.0),
            sample.uphill[0] * 0.5 + 0.5,
            sample.uphill[1] * 0.5 + 0.5,
            WATER_BED_VALID_ALPHA,
        ],
        None => [1.0, 1.0, 1.0, 1.0],
    }
}

fn build_full_detail_water_grid(
    half_extent: f32,
    terrain: Option<&esm::cell::LandscapeData>,
    water_height_zup: f32,
) -> (Vec<Vertex>, Vec<u32>) {
    // Over LAND the mesh follows LAND's own lattice (128 units): the waterline
    // is clipped against the same heights the terrain mesh is built from, and
    // at the old 256-unit grid it cut across every sand ridge and rock between
    // two samples as one straight edge (visible as a stepped, ruled shoreline
    // against an island). Without LAND (interiors) the coarse grid is enough.
    let segments = if terrain.is_some() {
        LAND_BED_SEGMENTS
    } else {
        FULL_DETAIL_WATER_GRID_SEGMENTS
    };
    let side = segments + 1;
    // The bed in the plane's own normalized coordinates (the mesh is a unit
    // square scaled by `half_extent`), baked into each vertex's colour.
    let bed = terrain.and_then(|land| bed_field_from_land(land, water_height_zup, [-1.0, -1.0], 1.0));
    let vertex = |x: f32, z: f32| Vertex {
        position: [x, 0.0, z],
        // A vertex on the plane's edge is shared with the neighbouring cell's
        // mesh, and each cell derives its shoreward direction from its own side
        // of the edge, so the two disagree. The swell turns toward that
        // direction, which would displace the shared vertex differently on each
        // side and open a hairline crack along the cell border. The depth is the
        // same on both sides (LAND edges match); only the direction is dropped
        // there, by `WaterBedField::sample_baked` - the rule the CPU crest and
        // current samplers read too (#6420).
        color: bed_vertex_color(bed.as_ref().and_then(|field| field.sample_baked(x, z))),
        normal: [0.0, 1.0, 0.0],
        // UVs are world-distance based so adjacent cells keep the same
        // normal-map derivative and wave phase.
        uv: [x * half_extent, z * half_extent],
        bone_indices: [0, 0, 0, 0],
        bone_weights: [0.0, 0.0, 0.0, 0.0],
        splat_weights_0: [0, 0, 0, 0],
        splat_weights_1: [0, 0, 0, 0],
        tangent: [1.0, 0.0, 0.0, -1.0],
    };

    // Keep the regular shared grid for interiors and for callers without a
    // valid LAND height field. Exterior shoreline cells use the clipped path
    // below, where each surviving polygon gets its own vertices.
    let mut vertices = if terrain.is_none() {
        let mut grid = Vec::with_capacity(side * side);
        for row in 0..=segments {
            let z = row as f32 / segments as f32 * 2.0 - 1.0;
            for col in 0..=segments {
                let x = col as f32 / segments as f32 * 2.0 - 1.0;
                grid.push(vertex(x, z));
            }
        }
        grid
    } else {
        Vec::with_capacity(segments * segments * 4)
    };
    let mut indices = Vec::with_capacity(segments * segments * 6);
    for row in 0..segments {
        for col in 0..segments {
            let Some(land) = terrain else {
                let top_left = (row * side + col) as u32;
                let top_right = top_left + 1;
                let bottom_left = top_left + side as u32;
                let bottom_right = bottom_left + 1;
                indices.extend_from_slice(&[
                    top_left,
                    bottom_left,
                    top_right,
                    top_right,
                    bottom_left,
                    bottom_right,
                ]);
                continue;
            };

            const LAND_SEGMENTS: usize = 32;
            // Grid row `r` runs from normalized z = -1 (north) to +1 (south);
            // LAND rows run south to north (`terrain.rs` places row 0 at
            // Z-up `origin_y`, the cell's +z edge after `zup_to_yup_pos`).
            // Reading row `r` directly mirrored the wet mask north↔south.
            let sample = |r: usize, c: usize| {
                land.heights.get(
                    ((segments - r) * LAND_SEGMENTS / segments) * (LAND_SEGMENTS + 1)
                        + c * LAND_SEGMENTS / segments,
                )
            };
            let x0 = col as f32 / segments as f32 * 2.0 - 1.0;
            let x1 = (col + 1) as f32 / segments as f32 * 2.0 - 1.0;
            let z0 = row as f32 / segments as f32 * 2.0 - 1.0;
            let z1 = (row + 1) as f32 / segments as f32 * 2.0 - 1.0;
            // Polygon order matches the original +Y winding: top-left,
            // bottom-left, bottom-right, top-right.
            let corners = [
                ([x0, z0], sample(row, col)),
                ([x0, z1], sample(row + 1, col)),
                ([x1, z1], sample(row + 1, col + 1)),
                ([x1, z0], sample(row, col + 1)),
            ];
            let Some(heights) = corners
                .iter()
                .map(|(_, height)| height.copied())
                .collect::<Option<Vec<f32>>>()
            else {
                // A malformed/incomplete LAND payload should not erase a
                // water surface. Fall back to the conservative full quad.
                let base = vertices.len() as u32;
                for (point, _) in corners {
                    vertices.push(vertex(point[0], point[1]));
                }
                indices.extend_from_slice(&[
                    base,
                    base + 1,
                    base + 3,
                    base + 1,
                    base + 2,
                    base + 3,
                ]);
                continue;
            };
            let mut polygon = Vec::with_capacity(6);
            for edge in 0..4 {
                let next = (edge + 1) % 4;
                let a = corners[edge].0;
                let b = corners[next].0;
                let ha = heights[edge];
                let hb = heights[next];
                let a_wet = ha <= water_height_zup;
                let b_wet = hb <= water_height_zup;
                if a_wet {
                    polygon.push(a);
                }
                if a_wet != b_wet {
                    let denom = hb - ha;
                    let t = if denom.abs() > f32::EPSILON {
                        ((water_height_zup - ha) / denom).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    polygon.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                }
            }
            if polygon.len() < 3 {
                continue;
            }
            let base = vertices.len() as u32;
            for point in polygon.iter().copied() {
                vertices.push(vertex(point[0], point[1]));
            }
            for i in 1..polygon.len() - 1 {
                indices.extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
            }
        }
    }
    (vertices, indices)
}

/// Return connected normalized X/Z footprints of LAND cells intersecting XCLW.
/// The components feed gameplay `WaterVolume`s as well as the render mask,
/// preventing an inherited worldspace sea level from making dry terrain
/// between disconnected ponds buoyant. `None` means no below-surface cells.
fn terrain_water_components(
    land: &esm::cell::LandscapeData,
    water_height_zup: f32,
) -> Option<Vec<(f32, f32, f32, f32)>> {
    const WATER_SEGMENTS: usize = FULL_DETAIL_WATER_GRID_SEGMENTS;
    const LAND_SEGMENTS: usize = 32;
    // Same south-first LAND row order as `build_full_detail_water_grid`:
    // mask row `r` (north → south) reads LAND row `WATER_SEGMENTS - r`.
    let sample = |r: usize, c: usize| {
        land.heights
            .get(
                ((WATER_SEGMENTS - r) * LAND_SEGMENTS / WATER_SEGMENTS) * (LAND_SEGMENTS + 1)
                    + c * LAND_SEGMENTS / WATER_SEGMENTS,
            )
            .copied()
    };
    let mut wet = vec![false; WATER_SEGMENTS * WATER_SEGMENTS];
    for row in 0..WATER_SEGMENTS {
        for col in 0..WATER_SEGMENTS {
            wet[row * WATER_SEGMENTS + col] = [
                sample(row, col),
                sample(row, col + 1),
                sample(row + 1, col),
                sample(row + 1, col + 1),
            ]
            .into_iter()
            .flatten()
            .any(|height| height <= water_height_zup);
        }
    }
    if !wet.iter().any(|is_wet| *is_wet) {
        return None;
    }

    let mut components = Vec::new();
    for seed in 0..wet.len() {
        if !wet[seed] {
            continue;
        }
        wet[seed] = false;
        let mut stack = vec![seed];
        let mut min_col = seed % WATER_SEGMENTS;
        let mut max_col = min_col;
        let mut min_row = seed / WATER_SEGMENTS;
        let mut max_row = min_row;
        while let Some(index) = stack.pop() {
            let row = index / WATER_SEGMENTS;
            let col = index % WATER_SEGMENTS;
            min_col = min_col.min(col);
            max_col = max_col.max(col);
            min_row = min_row.min(row);
            max_row = max_row.max(row);
            for (next_row, next_col) in [
                (row.wrapping_sub(1), col),
                (row + 1, col),
                (row, col.wrapping_sub(1)),
                (row, col + 1),
            ] {
                if next_row >= WATER_SEGMENTS || next_col >= WATER_SEGMENTS {
                    continue;
                }
                let next = next_row * WATER_SEGMENTS + next_col;
                if wet[next] {
                    wet[next] = false;
                    stack.push(next);
                }
            }
        }
        components.push((
            min_col as f32 / WATER_SEGMENTS as f32 * 2.0 - 1.0,
            (max_col + 1) as f32 / WATER_SEGMENTS as f32 * 2.0 - 1.0,
            min_row as f32 / WATER_SEGMENTS as f32 * 2.0 - 1.0,
            (max_row + 1) as f32 / WATER_SEGMENTS as f32 * 2.0 - 1.0,
        ));
    }
    Some(components)
}

/// Spawn one water-plane entity for the given cell.
///
/// `xclw_height` is the cell's parsed `water_height` in Bethesda
/// Z-up. `xcwt_form` is the optional `water_type_form` FormID into
/// the parsed `WATR` records table. `cell_origin_world_xz` is the
/// already-converted Y-up origin of the cell (X, Z components) —
/// for interior cells, this is `(0, 0)`; for exterior cells, the
/// renderer's grid translation.
///
/// Returns `Some(1)` on a successful spawn, `None` when mesh upload
/// fails (matches the terrain helper's signature).
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_water_plane(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    waters: &HashMap<u32, esm::records::misc::WatrRecord>,
    xclw_height: f32,
    xcwt_form: Option<u32>,
    cell_origin_world_xz: (f32, f32),
    half_extent: f32,
    interior: bool,
    terrain: Option<&esm::cell::LandscapeData>,
    game: esm::reader::GameKind,
) -> Option<usize> {
    // ── Resolve WATR → engine WaterMaterial (EXAL boundary) ──
    // The plane's current comes from its WATR (`NAM0`). CELL-level `XWCU`
    // is deliberately not a current source: its shipped entries carry no
    // velocity (see the plugin's `xwcu_linear_velocity`).
    let (mut material, kind, flow, normal_texture_path, noise_texture_paths) =
        crate::env_translate::resolve_water_material(waters, xcwt_form, game);

    ctx.allocator.as_ref()?;

    // ── Build the tessellated full-detail water mesh ──
    // The entity's Transform places the grid at `xclw_height` and scales it
    // by `half_extent`; tessellation lets the vertex shader's two authored
    // waves produce real near-field silhouette motion instead of only moving
    // the four corners of a cell plane.
    let (vertices, indices) = build_full_detail_water_grid(half_extent, terrain, xclw_height);
    if indices.is_empty() {
        // A cell can inherit a worldspace water height while its LAND tile is
        // entirely above that level. Keep the caller's successful-load path,
        // but do not create a render or physics surface on dry terrain.
        log::debug!("Water plane suppressed: LAND tile is entirely above water");
        return Some(0);
    }

    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
    let mesh_handle = match ctx.mesh_registry.upload_scene_mesh(
        upload_ctx, &vertices, &indices,
        // Water meshes do NOT need BLAS — they're skipped from TLAS
        // (water-on-water self-hits are avoided by the CP2077-style
        // terminate-on-hit policy on water rays).
        false, None,
    ) {
        Ok(h) => h,
        Err(e) => {
            log::warn!("Water plane mesh upload failed: {e}");
            return None;
        }
    };
    ctx.mesh_registry.note_mesh_provenance(
        mesh_handle,
        byroredux_renderer::MeshUploadSource::Water,
        false,
        None,
    );

    // #3733 (NIFAL-2026-08-30-D1-02) — clone before the texture-resolve
    // `if let` below consumes `normal_texture_path` by value. This is the
    // one texture path this spawner has bound, so it's what
    // `translate_texture_only_material` gets — same boundary helper
    // `terrain.rs`/`terrain_lod.rs`/`object_lod.rs`/`terrain_lod_btr.rs`
    // already use for populations with no source material record.
    let canonical_material_texture_path = normal_texture_path.clone();

    let (resolved_normal_idx, resolved_noise) = resolve_water_textures(
        ctx,
        tex_provider,
        &mut material,
        normal_texture_path.as_deref(),
        &noise_texture_paths,
    );

    // ── Spawn the entity ──
    let position = Vec3::new(
        cell_origin_world_xz.0,
        xclw_height,
        // Bethesda Z-up → Y-up: world_y → −Z. `cell_origin_world_xz.1`
        // is already pre-converted by the caller, so we use it as-is
        // (callers from interior path pass `(0, 0)`; exterior callers
        // pass `(grid_x * 4096, grid_y * 4096 * -1)` already swizzled).
        cell_origin_world_xz.1,
    );
    let scale = half_extent;

    let entity = world.spawn();
    world.insert(entity, Transform::new(position, Quat::IDENTITY, scale));
    world.insert(
        entity,
        GlobalTransform::new(position, Quat::IDENTITY, scale),
    );
    world.insert(entity, MeshHandle(mesh_handle));
    // #3733 (NIFAL-2026-08-30-D1-02) — every drawn surface's canonical
    // material is produced at one boundary (#2444); this water plane's
    // `MeshHandle` reaches `collect_static_mesh_draws` like any other
    // static, so without a `Material` component it fell into the render
    // path's no-`Material` arm and shaded against hardcoded literals
    // (roughness 0.5, metalness 0.0, …) on the RT/secondary path — the
    // primary water pass ignores this (`water.frag` derives its optics
    // from `WaterMaterial`, never `mat.roughness`/`mat.metalness`).
    world.insert(
        entity,
        crate::material_translate::translate_texture_only_material(canonical_material_texture_path),
    );
    let damage_per_second = watr_damage_per_second(waters, xcwt_form);
    world.insert(
        entity,
        WaterPlane {
            kind,
            material,
            damage_per_second,
        },
    );
    // Keep a dormant, textureless spray emitter resident on the plane. The
    // water interaction system only raises its rate while the active camera
    // is near the surface, so this produces localized ripples without
    // structural ECS mutation during the frame.
    world.insert(entity, ParticleEmitter::water_splash());
    // #1338 — pair the normal-map `resolve_texture` refcount bump above
    // with a handle component the cell-unload victim walk can reach.
    // The water plane is drawn by the water pipeline from
    // `WaterPlane.material.normal_map_index` (its static `DrawCommand`
    // is skipped via the `is_water` flag in `reemit_water_planes`), so
    // this handle is consumed only by `unload_cell`'s `NormalMapHandle`
    // sweep — without it the texture refcount + bindless slot leak on
    // every cell unload. Gated on `!= 0` to mirror the acquire gate
    // (the procedural-fallback path leaves `resolved_normal_idx == 0`).
    if resolved_normal_idx != 0 {
        world.insert(entity, NormalMapHandle(resolved_normal_idx));
    }
    if resolved_noise.iter().any(|&idx| idx != 0) {
        world.insert(entity, WaterNoiseMapHandles(resolved_noise));
    }
    if let Some(flow) = flow {
        world.insert(entity, flow);
    }
    // The bed under the plane, for physics: the same field the mesh vertices
    // were baked from, in world coordinates.
    let bed_field = terrain.and_then(|land| {
        bed_field_from_land(
            land,
            xclw_height,
            [position.x - half_extent, position.z - half_extent],
            half_extent,
        )
    });
    if let Some(field) = &bed_field {
        world.insert(entity, field.clone());
    }
    // Volume extends from the surface down to a per-mode floor (#6135: the
    // caller's `interior` flag decides it, not the plane's size).
    let volume_depth = water_volume_depth(interior);
    let volume_floor_y = xclw_height - volume_depth;
    let water_components = terrain
        .and_then(|land| terrain_water_components(land, xclw_height))
        .unwrap_or_else(|| vec![(-1.0, 1.0, -1.0, 1.0)]);
    let (coverage_min_x, coverage_max_x, coverage_min_z, coverage_max_z) = water_components[0];
    world.insert(
        entity,
        WaterVolume {
            min: [
                position.x + coverage_min_x * half_extent,
                volume_floor_y,
                position.z + coverage_min_z * half_extent,
            ],
            max: [
                position.x + coverage_max_x * half_extent,
                xclw_height,
                position.z + coverage_max_z * half_extent,
            ],
        },
    );
    // A single render mesh can contain several disconnected ponds, but one
    // AABB cannot represent their dry gap. Keep the primary plane as the
    // first component and attach the remaining components to volume-only
    // entities. They carry the same material/flow for physics and gameplay,
    // but no MeshHandle, so the water renderer naturally skips them.
    for &(min_x, max_x, min_z, max_z) in water_components.iter().skip(1) {
        let component_entity = world.spawn();
        world.insert(
            component_entity,
            WaterPlane {
                kind,
                material,
                damage_per_second,
            },
        );
        if let Some(flow) = flow {
            world.insert(component_entity, flow);
        }
        if let Some(field) = &bed_field {
            world.insert(component_entity, field.clone());
        }
        world.insert(
            component_entity,
            WaterVolume {
                min: [
                    position.x + min_x * half_extent,
                    volume_floor_y,
                    position.z + min_z * half_extent,
                ],
                max: [
                    position.x + max_x * half_extent,
                    xclw_height,
                    position.z + max_z * half_extent,
                ],
            },
        );
    }

    // RenderLayer::Decal here is purely a draw-order placement — it
    // sorts water late, after opaque architectural geometry (lake floor
    // mesh, river bed). It is NOT a depth-bias guard: the water pipeline
    // sets `depth_bias_enable(false)` and never binds DEPTH_BIAS dynamic
    // state (see `crates/renderer/src/vulkan/water.rs::build_pipeline`),
    // so no bias is actually applied here (#1998). Water also doesn't
    // write depth, which is what actually keeps it from z-fighting the
    // bed mesh; if real shoreline z-fighting is ever observed, add
    // genuine DEPTH_BIAS dynamic state + `cmd_set_depth_bias` instead of
    // relying on RenderLayer::Decal.
    world.insert(entity, byroredux_core::ecs::components::RenderLayer::Decal);

    log::debug!(
        "Water plane spawned: pos={:?}, half_extent={}, kind={:?}, normalIdx={}",
        position,
        half_extent,
        kind,
        material.normal_map_index
    );

    Some(1)
}

/// Resolve a WATR record's normal and noise texture paths into bindless
/// handles on `material`. Both are vector data, so they upload linear — an
/// sRGB decode tilts every flat texel by roughly 20°. Each non-zero handle holds a registry refcount the
/// caller must pair with [`NormalMapHandle`] / [`WaterNoiseMapHandles`] so
/// `unload_cell` releases it.
///
/// An absent normal path leaves `normal_map_index` at `u32::MAX`, the
/// shader's procedural-normal sentinel, rather than resolving to the
/// registry's diagnostic placeholder (handle 0). Missing noise layers reuse
/// the normal map.
fn resolve_water_textures(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    material: &mut WaterMaterial,
    normal_path: Option<&str>,
    noise_paths: &[Option<String>; 3],
) -> (u32, [u32; 3]) {
    let resolved_normal = normal_path
        .map(|path| resolve_linear_texture(ctx, tex_provider, Some(path)))
        .unwrap_or(0);
    let mut resolved_noise = [0u32; 3];
    for (slot, path) in resolved_noise.iter_mut().zip(noise_paths) {
        if let Some(path) = path {
            *slot = resolve_linear_texture(ctx, tex_provider, Some(path.as_str()));
        }
    }
    if resolved_normal != 0 {
        material.normal_map_index = resolved_normal;
    }
    material.noise_map_indices = resolved_noise.map(|idx| {
        if idx != 0 {
            idx
        } else {
            material.normal_map_index
        }
    });
    (resolved_normal, resolved_noise)
}

/// Damage per second a WATR record deals, from its hazard flag + legacy
/// damage word. `0.0` when the record is absent or not a hazard.
fn watr_damage_per_second(
    waters: &HashMap<u32, esm::records::misc::WatrRecord>,
    form: Option<u32>,
) -> f32 {
    form.and_then(|form| waters.get(&form))
        .filter(|record| {
            record
                .water_flags
                .or(record.legacy_flags)
                .is_some_and(|flags| flags & 0x01 != 0)
        })
        .and_then(|record| record.legacy_damage)
        .map(f32::from)
        .unwrap_or(0.0)
}

/// Merge a placed water activator's WATR translation onto the mesh water its
/// NIF produced. Pure so the precedence is testable without a device.
///
/// - Optics, colours, noise and tiling come from the WATR — Skyrim's
///   `BSWaterShaderProperty` meshes carry no water parameters of their own.
///   The NIF's authored reflection/refraction gates still apply.
/// - A vertical sheet the NIF path classified as `Waterfall` keeps that kind
///   and its downward flow; every other piece takes the WATR's kind —
///   promoted Calm → River/Rapids when the REFR carries an authored `XWCU`
///   current, mirroring the WATR arm's own flow-promotion rule (#5183).
/// - The REFR's own `XWCU` velocity (entry 0, Gamebyro Z-up) wins over the
///   WATR current — and #4911: when it wins, the pattern scroll term is
///   recomposed from it, so ripples, foam and the physics current agree.
///   The old "in vanilla the two are equal" claim was false: 2 of Skyrim's
///   128 XWCU REFRs run up to ~79° off their WATR.
#[allow(clippy::too_many_arguments)] // One input per distinct authored source (plane, flow, WATR record, material, bounds); see #4911.
fn merge_placed_water(
    mesh: &WaterPlane,
    mesh_flow: Option<WaterFlow>,
    watr_record: &esm::records::misc::WatrRecord,
    watr_material: WaterMaterial,
    watr_kind: WaterKind,
    watr_flow: Option<WaterFlow>,
    damage_per_second: f32,
    refr_velocity: Option<[f32; 3]>,
    game: esm::reader::GameKind,
) -> (WaterPlane, Option<WaterFlow>) {
    let mut material = watr_material;
    material.shader_flags = mesh.material.shader_flags;
    crate::material_translate::apply_water_shader_flag_gates(&mut material);
    if mesh.kind == WaterKind::Waterfall {
        material.foam_strength = WaterKind::Waterfall.canonical_foam_strength();
        let plane = WaterPlane {
            kind: WaterKind::Waterfall,
            material,
            damage_per_second,
        };
        return (plane, mesh_flow);
    }
    let reference_flow = refr_velocity.and_then(|[x, y, _z]| {
        let speed = x.hypot(y);
        (speed.is_finite() && speed > 1.0e-5).then(|| WaterFlow::new([x, 0.0, -y], speed))
    });
    // #4911 — an XWCU winner recomposes the flow scrolls from itself. For
    // the agreeing majority (within 3.8° of their WATR) the result is the
    // composition the WATR arm already produced; for the divergent few the
    // pattern stops running across the current.
    // #5183 — the kind follows the flow the same way the WATR arm promotes
    // an authored NAM0 current (`classify_water_kind_and_flow`): Calm →
    // Rapids at `SPEED_RAPIDS`, else River; only a Calm kind promotes (Lava
    // keeps, mirroring the WATR arm's lava-wins rule). Pre-fix the merge arm
    // returned the XWCU current onto a Calm plane with its authored scrolls
    // — a `WaterFlow` on a water whose kind says "no directed current",
    // against the component's own invariant, so floating bodies drifted
    // while the surface pattern sat still (8 FO4 REFRs, census on the issue).
    let kind = match (&reference_flow, watr_kind) {
        (Some(reference), WaterKind::Calm) => {
            if reference.speed >= WaterFlow::SPEED_RAPIDS {
                WaterKind::Rapids
            } else {
                WaterKind::River
            }
        }
        _ => watr_kind,
    };
    if kind != watr_kind {
        material.foam_strength = kind.canonical_foam_strength();
    }
    if let Some(reference) = reference_flow
        && kind.has_directional_flow() {
            crate::env_translate::compose_flow_scrolls(
                &mut material,
                watr_record,
                game,
                [reference.direction[0], reference.direction[2]],
                reference.speed,
            );
        }
    let plane = WaterPlane {
        kind,
        material,
        damage_per_second,
    };
    (plane, reference_flow.or(watr_flow))
}

/// Give the mesh water spawned under `placement_root` the WATR named by its
/// base activator's `WNAM`. Vanilla Skyrim builds its sloped rivers and
/// streams from these (`Water1024RiverFlowNE`, `TundraStreamStraight01WaterA`
/// → `CreekWaterFlow`); without this they rendered and behaved as generic
/// NIF water with no colour, current, or noise of their own.
///
/// Returns the number of water entities updated.
#[allow(clippy::too_many_arguments)] // World + GPU context + per-game tables and the placement's own identity — all independent.
pub(super) fn apply_placed_water_type(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    waters: &HashMap<u32, esm::records::misc::WatrRecord>,
    placement_root: EntityId,
    water_form: u32,
    refr_velocity: Option<[f32; 3]>,
    game: esm::reader::GameKind,
) -> usize {
    if !waters.contains_key(&water_form) {
        log::debug!("placed water type {water_form:08X} is not a WATR record; mesh water kept");
        return 0;
    }
    let targets: Vec<(EntityId, WaterPlane, Option<WaterFlow>)> = {
        // #4572 / #5713 — the shared cycle-safe collector carries the
        // visited set + traversal budget; a corrupt save that links a
        // cycle (validate_hierarchy checks Parent/Children agreement,
        // not acyclicity) cannot loop this walk. Collected before the water
        // guards, as it takes `Children` itself (#5954).
        let subtree = byroredux_core::ecs::collect_subtree(world, placement_root);
        let Some(planes) = world.query::<WaterPlane>() else {
            return 0;
        };
        let flows = world.query::<WaterFlow>();
        subtree
            .into_iter()
            .filter_map(|entity| {
                let plane = planes.get(entity)?;
                let flow = flows.as_ref().and_then(|q| q.get(entity)).copied();
                Some((entity, *plane, flow))
            })
            .collect::<Vec<_>>()
    };
    if targets.is_empty() {
        return 0;
    }

    let (watr_material, watr_kind, watr_flow, normal_path, noise_paths) =
        crate::env_translate::resolve_water_material(waters, Some(water_form), game);
    let damage_per_second = watr_damage_per_second(waters, Some(water_form));
    let watr_record = &waters[&water_form];
    for (entity, mesh, mesh_flow) in &targets {
        let (mut plane, flow) = merge_placed_water(
            mesh,
            *mesh_flow,
            watr_record,
            watr_material,
            watr_kind,
            watr_flow,
            damage_per_second,
            refr_velocity,
            game,
        );
        let (normal, noise) = resolve_water_textures(
            ctx,
            tex_provider,
            &mut plane.material,
            normal_path.as_deref(),
            &noise_paths,
        );
        world.insert(*entity, plane);
        if let Some(flow) = flow {
            world.insert(*entity, flow);
        }
        if normal != 0 {
            world.insert(*entity, NormalMapHandle(normal));
        }
        if noise.iter().any(|&idx| idx != 0) {
            world.insert(*entity, WaterNoiseMapHandles(noise));
        }
    }
    targets.len()
}

/// The per-cell inputs the distant-water builder needs — a projection of
/// `CellData`'s XCLW tri-state (`water_height` + `water_height_is_explicit`)
/// plus the cell's LAND minimum, so the builder is unit-testable without
/// constructing a full `CellData`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DistantWaterCell {
    pub grid: (i32, i32),
    pub water_height: Option<f32>,
    pub explicit: bool,
    /// Minimum LAND height (Z-up); `None` when the cell's landscape did not
    /// parse. A quad whose LAND minimum sits above its effective water is
    /// fully occluded and is skipped.
    pub land_min: Option<f32>,
}

/// Built distant-water geometry: world-space quads (one per distant wet
/// cell, at that cell's effective water height) plus the height histogram
/// `water.dump` reports.
pub(super) struct DistantWaterGeometry {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// `(height, quad count)` sorted by height — the distant mesh's height
    /// census, for the spawn log and `water.dump`.
    pub height_histogram: Vec<(f32, u32)>,
}

/// Build the distant (LOD) water mesh per cell at each cell's **effective**
/// water height (#5243): explicit XCLW → that height; authored dry sentinel →
/// skipped; absent → `default_height` (`None` → skipped).
///
/// `default_height` must be the SAME default the full-detail cell resolves
/// for an absent XCLW (`default_water_for_worldspace`'s `DNAM` / Oblivion
/// sea level, #5337) so an inherit cell's water does not step in height at
/// the streaming boundary.
///
/// The hole is the **resident set** (#5334), not a radius: a quad is emitted
/// for every wet cell within `reach` (Chebyshev from the player grid) that is
/// not `is_resident`. Streaming only ever requests cells out to `radius_load`
/// and unloads only beyond `radius_unload`, so the ring at `radius_load + 1`
/// is resident only as hysteresis — a radius hole left it with neither
/// full-detail nor distant water at worldspace entry and along the leading
/// edge of travel. This mirrors terrain LOD's set-based `cell_is_full_detail`.
/// Quads are skipped when the cell's LAND minimum sits above the effective
/// water (the terrain fully occludes the quad); cells whose landscape did not
/// parse keep their quad — conservative, and correct for LAND-less open ocean.
///
/// Pure over the inputs (no `VulkanContext`) so the tri-state, residency,
/// reach and LAND-mask logic is unit-testable.
pub(super) fn build_distant_water_mesh(
    cells: &[DistantWaterCell],
    default_height: Option<f32>,
    player_grid: (i32, i32),
    is_resident: impl Fn((i32, i32)) -> bool,
    reach: i32,
) -> DistantWaterGeometry {
    // UVs are relative to the player grid's corner, matching the old
    // annulus's float-precision profile (the shader's origin-offset rebase
    // handles the hashing side, #1502).
    let center_x_zup = player_grid.0 as f32 * EXTERIOR_CELL_UNITS;
    let center_y_zup = player_grid.1 as f32 * EXTERIOR_CELL_UNITS;
    let mut out = DistantWaterGeometry {
        vertices: Vec::new(),
        indices: Vec::new(),
        height_histogram: Vec::new(),
    };
    let mut heights: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
    for cell in cells {
        let distance =
            (cell.grid.0 - player_grid.0).abs().max((cell.grid.1 - player_grid.1).abs());
        if distance > reach || is_resident(cell.grid) {
            continue;
        }
        let effective = if cell.explicit {
            cell.water_height
        } else {
            default_height
        };
        let Some(height) = effective else {
            continue; // authored dry sentinel (or no default to inherit)
        };
        if cell.land_min.is_some_and(|min| min > height) {
            continue; // terrain fully occludes this quad
        }
        let x0 = cell.grid.0 as f32 * EXTERIOR_CELL_UNITS;
        let y0 = cell.grid.1 as f32 * EXTERIOR_CELL_UNITS;
        let x1 = x0 + EXTERIOR_CELL_UNITS;
        let y1 = y0 + EXTERIOR_CELL_UNITS;
        let base = out.vertices.len() as u32;
        for (world_x, world_y_zup) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            out.vertices.push(Vertex {
                position: zup_to_yup_pos([world_x, world_y_zup, height]),
                color: [1.0, 1.0, 1.0, 1.0],
                normal: [0.0, 1.0, 0.0],
                uv: [world_x - center_x_zup, world_y_zup - center_y_zup],
                bone_indices: [0, 0, 0, 0],
                bone_weights: [0.0, 0.0, 0.0, 0.0],
                splat_weights_0: [0, 0, 0, 0],
                splat_weights_1: [0, 0, 0, 0],
                // Non-degenerate placeholder — water.frag re-orthogonalises
                // against the world normal (matches `spawn_water_plane`).
                tangent: [1.0, 0.0, 0.0, -1.0],
            });
        }
        // Same tl/tr/bl/br two-triangle winding as `spawn_lod_block`.
        out.indices.extend_from_slice(&[base, base + 1, base + 2, base + 1, base + 3, base + 2]);
        *heights.entry(height.to_bits()).or_default() += 1;
    }
    let mut hist: Vec<(f32, u32)> = heights
        .into_iter()
        .map(|(bits, count)| (f32::from_bits(bits), count))
        .collect();
    // `total_cmp`, not the u32-key order it accumulated under: negative
    // floats' bit patterns sort after positives'.
    hist.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.height_histogram = hist;
    out
}

/// Resolve a worldspace's exterior cells into the builder's projection.
///
/// #7960 — `terrain()` inflates and decodes the stored LAND record on every
/// call (46 µs a cell on FNV), so reading every cell's lowest height serially
/// held the frame thread for 0.56 s on `WastelandNV` (16,396 cells). The cells
/// are independent, so the pool takes them: 26 ms for the same projection,
/// measured on that worldspace.
fn distant_water_cells(
    cells: &HashMap<(i32, i32), esm::cell::CellData>,
) -> Vec<DistantWaterCell> {
    use rayon::prelude::*;
    cells
        .par_iter()
        .map(|(grid, cell)| DistantWaterCell {
            grid: *grid,
            water_height: cell.water_height,
            explicit: cell.water_height_is_explicit,
            // Decoded here, once a worldspace (MRS-IDX-003), for its lowest height only.
            land_min: cell
                .terrain()
                .map(|land| land.heights.iter().copied().fold(f32::INFINITY, f32::min)),
        })
        .collect()
}

/// Cap the builder's height histogram into `WaterLodInfo`'s fixed array,
/// keeping the largest buckets when a worldspace exceeds eight distinct
/// heights — the dominant water never falls out of the dump.
fn lod_quad_heights(hist: &[(f32, u32)]) -> ([(f32, u32); 8], u8) {
    let mut slots = [(0.0f32, 0u32); 8];
    let mut take: Vec<_> = hist.to_vec();
    take.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.total_cmp(&b.0)));
    let kept = take.len().min(8);
    // Restore height order for a stable dump.
    take.truncate(kept);
    take.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (slot, entry) in slots.iter_mut().zip(take) {
        *slot = entry;
    }
    (slots, kept as u8)
}

/// Spawn the worldspace-wide distant LOD water mesh (#2449 / EXAL-01, per
/// cell since #5243) — one quad per distant cell at that cell's
/// **effective** water height (explicit XCLW → that height, absent → the
/// worldspace default, authored dry sentinel → skipped), built by
/// [`build_distant_water_mesh`]. The default and the appearance form come
/// from [`crate::env_translate::DistantWaterSource`] (#5335 / #5337): the
/// full-detail resolver's `DNAM`/`NAM2` — Oblivion included — with
/// `NAM3`/`NAM4` only where the LOD data is authored. The ring is every wet
/// cell that is not resident at full detail (#5334) out to the
/// distant-terrain LOD ring's total reach
/// (`super::terrain_lod::lod_ring_reach_cells`) for visual consistency.
/// Called once at worldspace entry; residency changes and grid crossings
/// rebuild the mesh through [`rebuild_lod_water_mesh`] — see
/// [`LodWaterPlane`]'s doc for why the hole follows the player by rebuild,
/// not by translation.
///
/// Uses the SAME safe upload path [`spawn_water_plane`] does
/// (`rt_enabled: false`, per-mesh buffer) — see [`LodWaterPlane`]'s doc for
/// why that matters.
///
/// Returns `None` when the worldspace has no LOD water, no distant cell in
/// the ring is wet, or the mesh upload fails.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_lod_water_plane(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    waters: &HashMap<u32, esm::records::misc::WatrRecord>,
    source: &crate::env_translate::DistantWaterSource,
    cells: &HashMap<(i32, i32), esm::cell::CellData>,
    player_grid: (i32, i32),
    is_resident: impl Fn((i32, i32)) -> bool,
    game: esm::reader::GameKind,
) -> Option<LodWaterPlane> {
    let lod_water_form = source.form;
    let lod_height = source.display_height;
    let (material, kind, flow, normal_texture_path, noise_texture_paths) =
        crate::env_translate::resolve_water_material(waters, lod_water_form, game);

    ctx.allocator.as_ref()?;

    // Track the terrain LOD ring's own reach, which since #2371 depends on
    // whether the game bakes a quadtree (Skyrim/FO4 reach their vanilla
    // `fBlockMaximumDistance`, the rest keep the synth ring). Reading it from
    // `terrain_lod` keeps the distant water from falling short of the terrain
    // it is supposed to meet.
    let reach = super::terrain_lod::lod_ring_reach_cells(game);
    // #5289 — projected once here and kept on the plane; every later
    // rebuild re-selects the ring from it.
    let projection: std::sync::Arc<[DistantWaterCell]> = distant_water_cells(cells).into();
    let geometry = build_distant_water_mesh(
        &projection,
        source.inherit_height,
        player_grid,
        is_resident,
        reach,
    );
    if geometry.indices.is_empty() {
        return None;
    }
    let DistantWaterGeometry {
        vertices,
        indices,
        height_histogram,
    } = geometry;

    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
    let mesh_handle = match ctx
        .mesh_registry
        .upload_scene_mesh(upload_ctx, &vertices, &indices, false, None)
    {
        Ok(h) => h,
        Err(e) => {
            log::warn!("LOD water plane mesh upload failed: {e}");
            return None;
        }
    };
    ctx.mesh_registry.note_mesh_provenance(
        mesh_handle,
        byroredux_renderer::MeshUploadSource::Water,
        false,
        None,
    );

    // #3733 (NIFAL-2026-08-30-D1-02) — clone before the `if let` below
    // consumes `normal_texture_path` by value; see `spawn_water_plane`'s
    // sibling comment for the full rationale.
    let canonical_material_texture_path = normal_texture_path.clone();
    let mut material = material;
    let (resolved_normal_idx, resolved_noise) = resolve_water_textures(
        ctx,
        tex_provider,
        &mut material,
        normal_texture_path.as_deref(),
        &noise_texture_paths,
    );

    let entity = world.spawn();
    world.insert(entity, Transform::IDENTITY);
    world.insert(entity, GlobalTransform::IDENTITY);
    world.insert(entity, MeshHandle(mesh_handle));
    // #3733 (NIFAL-2026-08-30-D1-02) — see `spawn_water_plane`'s sibling
    // comment; the LOD water frame has the same missing-`Material` shape.
    world.insert(
        entity,
        crate::material_translate::translate_texture_only_material(canonical_material_texture_path),
    );
    let damage_per_second = lod_water_form
        .and_then(|form| waters.get(&form))
        .filter(|record| {
            record
                .water_flags
                .or(record.legacy_flags)
                .is_some_and(|flags| flags & 0x01 != 0)
        })
        .and_then(|record| record.legacy_damage)
        .map(f32::from)
        .unwrap_or(0.0);
    world.insert(
        entity,
        WaterPlane {
            kind,
            material,
            damage_per_second,
        },
    );
    world.insert(
        entity,
        WaterLodInfo {
            height: lod_height,
            water_form: lod_water_form,
            quad_heights: lod_quad_heights(&height_histogram).0,
            quad_height_count: lod_quad_heights(&height_histogram).1,
        },
    );
    world.insert(entity, ParticleEmitter::water_splash());
    if resolved_normal_idx != 0 {
        world.insert(entity, NormalMapHandle(resolved_normal_idx));
    }
    if resolved_noise.iter().any(|&idx| idx != 0) {
        world.insert(entity, WaterNoiseMapHandles(resolved_noise));
    }
    if let Some(flow) = flow {
        world.insert(entity, flow);
    }
    // Distant water is render-only. It has no shoreline geometry, so a
    // matching AABB `WaterVolume` would falsely submerge actors/cameras on
    // dry land anywhere inside a covered cell (per-cell quads still cannot
    // be represented by the canonical AABB). Near, streamed cell planes
    // remain the authoritative source for swimming, buoyancy, currents, and
    // splash interaction.
    world.insert(entity, RenderLayer::Decal);

    let quads: u32 = height_histogram.iter().map(|(_, n)| n).sum();
    log::info!(
        "LOD water mesh spawned: {quads} quads, heights {} (worldspace default \
         {:?}, display {lod_height}), reach={reach} cells @ grid \
         {player_grid:?}, kind={kind:?}",
        height_histogram
            .iter()
            .map(|(h, n)| format!("{h}×{n}"))
            .collect::<Vec<_>>()
            .join(", "),
        source.inherit_height,
    );

    Some(LodWaterPlane {
        entity,
        mesh_handle: Some(mesh_handle),
        normal_map_handle: (resolved_normal_idx != 0).then_some(resolved_normal_idx),
        noise_map_handles: resolved_noise,
        default_height: source.inherit_height,
        center_grid: player_grid,
        projection,
        last_rebuilt: Some(std::time::Instant::now()),
    })
}

/// Rebuild the distant-water mesh for the current player grid and resident
/// set (#5243, #5334). The per-cell mesh's hole is which cells are skipped,
/// so following the player — and the streaming set filling in behind a
/// crossing — means rebuilding; the translated-hole trick the old
/// single-sheet annulus used would drag every distant quad's world position
/// with it. The entity, material, and texture handles are reused; only the
/// mesh swaps. The per-cell projection (including each cell's LAND minimum)
/// is the plane's, computed once at spawn (#5289) — a rebuild only
/// re-selects the ring.
///
/// Returns `true` when the mesh was swapped. `false` means it was not: the
/// new ring is empty (nothing wet — the old mesh is then released and the
/// entity lives mesh-less until a later rebuild finds water again) or the
/// upload failed (the previous mesh is kept). Either way the attempt is
/// recorded on the plane (`center_grid`, `last_rebuilt`), so a failure is
/// retried on the next real residency change or crossing, never every frame
/// (#5339).
pub(crate) fn rebuild_lod_water_mesh(
    world: &mut World,
    ctx: &mut VulkanContext,
    plane: &mut LodWaterPlane,
    game: esm::reader::GameKind,
    player_grid: (i32, i32),
    is_resident: impl Fn((i32, i32)) -> bool,
) -> bool {
    plane.center_grid = player_grid;
    plane.last_rebuilt = Some(std::time::Instant::now());
    let reach = super::terrain_lod::lod_ring_reach_cells(game);
    let geometry = build_distant_water_mesh(
        &plane.projection,
        plane.default_height,
        player_grid,
        is_resident,
        reach,
    );
    let DistantWaterGeometry {
        vertices,
        indices,
        height_histogram,
    } = geometry;
    if indices.is_empty() {
        if let Some(handle) = plane.mesh_handle.take() {
            ctx.mesh_registry.drop_mesh(handle);
        }
        world.remove::<MeshHandle>(plane.entity);
        // #5339 — `water.dump` must not keep reporting the last non-empty
        // histogram for a mesh that no longer exists.
        if let Some(mut lod) = world.query_mut::<WaterLodInfo>()
            && let Some(info) = lod.get_mut(plane.entity) {
                info.quad_heights = [(0.0, 0); 8];
                info.quad_height_count = 0;
            }
        log::info!("LOD water mesh emptied: no wet distant cells @ grid {player_grid:?}");
        return false;
    }
    let quads: u32 = height_histogram.iter().map(|(_, n)| n).sum();
    log::info!(
        "LOD water mesh rebuilt: {quads} quads, reach={reach} cells @ grid {player_grid:?}"
    );
    if ctx.allocator.is_none() {
        return false;
    }
    // #5289 — the batched path: identical mesh representation (per-mesh
    // buffers + global-pool offsets) as `upload_scene_mesh`, but the vertex
    // and index copies share ONE submit + fence wait through the registry's
    // staging pool instead of one blocking round-trip each, on the
    // boundary-cross frame.
    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
    let transfer_fence = std::sync::Arc::clone(&ctx.transfer_fence);
    let new_handle = match ctx.mesh_registry.upload_scene_meshes_batched(
        upload_ctx,
        &[SceneMeshUpload {
            vertices: &vertices,
            indices: &indices,
            rt_enabled: false,
            cache_key: None,
        }],
        transfer_fence.as_ref(),
    ) {
        Ok(handles) => handles[0],
        Err(e) => {
            log::warn!("LOD water mesh rebuild upload failed: {e}");
            return false;
        }
    };
    ctx.mesh_registry.note_mesh_provenance(
        new_handle,
        byroredux_renderer::MeshUploadSource::Water,
        false,
        None,
    );
    if let Some(old) = plane.mesh_handle.replace(new_handle) {
        ctx.mesh_registry.drop_mesh(old);
    }
    world.insert(plane.entity, MeshHandle(new_handle));
    // Overwrites when the mesh existed and re-adds after an emptied rebuild.
    if let Some(mut lod) = world.query_mut::<WaterLodInfo>()
        && let Some(info) = lod.get_mut(plane.entity) {
            let (heights, count) = lod_quad_heights(&height_histogram);
            info.quad_heights = heights;
            info.quad_height_count = count;
        }
    true
}

/// Tear down the worldspace-wide LOD water quad (#2449 / EXAL-01): release
/// its normal-map texture refcount (mirrors `NormalMapHandle`'s contract —
/// `World::despawn` has no GPU side effects), free its mesh, and despawn
/// the entity. The only reclaim path — like `LodBlock`, this entity carries
/// no `CellRoot`, so `unload_cell`'s victim walk can't reach it.
pub(crate) fn unload_lod_water_plane(
    world: &mut World,
    ctx: &mut VulkanContext,
    plane: &LodWaterPlane,
) {
    if let Some(normal_idx) = plane.normal_map_handle {
        ctx.texture_registry.drop_texture(&ctx.device, normal_idx);
    }
    for &noise_idx in &plane.noise_map_handles {
        if noise_idx != 0 {
            ctx.texture_registry.drop_texture(&ctx.device, noise_idx);
        }
    }
    if let Some(mesh) = plane.mesh_handle {
        ctx.mesh_registry.drop_mesh(mesh);
    }
    world.despawn(plane.entity);
}

/// Convenience for the exterior path — one exterior cell quad.
#[inline]
pub(super) fn exterior_half_extent() -> f32 {
    EXTERIOR_CELL_UNITS * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::components::water::{WaterKind, WaterMaterial};

    /// Blank out `//` line comments, `/* */` block comments, and string /
    /// char literals, keeping everything else (newlines collapse to
    /// spaces so formatting cannot hide token adjacency). Conservative by
    /// design: unrecognised constructs stay in the scanned text, so the
    /// only failure direction is a false positive, never a silent pass
    /// (#4500).
    fn strip_comments_and_strings(src: &str) -> String {
        #[derive(Clone, Copy, PartialEq)]
        enum St {
            Code,
            LineComment,
            BlockComment,
            Str,
            Char,
        }
        let mut out = String::with_capacity(src.len());
        let mut st = St::Code;
        let bytes: Vec<char> = src.chars().collect();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            let next = bytes.get(i + 1).copied();
            match st {
                St::Code => match (c, next) {
                    ('/', Some('/')) => {
                        st = St::LineComment;
                        out.push(' ');
                        i += 2;
                    }
                    ('/', Some('*')) => {
                        st = St::BlockComment;
                        out.push(' ');
                        i += 2;
                    }
                    ('"', _) => {
                        st = St::Str;
                        out.push(' ');
                        i += 1;
                    }
                    ('\'', _) => {
                        // Discriminate char literals from lifetimes so a
                        // `'a` can never swallow following code: a char
                        // literal closes (or escapes) within two chars,
                        // a lifetime keeps an identifier going.
                        let j = bytes.get(i + 1).copied();
                        let k = bytes.get(i + 2).copied();
                        if j == Some('\\') || k == Some('\'') {
                            st = St::Char;
                            out.push(' ');
                        } else if j.is_some_and(char::is_alphanumeric) {
                            // Lifetime — keep it in the scanned text.
                            out.push('\'');
                        } else {
                            st = St::Char;
                            out.push(' ');
                        }
                        i += 1;
                    }
                    (c, _) => {
                        out.push(if c.is_whitespace() { ' ' } else { c });
                        i += 1;
                    }
                },
                St::LineComment => {
                    if c == '\n' {
                        st = St::Code;
                        out.push(' ');
                    }
                    i += 1;
                }
                St::BlockComment => {
                    if c == '*' && next == Some('/') {
                        st = St::Code;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                St::Str | St::Char => {
                    // Escapes: keep consuming until the closing quote;
                    // `\` always skips the following char.
                    if c == '\\' {
                        i += 2;
                    } else if (st == St::Str && c == '"') || (st == St::Char && c == '\'') {
                        st = St::Code;
                        out.push(' ');
                        i += 1;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        out
    }

    fn mesh_plane(kind: WaterKind, shader_flags: u32) -> WaterPlane {
        WaterPlane {
            kind,
            material: WaterMaterial {
                shader_flags,
                ..WaterMaterial::default()
            },
            damage_per_second: 0.0,
        }
    }

    fn watr(foam: f32) -> WaterMaterial {
        WaterMaterial {
            foam_strength: foam,
            source_form: 0x000E_717C,
            ..WaterMaterial::default()
        }
    }

    #[test]
    fn placed_water_takes_watr_optics_kind_and_current() {
        let watr_flow = WaterFlow::new([0.883, 0.0, -0.469], 2.876);
        let (plane, flow) = merge_placed_water(
            &mesh_plane(WaterKind::Calm, 0x00C4),
            None,
            &esm::records::misc::WatrRecord::default(),
            watr(WaterKind::River.canonical_foam_strength()),
            WaterKind::River,
            Some(watr_flow),
            0.0,
            None,
            esm::reader::GameKind::Skyrim,
        );
        assert_eq!(plane.kind, WaterKind::River);
        assert_eq!(plane.material.source_form, 0x000E_717C);
        assert_eq!(plane.material.shader_flags, 0x00C4, "NIF gates are kept");
        let flow = flow.expect("WATR current");
        assert_eq!(flow.direction, watr_flow.direction);
        assert_eq!(flow.speed, watr_flow.speed);
    }

    #[test]
    fn placed_water_honours_the_nif_reflection_gate() {
        // Flags 0x0084 = DEPTH | REFRACTIONS: no REFLECTIONS bit.
        let (plane, _) = merge_placed_water(
            &mesh_plane(WaterKind::Calm, 0x0084),
            None,
            &esm::records::misc::WatrRecord::default(),
            watr(0.2),
            WaterKind::River,
            None,
            0.0,
            None,
            esm::reader::GameKind::Skyrim,
        );
        assert_eq!(plane.material.effect_controls[2], 0.0);
    }

    #[test]
    fn reference_current_overrides_the_watr_current() {
        // REFR XWCU entry 0 in Gamebryo Z-up: X east, Y north.
        let (_, flow) = merge_placed_water(
            &mesh_plane(WaterKind::Calm, 0x00C4),
            None,
            &esm::records::misc::WatrRecord::default(),
            watr(0.2),
            WaterKind::River,
            Some(WaterFlow::new([1.0, 0.0, 0.0], 1.0)),
            0.0,
            Some([3.0, 4.0, 0.0]),
            esm::reader::GameKind::Skyrim,
        );
        let flow = flow.expect("reference current");
        assert_eq!(flow.direction, [0.6, 0.0, -0.8]);
        assert_eq!(flow.speed, 5.0);
    }

    #[test]
    fn vertical_waterfall_sheet_keeps_its_kind_and_downward_flow() {
        let down = WaterFlow::for_kind(WaterKind::Waterfall, [0.0, -1.0, 0.0]);
        let (plane, flow) = merge_placed_water(
            &mesh_plane(WaterKind::Waterfall, 0x00C4),
            Some(down),
            &esm::records::misc::WatrRecord::default(),
            watr(0.2),
            WaterKind::River,
            Some(WaterFlow::new([1.0, 0.0, 0.0], 2.0)),
            0.0,
            Some([3.0, 4.0, 0.0]),
            esm::reader::GameKind::Skyrim,
        );
        assert_eq!(plane.kind, WaterKind::Waterfall);
        let flow = flow.expect("waterfall flow");
        assert_eq!(flow.direction, down.direction);
        assert_eq!(flow.speed, down.speed);
    }

    /// #4911 — an XWCU current that wins over the WATR flow must also win
    /// the pattern scroll term: ripples, foam and the physics current agree
    /// instead of the normal-map flow running up to ~79° across the current
    /// that carries floating bodies (2 of Skyrim's 128 XWCU REFRs).
    #[test]
    fn xwcu_current_recomposes_the_pattern_scroll() {
        // WATR current aimed +X; XWCU entry 0 = (3, 4) Gamebryo → the
        // canonical [0.6, 0, -0.8] at 5 BU/s, off the WATR axis.
        let (plane, flow) = merge_placed_water(
            &mesh_plane(WaterKind::Calm, 0x00C4),
            None,
            &esm::records::misc::WatrRecord::default(),
            WaterMaterial {
                scroll_a: [7.0, 11.0], // the WATR-flow-composed term, stale now
                scroll_b: [13.0, 17.0],
                scroll_c: [19.0, 23.0],
                ..watr(0.2)
            },
            WaterKind::River,
            Some(WaterFlow::new([1.0, 0.0, 0.0], 4.0)),
            0.0,
            Some([3.0, 4.0, 0.0]),
            esm::reader::GameKind::Skyrim,
        );
        let flow = flow.expect("reference current");
        assert_eq!(flow.direction, [0.6, 0.0, -0.8]);

        // Every layer's flow term is the 5 BU/s current at that layer's own
        // UV-per-BU scale; the default record authors no layer motion.
        let m = &plane.material;
        let along = |uv_scale: f32| {
            let uv = 5.0 * uv_scale.abs();
            [0.6 * uv, -0.8 * uv]
        };
        assert_eq!(m.scroll_a, along(m.uv_scale_a), "layer A rides the XWCU axis, not the WATR's");
        assert_eq!(
            m.scroll_b,
            along(m.uv_scale_b),
            "layer B rides the XWCU axis too: no perpendicular shear"
        );
        assert_eq!(m.scroll_c, along(m.uv_scale_c));
    }

    /// #5183 — the merge arm follows the WATR arm's rule for an authored
    /// current: an XWCU winner on a Calm WATR promotes the kind (Rapids at
    /// `SPEED_RAPIDS`, else River) instead of returning a `WaterFlow` onto
    /// a water whose kind says "no directed current". Pre-fix the physics
    /// current reached bodies while the surface kept the WATR's unrelated
    /// authored scrolls — the disagreement #4911 set out to remove (8 FO4
    /// REFRs: 7 interior ponds + `ExtOldGulletWater`).
    #[test]
    fn xwcu_current_promotes_a_calm_watr_like_the_watr_arm() {
        let (plane, flow) = merge_placed_water(
            &mesh_plane(WaterKind::Calm, 0x00C4),
            None,
            &esm::records::misc::WatrRecord::default(),
            WaterMaterial {
                scroll_a: [7.0, 11.0], // the Calm-authored term, stale now
                scroll_b: [13.0, 17.0],
                scroll_c: [19.0, 23.0],
                ..watr(0.2)
            },
            WaterKind::Calm,
            None,
            0.0,
            Some([3.0, 4.0, 0.0]),
            esm::reader::GameKind::Skyrim,
        );
        assert_eq!(
            plane.kind,
            WaterKind::River,
            "an authored current cannot ride a Calm plane (#5183)"
        );
        let flow = flow.expect("the physics current still wins");
        assert_eq!(flow.direction, [0.6, 0.0, -0.8]);

        // The pattern term follows the promoted flow — the same composition
        // the River case produces, so ripples and current agree.
        let m = &plane.material;
        let along = |uv_scale: f32| {
            let uv = 5.0 * uv_scale.abs();
            [0.6 * uv, -0.8 * uv]
        };
        assert_eq!(m.scroll_a, along(m.uv_scale_a));
        assert_eq!(m.scroll_b, along(m.uv_scale_b));
        assert_eq!(
            plane.material.foam_strength,
            WaterKind::River.canonical_foam_strength(),
            "foam follows the promoted kind"
        );
    }

    /// #5183 — the promotion threshold matches the WATR arm's: at
    /// `SPEED_RAPIDS` the kind lands on Rapids, not River.
    #[test]
    fn xwcu_current_at_rapids_speed_promotes_all_the_way() {
        let (plane, _) = merge_placed_water(
            &mesh_plane(WaterKind::Calm, 0x00C4),
            None,
            &esm::records::misc::WatrRecord::default(),
            watr(0.2),
            WaterKind::Calm,
            None,
            0.0,
            Some([8.0, 0.0, 0.0]),
            esm::reader::GameKind::Skyrim,
        );
        assert_eq!(plane.kind, WaterKind::Rapids);
        assert_eq!(
            plane.material.foam_strength,
            WaterKind::Rapids.canonical_foam_strength()
        );
    }

    // `resolve_water_material` (+ its WATR reflection-tint / default-tint
    // regressions for #1069) moved to the EXAL boundary in
    // `crate::env_translate`; the tests moved with it.

    /// Regression for #1338 / D3-01 — the normal map `spawn_water_plane`
    /// resolves (bumping a texture refcount) must be reachable by the
    /// SAME `NormalMapHandle` query `unload_cell`'s victim walk uses, so
    /// the refcount is released on cell unload. Pre-fix the index lived
    /// only in `WaterMaterial.normal_map_index`, which the walk can't
    /// reach → one leaked texture + bindless slot per water cell unload.
    ///
    /// The Vulkan half of spawn/unload can't run in a unit test (no
    /// headless `VulkanContext`), so we assert the reachability invariant
    /// directly: a water entity built like `spawn_water_plane` (MeshHandle,
    /// WaterPlane, and NormalMapHandle) is found by both the mesh-drop and
    /// the texture-drop queries the walk fans out to.
    #[test]
    fn water_normal_map_handle_reachable_by_unload_walk_query() {
        let mut world = World::new();
        let entity = world.spawn();
        // Mirror the production component set attached by spawn_water_plane.
        world.insert(entity, MeshHandle(7));
        world.insert(
            entity,
            WaterPlane {
                kind: WaterKind::Calm,
                material: WaterMaterial::default(),
                damage_per_second: 0.0,
            },
        );
        // The fix: a non-zero resolved normal index becomes a handle.
        let resolved_normal_idx: u32 = 42;
        if resolved_normal_idx != 0 {
            world.insert(entity, NormalMapHandle(resolved_normal_idx));
        }

        // `unload_cell` reaches mesh handles via `query::<MeshHandle>()`
        // and texture handles via `query::<NormalMapHandle>()`. Both must
        // find this water entity for cleanup to be complete.
        let mq = world.query::<MeshHandle>().expect("MeshHandle storage");
        assert_eq!(
            mq.get(entity).map(|m| m.0),
            Some(7),
            "water entity's mesh handle must be reachable by the unload walk"
        );
        let nq = world
            .query::<NormalMapHandle>()
            .expect("NormalMapHandle storage");
        assert_eq!(
            nq.get(entity).map(|n| n.0),
            Some(resolved_normal_idx),
            "water entity's normal-map handle must be reachable by the unload \
             walk's NormalMapHandle query so the texture refcount is released"
        );
    }

    /// #4500 — the previous guard matched the exact whitespace of
    /// `world.insert(\n        entity,\n        WaterVolume`, so any
    /// reformat or helper-mediated insert silently voided it. This one
    /// strips comments and string/char literals, then asserts the
    /// remaining *code* of the spawn path contains no `WaterVolume` /
    /// `WaterCurrentVolume` token at all — formatting-insensitive, and
    /// covering helper-mediated inserts because the whole function body
    /// is scanned, not just literal `world.insert` shapes. The stripper
    /// is deliberately conservative: anything it fails to recognise
    /// (e.g. raw strings) stays in the scanned text, so a miss can only
    /// false-positive the guard, never silently pass it.
    #[test]
    fn lod_water_is_render_only_and_cannot_create_false_submersion() {
        let src = include_str!("water.rs");
        let start = src
            .find("pub(crate) fn spawn_lod_water_plane")
            .expect("LOD-water spawn function");
        let end = src
            .find("pub(crate) fn unload_lod_water_plane")
            .expect("LOD-water unload function");
        let lod_body = strip_comments_and_strings(&src[start..end]);
        assert!(
            !lod_body.contains("WaterVolume") && !lod_body.contains("WaterCurrentVolume"),
            "distant LOD water has no shoreline geometry and must not drive \
             physics/submersion — a WaterVolume/WaterCurrentVolume appeared in \
             spawn_lod_water_plane's code"
        );
    }

    /// #5289 — a grid crossing re-selects the ring from the projection the
    /// plane carries; it must not re-fold every worldspace cell's 33×33
    /// heightmap (`distant_water_cells`) or upload through the two-fence
    /// scalar path. Source-shape pin on the rebuild body (comments and
    /// strings stripped), with the spawn body as the positive control that
    /// the projection really is computed once there.
    #[test]
    fn lod_water_rebuild_reuses_the_spawn_time_projection() {
        let src = include_str!("water.rs");
        let spawn_start = src
            .find("pub(crate) fn spawn_lod_water_plane")
            .expect("LOD-water spawn function");
        let rebuild_start = src
            .find("pub(crate) fn rebuild_lod_water_mesh")
            .expect("LOD-water rebuild function");
        let rebuild_end = src
            .find("pub(crate) fn unload_lod_water_plane")
            .expect("LOD-water unload function");
        let spawn = strip_comments_and_strings(&src[spawn_start..rebuild_start]);
        let rebuild = strip_comments_and_strings(&src[rebuild_start..rebuild_end]);
        assert!(
            spawn.contains("distant_water_cells("),
            "positive control: the spawn path computes the projection"
        );
        assert!(
            !rebuild.contains("distant_water_cells("),
            "rebuild_lod_water_mesh re-projects every worldspace cell per crossing"
        );
        assert!(
            rebuild.contains("plane.projection") && rebuild.contains("upload_scene_meshes_batched("),
            "rebuild must read the plane's projection and upload through the one-fence batched path"
        );
        assert!(
            !rebuild.contains(".upload_scene_mesh("),
            "rebuild regressed to the scalar two-fence upload"
        );
    }

    /// #5339 — a rebuild that fails (upload error) or empties the ring must
    /// not leave the caller seeing "still not rebuilt for this grid" on every
    /// following frame, and an emptied ring must zero the `water.dump`
    /// histogram. Source-shape pin on the rebuild body: the attempt is
    /// recorded before the first early `return`, and the empty arm clears
    /// `quad_height_count`.
    #[test]
    fn failed_or_emptied_lod_water_rebuild_records_the_attempt_and_clears_the_histogram() {
        let src = include_str!("water.rs");
        let start = src
            .find("pub(crate) fn rebuild_lod_water_mesh")
            .expect("rebuild fn");
        let end = src
            .find("pub(crate) fn unload_lod_water_plane")
            .expect("unload fn");
        let body = strip_comments_and_strings(&src[start..end]);
        let record = body
            .find("plane.center_grid = player_grid;")
            .expect("attempt recorded on the plane");
        let first_return = body.find("return false").expect("an early return exists");
        assert!(
            record < first_return,
            "the attempted grid must be recorded before any early return"
        );
        assert!(
            body.contains("plane.last_rebuilt ="),
            "the attempt time must be recorded for the rebuild throttle"
        );
        let empty_arm = &body[body.find("indices.is_empty()").expect("empty arm")..];
        let empty_arm = &empty_arm[..empty_arm.find("return false").unwrap()];
        assert!(
            empty_arm.contains("quad_height_count = 0"),
            "an emptied ring must zero the dump histogram"
        );
    }

    #[test]
    fn interior_water_placement_converts_horizontal_axes_and_adds_margin() {
        // Bethesda Z-up: source X is renderer X and source Y becomes
        // renderer -Z. The vertical source Z must not affect the footprint.
        let positions = [[0.0, 300.0, -500.0], [600.0, -300.0, 900.0]];
        let (center, half_extent) = interior_water_placement(positions.iter().copied());
        assert_eq!(center, (300.0, 0.0));
        assert_eq!(half_extent, 332.0); // max span 600 / 2 + 32
    }

    #[test]
    fn water_volume_depth_follows_the_cell_kind_not_the_plane_size() {
        // #6135 - a large interior clamps to the exterior half-extent (2048)
        // and used to inherit the 4096-wu exterior column from that alone.
        let positions = [[-1500.0, 0.0, 0.0], [1500.0, 0.0, 0.0]];
        let (_, large_interior) = interior_water_placement(positions.iter().copied());
        assert!(large_interior > 1024.0, "the fixture must be a large interior");
        assert_eq!(water_volume_depth(true), DEFAULT_INTERIOR_VOLUME_DEPTH);
        assert_eq!(water_volume_depth(false), EXTERIOR_CELL_UNITS);
    }

    #[test]
    fn interior_water_placement_keeps_safe_default_for_empty_or_invalid_cells() {
        let positions = [[f32::NAN, 0.0, 0.0], [0.0, f32::INFINITY, 0.0]];
        assert_eq!(
            interior_water_placement(positions.iter().copied()),
            ((0.0, 0.0), DEFAULT_INTERIOR_HALF_EXTENT)
        );
    }

    #[test]
    fn full_detail_water_grid_supports_vertex_wave_silhouette() {
        let (vertices, indices) = build_full_detail_water_grid(256.0, None, 0.0);
        let side = FULL_DETAIL_WATER_GRID_SEGMENTS + 1;
        assert_eq!(vertices.len(), side * side);
        assert_eq!(
            indices.len(),
            FULL_DETAIL_WATER_GRID_SEGMENTS * FULL_DETAIL_WATER_GRID_SEGMENTS * 6
        );
        assert_eq!(vertices[0].position, [-1.0, 0.0, -1.0]);
        assert_eq!(vertices[0].uv, [-256.0, -256.0]);
        assert_eq!(
            vertices.last().expect("grid has corners").position,
            [1.0, 0.0, 1.0]
        );
        // The first cell uses the same +Y winding as the former quad.
        assert_eq!(
            &indices[..6],
            &[0, side as u32, 1, 1, side as u32, side as u32 + 1]
        );
    }

    #[test]
    fn terrain_mask_removes_fully_dry_water_cells_and_preserves_shoreline_triangles() {
        let dry = esm::cell::LandscapeData {
            heights: vec![100.0; 33 * 33],
            normals: None,
            vertex_colors: None,
            quadrants: Default::default(),
        };
        let (_, dry_indices) = build_full_detail_water_grid(2048.0, Some(&dry), 0.0);
        assert!(dry_indices.is_empty());

        let mut mixed = dry.clone();
        mixed.heights[16 * 33 + 16] = -100.0;
        let (_, mixed_indices) = build_full_detail_water_grid(2048.0, Some(&mixed), 0.0);
        assert!(!mixed_indices.is_empty());
        assert!(
            mixed_indices.len()
                < FULL_DETAIL_WATER_GRID_SEGMENTS * FULL_DETAIL_WATER_GRID_SEGMENTS * 6
        );
    }

    /// A beach: LAND falls from 200 above the surface at the west edge to 400
    /// below it at the east edge, so the shore is to the west.
    fn beach_land() -> esm::cell::LandscapeData {
        let mut heights = vec![0.0; 33 * 33];
        for row in 0..33 {
            for col in 0..33 {
                heights[row * 33 + col] = 200.0 - col as f32 * (600.0 / 32.0);
            }
        }
        esm::cell::LandscapeData {
            heights,
            normals: None,
            vertex_colors: None,
            quadrants: Default::default(),
        }
    }

    #[test]
    fn the_mesh_bakes_bed_depth_and_the_shoreward_direction_into_vertex_colour() {
        let (vertices, _) = build_full_detail_water_grid(2048.0, Some(&beach_land()), 0.0);
        assert!(!vertices.is_empty());
        for vertex in &vertices {
            assert_eq!(vertex.color[3], WATER_BED_VALID_ALPHA, "every wet vertex carries bed data");
            let on_edge = vertex.position[0].abs() >= 1.0 - BORDER_EPSILON
                || vertex.position[2].abs() >= 1.0 - BORDER_EPSILON;
            if on_edge {
                // Shared with the neighbouring cell's mesh, which would derive
                // a different direction: dropped so both sides displace the
                // swell identically and no crack opens along the border.
                assert!(
                    (vertex.color[1] - 0.5).abs() < 1.0e-3 && (vertex.color[2] - 0.5).abs() < 1.0e-3,
                    "an edge vertex carries no shoreward direction, got {:?}",
                    vertex.color
                );
            } else {
                // The beach rises to the west, so the shoreward direction is -X.
                assert!(vertex.color[1] < 0.01, "uphill.x -1 -> 0.0, got {:?}", vertex.color);
                assert!((vertex.color[2] - 0.5).abs() < 1.0e-3, "uphill.z is 0 -> 0.5");
            }
            // Depth below the surface is the LAND drop, linear in X:
            // LAND col = (x + 1) * 16, depth = -(200 - col * 18.75).
            let col = (vertex.position[0] + 1.0) * 16.0;
            let want = (col * (600.0 / 32.0) - 200.0).max(0.0);
            let got = vertex.color[0] * WATER_BED_DEPTH_MAX;
            assert!(
                (got - want).abs() < 0.5 || got >= WATER_BED_DEPTH_MAX - 0.5,
                "x={} depth {got} vs {want}",
                vertex.position[0]
            );
        }
        // The waterline vertices sit at zero depth.
        assert!(vertices.iter().any(|v| v.color[0] < 0.01));
    }

    /// Two neighbouring cells over one continuous beach bake byte-identical
    /// colours on the vertices they share: the east edge of the west cell and
    /// the west edge of the east cell.
    #[test]
    fn neighbouring_cells_bake_identical_colour_on_a_shared_edge() {
        let west = beach_land();
        // The east cell continues the beach: its west column is the west
        // cell's east column.
        let mut east = beach_land();
        for row in 0..33 {
            for col in 0..33 {
                // Same shared edge, but the east side tilts along Z as it
                // leaves it, so its gradient differs from the west cell's.
                east.heights[row * 33 + col] = west.heights[row * 33 + 32]
                    - col as f32 * (600.0 / 32.0)
                    + col as f32 * row as f32 * 3.0;
            }
        }
        let (wv, _) = build_full_detail_water_grid(2048.0, Some(&west), 0.0);
        let (ev, _) = build_full_detail_water_grid(2048.0, Some(&east), 0.0);
        let mut shared = 0;
        for a in wv.iter().filter(|v| v.position[0] >= 1.0 - BORDER_EPSILON) {
            if let Some(b) = ev.iter().find(|v| {
                v.position[0] <= -1.0 + BORDER_EPSILON && (v.position[2] - a.position[2]).abs() < 1.0e-6
            }) {
                assert_eq!(a.color, b.color, "shared edge vertex at z={}", a.position[2]);
                shared += 1;
            }
        }
        assert!(shared > 8, "the cells must actually share edge vertices, found {shared}");
    }

    #[test]
    fn water_without_land_keeps_the_white_no_bed_colour() {
        let (vertices, _) = build_full_detail_water_grid(256.0, None, 0.0);
        assert!(vertices.iter().all(|v| v.color == [1.0, 1.0, 1.0, 1.0]));
    }

    #[test]
    fn the_physics_bed_field_agrees_with_the_baked_vertices() {
        let land = beach_land();
        // A plane at world (10_000, -20_000) with half extent 2048.
        let field = bed_field_from_land(&land, 0.0, [10_000.0 - 2048.0, -20_000.0 - 2048.0], 2048.0)
            .expect("a LAND tile gives a field");
        let (vertices, _) = build_full_detail_water_grid(2048.0, Some(&land), 0.0);
        for vertex in vertices.iter().step_by(7) {
            let world = (
                10_000.0 + vertex.position[0] * 2048.0,
                -20_000.0 + vertex.position[2] * 2048.0,
            );
            let sample = field.sample(world.0, world.1).expect("inside the plane");
            let baked = vertex.color[0] * WATER_BED_DEPTH_MAX;
            assert!(
                (sample.depth.min(WATER_BED_DEPTH_MAX) - baked).abs() < 0.5,
                "physics {} vs mesh {baked}",
                sample.depth
            );
        }
    }

    /// #6420 — the shoreward direction too, not just the depth: every vertex's baked direction is what
    /// the physics sampler reads at the same position (`WaterBedField::sample_baked`), so the visible
    /// and buoyancy crests turn the same way, and the plane's border vertices carry none.
    #[test]
    fn the_physics_bed_field_agrees_with_the_baked_shore_direction() {
        let land = beach_land();
        let field = bed_field_from_land(&land, 0.0, [10_000.0 - 2048.0, -20_000.0 - 2048.0], 2048.0)
            .expect("a LAND tile gives a field");
        let (vertices, _) = build_full_detail_water_grid(2048.0, Some(&land), 0.0);
        let (mut border, mut sloped_interior) = (0, 0);
        for vertex in &vertices {
            let world = (
                10_000.0 + vertex.position[0] * 2048.0,
                -20_000.0 + vertex.position[2] * 2048.0,
            );
            let sample = field.sample_baked(world.0, world.1).expect("inside the plane");
            let baked = [vertex.color[1] * 2.0 - 1.0, vertex.color[2] * 2.0 - 1.0];
            for axis in 0..2 {
                assert!(
                    (sample.uphill[axis] - baked[axis]).abs() < 1.0e-4,
                    "physics {:?} vs mesh {baked:?} at {world:?}",
                    sample.uphill
                );
            }
            let on_edge = vertex.position[0].abs() >= 1.0 - BORDER_EPSILON
                || vertex.position[2].abs() >= 1.0 - BORDER_EPSILON;
            if on_edge {
                border += 1;
                assert_eq!(baked, [0.0, 0.0], "a border vertex carries no shoreward direction");
            } else if baked != [0.0, 0.0] {
                sloped_interior += 1;
            }
        }
        assert!(border > 8, "the plane has border vertices, found {border}");
        assert!(sloped_interior > 8, "the beach slopes under interior vertices, found {sloped_interior}");
    }

    #[test]
    fn terrain_mask_clips_mixed_cells_at_the_waterline() {
        let mut land = esm::cell::LandscapeData {
            heights: vec![100.0; 33 * 33],
            normals: None,
            vertex_colors: None,
            quadrants: Default::default(),
        };
        // Only LAND sample (row 0, col 0) — the south-west corner — is below
        // XCLW. The south-west water cell must therefore be a clipped
        // polygon, not the original full quad.
        land.heights[0] = -100.0;
        let (vertices, indices) = build_full_detail_water_grid(2048.0, Some(&land), 0.0);
        assert!(!indices.is_empty());
        assert!(vertices.iter().any(|vertex| {
            (vertex.position[0] + 1.0).abs() < 1.0e-6
                && (vertex.position[2] - 0.96875).abs() < 1.0e-6
        }));
        assert!(vertices.iter().all(|vertex| {
            vertex.position[0] >= -1.0
                && vertex.position[0] <= 1.0
                && vertex.position[2] >= -1.0
                && vertex.position[2] <= 1.0
        }));
    }

    #[test]
    fn terrain_water_components_bound_the_physics_footprint() {
        let mut land = esm::cell::LandscapeData {
            heights: vec![100.0; 33 * 33],
            normals: None,
            vertex_colors: None,
            quadrants: Default::default(),
        };
        // LAND (row 0, col 0) is the south-west corner → normalized (-x, +z);
        // LAND (row 32, col 32) is the north-east corner → (+x, -z). The mask
        // is seeded north-first, so the north-east pond is found first.
        land.heights[0] = -10.0;
        land.heights[32 * 33 + 32] = -20.0;
        assert_eq!(
            terrain_water_components(&land, 0.0),
            Some(vec![(0.875, 1.0, -1.0, -0.875), (-1.0, -0.875, 0.875, 1.0)])
        );
    }

    /// LAND rows are south-first: `terrain.rs` places row 0 at Z-up
    /// `origin_y`, which `zup_to_yup_pos` maps to the cell's +z edge — the
    /// edge an exterior water plane reaches at normalized z = +1
    /// (`exterior_water_tile_transform` centres it at `origin.z - half`).
    /// Sampling LAND row `r` for grid row `r` mirrored every shoreline mask:
    /// Riverwood's (4,-11) riverbed rendered dry beside wet patches on its
    /// banks, and the plane's volume footprint was flipped with it.
    #[test]
    fn land_row_zero_wets_the_same_south_edge_the_terrain_mesh_occupies() {
        let terrain_row_0_z = zup_to_yup_pos([0.0, 0.0, 0.0])[2];
        let terrain_row_32_z = zup_to_yup_pos([0.0, EXTERIOR_CELL_UNITS, 0.0])[2];
        assert!(
            terrain_row_0_z > terrain_row_32_z,
            "terrain row 0 is the +z edge"
        );

        let mut land = esm::cell::LandscapeData {
            heights: vec![100.0; 33 * 33],
            normals: None,
            vertex_colors: None,
            quadrants: Default::default(),
        };
        // The whole southern LAND row sits below XCLW.
        land.heights[..33].fill(-100.0);
        let (vertices, indices) = build_full_detail_water_grid(2048.0, Some(&land), 0.0);
        assert!(!indices.is_empty());
        assert!(
            vertices.iter().all(|vertex| vertex.position[2] > 0.8),
            "southern wet row must clip water on the +z edge"
        );
        assert_eq!(
            terrain_water_components(&land, 0.0),
            Some(vec![(-1.0, 1.0, 0.875, 1.0)])
        );
    }

    #[test]
    fn terrain_water_components_keep_disconnected_ponds_separate() {
        let mut land = esm::cell::LandscapeData {
            heights: vec![100.0; 33 * 33],
            normals: None,
            vertex_colors: None,
            quadrants: Default::default(),
        };
        land.heights[2] = -10.0;
        land.heights[32 * 33 + 32] = -10.0;
        let components = terrain_water_components(&land, 0.0).expect("two wet cells");
        assert_eq!(components.len(), 2);
    }

    // ── build_distant_water_mesh (#5243) ──────────────────────────────

    fn distant_cell(grid: (i32, i32), water_height: Option<f32>, explicit: bool) -> DistantWaterCell {
        DistantWaterCell {
            grid,
            water_height,
            explicit,
            land_min: None,
        }
    }

    /// A radius-`r` resident disc, for tests that only care about the window.
    fn disc(center: (i32, i32), r: i32) -> impl Fn((i32, i32)) -> bool {
        move |g| (g.0 - center.0).abs().max((g.1 - center.1).abs()) <= r
    }

    /// #5334 — the hole is the actual resident set, not a radius. Streaming
    /// requests cells only out to `radius_load` (3 here) and unloads only
    /// beyond `radius_unload` (4), so at worldspace entry the ring at
    /// `radius_load + 1` is NOT resident. A radius-`radius_unload` hole left
    /// that ring with neither full-detail nor distant water; the set-based
    /// hole must give every non-resident wet cell within reach a quad.
    #[test]
    fn distant_water_covers_every_non_resident_wet_cell_up_to_reach() {
        let radius_load = 3;
        // Entry: exactly the (2·radius_load+1)² requested square is resident.
        let resident = disc((0, 0), radius_load);
        let mut cells = Vec::new();
        for x in -6..=6 {
            for y in -6..=6 {
                cells.push(distant_cell((x, y), None, false));
            }
        }
        let geometry = build_distant_water_mesh(&cells, Some(0.0), (0, 0), resident, 6);
        let drawn: std::collections::BTreeSet<(i32, i32)> = geometry
            .vertices
            .as_chunks::<4>().0.iter()
            .map(|quad| {
                (
                    (quad[0].position[0] / EXTERIOR_CELL_UNITS) as i32,
                    (-quad[0].position[2] / EXTERIOR_CELL_UNITS) as i32,
                )
            })
            .collect();
        for cell in &cells {
            let resident_here = disc((0, 0), radius_load)(cell.grid);
            assert_eq!(
                drawn.contains(&cell.grid),
                !resident_here,
                "cell {:?}: exactly the non-resident wet cells get a quad (the \
                 radius_load+1 ring included)",
                cell.grid
            );
        }
        assert!(drawn.contains(&(4, 0)), "the radius_load + 1 ring is covered");
    }

    /// #5334 — a cell that is resident only as hysteresis (inside
    /// `radius_unload`, requested by an earlier position) is holed; a cell
    /// the same distance out that was never requested is not.
    #[test]
    fn distant_water_holes_only_actual_residency() {
        let cells = [
            distant_cell((4, 0), None, false), // trailing edge: hysteresis resident
            distant_cell((-4, 0), None, false), // leading edge: never requested
        ];
        let resident = |g: (i32, i32)| g == (4, 0);
        let geometry = build_distant_water_mesh(&cells, Some(0.0), (0, 0), resident, 8);
        assert_eq!(geometry.indices.len(), 6, "one quad");
        assert!(geometry.vertices.iter().all(|v| v.position[0] < 0.0));
    }

    /// The XCLW tri-state is the whole fix (#5243): an override cell's quad
    /// sits at ITS height, an authored dry sentinel produces no quad, and an
    /// absent XCLW inherits the worldspace default (or nothing when the
    /// worldspace authors none). A `Some` height on a non-explicit cell also
    /// inherits — `CellData`'s merge overwrites it with the base's value, so
    /// the loader has never honoured it.
    #[test]
    fn distant_water_honors_the_xclw_tri_state() {
        let cells = [
            distant_cell((0, 6), Some(2600.0), true), // override
            distant_cell((6, 0), None, true),         // dry sentinel
            distant_cell((0, -6), None, false),       // inherit
            distant_cell((-6, 0), Some(42.0), false), // non-explicit value: inherits
        ];
        let geometry = build_distant_water_mesh(&cells, Some(-2300.0), (0, 0), disc((0, 0), 2), 8);
        // Two heights: the 2600 override and the inherited -2300 (twice) —
        // the dry sentinel contributes nothing.
        assert_eq!(geometry.indices.len(), 3 * 6);
        assert_eq!(
            geometry.height_histogram,
            vec![(-2300.0, 2), (2600.0, 1)]
        );
        // No quad anywhere at the default over the dry-sentinel cell. Each
        // quad's first vertex is its min corner, whose cell id divides
        // exactly.
        let quad_cells: Vec<((i32, i32), f32)> = geometry
            .vertices
            .as_chunks::<4>().0.iter()
            .map(|quad| {
                let v = quad[0];
                (
                    (
                        (v.position[0] / EXTERIOR_CELL_UNITS) as i32,
                        (-v.position[2] / EXTERIOR_CELL_UNITS) as i32,
                    ),
                    v.position[1],
                )
            })
            .collect();
        assert!(quad_cells.contains(&((0, 6), 2600.0)));
        assert!(quad_cells.contains(&((0, -6), -2300.0)));
        assert!(quad_cells.contains(&((-6, 0), -2300.0)));
        assert!(!quad_cells.iter().any(|((col, _), _)| *col == 6));

        // No worldspace default → inherit cells are dry too.
        let geometry = build_distant_water_mesh(&cells, None, (0, 0), disc((0, 0), 2), 8);
        assert_eq!(geometry.indices.len(), 6, "the 2600 override only");
    }

    /// The ring runs from the resident set's edge to the terrain-LOD reach:
    /// a resident cell is skipped (its full-detail plane covers it) and so is
    /// everything beyond the reach.
    #[test]
    fn distant_water_hole_and_reach_window() {
        let cells = [
            distant_cell((2, 0), None, false),   // == hole radius: skipped
            distant_cell((3, 0), None, false),   // hole+1: first kept
            distant_cell((8, 0), None, false),   // == reach: kept
            distant_cell((9, 0), None, false),   // beyond reach: skipped
            distant_cell((2, 2), None, false),   // Chebyshev == hole radius: skipped
            distant_cell((3, -3), None, false),  // Chebyshev hole+1: kept
        ];
        let geometry = build_distant_water_mesh(&cells, Some(0.0), (0, 0), disc((0, 0), 2), 8);
        assert_eq!(geometry.indices.len(), 3 * 6);
        // Each quad's first vertex is its min corner, whose cell id divides
        // exactly.
        let cols: std::collections::BTreeSet<(i32, i32)> = geometry
            .vertices
            .as_chunks::<4>().0.iter()
            .map(|quad| {
                let v = quad[0];
                (
                    (v.position[0] / EXTERIOR_CELL_UNITS) as i32,
                    (-v.position[2] / EXTERIOR_CELL_UNITS) as i32,
                )
            })
            .collect();
        assert_eq!(cols, [(3, 0), (3, -3), (8, 0)].into_iter().collect());
    }

    /// A quad whose LAND minimum sits above its effective water is fully
    /// occluded by the terrain and is skipped; a LAND-less cell keeps its
    /// quad (conservative, and correct for open ocean).
    #[test]
    fn distant_water_land_mask_skips_occluded_quads() {
        let mut occluded = distant_cell((0, 4), None, false);
        occluded.land_min = Some(-100.0);
        let mut visible = distant_cell((4, 0), None, false);
        visible.land_min = Some(-5000.0);
        let cells = [occluded, visible];
        let geometry = build_distant_water_mesh(&cells, Some(-2300.0), (0, 0), disc((0, 0), 2), 8);
        assert_eq!(geometry.indices.len(), 6, "only the visible quad");
        // All surviving vertices are on the +X axis.
        assert!(geometry.vertices.iter().all(|v| v.position[0] > 0.0));
    }

    /// Pin the coordinate conventions against a silent refactor: positions
    /// are world-space Y-up with `y == effective height`, UVs are relative
    /// to the player grid's corner, and each quad is two triangles over four
    /// corner vertices with the `spawn_lod_block` winding.
    #[test]
    fn distant_water_positions_and_uvs_follow_the_conventions() {
        let cells = [distant_cell((1, -2), Some(-1234.5), true)];
        let geometry = build_distant_water_mesh(&cells, None, (0, 0), |_| false, 8);
        assert_eq!(geometry.vertices.len(), 4);
        assert_eq!(geometry.indices, [0, 1, 2, 1, 3, 2]);
        for v in &geometry.vertices {
            assert_eq!(v.position[1], -1234.5, "Y-up height = effective water");
            // Cell (1,-2): X ∈ [4096, 8192], Z-up y ∈ [-8192, -4096] →
            // Z = -y_zup ∈ [4096, 8192].
            assert!((4096.0..=8192.0).contains(&v.position[0]));
            assert!((4096.0..=8192.0).contains(&v.position[2]));
            // Center-relative UV, player grid corner at the origin here.
            assert_eq!(v.uv[0], v.position[0]);
            assert_eq!(v.uv[1], -v.position[2]);
        }
    }

    /// FNV data dir for the `#[ignore]`d real-data test below — soft-skip
    /// unless `BYROREDUX_REQUIRE_GAME_DATA` is set (#3850's contract).
    fn fnv_data_dir() -> Option<std::path::PathBuf> {
        if let Some(v) = std::env::var_os("BYROREDUX_FNV_DATA").filter(|s| !s.is_empty()) {
            let p = std::path::PathBuf::from(v);
            assert!(p.is_dir(), "BYROREDUX_FNV_DATA points to {p:?}, not a directory");
            return Some(p);
        }
        let p = std::path::PathBuf::from("/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data");
        p.is_dir().then_some(p)
    }

    /// #5243, real-data half: on WastelandNV the distant mesh must be
    /// per-cell. Every emitted quad must sit at its own cell's effective
    /// height (authored, or the −2300 default for a cell that inherits) over
    /// terrain that reaches below it, and Lake Mead's 2600 band must be
    /// present beyond the hole.
    ///
    /// `cargo test -p byroredux -- --ignored distant_water`
    #[test]
    #[ignore = "needs FNV game data on disk"]
    fn distant_water_mesh_is_per_cell_on_real_fnv() {
        let Some(data) = fnv_data_dir() else {
            eprintln!("Skipping: BYROREDUX_FNV_DATA not set and default path missing");
            return;
        };
        let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
        let index = byroredux_plugin::esm::records::parse_esm(&bytes).expect("parse FalloutNV.esm");
        let cells = index
            .cells
            .exterior_cells
            .get("wastelandnv")
            .expect("WastelandNV exterior cells");
        let player_grid = (19, 13); // the W0/W1 fixture tile
        let reach =
            super::super::terrain_lod::lod_ring_reach_cells(esm::reader::GameKind::Fallout3NV);
        let geometry = build_distant_water_mesh(
            &distant_water_cells(cells),
            Some(-2300.0),
            player_grid,
            disc(player_grid, 4),
            reach,
        );
        assert!(
            !geometry.indices.is_empty(),
            "Lake Mead sits well inside the ring; the distant mesh must have quads"
        );
        let mead = geometry
            .height_histogram
            .iter()
            .find(|(h, _)| (*h - 2600.0).abs() < 1.0)
            .map(|(_, n)| *n)
            .unwrap_or(0);
        assert!(
            mead >= 200,
            "the 2600 Lake Mead band must dominate the distant mesh (census: 412 override \
             cells, 330 wet at distance); got histogram {:?}",
            geometry.height_histogram
        );
        // Every emitted quad belongs to a cell with resolved water and sits
        // in the (hole, reach] window. Quads emit their min corner first, so
        // its coordinates divide back to the cell id exactly.
        for quad in geometry.vertices.as_chunks::<4>().0 {
            let v = quad[0];
            let gx = (v.position[0] / EXTERIOR_CELL_UNITS) as i32;
            let gy = (-v.position[2] / EXTERIOR_CELL_UNITS) as i32;
            let distance = (gx - player_grid.0).abs().max((gy - player_grid.1).abs());
            assert!(
                distance > 4 && distance <= reach,
                "quad at ({gx},{gy}) distance {distance} outside the ring"
            );
            let cell = cells
                .get(&(gx, gy))
                .expect("emitted quad must belong to a real cell");
            let effective = if cell.water_height_is_explicit {
                cell.water_height
            } else {
                Some(-2300.0)
            };
            let height = v.position[1];
            assert_eq!(
                effective,
                Some(height),
                "cell ({gx},{gy}) drew water at a height it does not resolve to"
            );
            assert!(
                cell.terrain()
                    .is_none_or(|land| land.heights.iter().any(|&h| h <= height)),
                "cell ({gx},{gy}) drew water wholly under its terrain"
            );
        }
    }

    // ── translate_lod_water (#2449 / EXAL-01) ────────────────────────

    fn lod_map(
        wrld: byroredux_plugin::esm::cell::WorldspaceRecord,
    ) -> std::collections::HashMap<String, byroredux_plugin::esm::cell::WorldspaceRecord> {
        std::collections::HashMap::from([("w".to_string(), wrld)])
    }

    #[test]
    fn translate_lod_water_passes_through_authored_fields() {
        let wrld = byroredux_plugin::esm::cell::WorldspaceRecord {
            lod_water_height: Some(-500.0),
            lod_water_form: Some(0x0001_2345),
            ..Default::default()
        };
        assert_eq!(
            crate::env_translate::translate_lod_water(&lod_map(wrld), "w"),
            (Some(-500.0), Some(0x0001_2345))
        );
    }

    /// Oblivion WRLD authors no NAM3/NAM4 — the record's fields are
    /// already `None` at parse time, so no per-game branch is needed here.
    #[test]
    fn translate_lod_water_is_none_when_unauthored() {
        let wrld = byroredux_plugin::esm::cell::WorldspaceRecord::default();
        assert_eq!(
            crate::env_translate::translate_lod_water(&lod_map(wrld), "w"),
            (None, None)
        );
        assert_eq!(
            crate::env_translate::translate_lod_water(&Default::default(), "missing"),
            (None, None)
        );
    }
}

#[cfg(test)]
mod interior_water_gate_tests {
    use super::interior_water_height;

    /// #3548 — the exact value Skyrim and FO4 author on every one of their
    /// 240 / 324 XCLW-bearing interiors, and which neither Oblivion, FO3 nor
    /// FNV ever authors. It is the Creation Kit's inert default, not a
    /// surface, and treating it as one flooded 564 interiors across the two
    /// newest titles.
    #[test]
    fn a_zero_xclw_is_the_inert_default_not_a_water_surface() {
        assert_eq!(interior_water_height(Some(0.0), true), None);
        assert_eq!(interior_water_height(Some(-0.0), true), None);
    }

    /// Real interior water must still spawn. These are measured vanilla
    /// values: FNV's flooded caves cluster at 14095.908, Techatticup Mine at
    /// 30345, FO3's radio cache below zero, Oblivion's test cells at 7070 and
    /// -368. Zero is the only value the census ever finds inert.
    #[test]
    fn every_authored_non_zero_height_still_spawns() {
        for h in [
            14095.908_f32,
            30345.0,
            -1547.9294,
            7070.0,
            -368.0,
            0.001,
            -0.001,
        ] {
            assert_eq!(
                interior_water_height(Some(h), true),
                Some(h),
                "a non-zero authored XCLW is a real water surface"
            );
        }
    }

    /// An absent XCLW was never water and still isn't.
    #[test]
    fn an_absent_xclw_stays_absent() {
        assert_eq!(interior_water_height(None, false), None);
        assert_eq!(interior_water_height(None, true), None, "the no-water sentinel");
    }

    /// #7843 — Oblivion's flooded interior at 0 authors no XCLW, only the Has Water bit; the parse
    /// gives it `Some(0.0)` that is not explicit, and that is a surface.
    #[test]
    fn an_implied_zero_surface_spawns() {
        assert_eq!(interior_water_height(Some(0.0), false), Some(0.0));
    }
}
