//! Distant **tree** LOD for Oblivion and Fallout 3 (#6638, DLOD-TREE-001 to -007).
//!
//! Two families author distant trees in a container [`super::tree_lod`] does not read:
//!
//! * **Oblivion** — the `distantlod\<ws>_<x>_<y>.lod` placement groups whose base is a TREE record (82
//!   bases, 98 661 placements: most of all `.lod` placements). [`super::placement_lod`] skips them, because
//!   a TREE's `MODL` is a bare `.spt` name no `_far.nif` exists for.
//! * **Fallout 3** — `meshes\landscape\lod\<ws>\trees\<ws>.level<L>.x<X>.y<Y>.dtl` files
//!   ([`super::tree_lod::parse_dtl`]), each a list of records carrying a position, a rotation, a scale and the
//!   placed reference's FormID.
//!
//! They are drawn differently, because the data differs:
//!
//! * **Oblivion** tree groups translate into the representation `tree_lod.rs` draws (DLOD-TREE-006): one mesh
//!   of crossed upright alpha-tested cards per LOD cell ([`super::tree_lod::build_tree_lod_mesh`]),
//!   `IsLodTerrain`. A TREE is an `.spt` with no geometry, but it has a billboard texture and size.
//! * **Fallout 3**'s `.dtl` records do not name TREE bases: they name placed references whose bases are STAT
//!   records with NIF tree models (`landscape\trees\treedead03.nif`, 99.99 % of the 32,275 vanilla trees),
//!   and the archives ship an authored `<model>_lod_flat.nif` for each. Those are drawn as authored,
//!   instanced like `_far.nif` placements ([`super::placement_lod::spawn_placement_groups`]); there is no
//!   billboard texture to pack and no card shape to guess. This departs from PRD Q3's crossed cards for
//!   Fallout 3, which Q3 itself anticipated ("V5 may still show those titles drew them another way").
//!
//! ## Texturing the Oblivion cards: one runtime atlas per worldspace
//!
//! Skyrim ships a `treelod` atlas and a `.lst` giving each species' size and rect. Oblivion does not: a tree
//! is its TREE base record, whose `BNAM` is the billboard size and whose `.spt` stem names the billboard
//! texture, `textures\trees\billboards\<stem>.dds` (census: all 82 Oblivion TREE bases pair one-to-one with a
//! billboard by stem and none by `ICON`, V2). The billboards are packed once per streaming state into a
//! single RGBA atlas ([`pack_billboards`]) so a LOD file stays one mesh and one draw.
//!
//! ## What is an interpretation
//!
//! No document describes Oblivion's distant-tree shape (V5), so its crossed cards, the billboard texture's
//! size and the alpha cutoff are **an interpretation, not the engine's draw** (DLOD-TREE-010). Fallout 3's
//! `_lod_flat.nif` meshes are authored data; only the reach is an interpretation. The reaches are the games'
//! own settings, with the radius-or-diameter unit unsettled (V1, V10): Oblivion's `uGridDistantTreeRange`
//! (15, UESP) and Fallout 3's `[TerrainManager] fTreeLoadDistance` (40000 BU, line 26 of the shipped
//! `VeryHigh.ini`, so 10 cells). Both reaches sit inside the default full-detail radius, so at the default
//! `--radius` a ring draws only what lies beyond it (DLOD-BAND-007, Q7).

use std::collections::{HashMap, HashSet};

use byroredux_core::ecs::World;
use byroredux_menuxml::tex::Rgba8;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_renderer::VulkanContext;

use crate::asset_provider::TextureProvider;

use super::lod_bands::{cells_from_bu, lod_name_quad_in_range, quad_min_chebyshev};
use super::lod_coverage::{count_moat_cells, QUAD_EDGE_CELLS};
use super::lod_support::{
    keys_with_stale_holes, release_lod_gpu_resources, retain_resident, LodLoadGate,
    LodReconcileInput, LodWorkBudget,
};
use super::object_lod::{unload_object_lod_block, ObjectLodBlock};
use super::placement_lod::{
    parse_placement_lod, placement_lod_cell_path, placement_lod_cells_in_radius, spawn_placement_groups,
    unload_placement_lod_block, Placement, PlacementGroup, PlacementLodBlock,
};
use super::tree_lod::{
    build_tree_lod_mesh, parse_dtl, spawn_tree_lod_mesh, DtlTree, TreeLodInstance, TreeLodSpecies,
};

/// Oblivion's `[General] uGridDistantTreeRange`: 15 in the shipped `Oblivion_default.ini` (UESP, *Oblivion
/// Mod:Oblivion.ini*: "the visible distance on trees").
pub(crate) const OBLIVION_GRID_DISTANT_TREE_RANGE: i32 = 15;

/// The tree ring's reach in cells from the player. The INI value is read as a **diameter** in cells, like the
/// same file's `uGridsToLoad=5` (a 5x5 loaded grid): 15 across is a radius of 7. The unit has no second
/// source (V1), so this is the owner's ruling on the PRD's risk, taken 2026-11-08. It sits inside the default
/// 12-cell full-detail radius, so at the default `--radius` the ring draws nothing (DLOD-BAND-007, Q7).
/// Pinned by `legacy_tree_ranges_are_the_documented_ini_readings`.
pub(crate) const OBLIVION_TREE_RANGE_CELLS: i32 = OBLIVION_GRID_DISTANT_TREE_RANGE / 2;

/// Fallout 3's `[TerrainManager] fTreeLoadDistance` in BU (40000 in both the FO3 and FNV `VeryHigh.ini`, line
/// 26). What the key bounds on these games is undocumented (V10); this reads it as the `.dtl` ring's reach,
/// an interpretation. Pinned by `legacy_tree_ranges_are_the_documented_ini_readings`.
const FALLOUT3_TREE_LOAD_BU: f32 = 40_000.0;

/// Edge of one billboard's tile in the packed atlas, in texels. Billboards are stretched to the tile and the
/// card geometry (the TREE `BNAM` size) restores their aspect.
const ATLAS_TILE: u32 = 128;

/// The largest atlas side the packer will build.
const ATLAS_MAX_SIDE: u32 = 4096;

/// How many species the largest atlas holds: its tiles per side, squared.
const ATLAS_MAX_SPECIES: usize = ((ATLAS_MAX_SIDE / ATLAS_TILE) * (ATLAS_MAX_SIDE / ATLAS_TILE)) as usize;

/// The two legacy tree containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LegacyTreeFamily {
    /// Oblivion: TREE groups of the per-cell `distantlod\*.lod` placement files.
    OblivionLod,
    /// Fallout 3: the per-quad `.dtl` tree files, drawn as their authored `_lod_flat.nif` meshes. New Vegas
    /// shares `GameKind::Fallout3NV`; its archives hold no `.dtl`, so its ring finds nothing and spawns
    /// nothing (DLOD-TREE-009).
    FalloutDtl,
}

/// Which legacy tree container `game` authors, if any.
pub(crate) fn legacy_tree_family(game: GameKind) -> Option<LegacyTreeFamily> {
    match game {
        GameKind::Oblivion => Some(LegacyTreeFamily::OblivionLod),
        GameKind::Fallout3NV => Some(LegacyTreeFamily::FalloutDtl),
        _ => None,
    }
}

/// How many cells out the legacy tree ring reaches, `None` where `game` has no legacy tree family.
pub(crate) fn legacy_tree_range_cells(game: GameKind) -> Option<i32> {
    match legacy_tree_family(game)? {
        LegacyTreeFamily::OblivionLod => Some(OBLIVION_TREE_RANGE_CELLS),
        LegacyTreeFamily::FalloutDtl => Some(cells_from_bu(FALLOUT3_TREE_LOAD_BU)),
    }
}

// ── Billboard texture and atlas ────────────────────────────────────────────────────────────────────

/// The billboard texture a TREE base is drawn with at distance: `textures\trees\billboards\<stem>.dds`, where
/// `stem` is the `.spt` model's file stem. `None` for a model that is not an `.spt`.
pub(crate) fn billboard_texture_path(model_path: &str) -> Option<String> {
    let file = model_path.rsplit(['\\', '/']).next()?;
    let (stem, ext) = file.rsplit_once('.')?;
    (ext.eq_ignore_ascii_case("spt") && !stem.is_empty())
        .then(|| format!("textures\\trees\\billboards\\{}.dds", stem.to_ascii_lowercase()))
}

/// One billboard going into the atlas, already at tile size when it comes from [`gather_billboards`].
pub(crate) struct BillboardSource {
    /// The TREE base FormID; it becomes the species index.
    pub(crate) form_id: u32,
    /// World size of the card at scale 1 (the TREE `BNAM`).
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) image: Rgba8,
}

/// The packed billboards: an RGBA image and one species entry per source.
pub(crate) struct PackedBillboards {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
    pub(crate) species: Vec<TreeLodSpecies>,
}

/// Resample `image` to one [`ATLAS_TILE`]-sized tile (nearest, texel-centre). A tile-sized image maps to
/// itself, so resampling at decode time and again at packing is exact.
fn resample_to_tile(image: &Rgba8) -> Rgba8 {
    let mut tile = Rgba8::new(ATLAS_TILE, ATLAS_TILE);
    for ty in 0..ATLAS_TILE {
        let sy = (((ty as f32 + 0.5) / ATLAS_TILE as f32) * image.height as f32) as i64;
        for tx in 0..ATLAS_TILE {
            let sx = (((tx as f32 + 0.5) / ATLAS_TILE as f32) * image.width as f32) as i64;
            let at = ((ty * ATLAS_TILE + tx) as usize) * 4;
            tile.pixels[at..at + 4].copy_from_slice(&image.pixel(sx, sy));
        }
    }
    tile
}

/// Pack `sources` into a grid of [`ATLAS_TILE`]-sized tiles, row-major in source order. Each billboard is
/// resampled (nearest, texel-centre) to its tile; a species' rect is the tile in `[0, 1]` atlas coordinates
/// (`v_min` is the tile's top edge, matching [`super::tree_lod::build_tree_lod_mesh`]). `None` when there is
/// nothing to pack or the grid would exceed [`ATLAS_MAX_SIDE`].
pub(crate) fn pack_billboards(sources: &[BillboardSource]) -> Option<PackedBillboards> {
    if sources.is_empty() {
        return None;
    }
    let cols = (sources.len() as f64).sqrt().ceil() as u32;
    let rows = (sources.len() as u32).div_ceil(cols);
    let (width, height) = (cols * ATLAS_TILE, rows * ATLAS_TILE);
    if width > ATLAS_MAX_SIDE || height > ATLAS_MAX_SIDE {
        return None;
    }
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    let mut species = Vec::with_capacity(sources.len());
    for (i, source) in sources.iter().enumerate() {
        let (col, row) = (i as u32 % cols, i as u32 / cols);
        let (x0, y0) = (col * ATLAS_TILE, row * ATLAS_TILE);
        let tile = resample_to_tile(&source.image);
        let row_bytes = ATLAS_TILE as usize * 4;
        for ty in 0..ATLAS_TILE {
            let at = (((y0 + ty) as usize) * width as usize + x0 as usize) * 4;
            let from = ty as usize * row_bytes;
            pixels[at..at + row_bytes].copy_from_slice(&tile.pixels[from..from + row_bytes]);
        }
        species.push(TreeLodSpecies {
            index: source.form_id,
            width: source.width,
            height: source.height,
            uv: [
                x0 as f32 / width as f32,
                y0 as f32 / height as f32,
                (x0 + ATLAS_TILE) as f32 / width as f32,
                (y0 + ATLAS_TILE) as f32 / height as f32,
            ],
        });
    }
    Some(PackedBillboards { width, height, pixels, species })
}

/// Decode every usable TREE billboard the loaded archives hold: an `.spt` model with a positive finite `BNAM`
/// size and a decodable `trees\billboards\<stem>.dds`. Sorted by FormID so the atlas is deterministic.
fn gather_billboards(
    trees: &HashMap<u32, byroredux_plugin::esm::records::TreeRecord>,
    tex_provider: &TextureProvider,
) -> Vec<BillboardSource> {
    collect_billboards(trees, |path| {
        let bytes = tex_provider.extract(path)?;
        let Some(image) = Rgba8::decode_dds(&bytes) else {
            log::debug!("Tree-LOD billboard '{path}' is not a decodable DDS");
            return None;
        };
        // Only the tile stays: the full-size decode (up to 8192 x 8192, 256 MiB) is dropped here, so the
        // peak is one image, not the sum of every billboard (#7584).
        Some(resample_to_tile(&image))
    })
}

/// [`gather_billboards`] over a loader that returns a path's tile. A path shared by several TREE records
/// loads once, and the walk stops at the largest atlas's capacity ([`ATLAS_MAX_SPECIES`]), by FormID.
fn collect_billboards(
    trees: &HashMap<u32, byroredux_plugin::esm::records::TreeRecord>,
    mut load_tile: impl FnMut(&str) -> Option<Rgba8>,
) -> Vec<BillboardSource> {
    let mut forms: Vec<u32> = trees.keys().copied().collect();
    forms.sort_unstable();
    let mut tiles: HashMap<String, Option<Rgba8>> = HashMap::new();
    let mut out = Vec::new();
    for form_id in forms {
        let tree = &trees[&form_id];
        let Some((width, height)) = tree.billboard_size else { continue };
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            continue;
        }
        let Some(path) = billboard_texture_path(&tree.model_path) else { continue };
        let Some(image) = tiles.entry(path).or_insert_with_key(|path| load_tile(path)).clone() else {
            continue;
        };
        if out.len() == ATLAS_MAX_SPECIES {
            log::warn!(
                "Tree-LOD billboard atlas is full at {ATLAS_MAX_SPECIES} species; later TREE records keep no distant card"
            );
            break;
        }
        out.push(BillboardSource { form_id, width, height, image });
    }
    out
}

// ── Instances ──────────────────────────────────────────────────────────────────────────────────────

/// Oblivion: the placements of every `.lod` group whose base is a TREE (`is_tree`), as card instances. The
/// group's base FormID is the species; the Z euler is the yaw (cards are a symmetric cross, so its sign
/// convention only matters modulo 90 degrees).
pub(crate) fn oblivion_tree_instances(
    groups: &[PlacementGroup],
    is_tree: impl Fn(u32) -> bool,
) -> Vec<TreeLodInstance> {
    groups
        .iter()
        .filter(|group| is_tree(group.base_form_id))
        .flat_map(|group| {
            group.placements.iter().map(|placement| TreeLodInstance {
                species: group.base_form_id,
                position: placement.position,
                rotation: placement.rotation[2],
                scale: placement.scale,
                ref_form_id: 0,
            })
        })
        .collect()
}

/// Fallout 3: a `.dtl`'s trees as [`PlacementGroup`]s, one per STAT base, for the instanced flat-mesh path.
/// The record names the placed REFR the tree stands in for; `base_of_ref` resolves it to the base (whose
/// `landscape\trees\*.nif` model has the authored `_lod_flat.nif`). A tree whose reference does not resolve
/// is dropped rather than drawn as a guessed species. Groups are ordered by base FormID, so the result is
/// deterministic; the chunk's `treetypes.lst` index is not needed to draw.
pub(crate) fn dtl_placement_groups(
    trees: &[DtlTree],
    base_of_ref: impl Fn(u32) -> Option<u32>,
) -> Vec<PlacementGroup> {
    let mut by_base: std::collections::BTreeMap<u32, Vec<Placement>> = Default::default();
    for tree in trees {
        let Some(base) = base_of_ref(tree.ref_form_id) else { continue };
        by_base.entry(base).or_default().push(Placement {
            position: tree.position,
            rotation: [0.0, 0.0, tree.rotation],
            scale: tree.scale,
        });
    }
    by_base
        .into_iter()
        .map(|(base_form_id, placements)| PlacementGroup { base_form_id, placements })
        .collect()
}

/// The authored distant mesh of a Fallout 3 tree model: `landscape\trees\treedead03.nif` ships
/// `treedead03_lod_flat.nif` beside it (census: 8 of the 8 wasteland species the `.dtl` files place have one).
/// `None` for a model that is not a `.nif`.
pub(crate) fn lod_flat_nif_path(model_path: &str) -> Option<String> {
    let lower = model_path.to_ascii_lowercase().replace('/', "\\");
    let stem = lower.strip_suffix(".nif")?;
    Some(crate::asset_provider::canonical_mesh_key(&format!("{stem}_lod_flat.nif")))
}

/// One archive file name as a Fallout 3 tree quad: `Some((worldspace, level, x, y))` for
/// `meshes\landscape\lod\<ws>\trees\<ws>.level<L>.x<X>.y<Y>.dtl` (any case, either separator).
/// A name giving a quad that cannot be placed is not one ([`lod_name_quad_in_range`]).
pub(crate) fn parse_dtl_name(path: &str) -> Option<(String, i32, i32, i32)> {
    let p = path.to_ascii_lowercase().replace('/', "\\");
    let rest = p.strip_prefix("meshes\\landscape\\lod\\")?;
    let (world, tail) = rest.split_once("\\trees\\")?;
    let stem = tail.strip_suffix(".dtl")?;
    let fields = stem.strip_prefix(world)?.strip_prefix('.')?;
    let mut parts = fields.split('.');
    let level = parts.next()?.strip_prefix("level")?.parse::<i32>().ok()?;
    let qx = parts.next()?.strip_prefix('x')?.parse::<i32>().ok()?;
    let qy = parts.next()?.strip_prefix('y')?.parse::<i32>().ok()?;
    (parts.next().is_none() && lod_name_quad_in_range(level, qx, qy))
        .then(|| (world.to_owned(), level, qx, qy))
}

/// The `.dtl` files the ring draws from for worldspace `ws` (lower case), as sorted `(level, x, y, name)`:
/// one per quad, without the leftover finer quads ([`drop_covered_dtl_quads`]).
pub(crate) fn dtl_files_of<'a>(names: impl Iterator<Item = &'a str>, ws: &str) -> Vec<(i32, i32, i32, String)> {
    let mut files: Vec<(i32, i32, i32, String)> = names
        .filter_map(|name| parse_dtl_name(name).map(|(w, l, x, y)| (w, l, x, y, name.to_owned())))
        .filter(|(w, ..)| w == ws)
        .map(|(_, l, x, y, name)| (l, x, y, name))
        .collect();
    files.sort_unstable();
    files.dedup_by(|a, b| (a.0, a.1, a.2) == (b.0, b.1, b.2));
    drop_covered_dtl_quads(&mut files);
    files
}

/// Drop each quad whose every cell coarser quads cover (#7568). A `.dtl` ring has no level bands: every file
/// it keeps is drawn, so two levels over the same ground draw a tree twice. Vanilla Fallout 3 does this in one
/// worldspace, `dcworld09`: each of its 4 level-4 areas lies inside its level-8 files taken together (they
/// are not aligned, so one level-4 area can span two), and all 163 level-4 records name a reference a level-8
/// file also names, 158 within 1 unit of the same position. Keeping the coarser file is this engine's choice:
/// which level the original loads is not established. A finer quad with any cell of its own is kept whole.
fn drop_covered_dtl_quads(files: &mut Vec<(i32, i32, i32, String)>) {
    let mut levels: Vec<i32> = files.iter().map(|file| file.0).collect();
    levels.sort_unstable_by(|a, b| b.cmp(a));
    levels.dedup();
    let cells = |level: i32, qx: i32, qy: i32| (qx..qx + level).flat_map(move |x| (qy..qy + level).map(move |y| (x, y)));
    let mut covered: HashSet<(i32, i32)> = HashSet::new();
    let mut leftover: HashSet<(i32, i32, i32)> = HashSet::new();
    // Coarsest first; a level's own quads are judged before any of them counts as cover.
    for level in levels {
        let at_level = || files.iter().filter(|file| file.0 == level);
        leftover.extend(
            at_level()
                .filter(|&&(l, x, y, _)| cells(l, x, y).all(|cell| covered.contains(&cell)))
                .map(|&(l, x, y, _)| (l, x, y)),
        );
        covered.extend(at_level().flat_map(|&(l, x, y, _)| cells(l, x, y)));
    }
    files.retain(|&(l, x, y, _)| !leftover.contains(&(l, x, y)));
}

/// Whether cell `(gx, gy)` lies inside the level-`level` quad whose south-west cell is `(qx, qy)`.
fn quad_holds_cell((level, qx, qy): (i32, i32, i32), (gx, gy): (i32, i32)) -> bool {
    gx >= qx && gx < qx + level && gy >= qy && gy < qy + level
}

/// The resident full-detail cells inside a quad, sorted: the cells the quad is built without. A list rather
/// than the `.btt` / `.bto` rings' `u16` mask because most `.dtl` files are level 8, 64 cells.
fn resident_cells_in_quad(quad: (i32, i32, i32), resident: &HashSet<(i32, i32)>) -> Vec<(i32, i32)> {
    let mut cells: Vec<(i32, i32)> =
        resident.iter().copied().filter(|&cell| quad_holds_cell(quad, cell)).collect();
    cells.sort_unstable();
    cells
}

/// DLOD-TREE-007 / -008 — the trees of a `.dtl` file that stand outside `holes` (sorted). The full trees own a
/// resident cell's ground; every other tree in the file is drawn. A tree belongs to the cell its position
/// falls in, as in the `.btt` ring.
pub(crate) fn drop_dtl_trees_in_cells(trees: &[DtlTree], holes: &[(i32, i32)]) -> Vec<DtlTree> {
    trees
        .iter()
        .filter(|tree| {
            // `.dtl` positions are Z-up; the grid lookup takes engine Y-up world x and z, where z = -y.
            let cell = crate::streaming::world_pos_to_grid(tree.position[0], -tree.position[1]);
            holes.binary_search(&cell).is_err()
        })
        .copied()
        .collect()
}

/// The `.dtl` quads the ring wants, each with the cells it must be built without: every quad within `range` of
/// the player that is not wholly resident (DLOD-TREE-008).
///
/// DLOD-BAND-007 — a reach that ends inside the full-detail radius wants nothing. This has to be said: a
/// level-8 quad within reach can extend past the resident cells, so drawing its non-resident part would put
/// trees beyond the reach. Dropping every file that touched a resident cell used to hide that.
fn wanted_dtl_quads(
    files: &[(i32, i32, i32, String)],
    player: (i32, i32),
    range: i32,
    full_detail_radius: i32,
    resident: &HashSet<(i32, i32)>,
) -> HashMap<(i32, i32, i32), Vec<(i32, i32)>> {
    if range <= full_detail_radius {
        return HashMap::new();
    }
    files
        .iter()
        .filter(|&&(level, qx, qy, _)| quad_min_chebyshev(qx, qy, level, player) <= range)
        .filter_map(|&(level, qx, qy, _)| {
            let holes = resident_cells_in_quad((level, qx, qy), resident);
            let wholly_resident = holes.len() as i64 == i64::from(level) * i64::from(level);
            (!wholly_resident).then_some(((level, qx, qy), holes))
        })
        .collect()
}

// ── The ring ───────────────────────────────────────────────────────────────────────────────────────

struct LegacyAtlas {
    /// The registered atlas texture; owned by the ring (one reference), released on drain.
    handle: u32,
    species: Vec<TreeLodSpecies>,
}

/// One resident unit of the ring: Oblivion's single card mesh, or Fallout 3's instanced flat meshes.
pub(crate) enum LegacyTreeBlock {
    Cards(ObjectLodBlock),
    Flat(PlacementLodBlock),
}

impl LegacyTreeBlock {
    /// Whether the unit drew anything (an empty block is a "nothing here" sentinel).
    fn drew(&self) -> bool {
        match self {
            Self::Cards(block) => block.drew(),
            Self::Flat(block) => !block.entities.is_empty(),
        }
    }

    /// The cells a legacy unit left out live in its [`LegacyTreeUnit`], so the inner mask stays 0.
    fn sentinel() -> Self {
        Self::Cards(ObjectLodBlock::empty(0))
    }
}

/// One resident unit and the resident cells it was built without: empty for an Oblivion cell, which is only
/// wanted while it is not resident.
pub(crate) struct LegacyTreeUnit {
    block: LegacyTreeBlock,
    holes: Vec<(i32, i32)>,
}

/// Free one resident unit's meshes, textures and entities.
pub(crate) fn unload_legacy_tree_block(world: &mut World, ctx: &mut VulkanContext, block: &LegacyTreeBlock) {
    match block {
        LegacyTreeBlock::Cards(block) => unload_object_lod_block(world, ctx, block),
        LegacyTreeBlock::Flat(block) => unload_placement_lod_block(world, ctx, block),
    }
}

/// The legacy tree ring's streaming state, one per worldspace session.
#[derive(Default)]
pub(crate) struct LegacyTreeRing {
    /// Resident units by `(level, x, y)`: an Oblivion `.lod` cell is `(1, cx, cy)`, a Fallout 3 `.dtl` quad
    /// its authored level and south-west cell. An empty block is a sentinel for a unit that held no drawable
    /// tree, so it is not re-read every reconcile until the cells it was built without change.
    blocks: HashMap<(i32, i32, i32), LegacyTreeUnit>,
    /// Oblivion's packed billboard atlas; the outer `None` means "not built yet", the inner `None` "this
    /// worldspace has no usable billboard" (nothing draws). Fallout 3 builds none.
    atlas: Option<Option<LegacyAtlas>>,
    /// Fallout 3: the worldspace's `.dtl` files, scanned from the archive name tables once.
    dtl_files: Option<Vec<(i32, i32, i32, String)>>,
}

impl LegacyTreeRing {
    /// The resident units that drew something, as `(level, x, y)` footprint keys.
    pub(crate) fn resident_keys(&self) -> Vec<(i32, i32, i32)> {
        self.blocks.iter().filter(|(_, unit)| unit.block.drew()).map(|(&key, _)| key).collect()
    }

    /// DLOD-GATE-003 — resident full-detail cells inside a drawn unit that the unit was not built without.
    /// Each is ground where LOD trees and full trees can both stand. It reads nonzero while a unit still waits
    /// to be rebuilt for the current residency.
    pub(crate) fn full_detail_overlaps(&self, full_cells: &[(i32, i32)]) -> u32 {
        self.blocks
            .iter()
            .filter(|(_, unit)| unit.block.drew())
            .map(|(&quad, unit)| {
                full_cells
                    .iter()
                    .filter(|&&cell| quad_holds_cell(quad, cell) && unit.holes.binary_search(&cell).is_err())
                    .count() as u32
            })
            .sum()
    }

    /// DLOD-GATE-005 — this ring's moat cells ([`count_moat_cells`]). A resolved unit covers its footprint,
    /// drawn or not, as in the `.btt` ring. On Fallout 3 a cell outside every authored `.dtl` quad is not a gap,
    /// and a ring that wants nothing (DLOD-BAND-007), or has not scanned its files yet, has none. Every cell an
    /// Oblivion ring wants has to resolve; one with no `.lod` file resolves to a sentinel.
    pub(crate) fn moat_cells(
        &self,
        game: GameKind,
        resident: &HashSet<(i32, i32)>,
        player: (i32, i32),
        full_detail_radius: i32,
    ) -> u32 {
        let (Some(family), Some(range)) = (legacy_tree_family(game), legacy_tree_range_cells(game)) else {
            return 0;
        };
        let covered: Vec<(i32, i32, i32)> = self.blocks.keys().copied().collect();
        let files = match family {
            LegacyTreeFamily::OblivionLod => None,
            LegacyTreeFamily::FalloutDtl if range <= full_detail_radius => return 0,
            LegacyTreeFamily::FalloutDtl => match &self.dtl_files {
                Some(files) => Some(files),
                None => return 0,
            },
        };
        count_moat_cells(resident, &covered, player, range, QUAD_EDGE_CELLS, |cx, cy| {
            files.is_some_and(|files| {
                !files.iter().any(|&(level, qx, qy, _)| quad_holds_cell((level, qx, qy), (cx, cy)))
            })
        })
    }

    /// Forget everything cached and hand back the resident blocks and the atlas handle for the caller to
    /// release (worldspace teardown).
    pub(crate) fn drain(&mut self) -> (Vec<LegacyTreeBlock>, Option<u32>) {
        self.dtl_files = None;
        let atlas = self.atlas.take().flatten().map(|a| a.handle);
        (self.blocks.drain().map(|(_, unit)| unit.block).collect(), atlas)
    }
}

/// Build the worldspace's billboard atlas and register it as a texture. `None` when nothing usable packs.
fn build_atlas(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    worldspace: &str,
    trees: &HashMap<u32, byroredux_plugin::esm::records::TreeRecord>,
) -> Option<LegacyAtlas> {
    let sources = gather_billboards(trees, tex_provider);
    let packed = pack_billboards(&sources)?;
    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
    // Keyed by the worldspace: every streaming teardown releases the atlas and the next ring
    // builds it again, into the same bindless slot (#7730).
    let key = format!("tree-lod-atlas:{}", worldspace.to_ascii_lowercase());
    match ctx
        .texture_registry
        .register_rgba_keyed(upload_ctx, &key, packed.width, packed.height, &packed.pixels)
    {
        Ok(handle) => {
            log::info!(
                "Tree-LOD billboard atlas: {} species in {}x{} texels",
                packed.species.len(),
                packed.width,
                packed.height
            );
            Some(LegacyAtlas { handle, species: packed.species })
        }
        Err(e) => {
            log::warn!("Tree-LOD billboard atlas upload failed: {e}");
            None
        }
    }
}

/// Stream the Oblivion `.lod` tree cells / Fallout 3 `.dtl` quads around the player.
///
/// Returns `true` when every desired unit is resident or known missing. Reclaims are immediate; entering
/// units consume [`LodWorkBudget`] units and upload through the `Prop` admission tier (DLOD-PERF-001/-002).
pub(crate) fn stream_legacy_tree_lod_blocks(
    world: &mut World,
    ctx: &mut VulkanContext,
    input: &LodReconcileInput<'_>,
    ring: &mut LegacyTreeRing,
    budget: &mut LodWorkBudget,
) -> bool {
    let wctx = input.wctx;
    let game = wctx.record_index.game;
    let (Some(family), Some(range)) = (legacy_tree_family(game), legacy_tree_range_cells(game)) else {
        return true;
    };
    let tex_provider = input.tex_provider;
    // Oblivion's cards need the billboard atlas; Fallout 3 draws authored meshes and needs none.
    let (atlas_handle, species) = if family == LegacyTreeFamily::OblivionLod {
        if ring.atlas.is_none() {
            let worldspace = wctx.lod_worldspace_key();
            ring.atlas = Some(build_atlas(ctx, tex_provider, worldspace, &wctx.record_index.trees));
        }
        let Some(Some(atlas)) = ring.atlas.as_ref() else {
            return true;
        };
        (atlas.handle, atlas.species.clone())
    } else {
        (0, Vec::new())
    };
    let player = input.player_grid;
    let resident_full = input.resident_full_cells;

    // The units the ring wants, each with the cells to build it without: Oblivion cells that are not resident,
    // Fallout 3 quads that are not wholly resident (DLOD-TREE-008).
    let wanted: HashMap<(i32, i32, i32), Vec<(i32, i32)>> = match family {
        LegacyTreeFamily::OblivionLod => placement_lod_cells_in_radius(player, resident_full, range)
            .into_iter()
            .map(|(cx, cy)| ((1, cx, cy), Vec::new()))
            .collect(),
        LegacyTreeFamily::FalloutDtl => {
            let ws = wctx.lod_worldspace_key().to_ascii_lowercase();
            let files = ring.dtl_files.get_or_insert_with(|| dtl_files_of(tex_provider.all_archive_names(), &ws));
            wanted_dtl_quads(files, player, range, input.full_detail_radius, resident_full)
        }
    };
    let keep: HashSet<(i32, i32, i32)> = wanted.keys().copied().collect();

    let mut unloaded = 0usize;
    // A unit built without a different set of resident cells is dropped and built again, sentinels included.
    let stale = keys_with_stale_holes(&ring.blocks, |unit| &unit.holes, |key| {
        wanted.get(key).cloned().unwrap_or_default()
    });
    for key in stale {
        if let Some(unit) = ring.blocks.remove(&key)
            && unit.block.drew()
        {
            unload_legacy_tree_block(world, ctx, &unit.block);
            unloaded += 1;
        }
    }
    unloaded += retain_resident(&mut ring.blocks, &keep, |unit| {
        if unit.block.drew() {
            unload_legacy_tree_block(world, ctx, &unit.block);
            true
        } else {
            false
        }
    });

    let mut candidates: Vec<(i32, i32, i32)> =
        keep.into_iter().filter(|key| !ring.blocks.contains_key(key)).collect();
    candidates.sort_unstable_by_key(|&(level, x, y)| (quad_min_chebyshev(x, y, level, player), level, x, y));
    let mut spawned = 0usize;
    let mut gate = LodLoadGate::new(candidates.len());
    for &key in &candidates {
        if !gate.admit(budget, ctx.mesh_registry.prop_geometry_admission_open()) {
            break;
        }
        let holes = wanted.get(&key).cloned().unwrap_or_default();
        let block = match spawn_legacy_tree_unit(world, ctx, input, family, key, &holes, atlas_handle, &species) {
            Some(block) => block,
            // A pool refusal is not a missing unit: no sentinel.
            None if gate.miss(budget, ctx.mesh_registry.prop_geometry_admission_open()) => LegacyTreeBlock::sentinel(),
            None => break,
        };
        if block.drew() {
            spawned += 1;
        }
        ring.blocks.insert(key, LegacyTreeUnit { block, holes });
    }

    let complete = gate.complete();
    if complete && spawned + unloaded > 0 {
        log::info!(
            "Legacy tree-LOD ring @cell ({},{}): +{} units, -{} unloaded ({} tracked)",
            player.0,
            player.1,
            spawned,
            unloaded,
            ring.blocks.len(),
        );
    }
    complete
}

/// Read one unit's trees and spawn it, leaving out the trees in `holes`.
#[allow(clippy::too_many_arguments)]
fn spawn_legacy_tree_unit(
    world: &mut World,
    ctx: &mut VulkanContext,
    input: &LodReconcileInput<'_>,
    family: LegacyTreeFamily,
    (level, x, y): (i32, i32, i32),
    holes: &[(i32, i32)],
    atlas_handle: u32,
    species: &[TreeLodSpecies],
) -> Option<LegacyTreeBlock> {
    let wctx = input.wctx;
    let tex_provider = input.tex_provider;
    match family {
        LegacyTreeFamily::OblivionLod => {
            let path = placement_lod_cell_path(
                &wctx.worldspace_key,
                wctx.lod_worldspace_key(),
                x,
                y,
                |path| tex_provider.has_mesh_exact(path),
            )?;
            let bytes = tex_provider.extract_mesh_exact(&path)?;
            let groups = match parse_placement_lod(&bytes) {
                Ok(groups) => groups,
                Err(e) => {
                    log::warn!("Tree-LOD '{path}' parse failed: {e}");
                    return None;
                }
            };
            let trees = &wctx.record_index.trees;
            let instances = oblivion_tree_instances(&groups, |form| trees.contains_key(&form));
            let mesh = build_tree_lod_mesh(&instances, species);
            if mesh.indices.is_empty() {
                return None;
            }
            ctx.allocator.as_ref()?;
            // The ring owns the atlas reference, so the block carries none (texture_handle 0 is never
            // released).
            let name = format!("<tree-lod billboard atlas {}>", wctx.lod_worldspace_key());
            let mut block = spawn_tree_lod_mesh(world, ctx, &mesh, atlas_handle, Some(name), &path, 0)?;
            block.texture_handle = 0;
            if mesh.skipped > 0 {
                log::debug!(
                    "Tree-LOD '{path}': {} trees drawn, {} skipped (no usable species)",
                    instances.len() - mesh.skipped,
                    mesh.skipped
                );
            }
            Some(LegacyTreeBlock::Cards(block))
        }
        LegacyTreeFamily::FalloutDtl => {
            let ws = wctx.lod_worldspace_key().to_ascii_lowercase();
            let path = format!("meshes\\landscape\\lod\\{ws}\\trees\\{ws}.level{level}.x{x}.y{y}.dtl");
            let bytes = tex_provider.extract_mesh_exact(&path)?;
            let trees = match parse_dtl(&bytes) {
                Ok(trees) => trees,
                Err(e) => {
                    log::warn!("Tree-LOD '{path}' parse failed: {e}");
                    return None;
                }
            };
            let cells = &wctx.record_index.cells;
            let trees = drop_dtl_trees_in_cells(&trees, holes);
            let groups = dtl_placement_groups(&trees, |refr| {
                cells.locate_refr(refr).map(|(_, placed)| placed.base_form_id)
            });
            spawn_placement_groups(world, ctx, tex_provider, wctx, &groups, &|model_path: &str| {
                let flat = lod_flat_nif_path(model_path)?;
                tex_provider.extract_mesh_exact(&flat).map(|bytes| (flat, bytes))
            })
            .map(LegacyTreeBlock::Flat)
        }
    }
}

/// Release the atlas the ring owned, after its blocks were unloaded (worldspace teardown).
pub(crate) fn release_legacy_tree_atlas(ctx: &mut VulkanContext, atlas: Option<u32>) {
    if let Some(handle) = atlas {
        release_lod_gpu_resources(ctx, &[], &[handle]);
    }
}

#[cfg(test)]
#[path = "tree_lod_legacy_tests.rs"]
mod tests;
