//! NIF-to-ECS import — converts a parsed NifScene into meshes and nodes.
//!
//! Walks the NiNode scene graph tree, preserving hierarchy as `ImportedNode`
//! entries with parent indices. Produces `ImportedMesh` per geometry leaf and
//! `ImportedNode` per NiNode. Transforms are local (relative to parent).
//!
//! The output is GPU-agnostic: `ImportedMesh` contains plain `Vec<Vertex>`
//! and `Vec<u32>` data ready for upload via `MeshRegistry::upload()`.

mod attach_light;
pub mod collision;
mod coord;
mod material;
pub(crate) mod mesh;
pub mod precombine;
mod transform;
pub(crate) mod units;
mod walk;

// Re-export the public material capture types so `ImportedMesh`'s
// `effect_shader` field can name `BsEffectShaderData` without leaking
// the internal module path.
pub use attach_light::{find_attach_light_offset, find_projectile_node_offset, ATTACH_LIGHT_NODE, PROJECTILE_NODE};
pub use material::{
    canonical_shader_type, is_character_skin_texture, slot_to_colocated_role, slot_to_role, unrouted_texture_slot_bindings,
    BsEffectShaderData, NoLightingFalloff, ShaderTypeFields, TextureRole, TextureSlotContext,
    TextureSlotLayout,
};
pub use material::slot_role::bs_lighting;

use crate::scene::NifScene;
use crate::types::NiTransform;
use byroredux_core::string::StringPool;

// Cfg-test imports are reachable from the child `test_support` /
// `tests` modules through `use super::*;`.
#[cfg(test)]
use byroredux_core::string::FixedString;
#[cfg(test)]
use std::sync::Arc;

/// Callback for resolving Starfield external `.mesh` companion files (SF-D4-02).
///
/// Implementations look up the raw bytes of an external mesh file by its
/// archive-relative path (e.g. `"geometries/abc/abc.mesh"`). Returns `None`
/// when the file is not available (stripped archive, wrong BA2 chain, etc.).
///
/// The NIF importer calls this for each `BSGeometry` LOD slot whose
/// `mesh_name` reference is external. When `None` is returned the LOD slot
/// is silently skipped — existing callers that don't need Starfield mesh
/// support pass `None` for the resolver and take the same path.
pub trait MeshResolver {
    fn resolve(&self, mesh_name: &str) -> Option<Vec<u8>>;
}

mod types;

// Re-export every public type produced by the import pipeline so
// downstream callers keep importing them through `crate::import::*`.
pub use types::*;

/// Test-only helpers for the FixedString migration (#609 / D6-NEW-01).
/// Sibling test modules across the import tree resolve mesh paths via
/// these so per-test boilerplate stays minimal.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Resolve a `FixedString` path back to a `&str` using the supplied
    /// pool. Returns `None` when the handle is `None` or the lookup
    /// misses (which would indicate the wrong pool was used).
    pub(crate) fn resolve_path(pool: &StringPool, sym: Option<FixedString>) -> Option<&str> {
        sym.and_then(|s| pool.resolve(s))
    }
}

/// Walk a parsed NIF scene flat and return every renderable particle
/// emitter (`NiParticleSystem` and friends), with NIF-local positions
/// and the nearest named ancestor's name. See #401.
pub fn import_nif_particle_emitters(scene: &NifScene) -> Vec<ImportedParticleEmitterFlat> {
    let mut out = Vec::new();
    let Some(root_idx) = scene.root_index else {
        return out;
    };
    let mut inherited_props = Vec::new();
    let mut pool = StringPool::new();
    // #5485 — one revisit bitset per entry point bounds hostile graphs.
    let mut visited = walk::new_visited(scene);
    walk::walk_node_particle_emitters_flat(
        scene,
        root_idx,
        &NiTransform::default(),
        None,
        &mut inherited_props,
        &mut pool,
        &mut visited,
        0,
        &mut out,
    );
    let scale = units::length_scale(scene);
    if scale != 1.0 {
        for emitter in &mut out {
            units::scale_vec(&mut emitter.local_position, scale);
            units::emitter_params(&mut emitter.emitter_params, scale);
            units::force_fields(&mut emitter.force_fields, scale);
        }
    }
    out
}

/// Import all renderable meshes from a parsed NIF scene, preserving hierarchy.
///
/// Returns an `ImportedScene` with nodes (NiNode hierarchy) and meshes (geometry leaves).
/// Transforms are local-space (relative to parent). Use the parent indices
/// to rebuild the hierarchy in the ECS.
///
/// `pool` interns every texture-slot path through the engine-wide
/// [`StringPool`] so `MaterialInfo` / `ImportedMesh` can carry
/// [`FixedString`] handles instead of fresh `Option<String>` heap
/// allocations on every cell load. See #609 / D6-NEW-01.
///
/// For Starfield content that uses external `.mesh` companion files,
/// pass a [`MeshResolver`] implementation that can look up the raw bytes
/// by archive-relative path. Pass `None` to skip external meshes.
pub fn import_nif_scene_with_resolver(
    scene: &NifScene,
    pool: &mut StringPool,
    resolver: Option<&dyn MeshResolver>,
) -> ImportedScene {
    import_nif_scene_impl(scene, pool, resolver)
}

/// Import all renderable meshes from a parsed NIF scene, preserving hierarchy.
///
/// Equivalent to [`import_nif_scene_with_resolver`] with no external mesh resolver.
pub fn import_nif_scene(scene: &NifScene, pool: &mut StringPool) -> ImportedScene {
    import_nif_scene_impl(scene, pool, None)
}

fn import_nif_scene_impl(
    scene: &NifScene,
    pool: &mut StringPool,
    resolver: Option<&dyn MeshResolver>,
) -> ImportedScene {
    // Pre-size the collection Vecs from the scene block count to
    // avoid the 0→4→8→…→N realloc chain during the walk (#835). Every
    // ImportedNode / ImportedMesh comes from at most one block, so
    // `blocks.len()` is a safe upper bound for `nodes`. Shapes are
    // typically ~¼ of blocks; emitters are rare (most NIFs have 0).
    // The audit accepts a slight VM-commit over-allocation in exchange
    // for zero realloc churn at typical NIF sizes.
    let cap = scene.blocks.len();
    let mut imported = ImportedScene {
        nodes: Vec::with_capacity(cap),
        meshes: Vec::with_capacity(cap / 4),
        particle_emitters: Vec::new(),
        bsx_flags: None,
        bs_bound: None,
        phantom_bounds: collision::extract_phantom_bounds(scene),
        attach_points: None,
        child_attach_connections: None,
        furniture_markers: extract_furniture_markers(scene),
        embedded_clip: crate::anim::import_embedded_animations(scene),
        ragdoll: collision::extract_ragdoll(scene),
        // Not auto-populated here — see the field doc on `ImportedScene::lights`.
        lights: Vec::new(),
    };

    // A truncated scene means at least one block was lost to a mid-parse
    // abort. The root NiNode heuristic may pick a sibling subtree
    // instead of the real root, and block refs inside descendant nodes
    // may dangle. Surface this to any caller (cell_loader, etc.) so the
    // partial import isn't silently accepted as complete. See #393.
    if scene.truncated {
        log::warn!(
            "importing truncated NIF scene — {} blocks dropped; root/refs may be incomplete",
            scene.dropped_block_count,
        );
    }

    let Some(root_idx) = scene.root_index else {
        return imported;
    };

    let mut props_stack: Vec<crate::types::BlockRef> = Vec::new();
    let mut hier_ctx = walk::HierWalkCtx {
        scene,
        inherited_props: &mut props_stack,
        out: &mut imported,
        pool,
        resolver,
        inherited_billboard: None,
        visited: &mut walk::new_visited(scene),
    };
    walk::walk_node_hierarchical(&mut hier_ctx, root_idx, None, 0);

    // Resolve extra data from the root node (BSXFlags, BSBound,
    // BSConnectPoint::Parents / Children).
    if let Some(root_block) = scene.blocks.get(root_idx)
        && let Some(node) = root_block
            .as_any()
            .downcast_ref::<crate::blocks::node::NiNode>()
        {
            for &ref_idx in &node.av.net.extra_data_refs {
                // BlockRef::NULL (`u32::MAX`) maps to `None`; non-null
                // refs to `Some(usize)`. Pre-cleanup the code did
                // `if idx < 0` on the raw `u32` (always false), tripping
                // an `unused_comparisons` warning.
                let Some(idx) = ref_idx.index() else { continue };
                if let Some(block) = scene.blocks.get(idx) {
                    if let Some(ed) = block
                        .as_any()
                        .downcast_ref::<crate::blocks::extra_data::NiExtraData>()
                        && ed.type_name == "BSXFlags" {
                            imported.bsx_flags = ed.integer_value;
                        }
                    if let Some(bb) = block
                        .as_any()
                        .downcast_ref::<crate::blocks::extra_data::BsBound>()
                    {
                        // #986 / NIF-D5-ORPHAN-B2 — convert from
                        // Gamebryo Z-up to renderer Y-up so downstream
                        // ECS consumers (frustum culling, spatial
                        // queries) see the same coordinate system as
                        // `Transform` / `GlobalTransform`. `center` is
                        // a point, `dimensions` are unsigned half-
                        // extents along axes — under the Z-up→Y-up
                        // rotation around X, the half-extent along the
                        // new Y is the old Z half-extent and the new Z
                        // half-extent is the absolute value of the old
                        // Y half-extent. Magnitudes don't change sign,
                        // so the dimensions swap is just `[x, z, y]`.
                        // #1617 — center swap through the coord SoT
                        // (bit-identical). `half_extents` is a deliberate
                        // magnitude-only axis reorder (no sign flip), so it
                        // stays inline — NOT a `zup_to_yup_pos` call.
                        let center = byroredux_core::math::coord::zup_to_yup_pos(bb.center);
                        let half_extents = [bb.dimensions[0], bb.dimensions[2], bb.dimensions[1]];
                        imported.bs_bound = Some((center, half_extents));
                    }
                    // #985 / #1594 — the FO4+ weapon-mod attach graph
                    // (`BSConnectPoint::Parents` / `Children`) is extracted
                    // after this loop via the shared public walkers, which
                    // the flat cell-loader import path reuses (its
                    // `CachedNifImport` doesn't retain the node array).
                }
            }
        }

    // #985 / #1594 — FO4+ weapon-mod attach graph. Shared with the flat
    // cell-loader import path via the public walkers below.
    imported.attach_points = extract_attach_points(scene);
    imported.child_attach_connections = extract_child_attach_connections(scene);

    units::hierarchy(scene, &mut imported);
    imported
}

/// Extract the FO4+ `BSConnectPoint::Parents` attach points authored on a
/// NIF's root node, converted from Gamebryo Z-up to renderer Y-up. `None`
/// when the NIF carries no such block.
///
/// Public so the flat cell-loader import path can call it directly — that
/// path builds a `CachedNifImport` without retaining the node array, so it
/// can't reach `ImportedScene.attach_points`. The hierarchical
/// [`import_nif_scene`] lift calls the same walker. The Z-up→Y-up
/// conversion happens here, at NIF load time, so the materialized
/// `AttachPoints` ECS component honors its documented Y-up contract and
/// composes with `Transform` / `GlobalTransform`. See #985 / #1594.
pub fn extract_attach_points(scene: &NifScene) -> Option<Vec<ImportedAttachPoint>> {
    use byroredux_core::math::coord::{zup_to_yup_pos, zup_to_yup_quat_wxyz};
    let node = root_node(scene)?;
    for &ref_idx in &node.av.net.extra_data_refs {
        let Some(idx) = ref_idx.index() else { continue };
        let Some(block) = scene.blocks.get(idx) else {
            continue;
        };
        if let Some(parents) = block
            .as_any()
            .downcast_ref::<crate::blocks::extra_data::BsConnectPointParents>()
        {
            return Some(
                parents
                    .connect_points
                    .iter()
                    .map(|cp| {
                        // `zup_to_yup_quat_wxyz` takes the NiQuaternion
                        // `(w,x,y,z)` and returns glam order `(x,y,z,w)`;
                        // `ImportedAttachPoint` / `AttachPoint.rotation` are
                        // documented `(w,x,y,z)`, so reorder XYZW → WXYZ to
                        // keep the contract (a `BsBound`-style Y-up lift).
                        let g = zup_to_yup_quat_wxyz(cp.rotation);
                        ImportedAttachPoint {
                            parent: cp.parent.clone(),
                            name: cp.name.clone(),
                            rotation: [g[3], g[0], g[1], g[2]],
                            translation: zup_to_yup_pos(cp.translation)
                                .map(|v| v * units::length_scale(scene)),
                            scale: cp.scale,
                        }
                    })
                    .collect(),
            );
        }
    }
    None
}

/// Extract the FO4+ `BSConnectPoint::Children` connections from a NIF's
/// root node — the attach-point names a modular accessory connects back to
/// on its host. `None` when the block is absent. Names are plain strings
/// (no transform), so no coordinate conversion applies. See #985 / #1594.
pub fn extract_child_attach_connections(
    scene: &NifScene,
) -> Option<ImportedChildAttachConnections> {
    let node = root_node(scene)?;
    for &ref_idx in &node.av.net.extra_data_refs {
        let Some(idx) = ref_idx.index() else { continue };
        let Some(block) = scene.blocks.get(idx) else {
            continue;
        };
        if let Some(children) = block
            .as_any()
            .downcast_ref::<crate::blocks::extra_data::BsConnectPointChildren>()
        {
            return Some(ImportedChildAttachConnections {
                point_names: children.point_names.clone(),
                skinned: children.skinned,
            });
        }
    }
    None
}

/// Extract sit/sleep/lean entry markers from every `BSFurnitureMarker`
/// block in the scene, converted from Gamebryo Z-up to renderer Y-up.
/// Empty for the overwhelming majority of meshes (non-furniture).
///
/// Scans all blocks (not just root extra-data) — mirrors the
/// [`crate::anim::import_kf`] top-level-block sweep — because the marker
/// can hang off the root node's extra-data *or* a `BSFurnitureMarkerNode`
/// child; there is normally one per furniture NIF. Vanilla authors the
/// `FurniturePosition.offset` values relative to the furniture root, so
/// they're treated as root-local (composed with the placement entity's
/// world transform downstream). Public so the flat cell-loader import
/// path can call it directly — that path drops the node array and builds
/// a `CachedNifImport`, exactly like [`extract_attach_points`]. See M41.5
/// Phase B.
pub fn extract_furniture_markers(scene: &NifScene) -> Vec<ImportedFurnitureMarker> {
    use crate::blocks::extra_data::BsFurnitureMarker;

    let mut out = Vec::new();
    for block in &scene.blocks {
        let Some(marker) = block.as_any().downcast_ref::<BsFurnitureMarker>() else {
            continue;
        };
        out.extend(marker.positions.iter().map(imported_furniture_marker));
    }
    let scale = units::length_scale(scene);
    if scale != 1.0 {
        for marker in &mut out {
            units::scale_vec(&mut marker.offset, scale);
        }
    }
    out
}

/// The `furnituremarkerXX` numbers of a bed (CS *GetFurnitureMarkerID*: "1 - 10 for beds").
const LEGACY_BED_MARKERS: std::ops::RangeInclusive<u8> = 1..=10;
/// Skyrim+ `AnimationType` for sleeping (`1` Sit, `2` Sleep, `4` Lean; `3` is undocumented and unused).
const ANIMATION_TYPE_SLEEP: u16 = 2;
/// Skyrim+ `AnimationType` for leaning.
const ANIMATION_TYPE_LEAN: u16 = 4;
/// Not a nif.xml value: a legacy position that is no seat, bed or lean spot (a work station, a child's place at a bar).
pub const ANIMATION_TYPE_OTHER: u16 = u16::MAX;

/// What a legacy `furnituremarkerXX` position is, written as a Skyrim+ `AnimationType`; `0` is the Sit default.
///
/// The CS and GECK give ranges only (*GetFurnitureMarkerID*: "1 - 10 for beds, and 11 - 20 for chairs") and say the
/// idle manager uses the number to pick the clip. The FO3 / FNV `IDLE` records are finer
/// (`scripts/idle-marker-census.py`): 19 selects wall leaning, 20 a child at a bar, 22 work-station clips, none of them
/// a chair clip (AIP-SEAT-002). 11-18 select chair, stool, pod, floor and restrained sitting.
fn legacy_marker_animation_type(position_ref: u8) -> u16 {
    match position_ref {
        r if LEGACY_BED_MARKERS.contains(&r) => ANIMATION_TYPE_SLEEP,
        19 => ANIMATION_TYPE_LEAN,
        20 | 22 => ANIMATION_TYPE_OTHER,
        _ => 0,
    }
}

/// Convert one parsed `FurniturePosition` to an [`ImportedFurnitureMarker`]:
/// offset Gamebryo Z-up → renderer Y-up, and the version-split
/// heading/animation fields to the canonical shape. Split out so the
/// coordinate + branch mapping is unit-testable without a `NifScene`.
fn imported_furniture_marker(
    pos: &crate::blocks::extra_data::FurniturePosition,
) -> ImportedFurnitureMarker {
    use crate::blocks::extra_data::FurniturePositionData;
    use byroredux_core::math::coord::zup_to_yup_pos;

    let (heading_z_radians, animation_type) = match pos.data {
        // Skyrim+/FO4: `Heading` is documented radians about +Z.
        FurniturePositionData::Modern {
            heading,
            animation_type,
            ..
        } => (Some(heading), animation_type),
        // Oblivion/FO3/FNV: ushort `Orientation` has no verified radian
        // mapping (indexes a `furnituremarkerXX.nif`), so the heading stays
        // deferred. There is no AnimationType field either; what a position
        // is comes from the `furnituremarkerXX` it refers to.
        FurniturePositionData::Legacy { position_ref_1, .. } => (None, legacy_marker_animation_type(position_ref_1)),
    };
    ImportedFurnitureMarker {
        offset: zup_to_yup_pos(pos.offset),
        heading_z_radians,
        animation_type,
    }
}

/// The scene's root `NiNode`, if it has one. Connect-point extra-data hangs
/// off the root node per the FO4 authoring convention.
fn root_node(scene: &NifScene) -> Option<&crate::blocks::node::NiNode> {
    scene
        .blocks
        .get(scene.root_index?)?
        .as_any()
        .downcast_ref::<crate::blocks::node::NiNode>()
}

/// Flat import — harness/example entry point (#5853): production code (the
/// cell loader, streaming) uses `import_nif_scene*` /
/// `import_nif_with_collision_and_resolver`; this flat form is reached from
/// `byroredux/examples/*`, the corpus tests and `#[cfg(test)]` code.
///
/// Returns one `ImportedMesh` per NiTriShape with world-space transforms
/// (parent chain composed). Meshes have `parent_node: None`.
///
/// For Starfield external mesh support pass [`import_nif_with_resolver`].
pub fn import_nif(scene: &NifScene, pool: &mut StringPool) -> Vec<ImportedMesh> {
    import_nif_impl(scene, pool, None)
}

/// Flat import with an optional external mesh resolver (SF-D4-02 Stage B).
pub fn import_nif_with_resolver(
    scene: &NifScene,
    pool: &mut StringPool,
    resolver: Option<&dyn MeshResolver>,
) -> Vec<ImportedMesh> {
    import_nif_impl(scene, pool, resolver)
}

fn import_nif_impl(
    scene: &NifScene,
    pool: &mut StringPool,
    resolver: Option<&dyn MeshResolver>,
) -> Vec<ImportedMesh> {
    // Pre-size from block count; shapes are typically ~¼ of blocks. See #835.
    let mut meshes = Vec::with_capacity(scene.blocks.len() / 4);

    let Some(root_idx) = scene.root_index else {
        return meshes;
    };

    let mut props_stack: Vec<crate::types::BlockRef> = Vec::new();
    let mut flat_ctx = walk::FlatWalkCtx {
        scene,
        inherited_props: &mut props_stack,
        out: &mut meshes,
        collisions: None,
        pool,
        resolver,
        inherited_billboard: None,
        visited: &mut walk::new_visited(scene),
    };
    walk::walk_node_flat(&mut flat_ctx, root_idx, &NiTransform::default(), 0);
    units::meshes(scene, &mut meshes);
    meshes
}

/// Walk a parsed NIF scene and extract every NiLight subclass as an
/// `ImportedLight`, positioned in world space (Y-up).
///
/// This is an independent pass from `import_nif` — callers that care
/// about lights (currently: the cell loader) run it alongside the
/// mesh import. See issue #156.
/// Extract BSXFlags from the root node's extra data. Returns 0 if absent.
/// Bit 5 (0x20) = editor marker — the NIF should not be rendered.
pub fn extract_bsx_flags(scene: &NifScene) -> u32 {
    let Some(root_idx) = scene.root_index else {
        return 0;
    };
    let Some(root_block) = scene.blocks.get(root_idx) else {
        return 0;
    };
    let Some(node) = root_block
        .as_any()
        .downcast_ref::<crate::blocks::node::NiNode>()
    else {
        return 0;
    };
    for &ref_idx in &node.av.net.extra_data_refs {
        // BlockRef::NULL (`u32::MAX`) → `None`; non-null → `Some(usize)`.
        let Some(idx) = ref_idx.index() else { continue };
        if let Some(block) = scene.blocks.get(idx)
            && let Some(ed) = block
                .as_any()
                .downcast_ref::<crate::blocks::extra_data::NiExtraData>()
                && ed.type_name == "BSXFlags" {
                    return ed.integer_value.unwrap_or(0);
                }
    }
    0
}

/// The behavior-graph project a NIF names (`BSBehaviorGraphExtraData` on the
/// root node), relative to `meshes\\` — Skyrim's animated props (levers, doors,
/// traps) run a Havok behavior graph from it. `None` when the root authors none.
pub fn extract_behavior_graph_file(scene: &NifScene) -> Option<String> {
    let root_block = scene.blocks.get(scene.root_index?)?;
    let node = root_block.as_any().downcast_ref::<crate::blocks::node::NiNode>()?;
    node.av.net.extra_data_refs.iter().find_map(|reference| {
        let block = scene.blocks.get(reference.index()?)?;
        let extra = block
            .as_any()
            .downcast_ref::<crate::blocks::extra_data::BsBehaviorGraphExtraData>()?;
        extra.behaviour_graph_file.as_ref().map(|file| file.to_string()).filter(|file| !file.is_empty())
    })
}

/// Extract `NiAVObject.flags` from the root NiNode. Returns 0 if the
/// scene has no root or the root is not a NiNode (e.g. a malformed NIF
/// with no scene graph). Mirrors [`extract_bsx_flags`] — captured at
/// import time so the cell-loader spawn site can attach a `SceneFlags`
/// ECS row on the placement root without re-walking the scene. See #1235
/// / LC-D1-NEW-01. `APP_CULLED` (bit 0) is already filtered import-side
/// in `walk/mod.rs`, so callers don't need to re-check it.
pub fn extract_root_flags(scene: &NifScene) -> u32 {
    let Some(root_idx) = scene.root_index else {
        return 0;
    };
    let Some(root_block) = scene.blocks.get(root_idx) else {
        return 0;
    };
    if let Some(node) = root_block
        .as_any()
        .downcast_ref::<crate::blocks::node::NiNode>()
    {
        return node.av.flags;
    }
    0
}

pub fn import_nif_lights(scene: &NifScene) -> Vec<ImportedLight> {
    let mut lights = Vec::new();
    let Some(root_idx) = scene.root_index else {
        return lights;
    };
    // #5485 — one revisit bitset per entry point bounds hostile graphs.
    let mut visited = walk::new_visited(scene);
    walk::walk_node_lights(scene, root_idx, &NiTransform::default(), &mut visited, 0, &mut lights);
    let scale = units::length_scale(scene);
    if scale != 1.0 {
        for light in &mut lights {
            units::scale_vec(&mut light.translation, scale);
            light.radius *= scale;
        }
    }
    lights
}

/// Walk a parsed scene graph and surface every `NiTextureEffect`
/// projection (env map / projected light / projected shadow / fog) as
/// an [`ImportedTextureEffect`] with world-space pose + resolved
/// affected-node names + interned texture path. Mirrors
/// [`import_nif_lights`] for the `NiDynamicEffect` sibling that wasn't
/// previously imported. See #891.
///
/// Phase 1 capture only — the renderer-side projector pass is deferred.
/// Vanilla Oblivion / FO3 / FNV ship a small handful of these per
/// cell (sun gobos, light cookies, magic-FX env maps); Skyrim+ /
/// FO4 land most of the same effect surface through dedicated
/// `BSEffectShaderProperty` / `BSLightingShaderProperty` shader
/// variants and rarely use `NiTextureEffect` directly.
pub fn import_nif_texture_effects(
    scene: &NifScene,
    pool: &mut StringPool,
) -> Vec<ImportedTextureEffect> {
    let mut effects = Vec::new();
    let Some(root_idx) = scene.root_index else {
        return effects;
    };
    // #5485 — one revisit bitset per entry point bounds hostile graphs.
    let mut visited = walk::new_visited(scene);
    walk::walk_node_texture_effects(
        scene,
        root_idx,
        &NiTransform::default(),
        &mut visited,
        0,
        pool,
        &mut effects,
    );
    let scale = units::length_scale(scene);
    if scale != 1.0 {
        for effect in &mut effects {
            units::scale_vec(&mut effect.translation, scale);
        }
    }
    effects
}

/// Flat import with collision data — harness/example/test entry point
/// (#5853); production collision extraction runs
/// `import_nif_with_collision_and_resolver`.
///
/// Like `import_nif()`, returns world-space meshes (flat, no hierarchy).
/// Additionally extracts collision shapes from NiNodes, returning them
/// in world space alongside the geometry.
pub fn import_nif_with_collision(
    scene: &NifScene,
    pool: &mut StringPool,
) -> (Vec<ImportedMesh>, Vec<ImportedCollision>) {
    import_nif_with_collision_impl(scene, pool, None)
}

/// Flat import with collision data and an optional external mesh resolver (SF-D4-02).
pub fn import_nif_with_collision_and_resolver(
    scene: &NifScene,
    pool: &mut StringPool,
    resolver: Option<&dyn MeshResolver>,
) -> (Vec<ImportedMesh>, Vec<ImportedCollision>) {
    import_nif_with_collision_impl(scene, pool, resolver)
}

fn import_nif_with_collision_impl(
    scene: &NifScene,
    pool: &mut StringPool,
    resolver: Option<&dyn MeshResolver>,
) -> (Vec<ImportedMesh>, Vec<ImportedCollision>) {
    // Pre-size from block count: shapes are ~¼ of blocks, collision
    // blocks are rare (most NIFs carry 0-3 bhk* shapes — small floor
    // is enough to avoid the first realloc). See #835.
    let cap = scene.blocks.len();
    let mut meshes = Vec::with_capacity(cap / 4);
    let mut collisions = Vec::with_capacity(cap / 16);

    let Some(root_idx) = scene.root_index else {
        return (meshes, collisions);
    };

    let mut props_stack: Vec<crate::types::BlockRef> = Vec::new();
    let mut flat_ctx = walk::FlatWalkCtx {
        scene,
        inherited_props: &mut props_stack,
        out: &mut meshes,
        collisions: Some(&mut collisions),
        pool,
        resolver,
        inherited_billboard: None,
        visited: &mut walk::new_visited(scene),
    };
    walk::walk_node_flat(&mut flat_ctx, root_idx, &NiTransform::default(), 0);
    units::meshes(scene, &mut meshes);
    let scale = units::length_scale(scene);
    if scale != 1.0 {
        for collision in &mut collisions {
            units::scale_vec(&mut collision.translation, scale);
        }
    }
    (meshes, collisions)
}

#[cfg(test)]
mod tests;
