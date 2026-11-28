//! `SptScene → ImportedScene` adapter.
//!
//! Reuses the engine-wide [`byroredux_nif::import::ImportedScene`]
//! type so `byroredux/src/scene.rs`'s spawn path can consume `.spt`
//! output with zero new code paths. Same shape: `Vec<ImportedNode>`,
//! `Vec<ImportedMesh>`, no particle emitters / no embedded
//! animations.
//!
//! ## What lands today (Phase 1.4 first ship)
//!
//! This importer ships the **placeholder fallback** described in the
//! SpeedTree compatibility plan's section 1.7: a single yaw-billboard quad.
//! Strictly better than treeless cells:
//!
//! - **Texture** comes from (in priority order): the tree's whole-plant
//!   image `textures\trees\billboards\<stem>.dds`, when the caller found
//!   it ([`SptImportParams::billboard_texture`]); else the TREE record's
//!   `ICON`; else the `.spt` file's first relative leaf-texture tag
//!   (`4003`; absolute exporter paths are rejected, leaving the renderer's
//!   missing-texture placeholder reachable). The two leaf sources are
//!   sheets of detached foliage, not pictures of a tree: stretched over the
//!   quad they draw a crown with no trunk (Oblivion) or bare twig sprays
//!   (the Fallout wasteland shrubs).
//! - **Size** follows the TREE metadata precedence used by the live
//!   importer: `OBND` extents, then `BNAM` width/height, then an
//!   `MODB` radius-derived 1:2 silhouette, and finally the 256 × 512
//!   game-unit default. With the whole-plant image the quad takes `BNAM`'s
//!   width-to-height ratio, which the image is framed to, at the `OBND`
//!   height (or `BNAM`'s own height without `OBND`). Every source is
//!   clamped to the safe `[16, 8192]` band.
//! - **Billboard mode** is `BsRotateAboutUp` (yaw-to-camera) — the
//!   correct choice for tree imposters per the rendering plan.
//! - **Alpha** is alpha-test (cutout) at threshold `0.5`. Leaf
//!   billboards in vanilla content always use cutout, never blend.
//! - **Two-sided** is on, since the billboard rotates and we want
//!   both faces visible from any camera angle.
//!
//! ## Beyond the placeholder (open — `docs/engine/exal-trees.md` §3)
//!
//! There is no geometry to decode. `.spt` is a procedural tree
//! *definition* (parameters, BezierSpline curves, texture names), not a
//! geometry container: the 2026-09-07 dissection (#3808,
//! `crates/spt/docs/format-notes.md`) found the parameter TLV stream
//! continuing past `tail_offset`, and no file large enough to hold baked
//! meshes. `exal-trees.md` §3's re-scoping note leaves three directions
//! open, with the choice deliberately unmade:
//!
//! - Generate branch / frond / leaf-card geometry from the authored
//!   parameters — blocked on dictionarying the 14 000–22 000 tag bands.
//! - Keep the billboard permanently, which is what ships today.
//! - Source tree geometry outside `.spt` (Skyrim+ bakes trees into
//!   `BSTreeNode` NIFs; whether that serves pre-Skyrim content is its own
//!   question).
//!
//! Separately, `BezierSpline` curves could become typed wind-response data
//! on a per-tree component (consumed by [`SptImportParams::wind`]). Any of
//! these plugs in here without changing the public signature. Until then,
//! the parser-captured `wind` / `bound_radius` / `billboard_size` fields
//! below ride through onto `SptImportParams` so the silent-drop is at the
//! consumer, not the parser surface.

use std::sync::Arc;

use byroredux_core::string::{FixedString, StringPool};
use byroredux_nif::import::{
    ImportedMaterial, ImportedMesh, ImportedNode, ImportedScene, MaterialTextureSet,
};

use crate::scene::SptScene;

/// Parameters threaded through from the cell loader's TREE record to
/// the SpeedTree importer. Every field is optional — empty defaults
/// produce a generic billboard.
#[derive(Debug, Default, Clone)]
pub struct SptImportParams<'a> {
    /// Leaf texture path. Sourced from the TREE record's `ICON`
    /// sub-record. Wins over any leaf path discovered inside the `.spt`
    /// itself (mods retexture trees by re-pointing TREE ICON without
    /// rewriting the `.spt`). Used only without a
    /// [`billboard_texture`](Self::billboard_texture).
    pub leaf_texture_override: Option<&'a str>,
    /// The tree's whole-plant image,
    /// `textures\trees\billboards\<stem>.dds`. The caller sets it only
    /// when a loaded archive holds the file. It wins over both leaf sources,
    /// because the placeholder stands in for the whole tree, and it makes
    /// [`billboard_size`](Self::billboard_size) set the quad's shape.
    pub billboard_texture: Option<&'a str>,
    /// Object bounds from the TREE record's `OBND` sub-record.
    /// `(min, max)` in Bethesda Z-up game units. This is the preferred
    /// placeholder-size source; when absent, sizing falls through to
    /// `billboard_size` (BNAM), `bound_radius` (MODB), then the default.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// Currently a neutral runtime constant (`(1.0, 0.0)`), carried to the
    /// spawned SpeedTree billboard to modulate its response to the shared
    /// weather `WindField`; the atmospheric direction and gust phase remain
    /// shared with water. `TreeRecord.canopy_params` (the TREE record's
    /// `CNAM`, 8 × f32 on all three games — Oblivion, FO3, FNV, no split)
    /// is parsed but not consumed here — its field semantics aren't pinned
    /// to a citable layout yet (#3190). **Not** sourced from `BNAM` — per
    /// UESP + the TREE parser, BNAM is billboard width/height, which flows
    /// into `billboard_size` instead (see #1002).
    pub wind: Option<(f32, f32)>,
    /// FormID of the source TREE record. Useful when downstream code
    /// wants to seed per-tree variation (sway phase, leaf-tint
    /// random offset) deterministically.
    pub form_id: Option<u32>,
    /// MODB bound radius from the TREE record, in game units. Used as
    /// a per-tree size fallback when both `bounds` (OBND) and
    /// `billboard_size` (BNAM) are absent —
    /// vanilla Oblivion ships MODB on 100 % of TREE records and OBND
    /// on none, while FO3/FNV ship OBND on 100 % and MODB on none
    /// (corpus stats 2026-05-13). Resolving to a billboard size:
    /// width ≈ R, height ≈ 2R (matches the existing default's 1:2
    /// ratio; verified against the Oblivion MODB range 157–3621).
    /// **This tier is reached by 0 vanilla records in any game** (audit
    /// 2026-08-30): Oblivion also ships BNAM on 100 % of `.spt`-bearing
    /// TREE records, and BNAM sits above MODB in `compute_billboard_size`'s
    /// precedence, so BNAM wins every vanilla Oblivion tree. Whether
    /// Oblivion *should* size from BNAM or MODB is an open format
    /// question (BNAM-chosen height is ~41% of the MODB-derived height on
    /// the measured corpus) — not resolved by this comment; see #3740.
    pub bound_radius: Option<f32>,
    /// BNAM billboard width/height. Present on 100% of vanilla
    /// `.spt`-bearing TREE records across Oblivion, FO3 and FNV — not
    /// FO3/FNV-only, an earlier claim here was wrong (audit 2026-08-30).
    /// The Construction Set wiki's `Tree` page calls these the billboard
    /// dimensions, so with a [`billboard_texture`](Self::billboard_texture)
    /// their ratio shapes the quad (FO3 `OasisElm02`: 1551 × 815 image
    /// frame against an 866-wide OBND). Otherwise used as a fallback below
    /// OBND but above MODB. Its **height** is not preferred over OBND: corpus check
    /// on FNV/FO3 (#1002, 2026-05-13) showed BNAM encodes a
    /// distance-imposter quad size that *clamps* tall trees — e.g.
    /// `WhiteOak01` OBND `802×1567` vs BNAM `768×768`, `Pine01` OBND
    /// `766×1277` vs BNAM `768×768`. The placeholder stands in for
    /// the *whole* tree (not just a distance imposter), so OBND's
    /// full silhouette is the more visually accurate source. BNAM
    /// is captured for the rare mod-content case where OBND is
    /// absent but BNAM is present.
    pub billboard_size: Option<(f32, f32)>,
}

/// Default placeholder billboard size in game units (1 unit ≈ 1.4 cm).
/// 256 × 512 ≈ 3.6 m wide × 7.2 m tall — a believable middle ground
/// for FNV creosote / Joshua trees and Cyrodiil shrubs.
const DEFAULT_BILLBOARD_WIDTH: f32 = 256.0;
const DEFAULT_BILLBOARD_HEIGHT: f32 = 512.0;

/// Safe band for a placeholder billboard extent, in game units. Below the
/// floor a tree is a 1-pixel mosquito; above the ceiling it is a
/// floor-to-skybox planet. Named (#3529) because the band is now enforced by
/// one helper rather than six inline `clamp` calls.
const MIN_BILLBOARD_EXTENT: f32 = 16.0;
const MAX_BILLBOARD_EXTENT: f32 = 8192.0;

/// Clamp one billboard extent into the safe band, rejecting non-finite input.
///
/// #3529 — `f32::clamp` is **NaN-transparent**: it returns `self` unchanged
/// when `self` is NaN, so a bare `clamp` is not the corrupt-input guard this
/// module's docs claimed it was. BNAM is the one tier fed by a raw
/// unvalidated `f32` read off disk (`plugin`'s `parse_tree` does no
/// finiteness check), and a NaN width propagates into the quad's vertex
/// positions, `local_bound_center`/`local_bound_radius`, the ECS
/// `LocalBound`, the parent-fold `WorldBound`, frustum-cull comparisons and
/// ultimately a static BLAS build — undefined behaviour on the Vulkan side,
/// not just a visual artifact.
///
/// Returning `Option` rather than substituting a value keeps the tier
/// precedence honest: a non-finite field falls through to the next tier
/// exactly as an absent one does, instead of silently winning with a
/// fabricated size. Same shape as the MODB tier's existing `> 0.0` filter,
/// which already rejects NaN — the pattern was applied inconsistently rather
/// than deliberately omitted. Sibling of #3194, the identical NaN class in
/// `apply_speedtree_wind`'s gust.
fn clamp_billboard_extent(value: f32) -> Option<f32> {
    value.is_finite().then(|| {
        value
            .abs()
            .clamp(MIN_BILLBOARD_EXTENT, MAX_BILLBOARD_EXTENT)
    })
}

/// `BillboardMode::BsRotateAboutUp` — yaw-to-camera with no pitch.
/// Mirrors `crates/core/src/ecs/components/billboard.rs` enum values
/// so the engine's billboard_system picks up the correct rotation
/// behaviour on the spawned entity.
const BILLBOARD_MODE_BS_ROTATE_ABOUT_UP: u16 = 5;

/// Convert a parsed `.spt` parameter section into a renderable
/// [`ImportedScene`]. See module docs for the placeholder-fallback
/// behaviour today.
pub fn import_spt_scene(
    scene: &SptScene,
    params: &SptImportParams,
    pool: &mut StringPool,
) -> ImportedScene {
    // The whole-plant image wins. Without one: TREE.ICON, then .spt's tag 4003.
    // "First wins" on duplicate tag-4003 entries: vanilla `.spt` files
    // emit at most one leaf texture tag, but mod content occasionally
    // ships several. The first one is the SpeedTree exporter's primary
    // — later entries (when present) are LOD-tier alternates that the
    // placeholder doesn't render at distance anyway. See #997.
    let quad_texture: Option<String> = params
        .billboard_texture
        .or(params.leaf_texture_override)
        .map(str::to_string)
        .or_else(|| {
            scene
                .leaf_textures()
                .first()
                .copied()
                .filter(|path| is_relative_texture_path(path))
                .map(str::to_string)
        });

    let texture_handle: Option<FixedString> = quad_texture
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| pool.intern(s));

    // Compute billboard size: the image-framed rule when the whole-plant
    // image is used, else OBND → BNAM → MODB → default. OBND width tracks X and height tracks Z
    // (Bethesda Z-up; the importer converts the retained bounds to Y-up
    // below).
    let (bb_width, bb_height) = compute_billboard_size(params);

    // Keep the placement root as a plain hierarchy anchor. The renderable
    // quad carries the billboard mode itself; `billboard_system` updates its
    // `GlobalTransform` after hierarchy propagation (#3076).
    let root_node = placeholder_root_node(/* billboard */ false);

    // Single billboard quad, parented to the root.
    let mesh = placeholder_billboard_mesh(bb_width, bb_height, texture_handle);

    ImportedScene {
        nodes: vec![root_node],
        meshes: vec![mesh],
        particle_emitters: Vec::new(),
        bsx_flags: None,
        // Carry the bounds through so the cell loader can surface a
        // `LocalBound` ECS component on the spawned entity. Frustum
        // culling and tex.missing diagnostics both consume it.
        //
        // #995 — TREE.OBND is Bethesda Z-up; the engine expects Y-up.
        // Apply the same axis swap that the NIF importer applies
        // (`crates/nif/src/import/mod.rs:208-211`): (x, y, z)_zup →
        // (x, z, -y)_yup for the center, and the half-extent
        // magnitudes swap as `(x, z, y)` since they're unsigned. The
        // center swap routes through the canonical
        // `byroredux_core::math::coord::zup_to_yup_pos` helper so the
        // SpeedTree path can't drift from the NIF / REFR import
        // boundary (post-#1044 / TD3-004 consolidation).
        bs_bound: params.bounds.map(|(min, max)| {
            let cx = (min[0] + max[0]) * 0.5;
            let cy = (min[1] + max[1]) * 0.5;
            let cz = (min[2] + max[2]) * 0.5;
            let hx = (max[0] - min[0]).abs() * 0.5;
            let hy = (max[1] - min[1]).abs() * 0.5;
            let hz = (max[2] - min[2]).abs() * 0.5;
            let center_yup = byroredux_core::math::coord::zup_to_yup_pos([cx, cy, cz]);
            let half_yup = [hx, hz, hy];
            (center_yup, half_yup)
        }),
        // SpeedTree placeholders carry no Havok phantom volume.
        phantom_bounds: None,
        // SpeedTree placeholders carry no FO4-weapon-mod attach graph.
        attach_points: None,
        child_attach_connections: None,
        // SpeedTree placeholder billboards carry no furniture markers.
        furniture_markers: Vec::new(),
        embedded_clip: None,
        // SpeedTree placeholder billboards carry no Havok ragdoll.
        ragdoll: None,
        // SpeedTree placeholder billboards author no lights.
        lights: Vec::new(),
    }
}

/// Pick a billboard size for the placeholder.
///
/// Returns `(width, height)` in game units. With the whole-plant image,
/// [`image_framed_size`] decides when `BNAM` is usable. Otherwise, and for
/// the leaf-sheet quad, precedence is:
/// 1. **OBND** (`params.bounds`) — width is the X extent, height the
///    Z extent (Bethesda Z-up). FO3/FNV TREE records ship this on
///    100 % of vanilla content.
/// 2. **BNAM** (`params.billboard_size`) — billboard width × height
///    pair, present on 100% of vanilla `.spt`-bearing TREE records
///    across Oblivion, FO3 and FNV (not FO3/FNV-only). Only reached
///    when OBND is absent (#1002, corpus verification showed BNAM
///    clamps tall trees so OBND wins for our whole-tree placeholder) —
///    which on the measured corpus means every vanilla Oblivion tree,
///    since Oblivion ships no OBND.
/// 3. **MODB** (`params.bound_radius`) — sphere radius converted as
///    `(width, height) = (R, 2R)`. **Reached by 0 vanilla records in
///    any game** (audit 2026-08-30): Oblivion ships MODB on 100 % of
///    TREE records but also BNAM on 100 %, and tier 2 wins first. Matches
///    the existing 256×512 default's 1:2 ratio; kept for mod content
///    that authors MODB without BNAM.
/// 4. **Default** — 256 × 512. Only reaches mod content with no
///    fields authored.
///
/// All paths clamp to the `[16, 8192]` band so corrupt input can't
/// produce a 1-pixel mosquito or a floor-to-skybox planet-sized
/// billboard — and, since #3529, a *non-finite* field falls through to
/// the next tier rather than clamping to itself (`f32::clamp` passes NaN
/// straight through). See [`clamp_billboard_extent`].
fn compute_billboard_size(params: &SptImportParams) -> (f32, f32) {
    if params.billboard_texture.is_some()
        && let Some(size) = image_framed_size(params)
    {
        return size;
    }
    // Every tier goes through `clamp_billboard_extent`, so a non-finite
    // field falls through instead of poisoning the quad (#3529). OBND
    // reaches the cell route as `i16`→`f32` and cannot be NaN today, but
    // `SptImportParams` is public and the guard costs nothing.
    if let Some((min, max)) = params.bounds
        && let (Some(width), Some(height)) = (
            clamp_billboard_extent(max[0] - min[0]),
            clamp_billboard_extent(max[2] - min[2]),
        ) {
            return (width, height);
        }
    if let Some((w, h)) = params.billboard_size
        && let (Some(width), Some(height)) = (clamp_billboard_extent(w), clamp_billboard_extent(h))
        {
            return (width, height);
        }
    if let Some(r) = params.bound_radius.filter(|r| *r > 0.0)
        && let (Some(width), Some(height)) =
            (clamp_billboard_extent(r), clamp_billboard_extent(2.0 * r))
        {
            return (width, height);
        }
    (DEFAULT_BILLBOARD_WIDTH, DEFAULT_BILLBOARD_HEIGHT)
}

/// Quad size for the whole-plant image: `BNAM`'s width-to-height ratio, which
/// the image is framed to, at the `OBND` height (`BNAM`'s own height without
/// one). Keeping the OBND height leaves tree heights as the leaf-sheet quad
/// had them. Most vanilla FO3 trees author the two heights equal; `Pine01`
/// and `WhiteOak01` do not, and which height the original gives their near
/// model is unverified. `None` without a positive, finite `BNAM`.
fn image_framed_size(params: &SptImportParams) -> Option<(f32, f32)> {
    let (frame_width, frame_height) = params
        .billboard_size
        .filter(|(w, h)| w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0)?;
    let height = params
        .bounds
        .map(|(min, max)| max[2] - min[2])
        .filter(|h| h.is_finite() && *h > 0.0)
        .unwrap_or(frame_height);
    Some((
        clamp_billboard_extent(height * (frame_width / frame_height))?,
        clamp_billboard_extent(height)?,
    ))
}

/// Construct a minimal `ImportedNode` for the placeholder root.
fn placeholder_root_node(billboard: bool) -> ImportedNode {
    ImportedNode {
        name: Some(Arc::from("SptPlaceholderRoot")),
        translation: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: 1.0,
        parent_node: None,
        collision: None,
        billboard_mode: billboard.then_some(BILLBOARD_MODE_BS_ROTATE_ABOUT_UP),
        tree_bones: None,
        range_kind: None,
        flags: 0,
        bs_value_node: None,
        bs_ordered_node: None,
        lod_group: None,
    }
}

/// Construct a single-quad billboard mesh facing -Z, sized in
/// game units. Corner ordering is bottom-left → bottom-right →
/// top-right → top-left, with UVs `(0,1) (1,1) (1,0) (0,0)` so the
/// texture's top-left maps to the quad's top-left at sample time.
///
/// **Normal convention** (#1000): the billboard system rotates the
/// entity via `Quat::from_rotation_arc(-Z, look_dir)` — i.e. the
/// object-space `-Z` axis ends up pointing at the camera. The front
/// face of the placeholder must therefore have its normal along
/// `-Z` so the textured side renders toward the camera at the
/// rotation arc's terminal direction. Pre-#1000 the normals
/// pointed `+Z` and `two_sided: true` masked the inverted convention;
/// the indexed winding has been flipped to `[0, 3, 2, 2, 1, 0]` to
/// keep the front face CCW when viewed from -Z (matches the NIF
/// importer's billboard mesh convention).
fn placeholder_billboard_mesh(
    width: f32,
    height: f32,
    texture_path: Option<FixedString>,
) -> ImportedMesh {
    let half_w = width * 0.5;
    let positions = vec![
        [-half_w, 0.0, 0.0],    // bottom-left
        [half_w, 0.0, 0.0],     // bottom-right
        [half_w, height, 0.0],  // top-right
        [-half_w, height, 0.0], // top-left
    ];
    // The billboard rotation maps object-space -Z toward the camera.
    let normals = vec![[0.0, 0.0, -1.0]; 4];
    let uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let colors = vec![[1.0, 1.0, 1.0, 1.0]; 4];
    // Counter-clockwise when viewed from -Z.
    let indices = vec![0, 3, 2, 2, 1, 0];

    ImportedMesh {
        positions,
        colors,
        normals,
        tangents: Vec::new(),
        uvs,
        indices,
        translation: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: 1.0,
        material: ImportedMaterial {
            textures: MaterialTextureSet {
                base_color: texture_path,
                ..Default::default()
            },
            // SpeedTree leaf cards use cutout alpha and can expose either
            // face while rotating toward the camera.
            alpha_test: true,
            alpha_threshold: 0.5,
            alpha_test_func: 6,
            two_sided: true,
            // Foliage is matte/non-metallic. Resolve this here instead of
            // letting texture-name keywords misclassify leaves as wood/glass.
            metalness_override: Some(0.0),
            roughness_override: Some(0.85),
            ..Default::default()
        },
        name: Some(Arc::from("SptPlaceholderBillboard")),
        parent_node: Some(0),
        skin: None,
        local_bound_center: [0.0, height * 0.5, 0.0],
        local_bound_radius: (half_w * half_w + height * height * 0.25).sqrt(),
        flags: 0,
        bs_lod_cutoffs: None,
        bs_sub_index: None,
        bs_geometry_lod_slot: None,
        // Billboard updates operate on renderable mesh entities. Keeping the
        // mode here avoids rotating the non-renderable placement root (#3076).
        billboard_mode: Some(BILLBOARD_MODE_BS_ROTATE_ABOUT_UP),
        // #3231 — SpeedTree placeholder billboards are synthesized quads,
        // not NIF-sourced geometry; no NiGeomMorpherController to capture.
        morph_targets: None,
    }
}

/// Tag 4003 stores the exporter's authoring path. Vanilla files use absolute
/// Windows/UNC paths that cannot exist in a shipped archive. Leave those
/// values unset so the renderer's documented fallback remains reachable.
fn is_relative_texture_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.is_empty() || matches!(bytes[0], b'/' | b'\\') {
        return false;
    }
    !(bytes.len() >= 2 && bytes[1] == b':')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{SptScene, SptValue, TagEntry};

    fn empty_scene() -> SptScene {
        SptScene::default()
    }

    fn scene_with_tag(tag: u32, value: SptValue) -> SptScene {
        SptScene {
            entries: vec![TagEntry {
                tag,
                value,
                offset: 0,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn placeholder_uses_default_size_without_bounds() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams::default();
        let imported = import_spt_scene(&scene, &params, &mut pool);

        assert_eq!(imported.nodes.len(), 1, "single root placeholder");
        assert_eq!(imported.meshes.len(), 1, "single billboard quad");
        assert_eq!(
            imported.nodes[0].billboard_mode, None,
            "root is a plain anchor"
        );
        assert_eq!(
            imported.meshes[0].billboard_mode,
            Some(BILLBOARD_MODE_BS_ROTATE_ABOUT_UP),
            "renderable quad flagged as yaw-to-camera billboard",
        );
        assert!(imported.bs_bound.is_none(), "no bounds without TREE OBND");
        assert!(imported.embedded_clip.is_none());

        let mesh = &imported.meshes[0];
        // Default size: 256 wide × 512 tall.
        assert_eq!(mesh.positions[0], [-128.0, 0.0, 0.0]);
        assert_eq!(mesh.positions[2], [128.0, 512.0, 0.0]);
        // #1000 — front-face winding flipped to match the -Z normal
        // convention. Triangulation diagonal stays BL-TR (same as
        // pre-fix), but each triangle's vertex order is reversed.
        assert_eq!(mesh.indices, vec![0, 3, 2, 2, 1, 0]);
        assert!(
            mesh.material.alpha_test,
            "leaf billboards use alpha-test cutout"
        );
        assert!(
            mesh.material.two_sided,
            "billboard rotates, both faces visible"
        );
        assert!(
            !mesh.material.has_alpha,
            "alpha-test and alpha-blend are exclusive"
        );
        assert_eq!(mesh.parent_node, Some(0), "mesh is a child of node 0");
    }

    /// #1000 — front-face normal must point -Z so the billboard
    /// rotation arc (`Quat::from_rotation_arc(-Z, look_dir)`) maps
    /// the textured side to the camera. Pre-fix the normals pointed
    /// +Z and `two_sided: true` masked the inverted convention.
    #[test]
    fn placeholder_normals_point_negative_z_for_billboard_arc() {
        let mut pool = StringPool::new();
        let imported = import_spt_scene(&empty_scene(), &SptImportParams::default(), &mut pool);
        let mesh = &imported.meshes[0];
        assert_eq!(mesh.normals.len(), 4, "one normal per quad corner");
        for (i, n) in mesh.normals.iter().enumerate() {
            assert_eq!(
                n, &[0.0, 0.0, -1.0],
                "normal[{i}] must point -Z (engine convention: object -Z faces camera at rotation-arc termination)"
            );
        }
    }

    /// #1000 — index winding must be CCW when viewed from -Z so the
    /// front face is the visible side after the billboard rotation
    /// arc. Computes the geometric normal of triangle 0 (vertices 0,
    /// 3, 2 = BL, TL, TR) via the cross product and asserts the Z
    /// component is negative (i.e., facing -Z).
    #[test]
    fn placeholder_index_winding_produces_negative_z_geometric_normal() {
        let mut pool = StringPool::new();
        let imported = import_spt_scene(&empty_scene(), &SptImportParams::default(), &mut pool);
        let mesh = &imported.meshes[0];

        let i0 = mesh.indices[0] as usize;
        let i1 = mesh.indices[1] as usize;
        let i2 = mesh.indices[2] as usize;
        let p0 = mesh.positions[i0];
        let p1 = mesh.positions[i1];
        let p2 = mesh.positions[i2];
        let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        // Cross product (e1 × e2). Front face under CCW winding has
        // the cross product pointing along the front-face normal.
        let nz = e1[0] * e2[1] - e1[1] * e2[0];
        assert!(
            nz < 0.0,
            "geometric normal of triangle 0 must have negative Z (winding CCW from -Z); got nz = {nz}"
        );
    }

    #[test]
    fn placeholder_uses_obnd_bounds_when_present() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams {
            bounds: Some(([-50.0, -50.0, 0.0], [50.0, 50.0, 800.0])),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);

        let mesh = &imported.meshes[0];
        // Width = 100 (X extent), height = 800 (Z extent).
        assert_eq!(mesh.positions[0], [-50.0, 0.0, 0.0]);
        assert_eq!(mesh.positions[2], [50.0, 800.0, 0.0]);
        assert!(imported.bs_bound.is_some());
        let (center, half) = imported.bs_bound.unwrap();
        // #995 — bounds emerge in Y-up: (x, y, z)_zup → (x, z, -y)_yup.
        // Input Bethesda Z-up center `(0, 0, 400)` → Y-up `(0, 400, 0)`
        // (tall tree centred on Y-up vertical). Half-extent magnitudes
        // re-shuffle from `(50, 50, 400)` to `(50, 400, 50)` so the tall
        // axis lives on Y, matching the placeholder mesh's Y-vertical.
        assert_eq!(center, [0.0, 400.0, 0.0]);
        assert_eq!(half, [50.0, 400.0, 50.0]);
    }

    #[test]
    fn billboard_texture_wins_over_both_leaf_sources() {
        let image = "textures\\trees\\billboards\\whiteoak01.dds";
        let scene = scene_with_tag(4003, SptValue::String("trees\\insidespt.dds".to_string()));
        let mut pool = StringPool::new();
        let params = SptImportParams {
            leaf_texture_override: Some("trees\\leaves\\icon.dds"),
            billboard_texture: Some(image),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let texture = imported.meshes[0]
            .material
            .textures
            .base_color
            .and_then(|h| pool.resolve(h).map(str::to_string));
        assert_eq!(texture.as_deref(), Some(image));
    }

    /// The image is framed to BNAM, so the quad takes BNAM's ratio at the
    /// OBND height. Values are vanilla records.
    #[test]
    fn billboard_texture_shapes_the_quad_to_bnam_at_obnd_height() {
        let framed = |obnd: Option<(f32, f32)>, bnam: Option<(f32, f32)>| {
            compute_billboard_size(&SptImportParams {
                billboard_texture: Some("billboard.dds"),
                bounds: obnd.map(|(w, h)| ([-w * 0.5, -w * 0.5, 0.0], [w * 0.5, w * 0.5, h])),
                billboard_size: bnam,
                ..Default::default()
            })
        };
        // FO3 OasisElm02: equal heights, much wider than OBND.
        let elm = framed(Some((866.0, 815.0)), Some((1550.0, 815.0)));
        assert_eq!(elm, (1550.0, 815.0));
        // FO3 Pine01: square image keeps the OBND height.
        assert_eq!(framed(Some((766.0, 1277.0)), Some((768.0, 768.0))), (1277.0, 1277.0));
        // Oblivion authors no OBND: BNAM as it stands.
        assert_eq!(framed(None, Some((950.0, 950.0))), (950.0, 950.0));
        // No usable BNAM: the ordinary precedence.
        assert_eq!(framed(Some((100.0, 800.0)), None), (100.0, 800.0));
        for bad in [(0.0, 768.0), (768.0, 0.0), (f32::NAN, 768.0), (768.0, f32::INFINITY)] {
            assert_eq!(framed(Some((100.0, 800.0)), Some(bad)), (100.0, 800.0), "{bad:?}");
        }
    }

    /// The leaf-sheet quad is not framed to BNAM, so OBND still sizes it.
    #[test]
    fn leaf_sheet_quad_keeps_the_obnd_precedence() {
        let size = compute_billboard_size(&SptImportParams {
            leaf_texture_override: Some("icon.dds"),
            bounds: Some(([-433.0, -433.0, 0.0], [433.0, 433.0, 815.0])),
            billboard_size: Some((1550.0, 815.0)),
            ..Default::default()
        });
        assert_eq!(size, (866.0, 815.0));
    }

    #[test]
    fn leaf_texture_override_wins_over_spt_tag() {
        let mut pool = StringPool::new();
        let scene = scene_with_tag(4003, SptValue::String("trees\\insidespt.dds".to_string()));
        let params = SptImportParams {
            leaf_texture_override: Some("textures/treeicon.dds"),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let texture = imported.meshes[0]
            .material
            .textures
            .base_color
            .and_then(|h| pool.resolve(h).map(|s| s.to_string()));
        assert_eq!(
            texture.as_deref(),
            Some("textures/treeicon.dds"),
            "TREE.ICON override wins over .spt tag 4003",
        );
    }

    /// #1819 / SPT-NEW-05 — the placeholder billboard must classify PBR
    /// at import time (matching every NIF path) rather than leaving both
    /// overrides `None` and falling through to `classify_pbr_keyword`'s
    /// texture-path substring classifier. Pre-fix, leaf texture paths
    /// that happen to contain unrelated keyword substrings (WOOD, GLASS,
    /// …) were mis-tagged — e.g. "ShrubBoxwoodLeaves" contains "wood",
    /// and "ShrubGenericElderberryLeaves" contains "ic"+"e" across the
    /// "generIC ElderberrY" word seam, tripping the GLASS arm
    /// (roughness 0.1) and crossing the RT-reflection gate (< 0.6).
    #[test]
    fn placeholder_billboard_sets_foliage_pbr_overrides_regardless_of_texture_path() {
        let mut pool = StringPool::new();
        for leaf_path in [
            "textures/plants/shrubboxwoodleaves01.dds",
            "textures/plants/shrubgenericelderberryleavesfa01.dds",
            "textures/plants/genericleaf.dds",
        ] {
            let scene = scene_with_tag(4003, SptValue::String(leaf_path.to_string()));
            let params = SptImportParams::default();
            let imported = import_spt_scene(&scene, &params, &mut pool);
            let mesh = &imported.meshes[0];
            assert_eq!(
                mesh.material.metalness_override,
                Some(0.0),
                "leaf path {leaf_path:?} must not classify metallic"
            );
            assert_eq!(
                mesh.material.roughness_override,
                Some(0.85),
                "leaf path {leaf_path:?} must use the matte foliage default, \
                 not a keyword-collision classification (WOOD=0.7, GLASS=0.1)"
            );
        }
    }

    #[test]
    fn falls_back_to_spt_leaf_tag_when_no_override() {
        let mut pool = StringPool::new();
        let scene = scene_with_tag(4003, SptValue::String("trees\\bushleaf.dds".to_string()));
        let params = SptImportParams::default();
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let texture = imported.meshes[0]
            .material
            .textures
            .base_color
            .and_then(|h| pool.resolve(h).map(|s| s.to_string()));
        assert_eq!(texture.as_deref(), Some("trees\\bushleaf.dds"));
    }

    #[test]
    fn ignores_absolute_spt_leaf_tag_path() {
        let mut pool = StringPool::new();
        let scene = scene_with_tag(
            4003,
            SptValue::String("C:\\Hope\\IDV\\Cottonwood\\TreeLeaves.tga".to_string()),
        );
        let imported = import_spt_scene(&scene, &SptImportParams::default(), &mut pool);
        assert!(
            imported.meshes[0].material.textures.base_color.is_none(),
            "absolute exporter paths cannot resolve in game archives",
        );
    }

    #[test]
    fn empty_texture_leaves_path_unset_for_renderer_placeholder() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams::default();
        let imported = import_spt_scene(&scene, &params, &mut pool);
        assert!(
            imported.meshes[0].material.textures.base_color.is_none(),
            "no texture → leave path unset, renderer fills the magenta placeholder",
        );
    }

    /// #1002 — BNAM (billboard width × height, present on all three games)
    /// is consumed when OBND is absent but BNAM is present — every vanilla
    /// Oblivion tree, which ships no OBND (#3740). Vanilla FO3/FNV ship
    /// both fields and OBND wins.
    #[test]
    fn bnam_drives_placeholder_size_when_obnd_absent() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams {
            billboard_size: Some((300.0, 600.0)),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // Width = 300, height = 600 — straight from BNAM.
        assert_eq!(mesh.positions[0], [-150.0, 0.0, 0.0]);
        assert_eq!(mesh.positions[2], [150.0, 600.0, 0.0]);
    }

    /// #1002 — OBND wins over BNAM when both are authored. Verified
    /// against vanilla `WhiteOak01` (FNV/FO3): OBND `802×1567`, BNAM
    /// `768×768`. Pre-fix using BNAM would have rendered WhiteOak as
    /// a 768×768 stump instead of the 1567-tall tree.
    #[test]
    fn obnd_precedence_over_bnam() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams {
            // Vanilla WhiteOak01 OBND extent (rounded).
            bounds: Some(([-401.0, -401.0, 0.0], [401.0, 401.0, 1567.0])),
            // Vanilla WhiteOak01 BNAM.
            billboard_size: Some((768.0, 768.0)),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // Must size by OBND (1567 tall), not BNAM (would clamp to 768).
        assert_eq!(mesh.positions[2][1], 1567.0);
    }

    /// #1002 — corrupt BNAM (negative or oversized) clamps to the
    /// safe [16, 8192] band, mirroring the OBND/MODB clamp.
    #[test]
    fn bnam_clamps_to_safe_band() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        // Negative-w mod content (sign flip).
        let params = SptImportParams {
            billboard_size: Some((-500.0, 50_000.0)),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // |-500| = 500 stays in band; 50000 clamps to 8192.
        assert_eq!(mesh.positions[2], [250.0, 8192.0, 0.0]);
    }

    /// #3529 — `f32::clamp` is NaN-transparent, so the `[16, 8192]` band was
    /// never the corrupt-input guard the module docs claimed. BNAM is the one
    /// tier read as a raw unvalidated `f32` off disk, and a NaN there reached
    /// the quad's vertex positions, the `LocalBound` sphere and a static BLAS
    /// build. A non-finite pair must now fall through to the next tier.
    #[test]
    fn non_finite_bnam_falls_through_instead_of_producing_a_nan_quad() {
        let mut pool = StringPool::new();
        let scene = empty_scene();

        // No other tier authored → the default 256 × 512 must win.
        let params = SptImportParams {
            billboard_size: Some((f32::NAN, f32::NAN)),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        assert!(
            mesh.positions
                .iter()
                .all(|p| p.iter().all(|c| c.is_finite())),
            "a non-finite BNAM must not reach the vertex positions"
        );
        assert!(
            mesh.local_bound_center.iter().all(|c| c.is_finite())
                && mesh.local_bound_radius.is_finite(),
            "a non-finite BNAM must not reach the bounding sphere — a NaN \
             WorldBound propagates up the placement hierarchy and into BLAS"
        );
        // 256 wide × 512 tall, same corner the default-size test checks.
        assert_eq!(mesh.positions[2], [128.0, 512.0, 0.0]);

        // Infinity is the same class and must behave identically.
        let params = SptImportParams {
            billboard_size: Some((f32::INFINITY, 700.0)),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        assert_eq!(
            imported.meshes[0].positions[2],
            [128.0, 512.0, 0.0],
            "one non-finite component invalidates the pair — a half-authored \
             size is not a size"
        );

        // And the tier really does fall THROUGH rather than short-circuit to
        // the default: MODB below it still wins when it is authored.
        let params = SptImportParams {
            billboard_size: Some((f32::NAN, f32::NAN)),
            bound_radius: Some(300.0),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        assert_eq!(
            imported.meshes[0].positions[2],
            [150.0, 600.0, 0.0],
            "MODB (R, 2R) must still be reached past a non-finite BNAM"
        );
    }

    /// #1002 — precedence chain order: when OBND is absent but both
    /// BNAM and MODB are authored, BNAM wins.
    #[test]
    fn bnam_precedence_over_modb() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams {
            billboard_size: Some((400.0, 700.0)),
            bound_radius: Some(1000.0),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // BNAM wins over MODB-derived (1000, 2000).
        assert_eq!(mesh.positions[2], [200.0, 700.0, 0.0]);
    }

    /// #1001 — Oblivion TREE records ship MODB but no OBND. Pre-fix
    /// the placeholder fell back to the 256×512 default, sizing
    /// Cyrodiil pine trees like Mojave creosote bushes. Post-fix the
    /// MODB radius drives the size as `(R, 2R)`.
    #[test]
    fn modb_drives_placeholder_size_when_obnd_absent() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        // Vanilla Oblivion `TreeSugarMapleForestFA`: MODB ≈ 1931.
        let params = SptImportParams {
            bound_radius: Some(1931.0),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // width = R, height = 2R.
        assert_eq!(mesh.positions[0], [-1931.0 * 0.5, 0.0, 0.0]);
        assert_eq!(mesh.positions[2], [1931.0 * 0.5, 1931.0 * 2.0, 0.0]);
    }

    /// MODB outside the safe band must clamp like OBND does. A
    /// mod-authored MODB of 50 000 would otherwise span the entire
    /// skybox.
    #[test]
    fn modb_clamps_to_safe_band() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams {
            bound_radius: Some(50_000.0),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // Width clamps at 8192, height also at 8192 (2R = 100 000 → 8192).
        assert_eq!(mesh.positions[2][0], 8192.0 * 0.5);
        assert_eq!(mesh.positions[2][1], 8192.0);
    }

    /// OBND wins over MODB when both are present. FO3/FNV TREE records
    /// don't ship MODB so this is more of a defensive guarantee for
    /// mod content / Skyrim+ TREE records that authored both.
    #[test]
    fn obnd_precedence_over_modb() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams {
            bounds: Some(([-100.0, -100.0, 0.0], [100.0, 100.0, 1000.0])),
            bound_radius: Some(9999.0),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // Width = 200 (OBND X extent), height = 1000 (OBND Z extent).
        // MODB ignored.
        assert_eq!(mesh.positions[2], [100.0, 1000.0, 0.0]);
    }

    #[test]
    fn corrupt_obnd_clamps_size_to_safe_band() {
        let mut pool = StringPool::new();
        // Inverted bounds (max < min) are mod-content edge cases.
        let scene = empty_scene();
        let params = SptImportParams {
            bounds: Some(([1000.0, 1000.0, 1000.0], [0.0, 0.0, 0.0])),
            ..Default::default()
        };
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // .abs() recovers the magnitude, then clamp keeps us in band.
        assert!(mesh.positions[2][0] > 0.0, "positive width");
        assert!(mesh.positions[2][1] > 0.0, "positive height");
        assert!(mesh.positions[2][1] <= 8192.0, "height clamped");
    }

    #[test]
    fn local_bound_radius_encloses_quad() {
        let mut pool = StringPool::new();
        let scene = empty_scene();
        let params = SptImportParams::default();
        let imported = import_spt_scene(&scene, &params, &mut pool);
        let mesh = &imported.meshes[0];
        // Bounding sphere centred at (0, height/2, 0) must reach the
        // quad's farthest corner (top-left or top-right).
        let max_corner_dist = ((128.0_f32).powi(2) + (256.0_f32).powi(2)).sqrt();
        assert!(
            mesh.local_bound_radius >= max_corner_dist - 0.01,
            "radius {} must enclose the corner distance {}",
            mesh.local_bound_radius,
            max_corner_dist,
        );
    }

    /// `BsValueNodeData` / `BsOrderedNodeData` / `TreeBones` are
    /// only relevant for NIF-rooted Skyrim+ trees — they should be
    /// absent on every `.spt` placeholder. Pin that so a future
    /// refactor that copies fields from the NIF importer can't
    /// accidentally start populating them on the SpeedTree path.
    #[test]
    fn placeholder_clears_nif_specific_node_metadata() {
        let mut pool = StringPool::new();
        let imported = import_spt_scene(&empty_scene(), &SptImportParams::default(), &mut pool);
        let n = &imported.nodes[0];
        assert!(n.bs_value_node.is_none());
        assert!(n.bs_ordered_node.is_none());
        assert!(n.tree_bones.is_none());
        assert!(n.range_kind.is_none());
        assert!(n.collision.is_none());
    }
}
