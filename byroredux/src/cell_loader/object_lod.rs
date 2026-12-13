//! Distant **object** LOD — the prebaked per-quad macro-meshes that combine
//! many static objects into one mesh per quad, against one shared worldspace
//! atlas.
//!
//! This is the object-LOD counterpart to [`super::terrain_lod`] (which
//! synthesizes distant *terrain* from heightmaps). Two shipped schemes fit
//! that shape and share this module (EXAL §5, docs/engine/exal.md); see
//! [`ObjectLodScheme`] for the naming each uses:
//!
//! - **Skyrim LE/SE, FO4**: baked per-quad `.bto` files — renamed NIFs —
//!   selected purely **by filename**
//!   (`meshes\terrain\<world>\objects\<world>.<level>.<x>.<y>.bto`). STAT
//!   `MNAM` is generation-time only; the engine never reads it at runtime
//!   (EXAL Q3, verified). The base record's VWD / "Has Distant LOD" flag is
//!   the one runtime signal — it culls the full model so the LOD doesn't
//!   z-fight it (future slice; for now object LOD is loaded only for quads
//!   **outside** the full-detail ring, where no full model is resident).
//! - **FO3/FNV** (#3321): per-quad combined NIFs in a sibling directory of
//!   the terrain quads,
//!   `meshes\landscape\lod\<world>\blocks\<world>.level<L>.x<qx>.y<qy>.nif`,
//!   sampling `textures\landscape\lod\<world>\blocks\<world>.buildings.dds`.
//!   Same quad grid and level naming as their terrain siblings, so they ride
//!   the same legacy band ladder ([`LodBandLadder::for_object_game`]).
//!
//! **#4913 — Skyrim's tree tier is a third family this ring does not
//! consume.** Vanilla `.bto` macro-meshes carry no trees: the tree LOD is
//! 386 `.btt` quad billboards (`meshes\terrain\<world>\trees\`, level 4
//! only) + 9 `.lst` species lists (`Meshes1.bsa`) + the `treelod` atlases
//! (Textures5/6/7 on the SE install), all counted by `probe_lod_corpus`.
//! FO4/FO76 bake their trees into the `.bto`. The family has its own ring in
//! [`super::tree_lod`]; this module owns its path naming
//! ([`tree_lod_archive_path`] and friends) beside the `.bto` family's.
//!
//! **This module was documented as Skyrim/FO4-only until #3321**, on the
//! strength of #2086's conclusion that "FO3/FNV ship neither LOD scheme for
//! distant objects" — reached without opening a `blocks\` NIF. Re-probing
//! the archives falsified it (295 level-4 quads for `wastelandnv` alone);
//! see [`object_lod_scheme`] for the census.
//!
//! - **Oblivion**: a different scheme entirely — per-cell `DistantLOD\*.lod`
//!   placement lists instancing `_far.nif` meshes, handled by the sibling
//!   [`super::placement_lod`] module (#1726). **FO3/FNV do not share this**:
//!   `placement_lod_supported` gates on `GameKind::Oblivion` only (#2086) —
//!   FO3/FNV ship zero vanilla `distantlod\*.lod` files, so for those two
//!   titles that module is a documented no-op. That much of #2086 stands;
//!   what it got wrong was concluding they therefore have no object LOD.
//!
//! Verified (2026-06-02): vanilla Skyrim `.bto` (e.g.
//! `meshes\terrain\tamriel\objects\tamriel.4.-8.-16.bto`) parse with the
//! existing NIF pipeline (BSVER 100 / v20.2.0.7) and yield geometry — so the
//! loader is "resolve the filename → extract from BSA → `import_nif_scene`
//! → spawn the meshes as LOD entities", reusing the proven paths.

use std::collections::{HashMap, HashSet};

use byroredux_core::ecs::components::RenderLayer;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{
    GlobalTransform, MeshHandle, TextureHandle, Transform, World, WorldBound,
};
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_renderer::VulkanContext;

use crate::asset_provider::{resolve_texture, resolve_texture_with_clamp, TextureProvider};
use crate::components::IsLodTerrain;

use super::exterior::ExteriorWorldContext;
use super::lod_bands::{self, quad_min_chebyshev, LodBandLadder, LodBandSelection};
use super::lod_support::{
    keys_with_stale_holes, lod_source_cell_exists, release_lod_gpu_resources, retain_resident,
    worldspace_cell_bounds, LodLoadGate, LodReconcileInput, LodWorkBudget,
};

/// One streamed object-LOD quad: the `.bto` macro-mesh imports to several
/// sub-meshes, each spawned as its own [`IsLodTerrain`] entity. Tracked so a
/// quad leaving the ring frees every mesh + entity (mirrors
/// [`super::terrain_lod::LodBlock`], but a quad is 1→N meshes).
pub(crate) struct ObjectLodBlock {
    pub(crate) entities: Vec<EntityId>,
    pub(crate) mesh_handles: Vec<u32>,
    /// Shared worldspace object atlas `TextureHandle`, acquired once via
    /// `resolve_texture` (refcount bump) per quad and reused across the
    /// sub-meshes. Dropped once on unload — `World::despawn` has no GPU side
    /// effects, so without it the refcount never reaches 0 (#1537, sibling
    /// of the terrain-LOD leak). `0` = fallback/untextured, never refcounted.
    pub(crate) texture_handle: u32,
    /// Every DISTINCT non-atlas sub-mesh texture handle resolved for this
    /// quad (#3412's per-sub-mesh resolution, #4253). One entry per
    /// successful (non-fallback) resolve beyond the atlas — one per distinct
    /// `(path, clamp mode)` since #4553 —
    /// each such call is exactly one refcount increment on the registry, so
    /// this Vec is exactly what `unload_object_lod_block` must release to
    /// balance it. Deliberately NOT deduped by handle value: two distinct
    /// authored paths that happen to resolve to the same underlying handle
    /// each still took their own increment and need their own release.
    pub(crate) extra_texture_handles: Vec<u32>,
    /// The cells of this level-4 quad that were left out because full detail covers them
    /// (DLOD-OBJ-002): bit `(cy - qy) * 4 + (cx - qx)`, as [`super::lod_coverage::quad_resident_mask`]. `0` for
    /// a whole quad. A resident quad, drawn or empty, whose mask no longer matches the full-detail residency is
    /// respawned ([`keys_with_stale_holes`]).
    pub(crate) hole_mask: u16,
}

impl ObjectLodBlock {
    /// Sentinel for a quad that produced nothing: no baked file (most quads have none), or nothing left once
    /// the `hole_mask` cells were left out. Inserted so the streaming reconcile does not re-extract it on every
    /// cell-boundary crossing. It records the mask it was built with, so it goes stale when that mask changes
    /// (#7431): the cells it left out may be the only ones that had anything to draw.
    pub(super) fn empty(hole_mask: u16) -> Self {
        Self {
            entities: Vec::new(),
            mesh_handles: Vec::new(),
            texture_handle: 0,
            extra_texture_handles: Vec::new(),
            hole_mask,
        }
    }

    /// Whether the quad spawned anything; `false` is the [`Self::empty`] sentinel.
    pub(crate) fn drew(&self) -> bool {
        !self.entities.is_empty()
    }
}

/// The complete set of texture handles one quad's release must cover:
/// the shared atlas (if it was actually acquired — `0` is the
/// fallback/untextured sentinel and was never refcounted) plus every
/// distinct non-atlas sub-mesh handle #3412's per-sub-mesh resolution
/// took (#4253). Shared by `unload_object_lod_block` and the
/// `entities.is_empty()` early-abandon path so the two release sites
/// can't independently drift out of sync with each other.
fn object_lod_release_texture_set(atlas: u32, extra: &[u32]) -> Vec<u32> {
    let mut textures = extra.to_vec();
    if atlas != 0 {
        textures.push(atlas);
    }
    textures
}

fn quad_intersects_full_detail(
    level: i32,
    qx: i32,
    qy: i32,
    resident_full_cells: &HashSet<(i32, i32)>,
) -> bool {
    resident_full_cells
        .iter()
        .any(|&(gx, gy)| gx >= qx && gx < qx + level && gy >= qy && gy < qy + level)
}

/// DLOD-OBJ-002 / -004 / -005 — a level-4 quad that straddles the resident boundary draws the cells that are
/// not resident and none of the ones that are. [`drop_holed_triangles`] places each triangle by position, so
/// it needs no authored partition: Skyrim and FO4 `.bto` quads happen to ship one segment per cell (V6),
/// FO3/FNV `blocks\` quads ship none (V7) and are holed the same way. Dropping those whole left an empty
/// band around the loaded area. Levels 8 and up have no 16-bit mask, so one touching a resident cell is
/// dropped whole (DLOD-OBJ-003).
///
/// Removes the quads that may not draw from `desired` and returns the hole mask of each straddling quad
/// that stays.
fn exclude_full_detail_ground(
    desired: &mut Vec<(i32, i32, i32)>,
    resident_full_cells: &HashSet<(i32, i32)>,
) -> HashMap<(i32, i32, i32), u16> {
    let mut hole_masks = HashMap::new();
    desired.retain(|&(level, qx, qy)| {
        if !quad_intersects_full_detail(level, qx, qy, resident_full_cells) {
            return true;
        }
        if level == 4 {
            let mask = super::lod_coverage::quad_resident_mask(qx, qy, resident_full_cells);
            if mask != 0xFFFF {
                hole_masks.insert((level, qx, qy), mask);
                return true;
            }
        }
        false
    });
    hole_masks
}

/// Stream the distant **object** LOD bands around the player
/// (Skyrim+/FO4/FO76).
/// Mirrors [`super::terrain_lod::stream_lod_blocks`]: quads entering the ring
/// load their `.bto`, quads leaving unload. A quad loads whenever its authored
/// footprint intersects no actually-resident full-detail cell, so the baked
/// LOD never overlaps a resident full model without suppressing never-loaded
/// cells in the streaming hysteresis band.
///
/// Which **level** each quad draws at comes from [`super::lod_bands`]: a
/// quadtree descent over the game's own `[TerrainManager]` band distances,
/// keyed `(level, qx, qy)`. Pre-#2371 this streamed a single hardcoded
/// level-4 ring 16 cells deep; it now spans 4/8/16 (Skyrim) or 4/8/16/32
/// (FO4) out to the vanilla `fBlockMaximumDistance`, with band-switch
/// hysteresis. Because the descent partitions the ring, two levels can never
/// both claim the same ground.
///
/// No-op only where [`object_lod_scheme`] returns `None` — today Oblivion
/// (which uses the `DistantLOD\*.lod` + `_far.nif` placement scheme
/// instead, EXAL §5) and Starfield (#4488 re-verified its archives carry
/// zero baked object LOD). FO76 is wired: its `.bto` family rides
/// [`ObjectLodScheme::BakedBto`], terrain aside.
/// Reclaims are immediate; entering quads consume [`LodWorkBudget`] units.
/// Returns `true` when every desired quad is resident or represented by its
/// known-missing sentinel.
pub(crate) fn stream_object_lod_blocks(
    world: &mut World,
    ctx: &mut VulkanContext,
    input: &LodReconcileInput<'_>,
    blocks: &mut HashMap<(i32, i32, i32), ObjectLodBlock>,
    available_cache: &mut rustc_hash::FxHashMap<(i32, i32, i32), bool>,
    budget: &mut LodWorkBudget,
) -> bool {
    let tex_provider = input.tex_provider;
    let wctx = input.wctx;
    let player_grid = input.player_grid;
    let Some(scheme) = object_lod_scheme(wctx.record_index.game) else {
        return true;
    };
    let Some(ladder) = LodBandLadder::for_object_game(wctx.record_index.game) else {
        return true;
    };

    let selection = LodBandSelection {
        ladder: &ladder,
        player: player_grid,
        grid_origin: input.lod_grid_origin,
        // Build the whole authored partition. Actual full-detail residency,
        // not the larger possible hysteresis area, is filtered below.
        exclude_within: -1,
        refine_within: -1,
        world_bounds: worldspace_cell_bounds(wctx),
        // #3502 — the object ring's only fallback for a missing quad is the
        // `ObjectLodBlock::empty` sentinel below, so subdividing into an
        // unbaked level draws nothing. FO3 bakes 93 of its 366 plain object
        // quads at level 8 with no level-4 sibling (the archive's 422
        // `blocks\` entries also carry 54 `.high.` variants and 2
        // `…postapocalypse.nif` — variant files, not additional quads);
        // without this those worldspaces lose every distant building in the
        // middle band.
        coarsen_to_available: true,
    };
    let mut desired = if matches!(scheme, ObjectLodScheme::FalloutLegacyBlocks) {
        // #5222 — the Fallout legacy family selects from the archive
        // name-table index instead of a derived lattice: 26 of 29 FO3
        // worldspace/level sets sit off the `(0,0)` grid no origin
        // (`quad_origin`) reproduces, so every lattice probe missed and no
        // distant object drew outside `wasteland`. The ladder's bands still
        // partition distance; only the enumeration is authored.
        // #5518 — a missing index here means the scan never ran (or found
        // no name tables at all); without the warn the `unwrap_or_default`
        // below selects nothing, silently — the "authored path in one
        // ring, nothing in the other" split #5423 set out to remove.
        if input.legacy_lod_quads.is_none() {
            log::warn!(
                "object LOD: the FalloutLegacyBlocks scheme has no authored-quad \
                 index — the #5222 scan never ran for this streaming state; no \
                 distant objects will draw"
            );
        }
        let authored = input
            .legacy_lod_quads
            // #5496 — a LOD-inheriting child owns no quads; the distant
            // objects come from the "Use LOD Data" ancestor.
            .map(|index| index.objects_for(wctx.lod_worldspace_key()))
            .unwrap_or_default();
        lod_bands::select_authored_lod_quads_refining(
            &authored,
            &ladder,
            player_grid,
            selection.world_bounds,
            &lod_source_cell_exists(wctx),
            -1,
        )
    } else {
        lod_bands::select_lod_quads(
            &selection,
            |level, qx, qy| blocks.contains_key(&(level, qx, qy)),
            // #3385 — memoised for the same reason as the terrain ring's probe.
            |level, qx, qy| {
                *available_cache.entry((level, qx, qy)).or_insert_with(|| {
                    tex_provider.has_mesh(&object_lod_archive_path(
                        scheme,
                        wctx.lod_worldspace_key(),
                        level,
                        qx,
                        qy,
                    ))
                })
            },
        )
    };
    let hole_masks = exclude_full_detail_ground(&mut desired, input.resident_full_cells);
    // Closest-first, so a budgeted reconcile fills the near bands before the
    // far ones. Ties break on level so a quad's own band stays grouped.
    desired.sort_unstable_by_key(|&(level, qx, qy)| {
        (
            quad_min_chebyshev(qx, qy, level, player_grid),
            level,
            qy,
            qx,
        )
    });
    let desired_set: std::collections::HashSet<_> = desired.iter().copied().collect();

    let mut spawned = 0usize;
    let mut unloaded = 0usize;

    // A resident quad whose hole mask no longer matches full-detail residency (a cell entered or left the
    // resident set) is respawned: drop it so it becomes a candidate again below. Empty sentinels too (#7431).
    let stale = keys_with_stale_holes(blocks, |blk| &blk.hole_mask, |key| {
        hole_masks.get(key).copied().unwrap_or(0)
    });
    for key in stale {
        if let Some(blk) = blocks.remove(&key)
            && !blk.entities.is_empty()
        {
            unload_object_lod_block(world, ctx, &blk);
            unloaded += 1;
        }
    }

    // Unload quads that left the ring or changed band (skip empty sentinels —
    // nothing to free). A band switch shows up here as the old
    // `(level, qx, qy)` key vanishing from `desired_set`, so the coarser or
    // finer replacement can never double-draw the ground it covers.
    unloaded += retain_resident(&mut *blocks, &desired_set, |blk| {
        if !blk.entities.is_empty() {
            unload_object_lod_block(world, ctx, blk);
            true
        } else {
            false
        }
    });

    let candidates: Vec<_> = desired
        .into_iter()
        .filter(|coord| !blocks.contains_key(coord))
        .collect();
    // Load entering quads. #6092 / #6955 — the shared load gate holds the rest
    // of the ring back once the geometry pool stops admitting uploads.
    let mut gate = LodLoadGate::new(candidates.len());
    for (level, qx, qy) in candidates {
        if !gate.admit(budget, ctx.mesh_registry.prop_geometry_admission_open()) {
            break;
        }
        let hole_mask = hole_masks.get(&(level, qx, qy)).copied().unwrap_or(0);
        let quad = ObjectLodQuadKey {
            scheme,
            level,
            qx,
            qy,
            hole_mask,
        };
        match spawn_object_lod_quad(world, ctx, tex_provider, wctx, quad) {
            Some(blk) => {
                if !blk.entities.is_empty() {
                    spawned += 1;
                }
                blocks.insert((level, qx, qy), blk);
            }
            // Nothing to draw for this quad — remember so we don't re-extract on
            // every boundary crossing. A pool refusal (the quad was abandoned
            // whole by `spawn_object_lod_quad`) leaves no sentinel.
            None if gate.miss(budget, ctx.mesh_registry.prop_geometry_admission_open()) => {
                blocks.insert((level, qx, qy), ObjectLodBlock::empty(hole_mask));
            }
            None => break,
        }
    }

    let complete = gate.complete();
    if complete && spawned + unloaded > 0 {
        log::info!(
            "Object-LOD bands @cell ({},{}): +{} quads loaded, -{} unloaded \
             ({} tracked, levels 4..={}, {} cells deep)",
            player_grid.0,
            player_grid.1,
            spawned,
            unloaded,
            blocks.len(),
            ladder.coarsest_level(),
            ladder.max_cells(),
        );
    }

    complete
}

/// Which distant-object-LOD quad to load: the scheme plus the
/// `(level, qx, qy)` address on the worldspace-relative quad grid.
///
/// #3525 — bundled into one value because passing the four separately put
/// [`spawn_object_lod_quad`] at 8 parameters, one past
/// `clippy::too_many_arguments`, and the workspace CI gate is
/// `cargo clippy --workspace -- -D warnings`. They already travel together
/// everywhere: the residency map is keyed `(level, qx, qy)` and `scheme` is
/// fixed per worldspace, so this is the address the two path builders
/// (`object_lod_archive_path` / `object_lod_atlas_path`) both consume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ObjectLodQuadKey {
    scheme: ObjectLodScheme,
    level: i32,
    qx: i32,
    qy: i32,
    /// Cells of a level-4 quad to leave out (see [`ObjectLodBlock::hole_mask`]); `0` draws it whole.
    hole_mask: u16,
}

/// DLOD-OBJ-002 -- the triangles of a level-4 quad that stand in a cell `hole_mask` marks, removed from
/// `indices`. A triangle belongs to the cell its centroid falls in. A `.bto` bake partitions its triangles one
/// segment per cell (V6). FO3/FNV `blocks\` quads do not: measured 2026-11-27 over their level-4 files, about
/// 11% of triangles cross a cell edge and 1.3% reach more than 256 units past it, so a holed edge can overlap
/// full detail, or fall short of it, by that much.
/// `to_world` carries a vertex position to world Z-up (x, y, z); a triangle whose centroid is outside the quad
/// is kept.
pub(crate) fn drop_holed_triangles(
    positions: &[[f32; 3]],
    indices: &[u32],
    to_world: impl Fn([f32; 3]) -> [f32; 3],
    qx: i32,
    qy: i32,
    hole_mask: u16,
) -> Vec<u32> {
    if hole_mask == 0 {
        return indices.to_vec();
    }
    let mut kept = Vec::with_capacity(indices.len());
    for tri in indices.as_chunks::<3>().0 {
        let corner = |i: u32| positions.get(i as usize).map(|&p| to_world(p));
        let (Some(a), Some(b), Some(c)) = (corner(tri[0]), corner(tri[1]), corner(tri[2])) else {
            kept.extend_from_slice(tri);
            continue;
        };
        let (wx, wy) = ((a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0);
        let holed = super::lod_coverage::quad_cell_bit(qx, qy, wx, wy).is_some_and(|bit| hole_mask & bit != 0);
        if !holed {
            kept.extend_from_slice(tri);
        }
    }
    kept
}

/// Alpha-test cutoff for the FO3/FNV `blocks\` quads, in `[0, 1]`. Their `<ws>.buildings.dds` atlases carry a
/// cutout mask in alpha: trees, lattice towers, windmills and sign lettering on black. No `blocks\` quad has a
/// `NiAlphaProperty` (0 of FNV's 349 level-4 files and 0 of FO3's 366, 2026-11-27), so the cutout is the
/// loader's to apply. The value is unsourced; the masks are near-binary (1.2-4.4% of texels fall between 16
/// and 239 across both games' atlases), so any middle cutoff separates them alike.
const BLOCKS_ATLAS_ALPHA_CUTOFF: f32 = 0.5;

/// Insert one object-LOD sub-mesh's canonical `Material` and its blend / decal /
/// facing markers (#4245).
///
/// A quad runs a full `import_nif_scene_with_resolver`, so every sub-mesh
/// carries a real `ImportedMaterial`. It therefore goes through
/// `translate_material`, the same boundary a full-detail spawn uses, and
/// keeps its authored alpha test, two-sidedness, material kind and shader
/// flags. `translate_texture_only_material` is for draws with no source
/// record, which these are not.
///
/// Under [`ObjectLodScheme::FalloutLegacyBlocks`] the draw is also alpha
/// tested ([`BLOCKS_ATLAS_ALPHA_CUTOFF`]). Otherwise the only override is the
/// base-color path: it is the texture this draw actually samples (#3412 — the sub-mesh's own, or the worldspace atlas
/// when that missed). The mesh's own path goes in as `source_base_color`,
/// so `translate_material` re-classifies the keyword PBR scalars whenever
/// the sampled texture differs from it.
fn insert_object_lod_submesh_material(
    scheme: ObjectLodScheme,
    world: &mut World,
    entity: EntityId,
    source: &byroredux_nif::import::ImportedMaterial,
    mesh_name: Option<&str>,
    pool: &byroredux_core::string::StringPool,
    sampled_base_color: Option<String>,
) {
    let mut textures = source
        .textures
        .map_ref(|sym| sym.and_then(|s| pool.resolve(s)).map(str::to_owned));
    let source_base_color = std::mem::replace(&mut textures.base_color, sampled_base_color);
    let mut material = crate::material_translate::translate_material(
        source,
        mesh_name,
        crate::material_translate::ResolvedPaths {
            textures,
            material_path: source
                .material_path
                .and_then(|s| pool.resolve(s))
                .map(str::to_owned),
            source_base_color,
            // Object LOD has no placed reference, so no texture set flags.
            texture_set_flags: 0,
        },
        0,
    );
    if scheme == ObjectLodScheme::FalloutLegacyBlocks {
        material.alpha_test = true;
        material.alpha_threshold = BLOCKS_ATLAS_ALPHA_CUTOFF;
    }
    crate::material_translate::attach_blend_and_facing_markers(
        world,
        entity,
        source,
        material.src_blend_mode,
        material.dst_blend_mode,
    );
    world.insert(entity, material);
}

/// The archive path of one object-LOD quad and the path of its worldspace
/// atlas. #5496 — both are authored on the LOD source worldspace: the quad
/// index selects the ancestor's quads for an inheriting child, so keying
/// either path on the child extracted nothing and the ring stayed empty.
pub(crate) fn object_lod_quad_paths(
    wctx: &ExteriorWorldContext,
    scheme: ObjectLodScheme,
    level: i32,
    qx: i32,
    qy: i32,
) -> (String, String) {
    let lod_key = wctx.lod_worldspace_key();
    (
        object_lod_archive_path(scheme, lod_key, level, qx, qy),
        object_lod_atlas_path(scheme, lod_key),
    )
}

/// Resolve + import + spawn one quad's `.bto`. Returns `None` when the quad
/// has no baked `.bto` (the common case), `Some(empty)`-equivalent is handled
/// by the caller. Each imported sub-mesh becomes an [`IsLodTerrain`] entity
/// (no BLAS at spawn, ordinary static draw) positioned by its world-absolute import
/// transform (verified: `.bto` geometry is authored in engine-aligned world
/// coords — EXAL step 6).
///
/// Each sub-mesh binds the texture its OWN `BSShaderTextureSet` names, falling
/// back to the per-worldspace object atlas only when it names nothing (#3412).
/// The old "all sub-meshes share the worldspace object atlas" premise is
/// contradicted by shipped data: across all 1,078 `.bto` in
/// `Skyrim - Meshes1.bsa`, 809 of 2,357 slot-0 bindings (34.3%) name
/// `textures\landscape\mountains\mountainslab02.dds` rather than the atlas,
/// and every one of the 12 worldspaces with baked object LOD has some. In
/// Tamriel that is the mountain silhouette — the most prominent distant
/// feature in the game — sampling the object atlas with UVs authored for a
/// tiling slab.
fn spawn_object_lod_quad(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    wctx: &ExteriorWorldContext,
    quad: ObjectLodQuadKey,
) -> Option<ObjectLodBlock> {
    let ObjectLodQuadKey {
        scheme,
        level,
        qx,
        qy,
        hole_mask,
    } = quad;
    let (path, atlas_path) = object_lod_quad_paths(wctx, scheme, level, qx, qy);
    let bytes = tex_provider.extract_mesh(&path)?;
    let scene = match byroredux_nif::parse_nif(&bytes) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("Object-LOD '{}' parse failed: {}", path, e);
            return None;
        }
    };
    crate::parsed_nif_cache::note_scene_health(&path, &scene);
    // Local pool — we consume only geometry + transforms, not the interned
    // texture handles (the atlas path is deterministic).
    let mut pool = byroredux_core::string::StringPool::new();
    // #2362 / SF2D2-05 — thread the already-in-scope `tex_provider`
    // (a `MeshResolver`) through so external-geometry `BSGeometry` LOD
    // slots (Starfield's `meshes\lod\generated\..._lod_N.nif`) resolve
    // instead of silently importing to zero meshes. Not reachable today
    // (object_lod is `.bto`-keyed and Starfield's LODMeshes.ba2 has no
    // `.bto`), but this is exactly the helper a future Starfield
    // distant-object-LOD arc would reuse.
    let imported = byroredux_nif::import::import_nif_scene_with_resolver(
        &scene,
        &mut pool,
        Some(tex_provider),
    );
    if imported.meshes.is_empty() {
        return None;
    }

    ctx.allocator.as_ref()?;
    // #6332 — the quad's sub-meshes stand or fall together: if the pool refuses one, the ones
    // already uploaded are taken back without a hole (see `abandon_scene_geometry_group`).
    let group = ctx.mesh_registry.begin_scene_geometry_group();

    // Shared object atlas for the worldspace (`<world>.objects.dds`). `0` /
    // fallback → the LOD draws untextured-grey, still better than no distant
    // objects. Resolved once and reused across the quad's sub-meshes.
    let atlas = resolve_texture(ctx, tex_provider, Some(atlas_path.as_str()));
    let atlas = if atlas == ctx.texture_registry.fallback() {
        0
    } else {
        atlas
    };
    // #3412 — one resolve per DISTINCT authored path per quad, not one per
    // sub-mesh: a quad's sub-meshes overwhelmingly share a handful of
    // textures, so this stays the same order of work the single-atlas resolve
    // was. Seeded with the atlas so a sub-mesh naming it explicitly reuses the
    // handle above rather than re-entering the registry. #4553 — keyed by
    // (path, clamp mode): the registry itself caches per `(path, clamp)`, and
    // the atlas (worldspace-authored, no material) is resolved at the default
    // WRAP (3).
    let mut resolved: rustc_hash::FxHashMap<(String, u8), u32> = rustc_hash::FxHashMap::default();
    resolved.insert((atlas_path.clone(), 3), atlas);
    // #4253 — every successful (non-fallback) resolve beyond the atlas seed
    // above is its own refcount increment; recorded here (not reverse-
    // derived from `resolved`'s final values) so a fallback-substituted
    // entry — which took no extra increment, since the miss's own handle
    // was discarded in favor of `atlas` — is never mistaken for a real one
    // and over-released.
    let mut extra_texture_handles: Vec<u32> = Vec::new();

    let mut entities = Vec::new();
    let mut mesh_handles = Vec::new();
    // #6092 — the pool refused a sub-mesh. A quad missing some of its
    // sub-meshes would be stored as a normal resident block with no record
    // that parts are absent, so the whole quad is abandoned and retried when
    // admission reopens.
    let mut refused = false;

    for mesh in &imported.meshes {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        let verts = super::lod_support::imported_mesh_to_vertices(mesh);
        // DLOD-OBJ-002 — leave out the triangles of cells full detail covers. Positions are renderer Y-up
        // through the sub-mesh's transform; world Z-up is (x, -z, y).
        let indices = if hole_mask != 0 {
            let (t, q, s) = (
                Vec3::from_array(mesh.translation),
                Quat::from_xyzw(mesh.rotation[0], mesh.rotation[1], mesh.rotation[2], mesh.rotation[3]),
                mesh.scale,
            );
            let kept = drop_holed_triangles(
                &mesh.positions,
                &mesh.indices,
                |p| {
                    let w = t + q * (Vec3::from_array(p) * s);
                    [w.x, -w.z, w.y]
                },
                qx,
                qy,
                hole_mask,
            );
            if kept.is_empty() {
                continue;
            }
            kept
        } else {
            mesh.indices.clone()
        };

        // Lean global-only upload (no per-mesh buffers / no BLAS) — same path
        // terrain LOD uses: LOD geometry rasterizes from the global SSBO and
        // enters the TLAS only within `LOD_SHADOW_CASTER_DISTANCE`.
        let handle = match ctx.mesh_registry.with_admission_class(
            byroredux_renderer::GeometryAdmissionClass::Prop,
            |registry| registry.upload_scene_mesh_global_only(&verts, &indices),
        )
        {
            Ok(h) => h,
            Err(e) => {
                log::warn!("Object-LOD '{}' mesh upload failed: {}", path, e);
                if !ctx.mesh_registry.prop_geometry_admission_open() {
                    refused = true;
                    break;
                }
                continue;
            }
        };
        // #4936 — census the `.bto` / FO3-FNV `blocks\` upload as LOD like
        // the terrain and placement LOD siblings, not as `Other`.
        ctx.mesh_registry.note_mesh_provenance(
            handle,
            byroredux_renderer::MeshUploadSource::Lod,
            false,
            Some(path.as_str()),
        );

        let pos = Vec3::from_array(mesh.translation);
        let rot = Quat::from_xyzw(
            mesh.rotation[0],
            mesh.rotation[1],
            mesh.rotation[2],
            mesh.rotation[3],
        );
        let scale = mesh.scale;

        // World-space bound from the local AABB through the transform (rotation
        // preserves length, so the radius just scales).
        let (lc, lr) = super::lod_support::local_aabb_center_radius(&mesh.positions);
        let bound = WorldBound::new(pos + rot * (lc * scale), lr * scale);

        // #3412 — the sub-mesh's own authored diffuse wins. `.bto` slot 0
        // carries a `data\textures\…` build-root prefix that
        // `strip_build_prefix` deliberately does NOT catch (it requires a
        // separator BEFORE `data`), so normalize here — otherwise the same
        // physical DDS would occupy two bindless slots under two cache keys,
        // one per spelling.
        let authored = object_lod_submesh_texture(
            mesh.material
                .textures
                .base_color
                .and_then(|sym| pool.resolve(sym)),
        );
        // #4553 — the canonical clamp `insert_object_lod_submesh_material`'s
        // `translate_material` will store below; resolved here because that
        // translate takes this resolve's outcome as input.
        let clamp_mode = crate::material_translate::translate_texture_clamp_mode(&mesh.material);
        let (tex_path, texture) = match authored {
            Some(p) => {
                let key = (p, clamp_mode);
                let handle = match resolved.get(&key) {
                    Some(&h) => h,
                    None => {
                        let h = resolve_texture_with_clamp(
                            ctx,
                            tex_provider,
                            Some(key.0.as_str()),
                            clamp_mode,
                        );
                        // A miss falls back to the worldspace atlas rather
                        // than to the magenta placeholder: an imposter with
                        // the wrong atlas still reads as distant scenery,
                        // where a checker does not.
                        let h = if h == ctx.texture_registry.fallback() {
                            atlas
                        } else {
                            // #4253 — a genuine, non-fallback resolve: this
                            // call took a real refcount increment on `h`
                            // (distinct from the atlas seed) that must be
                            // released on unload.
                            extra_texture_handles.push(h);
                            h
                        };
                        resolved.insert(key.clone(), h);
                        h
                    }
                };
                if handle == atlas {
                    (atlas_path.clone(), atlas)
                } else {
                    (key.0, handle)
                }
            }
            None => (atlas_path.clone(), atlas),
        };

        let entity = world.spawn();
        world.insert(entity, Transform::new(pos, rot, scale));
        world.insert(entity, GlobalTransform::new(pos, rot, scale));
        world.insert(entity, MeshHandle(handle));
        if texture != 0 {
            world.insert(entity, TextureHandle(texture));
        }
        world.insert(entity, bound);
        // #2444 (MAT-D3-02) / #4245 — imposters are drawn surfaces and need
        // a canonical `Material` like everything else, from the sub-mesh's
        // own imported material.
        insert_object_lod_submesh_material(
            scheme,
            world,
            entity,
            &mesh.material,
            mesh.name.as_deref(),
            &pool,
            (texture != 0).then(|| tex_path.clone()),
        );
        world.insert(entity, RenderLayer::Architecture);
        // No BLAS at spawn; out of the TLAS beyond `LOD_SHADOW_CASTER_DISTANCE`
        // (shared with terrain LOD). The active full-model VWD cull is deferred; reconciliation
        // rejects any quad intersecting actual full-cell residency, so no
        // resident full model conflicts here. The per-record VWD signal is
        // now materialised as the
        // `VisibleWhenDistant` marker at spawn (#1889) — the hook that cull
        // would read once handoff becomes finer than a whole LOD quad.
        world.insert(entity, IsLodTerrain);

        entities.push(entity);
        mesh_handles.push(handle);
    }

    let mut block = ObjectLodBlock {
        entities,
        mesh_handles,
        texture_handle: atlas,
        extra_texture_handles,
        hole_mask,
    };
    if refused || block.entities.is_empty() {
        // #6332 — a refused quad's uploaded sub-meshes leave the pools exactly as they were, so
        // the compaction that would otherwise reopen admission has no hole to find and the quad
        // is not retried against the same free space. `drop_meshes` below only runs for the
        // handles that were not taken back.
        if refused && ctx.mesh_registry.abandon_scene_geometry_group(group) {
            block.mesh_handles.clear();
        }
        // #4253 — release every distinct non-atlas handle resolved above,
        // not just the atlas: mesh uploads may have failed for every
        // sub-mesh (the `continue` on upload error above) after textures
        // were already resolved, and this path abandons the whole quad
        // without keeping a block around to release them later. #6092 — the
        // same release also unwinds the sub-meshes of a refused quad that did
        // upload (their entities and meshes), so none is left half-resident.
        unload_object_lod_block(world, ctx, &block);
        return None;
    }
    Some(block)
}

/// Free one object-LOD quad: drop each sub-mesh's global-SSBO range and
/// despawn its entity (mirrors [`super::terrain_lod::unload_lod_block`]).
pub(crate) fn unload_object_lod_block(
    world: &mut World,
    ctx: &mut VulkanContext,
    block: &ObjectLodBlock,
) {
    // #4253 — release the atlas AND every distinct non-atlas sub-mesh
    // texture handle #3412 resolved for this quad. Pre-fix only the atlas
    // was released here, leaking one registry refcount + bindless
    // descriptor slot per distinct non-atlas texture on every unload.
    let textures =
        object_lod_release_texture_set(block.texture_handle, &block.extra_texture_handles);
    release_lod_gpu_resources(ctx, &block.mesh_handles, &textures);
    for &e in &block.entities {
        world.despawn(e);
    }
}

// Canonical quad levels (cells per quad edge), Skyrim+: 4 = closest/highest
// detail (4×4 cells), then 8, 16, 32 (lowest; level 32 also makes the world
// map). Matches `LODSettings\<World>.lod`'s level-min 4 / level-max 32 (EXAL
// Q2). All of them are streamed since #2371 — see [`super::lod_bands`] for
// the per-game ladder that picks between them. `lod_support::quad_origin`
// works for any level and keeps the worldspace-relative grid shared with
// terrain LOD (#2586).

/// Which distant-object-LOD scheme a game ships. Both are per-quad combined
/// meshes against one shared worldspace atlas — only the naming and the
/// container differ — so they share this module's residency, budget and
/// eviction machinery and differ only in two path builders.
///
/// Oblivion's per-cell `DistantLOD\*.lod` + `_far.nif` placement lists are a
/// genuinely different shape (per-object instancing, no atlas, no combined
/// mesh) and stay in [`super::placement_lod`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObjectLodScheme {
    /// Skyrim LE/SE + FO4: baked `.bto` under
    /// `meshes\terrain\<world>\objects\`, atlas
    /// `textures\terrain\<world>\objects\<world>.objects.dds`.
    BakedBto,
    /// FO3/FNV (#3321): per-quad combined NIFs under
    /// `meshes\landscape\lod\<world>\blocks\`, atlas
    /// `textures\landscape\lod\<world>\blocks\<world>.buildings.dds`.
    ///
    /// A clean sibling directory of the terrain quads this engine already
    /// resolves, sharing their `level<L>.x<qx>.y<qy>` naming and quad grid.
    FalloutLegacyBlocks,
}

/// The object-LOD scheme `game` ships, or `None` for titles with none.
///
/// **Oblivion is the only `None`.** FO3/FNV were `None` until #3321 on the
/// strength of #2086's conclusion that they "ship neither LOD scheme for
/// distant objects" — a conclusion reached without opening a `blocks\` NIF.
/// Re-probing `Fallout - Meshes.bsa` (v104, 19,587 entries) falsifies it:
///
/// ```text
/// FNV  landscape\lod entries 2663   _far.nif 0   distantlod\ 0
///        terrain wastelandnv 1360  (level4 1024 / 8 256 / 16 64 / 32 16)
///        blocks  wastelandnv  295  (level4)          + 7 more worldspaces
/// FO3  landscape\lod entries 2232   _far.nif 2   distantlod\ 0
///        blocks  across 15 worldspaces (level4 and level8)
/// ```
///
/// 295 level-4 quads covering a whole worldspace is systematic by any
/// definition. Note also that the "2 `_far.nif`" figure `exal.md` attributed
/// to FNV is **FO3's** — FNV ships zero.
///
/// #3502 — the FO3 "level4 and level8" line above hides a per-worldspace
/// split that matters to the descent. Seven of FO3's fifteen bake objects at
/// level 8 with **no level-4 sibling at all** — 93 of its 366 plain object
/// quads (65 of them washmontop's; 366 base + 331 DLC = 697 plain quads
/// corpus-wide — the archive's 422 `blocks\` entries count file variants:
/// 54 `.high.` plus 2 `…postapocalypse.nif` beside the 366 plain forms):
///
/// ```text
/// dcworld01 {8: 3}   dcworld03 {8: 4}   dcworld06 {8: 6}   dcworld12 {8: 8}
/// dcworld17 {8: 6}   paradisefalls {8: 1}   washmontop {8: 65}
/// ```
///
/// FNV has no such worldspace, which is why the descent's
/// subdivide-on-missing-asset rule went unchallenged until FO3: subdividing
/// a level-8 quad on these worldspaces lands on absent level-4 assets and
/// draws nothing. See [`LodBandSelection::coarsen_to_available`].
///
/// #4468 — the Fallout-legacy DLC archives bake a second, higher-detail
/// object-quad filename variant `<world>.level<L>.high.<x>.<y>.nif` beside
/// the plain form, and so does the base archive. Verified census
/// (`probe_lod_corpus`'s `.high.` counter + `bsa_list`): `Fallout -
/// Meshes.bsa` ships 54 (28 `washmontop` level8, 26 `wasteland` level4),
/// FO3 `Anchorage - Main.bsa` ships 60 — dlc02anchoragebattle 12,
/// dlc02chinesehq 13, dlc02glacier 21, dlc02overlook 11, tlandscape 3 —
/// and FNV `LonesomeRoad - Main.bsa` ships 19 (nvdlc04dividevistaworld);
/// all with a plain sibling in the same archive (set-difference = 0 in
/// every case), so the plain-form descent still finds a quad everywhere
/// the variant exists — a detail-fidelity difference only, no coverage
/// hole. [`object_lod_archive_path`] builds only the plain form,
/// deliberately: no source documents vanilla's LOD-distance selection rule
/// for the variant, and inventing one is the invented-behavior work the
/// project's no-guessing policy exists to prevent. A future consumer must
/// probe `.high.` first and fall back to plain (never the reverse),
/// keeping the verified sibling invariant.
pub(crate) fn object_lod_scheme(game: GameKind) -> Option<ObjectLodScheme> {
    match game {
        // FO76 joins under #4488: the `.bto` family lives across TWO
        // archives (2026-09-20 rewrite — #4736 census): `SeventySix -
        // GeneratedMeshes01.ba2` carries 1,001
        // `meshes\terrain\appalachia\objects\appalachia.<L>.<x>.<y>.bto`
        // (level4 ×789 / level16 ×164 / level32 ×48) and the auto-loaded
        // `GeneratedMeshes02.ba2` sibling carries 2,055 more (level4
        // ×1,465 / level8 ×590) — 3,056 total, level 8 included. The
        // earlier "1,007, no level 8" claim came from a `…01`-only
        // name-table scan (the #3321 single-archive shape) and is
        // retired. Same level-first BakedBto naming family Skyrim/FO4
        // use, one worldspace (appalachia).
        GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76 => {
            Some(ObjectLodScheme::BakedBto)
        }
        GameKind::Fallout3NV => Some(ObjectLodScheme::FalloutLegacyBlocks),
        // Oblivion: `DistantLOD\*.lod` placement lists (`placement_lod`).
        // Starfield: `LODMeshes.ba2` re-verified to carry zero `.bto`/`.btr`
        // — `None` stands (AUDIT_EXTERIOR_2026-09-19, EXT-D6).
        _ => None,
    }
}

/// Archive-relative path of one quad's combined object-LOD mesh.
///
/// Both schemes are **level-first** with the quad's SW-corner cell
/// `(qx, qy)` — for `.bto` that is the ordering EXAL Q2 corrected (it is NOT
/// `<x>.<y>.<level>`), and the Fallout family spells the level as
/// `level<L>` and prefixes the coordinates, matching its terrain siblings
/// (`env_translate::translate_terrain_lod_texture`'s `FalloutLegacy` arm).
/// The worldspace folder + filename stem are the EDID lowercased (the cell
/// loader's `worldspace_key` is already lowercase). Backslash separators
/// match the BSA's internal path convention.
pub(crate) fn object_lod_archive_path(
    scheme: ObjectLodScheme,
    worldspace_key: &str,
    level: i32,
    qx: i32,
    qy: i32,
) -> String {
    let w = worldspace_key.to_ascii_lowercase();
    match scheme {
        ObjectLodScheme::BakedBto => {
            format!("meshes\\terrain\\{w}\\objects\\{w}.{level}.{qx}.{qy}.bto")
        }
        ObjectLodScheme::FalloutLegacyBlocks => {
            format!("meshes\\landscape\\lod\\{w}\\blocks\\{w}.level{level}.x{qx}.y{qy}.nif")
        }
    }
}

/// #4913 — Skyrim's distant-**tree** family: naming and layout, consumed by
/// [`super::tree_lod`].
///
/// Vanilla `.bto` macro-meshes bake no trees; the tree tier is its own
/// family on the same quad residency — 386 level-4 `.btt` quad files under
/// `meshes\terrain\<ws>\trees\` (Tamriel 329, dlc2solstheimworld 24, …),
/// 9 `.lst` species lists, and the `<ws>treelod.dds` atlases
/// (`probe_lod_corpus` counts all three). FO4/FO76 bake their trees into
/// the `.bto` and do not ship the family.
///
/// Layout (census-verified 2026-10-02 against all 386 corpus `.btt` +
/// their `.lst`, audit `EXT-D6-2026-10-02-02`): a `.btt` is a u32 **group
/// count**, then per group a u32 **tree-type index** (keying the
/// worldspace's `.lst`), a u32 count, and that many 32-byte records —
/// f32 x, y, z (world, Z-up), f32 rotation (radians), f32 scale, u32 REFR
/// FormID, two zero u32s. `tamriel.4.4.-12.btt`'s `15, 9, 21` header reads
/// as 15 groups, first group type 9 with 21 trees. A `.lst` is a u32 count
/// then 32-byte entries — u32 index, f32 width, f32 height, f32 u_min,
/// v_min, u_max, v_max (rect in `<ws>treelod.dds`), u32. 380/386 `.btt`
/// parse to exactly their length under this layout; the 6 exceptions
/// (`dlc2solstheimworld.4.{12,16}.{4,8,12}.btt`) carry trailing bytes past
/// their declared groups — **OPEN**, unexplained.
///
/// The `.lst` is **required**, not generation-time scratch: each
/// billboard's world size (width/height) and atlas UV rect live only there
/// (`tamriel.lst` entry 0: 566.4 × 1521.5 BU, UV (0.809, 0.002)–(0.895,
/// 0.250)) — a consumer cannot size or place a `.btt` quad without it.
/// Each `.btt` record carries a REFR FormID, so the tree tier *does* have
/// per-object ids — #3307's "baked quads carry no per-object ids" premise
/// holds for `.bto` but not here; revisit when VWD culling is designed.
/// `exal.md`'s LOD section already states the `.btt`+`.lst` pairing.
pub(crate) fn tree_lod_supported(game: GameKind) -> bool {
    matches!(game, GameKind::Skyrim)
}

/// Archive path of one quad's baked tree-LOD billboards (#4913). Level 4 is
/// the only level the vanilla corpus ships.
pub(crate) fn tree_lod_archive_path(worldspace_key: &str, qx: i32, qy: i32) -> String {
    let w = worldspace_key.to_ascii_lowercase();
    format!("meshes\\terrain\\{w}\\trees\\{w}.4.{qx}.{qy}.btt")
}

/// A worldspace's tree species list (#4913) — the `.lst` that sizes every
/// `.btt` billboard and locates it in the atlas. One per worldspace, beside
/// its `.btt` files.
pub(crate) fn tree_lod_list_path(worldspace_key: &str) -> String {
    let w = worldspace_key.to_ascii_lowercase();
    format!("meshes\\terrain\\{w}\\trees\\{w}.lst")
}

/// The per-worldspace tree-LOD atlas the `.btt` billboards sample (#4913).
pub(crate) fn tree_lod_atlas_path(worldspace_key: &str) -> String {
    let w = worldspace_key.to_ascii_lowercase();
    format!("textures\\terrain\\{w}\\trees\\{w}treelod.dds")
}

/// The texture a `.bto` / legacy-block sub-mesh should sample from its own
/// `BSShaderTextureSet` slot 0, normalized into the archive's canonical
/// `textures\…` form. `None` means the sub-mesh named nothing and the caller
/// falls back to the per-worldspace atlas.
///
/// The normalization is load-bearing, not cosmetic. Shipped `.bto` slot-0
/// paths carry a build-root prefix (`data\textures\landscape\mountains\
/// mountainslab02.dds`) and `strip_build_prefix` deliberately does NOT catch
/// it — that helper requires a separator BEFORE `data`, which a leading
/// `data\` has not. Without this step the same physical DDS would occupy two
/// bindless slots, one per spelling, and only one of them would match the
/// atlas handle the fallback uses. See #3412.
fn object_lod_submesh_texture(authored: Option<&str>) -> Option<String> {
    let path = authored?.trim();
    if path.is_empty() {
        return None;
    }
    Some(crate::asset_provider::normalize_texture_path(path).into_owned())
}

/// Archive-relative path of the shared worldspace object atlas every quad of
/// a scheme samples. Resolved once per quad and reused across its sub-meshes.
pub(crate) fn object_lod_atlas_path(scheme: ObjectLodScheme, worldspace_key: &str) -> String {
    let w = worldspace_key.to_ascii_lowercase();
    match scheme {
        ObjectLodScheme::BakedBto => {
            format!("textures\\terrain\\{w}\\objects\\{w}.objects.dds")
        }
        // Verified by extracting `wastelandnv.level4.x24.y-12.nif`: its
        // `BSShaderTextureSet` names
        // `Data\Textures\Landscape\LOD\WastelandNV\Blocks\WastelandNV.Buildings.dds`
        // (+ `_n`). Diffuse only here, matching the `.bto` arm — the normal
        // slot is a follow-up for both schemes, not an FNV-specific gap.
        ObjectLodScheme::FalloutLegacyBlocks => {
            format!("textures\\landscape\\lod\\{w}\\blocks\\{w}.buildings.dds")
        }
    }
}

#[cfg(test)]
mod submesh_texture_tests {
    use super::object_lod_submesh_texture;

    /// #3412 — the shipped `.bto` form. `Skyrim - Meshes1.bsa` binds
    /// `data\textures\landscape\mountains\mountainslab02.dds` on 809 of
    /// 2,357 slot-0 bindings; the archive stores it without the `data\`
    /// root, so the leading prefix has to come off or the lookup keys on a
    /// spelling the atlas fallback never uses.
    #[test]
    fn strips_the_bto_build_root_prefix() {
        assert_eq!(
            object_lod_submesh_texture(Some(
                r"data\textures\landscape\mountains\mountainslab02.dds"
            ))
            .as_deref(),
            Some(r"textures\landscape\mountains\mountainslab02.dds"),
        );
    }

    /// An already-canonical path is passed through unchanged, so a sub-mesh
    /// that names the atlas itself collapses onto the handle already resolved
    /// for the quad rather than claiming a second bindless slot.
    #[test]
    fn canonical_path_passes_through() {
        let atlas = r"textures\terrain\tamriel\objects\tamriel.objects.dds";
        assert_eq!(
            object_lod_submesh_texture(Some(atlas)).as_deref(),
            Some(atlas)
        );
    }

    /// Nothing authored → `None`, which is what routes the caller to the
    /// per-worldspace atlas. Empty and whitespace-only slots count as
    /// nothing: a `BSShaderTextureSet` that reserves the slot without filling
    /// it must not resolve to `textures\`.
    #[test]
    fn unauthored_slot_falls_back_to_the_atlas() {
        assert_eq!(object_lod_submesh_texture(None), None);
        assert_eq!(object_lod_submesh_texture(Some("")), None);
        assert_eq!(object_lod_submesh_texture(Some("   ")), None);
    }
}

/// Regression for #4253 — `.bto` object-LOD sub-mesh textures were acquired
/// (refcounted) but never released on unload, beyond the shared atlas.
/// `unload_object_lod_block` and the `entities.is_empty()` early-abandon
/// path both build their release list through the shared
/// `object_lod_release_texture_set` helper; these tests exercise that
/// helper directly (the surrounding function needs a live `VulkanContext`
/// for mesh upload / real texture resolution and can't run headless — same
/// constraint `unload_greyscale_lut_tests.rs` documents for its own #1341
/// fix, solved the same way: test the GPU-free collection logic directly).
#[cfg(test)]
mod submesh_material_tests {
    use super::{insert_object_lod_submesh_material, ObjectLodScheme};
    use crate::components::TwoSided;
    use byroredux_core::ecs::components::Material;
    use byroredux_core::ecs::World;
    use byroredux_core::string::StringPool;
    use byroredux_nif::import::ImportedMaterial;

    /// The material one atlas-sampling sub-mesh with no authored alpha state gets under `scheme`.
    fn bare_submesh_material(scheme: ObjectLodScheme) -> Material {
        let mut world = World::new();
        let entity = world.spawn();
        insert_object_lod_submesh_material(
            scheme,
            &mut world,
            entity,
            &ImportedMaterial::default(),
            None,
            &StringPool::new(),
            Some("textures\\landscape\\lod\\wastelandnv\\blocks\\wastelandnv.buildings.dds".to_string()),
        );
        let materials = world.query::<Material>().unwrap();
        materials.get(entity).expect("a canonical Material").clone()
    }

    /// The FO3/FNV `buildings.dds` atlases carry a cutout mask in alpha (trees, lattice towers,
    /// signs) and no `blocks\` quad has a `NiAlphaProperty`, so the loader supplies the alpha
    /// test. Without it every card drew as a solid black slab.
    #[test]
    fn fallout_block_quads_are_alpha_tested_against_their_atlas() {
        let material = bare_submesh_material(ObjectLodScheme::FalloutLegacyBlocks);
        assert!(material.alpha_test);
        assert_eq!(material.alpha_threshold, 0.5);
        assert_eq!(material.alpha_test_func, 6, "pass at or above the cutoff");
    }

    /// The control: a `.bto` sub-mesh keeps what it authored.
    #[test]
    fn a_bto_submesh_without_authored_alpha_stays_opaque() {
        assert!(!bare_submesh_material(ObjectLodScheme::BakedBto).alpha_test);
    }

    /// #4245 — an alpha-tested, two-sided `.bto` sub-mesh (fences,
    /// railings, billboard foliage) must keep its cutout and its facing.
    /// Pre-fix the texture-only helper dropped both, so the cutout drew as
    /// an opaque quad at LOD distance.
    #[test]
    fn alpha_tested_two_sided_submesh_keeps_its_authored_state() {
        let mut pool = StringPool::new();
        let mut source = ImportedMaterial {
            alpha_test: true,
            alpha_threshold: 0.5,
            two_sided: true,
            ..ImportedMaterial::default()
        };
        source.textures.base_color = Some(pool.intern("textures\\lod\\fence01.dds"));

        let mut world = World::new();
        let entity = world.spawn();
        insert_object_lod_submesh_material(
            ObjectLodScheme::BakedBto,
            &mut world,
            entity,
            &source,
            None,
            &pool,
            Some("textures\\lod\\fence01.dds".to_string()),
        );

        let materials = world.query::<Material>().unwrap();
        let material = materials.get(entity).expect("a canonical Material");
        assert!(material.alpha_test);
        assert_eq!(material.alpha_threshold, 0.5);
        assert_eq!(
            material.texture_path.as_deref(),
            Some("textures\\lod\\fence01.dds")
        );
        assert!(
            world.query::<TwoSided>().unwrap().get(entity).is_some(),
            "two-sided LOD geometry needs the TwoSided marker"
        );
    }

    /// The atlas fallback (#3412) still wins the base-color slot: the draw
    /// samples the atlas, so the canonical material must name it.
    #[test]
    fn sampled_atlas_path_replaces_the_missing_authored_texture() {
        let mut pool = StringPool::new();
        let mut source = ImportedMaterial::default();
        source.textures.base_color = Some(pool.intern("textures\\missing.dds"));

        let mut world = World::new();
        let entity = world.spawn();
        insert_object_lod_submesh_material(
            ObjectLodScheme::BakedBto,
            &mut world,
            entity,
            &source,
            None,
            &pool,
            Some("textures\\terrain\\tamriel\\tamriel.objects.dds".to_string()),
        );

        let materials = world.query::<Material>().unwrap();
        assert_eq!(
            materials.get(entity).unwrap().texture_path.as_deref(),
            Some("textures\\terrain\\tamriel\\tamriel.objects.dds")
        );
        assert!(world
            .query::<TwoSided>()
            .is_none_or(|q| q.get(entity).is_none()));
    }
}

#[cfg(test)]
mod release_texture_set_tests {
    use super::object_lod_release_texture_set;

    /// The exact #4253 leak shape: two distinct non-atlas sub-mesh textures
    /// resolved for one quad must BOTH appear in the release set alongside
    /// the atlas. Pre-fix, `extra` didn't exist at all and only the atlas
    /// was ever released.
    #[test]
    fn releases_atlas_and_every_extra_handle() {
        let textures = object_lod_release_texture_set(7, &[11, 12]);
        assert_eq!(textures.len(), 3);
        assert!(textures.contains(&7), "atlas handle must be released");
        assert!(textures.contains(&11));
        assert!(textures.contains(&12));
    }

    /// Two distinct authored paths that happen to resolve to the SAME
    /// underlying handle each still took their own registry refcount
    /// increment (the resolve runs once per distinct `(path, clamp)` key,
    /// not deduped by result) — the release set must therefore NOT dedupe by
    /// value either, or one of the two increments would never be balanced.
    #[test]
    fn does_not_dedupe_extra_handles_by_value() {
        let textures = object_lod_release_texture_set(7, &[42, 42]);
        assert_eq!(
            textures.iter().filter(|&&h| h == 42).count(),
            2,
            "each distinct resolve_texture call's increment needs its own release"
        );
    }

    /// Atlas handle `0` is the fallback/untextured sentinel — it was never
    /// refcounted (mirrors every other LOD path's `0` convention) and must
    /// not be released.
    #[test]
    fn zero_atlas_is_not_released() {
        let textures = object_lod_release_texture_set(0, &[5]);
        assert_eq!(textures, vec![5]);
    }

    /// No extra sub-mesh textures (the common case pre-#3412, and the
    /// majority of quads today) must still release just the atlas, matching
    /// pre-#4253 behaviour exactly — this fix must not change anything for
    /// quads with no distinct non-atlas texture.
    #[test]
    fn no_extras_releases_only_the_atlas() {
        let textures = object_lod_release_texture_set(7, &[]);
        assert_eq!(textures, vec![7]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_quad_handoff_tracks_actual_full_cell_residency() {
        let resident = HashSet::from([(2, 1), (-5, -6)]);

        assert!(quad_intersects_full_detail(4, 0, 0, &resident));
        assert!(quad_intersects_full_detail(4, -8, -8, &resident));
        assert!(
            !quad_intersects_full_detail(4, 4, 0, &resident),
            "an equally near but never-loaded quad remains LOD-owned"
        );
        assert!(
            !quad_intersects_full_detail(4, 0, 4, &resident),
            "the upper bound of a quad footprint is exclusive"
        );
    }
    use crate::cell_loader::lod_support::quad_origin;
    use byroredux_plugin::esm::reader::GameKind;

    fn quads_for(player: (i32, i32), exclude_within: i32) -> Vec<(i32, i32, i32)> {
        let ladder = LodBandLadder::for_game(GameKind::Fallout4).unwrap();
        let selection = LodBandSelection {
            ladder: &ladder,
            player,
            grid_origin: (0, 0),
            exclude_within,
            refine_within: -1,
            world_bounds: None,
            // The object ring's production policy (#3502); inert here since
            // every quad is available.
            coarsen_to_available: true,
        };
        lod_bands::select_lod_quads(&selection, |_, _, _| false, |_, _, _| true)
    }

    /// #1866 / LC0703-01 — no quad may reach inside `radius_unload`, the
    /// streaming hysteresis boundary. Full cells load at `radius_load` but
    /// only unload past `radius_load + 1`, so that one-cell band can still
    /// hold a resident full REFR; baked LOD drawn there would z-fight it.
    /// Now enforced for every band, not just the old level-4 ring.
    #[test]
    fn no_band_reaches_inside_the_streaming_hysteresis_boundary() {
        let radius_load = 5;
        let radius_unload = radius_load + 1; // streaming's hysteresis rule (streaming/mod.rs)
                                             // Offset from a quad corner so a level-4 quad lands at exactly
                                             // `radius_unload`: from (2,0), quad (8, 0) is 6 cells out. At an
                                             // exact corner the two gatings are indistinguishable (4-aligned
                                             // quads step 0, 4, 8… so nothing sits at 6) and the regression
                                             // would not be observable at all.
        let player = (2, 0);

        for (level, qx, qy) in quads_for(player, radius_unload) {
            let d = quad_min_chebyshev(qx, qy, level, player);
            assert!(
                d > radius_unload,
                "level-{level} quad ({qx}, {qy}) sits {d} cells out — inside the \
                 load/unload hysteresis band, where a full REFR can still be resident"
            );
        }

        // Sanity: the guard actually binds. Gating on `radius_load` instead
        // admits a quad sitting exactly in the hysteresis band — the shape
        // of the pre-fix bug.
        assert!(
            quads_for(player, radius_load)
                .iter()
                .any(|&(level, qx, qy)| quad_min_chebyshev(qx, qy, level, player) == radius_unload),
            "radius_load gating must reproduce the pre-fix bug"
        );
    }

    /// #2371 — object LOD spans the full band ladder now, not one hardcoded
    /// level-4 ring 16 cells deep. FO4 authors `fBlockLevel2Distance`, so
    /// all four bands are live (and it ships level-32 `.bto` to match).
    ///
    /// Unioned over player positions within a coarse quad: a strict
    /// quadtree quantises each band's candidates to its own quad size, so
    /// any single position may skip one (see
    /// `lod_bands::every_declared_band_is_reachable_from_some_position`).
    #[test]
    fn object_lod_streams_every_band_out_to_the_vanilla_max_distance() {
        let mut levels: Vec<i32> = Vec::new();
        let mut furthest = 0;
        for py in 0..32 {
            for px in 0..32 {
                for (level, qx, qy) in quads_for((px, py), 6) {
                    levels.push(level);
                    furthest = furthest.max(quad_min_chebyshev(qx, qy, level, (px, py)));
                }
            }
        }
        levels.sort_unstable();
        levels.dedup();
        assert_eq!(levels, vec![4, 8, 16, 32]);
        assert!(
            furthest > 16,
            "bands must reach past the old 16-cell ring, got {furthest}"
        );
    }

    #[test]
    fn tamriel_quad_origin_snaps_to_level_multiples() {
        // Positive: cell (89, 9) at level 4 → SW corner (88, 8) — the quad
        // `tamriel.4.88.8.bto` covers cells [88,92)×[8,12).
        assert_eq!(quad_origin(89, 9, 4, (0, 0)), (88, 8));
        assert_eq!(quad_origin(88, 8, 4, (0, 0)), (88, 8)); // corner maps to itself
        assert_eq!(quad_origin(91, 11, 4, (0, 0)), (88, 8)); // last cell in the quad
                                                             // Negative: Euclidean floor — cell (-5, -13) at level 4 → (-8, -16),
                                                             // the quad `tamriel.4.-8.-16.bto` covers [-8,-4)×[-16,-12).
        assert_eq!(quad_origin(-5, -13, 4, (0, 0)), (-8, -16));
        assert_eq!(quad_origin(-8, -16, 4, (0, 0)), (-8, -16));
        // Coarser levels snap to their own multiples.
        assert_eq!(quad_origin(-70, -3, 8, (0, 0)), (-72, -8)); // → tamriel.8.-72.-8
        assert_eq!(quad_origin(5, 5, 16, (0, 0)), (0, 0)); // → tamriel.16.0.0
        assert_eq!(quad_origin(33, -1, 32, (0, 0)), (32, -32));
    }

    #[test]
    fn object_lod_bands_keep_nonzero_worldspace_phase() {
        let origin = (-50, -50);
        let ladder = LodBandLadder::for_game(GameKind::Skyrim).unwrap();
        let selection = LodBandSelection {
            ladder: &ladder,
            player: (-49, -49),
            grid_origin: origin,
            exclude_within: 0,
            refine_within: -1,
            world_bounds: None,
            coarsen_to_available: true,
        };
        let quads = lod_bands::select_lod_quads(&selection, |_, _, _| false, |_, _, _| true);
        assert!(!quads.is_empty());
        assert!(quads.iter().all(|&(level, qx, qy)| {
            (qx - origin.0).rem_euclid(level) == 0 && (qy - origin.1).rem_euclid(level) == 0
        }));
    }

    #[test]
    fn bto_path_matches_vanilla_skyrim_filenames() {
        use ObjectLodScheme::BakedBto;
        // These four paths were extracted verbatim from vanilla
        // Skyrim - Meshes1.bsa (2026-06-02) and parsed OK by the NIF pipeline.
        assert_eq!(
            object_lod_archive_path(BakedBto, "Tamriel", 4, 88, 8),
            "meshes\\terrain\\tamriel\\objects\\tamriel.4.88.8.bto"
        );
        assert_eq!(
            object_lod_archive_path(BakedBto, "tamriel", 4, -8, -16),
            "meshes\\terrain\\tamriel\\objects\\tamriel.4.-8.-16.bto"
        );
        assert_eq!(
            object_lod_archive_path(BakedBto, "Tamriel", 16, 0, 0),
            "meshes\\terrain\\tamriel\\objects\\tamriel.16.0.0.bto"
        );
        assert_eq!(
            object_lod_archive_path(BakedBto, "DLC2SolstheimWorld", 8, 0, 8),
            "meshes\\terrain\\dlc2solstheimworld\\objects\\dlc2solstheimworld.8.0.8.bto"
        );
        assert_eq!(
            object_lod_atlas_path(BakedBto, "Tamriel"),
            "textures\\terrain\\tamriel\\objects\\tamriel.objects.dds"
        );
    }

    /// #3321 — the FO3/FNV arm. Every path here was read out of vanilla
    /// `Fallout - Meshes.bsa` (v104), not constructed from the naming rule:
    /// the census found 295 level-4 `blocks\` quads for `wastelandnv` alone
    /// (355 across 8 worldspaces) plus a further 15 worldspaces in
    /// `Fallout3.esm`'s archive, against 0 `_far.nif` and 0 `distantlod\`.
    #[test]
    fn fallout_blocks_path_matches_vanilla_fnv_filenames() {
        use ObjectLodScheme::FalloutLegacyBlocks as Blocks;
        assert_eq!(
            object_lod_archive_path(Blocks, "WastelandNV", 4, 24, -12),
            "meshes\\landscape\\lod\\wastelandnv\\blocks\\wastelandnv.level4.x24.y-12.nif"
        );
        assert_eq!(
            object_lod_archive_path(Blocks, "wastelandnv", 4, 0, -24),
            "meshes\\landscape\\lod\\wastelandnv\\blocks\\wastelandnv.level4.x0.y-24.nif"
        );
        assert_eq!(
            object_lod_archive_path(Blocks, "wastelandnv", 4, -16, 28),
            "meshes\\landscape\\lod\\wastelandnv\\blocks\\wastelandnv.level4.x-16.y28.nif"
        );
        // FO3 ships level-8 blocks in some worldspaces, which is why the arm
        // rides the legacy ladder rather than pinning a single level.
        assert_eq!(
            object_lod_archive_path(Blocks, "DCWorld01", 8, 0, 0),
            "meshes\\landscape\\lod\\dcworld01\\blocks\\dcworld01.level8.x0.y0.nif"
        );
        // Atlas named by the extracted `BSShaderTextureSet` of
        // `wastelandnv.level4.x24.y-12.nif`.
        assert_eq!(
            object_lod_atlas_path(Blocks, "WastelandNV"),
            "textures\\landscape\\lod\\wastelandnv\\blocks\\wastelandnv.buildings.dds"
        );
    }

    /// DLOD-OBJ-002 -- a baked level-4 quad that straddles the resident boundary draws the triangles of its
    /// non-resident cells and none of the resident ones.
    #[test]
    fn holed_triangles_are_dropped_by_the_cell_their_centroid_is_in() {
        // Renderer Y-up -> world Z-up (x, -z, y).
        let to_world = |p: [f32; 3]| [p[0], -p[2], p[1]];
        let cell = 4096.0f32;
        // Quad SW cell (0, 0). Triangle A in cell (0, 0); triangle B in cell (1, 0); triangle C in cell (3, 3).
        let tri = |cx: f32, cy: f32| {
            let (x, y) = (cx * cell + 100.0, cy * cell + 100.0);
            [[x, 5.0, -y], [x + 50.0, 5.0, -y], [x, 5.0, -(y + 50.0)]]
        };
        let (a, b, c) = (tri(0.0, 0.0), tri(1.0, 0.0), tri(3.0, 3.0));
        let positions: Vec<[f32; 3]> = [a, b, c].concat();
        let indices: Vec<u32> = (0..9).collect();
        // Cell (0,0) bit 0 and cell (1,0) bit 1 resident.
        let kept = drop_holed_triangles(&positions, &indices, to_world, 0, 0, 0b11);
        assert_eq!(kept, vec![6, 7, 8], "only the (3,3) triangle remains");
        assert_eq!(drop_holed_triangles(&positions, &indices, to_world, 0, 0, 0), indices, "no mask keeps all");
        // A triangle with an out-of-range index is kept rather than guessed at.
        assert_eq!(drop_holed_triangles(&positions, &[0, 1, 99], to_world, 0, 0, 0xFFFF), vec![0, 1, 99]);
    }

    /// The scheme table is the single place a game's object-LOD support is
    /// declared. Oblivion stays `None` (its `DistantLOD\*.lod` placement
    /// lists are `placement_lod`'s, a genuinely different shape); FO3/FNV
    /// moved off `None` under #3321.
    #[test]
    fn object_lod_scheme_table() {
        // The scheme / tree-support rows moved to `lod_family_table_covers_every_game` (DLOD-GATE-008).
        assert_eq!(
            tree_lod_archive_path("Tamriel", 4, -12),
            "meshes\\terrain\\tamriel\\trees\\tamriel.4.4.-12.btt",
            "level-first stem, same as the .bto family, under trees\\"
        );
        assert_eq!(
            tree_lod_atlas_path("Tamriel"),
            "textures\\terrain\\tamriel\\trees\\tamrieltreelod.dds"
        );
        // A game with a scheme must also have a ladder, or its quads are
        // selected by nothing and the arm is silently dead — the exact shape
        // of the bug #3321 reported.
        for game in [
            GameKind::Skyrim,
            GameKind::Fallout4,
            GameKind::Fallout3NV,
            GameKind::Fallout76,
        ] {
            assert!(
                LodBandLadder::for_object_game(game).is_some(),
                "{game:?} declares an object-LOD scheme but has no band ladder"
            );
        }
        assert!(LodBandLadder::for_object_game(GameKind::Oblivion).is_none());
    }

    /// Skyrim ships no level-32 `.bto` (measured on
    /// `Skyrim - Meshes1.bsa`: 517 / 152 / 48 at levels 4 / 8 / 16, none at
    /// 32) and authors no `fBlockLevel2Distance`. The ladder must therefore
    /// never ask for a level-32 Skyrim object quad in the first place.
    #[test]
    fn skyrim_object_bands_stop_at_level_16() {
        let ladder = LodBandLadder::for_game(GameKind::Skyrim).unwrap();
        assert_eq!(ladder.coarsest_level(), 16);

        let selection = LodBandSelection {
            ladder: &ladder,
            player: (0, 0),
            grid_origin: (0, 0),
            exclude_within: 6,
            refine_within: -1,
            world_bounds: None,
            coarsen_to_available: true,
        };
        let quads = lod_bands::select_lod_quads(&selection, |_, _, _| false, |_, _, _| true);
        assert!(quads.iter().all(|&(level, _, _)| level <= 16));
        assert!(quads.iter().any(|&(level, _, _)| level == 16));
    }

    /// #2362 / SF2D2-05 — `spawn_object_lod_quad` must thread the
    /// already-in-scope `tex_provider` through as a `MeshResolver`, not
    /// call the no-resolver `import_nif_scene` overload. Not
    /// Vulkan/archive-reachable to exercise end-to-end (object_lod is
    /// `.bto`-keyed; Starfield's `LODMeshes.ba2` ships none today), so this
    /// pins the wiring by source inspection — a regression here would
    /// silently import every external-geometry `BSGeometry` LOD mesh to
    /// zero once a future Starfield distant-object-LOD arc reuses this
    /// path.
    #[test]
    fn spawn_object_lod_quad_threads_the_mesh_resolver() {
        // Whitespace-insensitive so a reformat doesn't spuriously break this.
        let normalized: String = include_str!("object_lod.rs")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        assert!(
            normalized
                .contains("import_nif_scene_with_resolver(&scene,&mutpool,Some(tex_provider))"),
            "spawn_object_lod_quad must pass tex_provider as the MeshResolver, \
             not call the no-resolver import_nif_scene overload",
        );
    }
}

/// #4553 — both LOD spawn paths sample a sub-mesh's base texture with the
/// canonical clamp its `Material` carries, like the full-detail spawns
/// (#2571 / #610): they attach no `MaterialTextureHandles`, so the base
/// texture is the only sampler an authored CLAMP can reach. Resolving with
/// plain `resolve_texture` hardcodes WRAP. (The GPU resolve itself needs a
/// device, so this pins the call shape.)
#[cfg(test)]
mod lod_clamp_resolve_tests {
    fn production(src: &'static str) -> &'static str {
        byroredux_core::source_scan::production_text(src)
    }

    #[test]
    fn object_lod_submesh_resolve_uses_the_canonical_clamp() {
        let src = production(include_str!("object_lod.rs"));
        assert!(src.contains("translate_texture_clamp_mode(&mesh.material)"));
        assert!(src.contains("resolve_texture_with_clamp("));
        assert!(
            src.matches("resolve_texture(ctx, tex_provider").count() == 1,
            "only the worldspace atlas (no material) may resolve at default WRAP"
        );
    }

    #[test]
    fn placement_lod_resolve_uses_the_canonical_clamp() {
        let src = production(include_str!("placement_lod.rs"));
        assert!(src.contains("material.texture_clamp_mode,"));
        assert!(!src.contains("resolve_texture(ctx"));
    }

    /// #4912 — the texture-only terrain-LOD families reached #4553's sweep
    /// only as the MSN-bit carrier: every imported land shape authors
    /// `0 = CLAMP_S_CLAMP_T`, but the resolves ran at the WRAP default, so
    /// filtering bled the opposite edge in at quad borders — seam lines in
    /// colour and normals. Both files must resolve diffuse and (where
    /// present) normal with the authored clamp, and the `Material` must
    /// carry the same mode.
    #[test]
    fn btr_terrain_lod_resolve_uses_the_authored_clamp() {
        // Whole-file scan: `terrain_lod_btr.rs` interleaves #[cfg(test)]
        // helpers before the spawn path, so `production()`'s first-cut would
        // truncate it; its test half contains none of these needles.
        let src = include_str!("terrain_lod_btr.rs");
        assert!(
            src.contains("resolve_texture_with_clamp(ctx, tex_provider"),
            "the .btr diffuse resolves with the authored clamp"
        );
        assert!(
            src.contains("resolve_linear_texture_with_clamp("),
            "the .btr normal resolves linear AND clamped"
        );
        assert_eq!(
            src.matches("resolve_texture(ctx").count(),
            0,
            "no .btr resolve may run at the WRAP default"
        );
        assert!(src.contains("authored_model_space_normals,\n            // #4912"));
    }

    #[test]
    fn legacy_terrain_lod_clamps_only_the_authored_quad() {
        // Whole-file scan, same reason as the `.btr` pin above.
        let src = include_str!("terrain_lod.rs");
        assert!(
            src.contains("resolve_texture_with_clamp(ctx, tex_provider"),
            "the authored legacy quad clamps"
        );
        assert!(
            src.contains("resolve_linear_texture_with_clamp("),
            "the authored legacy normal clamps"
        );
        // The BTXT base-LTEX fallback is tiled like full-detail terrain and
        // legitimately stays at the WRAP default — exactly one such resolve.
        assert_eq!(
            src.matches("resolve_texture(ctx, tex_provider").count(),
            1,
            "only the tiled base-LTEX fallback may resolve at WRAP"
        );
        assert!(
            src.contains("if translated_lod.is_some() { 0 } else { 3 }"),
            "the Material's clamp follows the arm that resolved"
        );
    }
}

/// #4936 — every LOD-family mesh upload in `cell_loader/*lod*.rs` must tag
/// itself `MeshUploadSource::Lod`; an untagged upload censuses as `Other`
/// (object LOD, the largest family, shipped that way). The needles are
/// split with `concat!` so this module's own text never matches.
#[cfg(test)]
mod lod_mesh_provenance_tests {
    const LOD_SOURCES: &[(&str, &str)] = &[
        ("legacy_lod_index.rs", include_str!("legacy_lod_index.rs")),
        ("lod_bands.rs", include_str!("lod_bands.rs")),
        ("lod_coverage.rs", include_str!("lod_coverage.rs")),
        ("lod_support.rs", include_str!("lod_support.rs")),
        ("object_lod.rs", include_str!("object_lod.rs")),
        ("placement_lod.rs", include_str!("placement_lod.rs")),
        ("terrain_lod.rs", include_str!("terrain_lod.rs")),
        ("terrain_lod_btr.rs", include_str!("terrain_lod_btr.rs")),
        ("tree_lod.rs", include_str!("tree_lod.rs")),
        ("tree_lod_legacy.rs", include_str!("tree_lod_legacy.rs")),
    ];

    #[test]
    fn every_lod_mesh_upload_is_tagged_lod() {
        let uploads = [
            concat!(".upload_scene_mesh", "("),
            concat!(".upload_scene_mesh", "_global_only("),
            concat!(".upload_scene_mesh", "es_batched("),
        ];
        let tag = concat!("MeshUploadSource", "::Lod,");
        let mut total_uploads = 0;
        for (name, src) in LOD_SOURCES {
            let n_uploads: usize = uploads.iter().map(|u| src.matches(u).count()).sum();
            total_uploads += n_uploads;
            assert_eq!(
                src.matches(tag).count(),
                n_uploads,
                "{name}: every mesh upload must be followed by a \
                 note_mesh_provenance tag with the Lod source"
            );
        }
        // terrain, `.btr`, placement and object LOD — a rename of the upload
        // API must not turn this into a vacuous 0 == 0.
        assert!(total_uploads >= 4, "found only {total_uploads} LOD uploads");
    }

    #[test]
    fn lod_source_list_covers_every_lod_module() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cell_loader");
        let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
            .expect("cell_loader dir")
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".rs") && n.contains("lod") && !n.ends_with("_tests.rs"))
            .collect();
        on_disk.sort();
        let listed: Vec<&str> = LOD_SOURCES.iter().map(|(n, _)| *n).collect();
        assert_eq!(on_disk, listed, "add new cell_loader/*lod*.rs files to LOD_SOURCES");
    }
}

#[cfg(test)]
mod full_detail_exclusion_tests {
    use super::exclude_full_detail_ground;
    use std::collections::HashSet;

    /// Cells (0, 0) and (1, 0), plus all sixteen cells of the level-4 quad at (-4, 0).
    fn resident() -> HashSet<(i32, i32)> {
        let mut cells: HashSet<(i32, i32)> = [(0, 0), (1, 0)].into_iter().collect();
        cells.extend((-4..0).flat_map(|x| (0..4).map(move |y| (x, y))));
        cells
    }

    /// DLOD-OBJ-002 / -005 — a level-4 quad straddling the resident boundary stays, holed over the
    /// resident cells, so it leaves no empty band around the loaded area. A wholly resident quad
    /// goes, and a clear one is untouched.
    #[test]
    fn a_straddling_level_4_quad_is_holed_not_dropped() {
        let mut desired = vec![(4, 0, 0), (4, -4, 0), (4, 8, 8)];
        let masks = exclude_full_detail_ground(&mut desired, &resident());
        assert_eq!(desired, [(4, 0, 0), (4, 8, 8)]);
        assert_eq!(masks.len(), 1);
        assert_eq!(masks[&(4, 0, 0)], 0b11);
    }

    /// DLOD-OBJ-003 — a coarser quad has no 16-bit mask, so one touching a resident cell is
    /// dropped whole.
    #[test]
    fn a_straddling_coarser_quad_is_still_dropped_whole() {
        let mut desired = vec![(8, 0, 0), (8, 8, 8)];
        let masks = exclude_full_detail_ground(&mut desired, &resident());
        assert_eq!(desired, [(8, 8, 8)]);
        assert!(masks.is_empty());
    }
}
