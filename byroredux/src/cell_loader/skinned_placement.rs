//! Cell-placed skinned content (`docs/prd/cell-skinned-statics.md`, #7536 / #7741).
//!
//! A placed model with a skin is bound only when something moves its bones (a behavior graph, or a
//! NIF sequence or controller that targets a bone or a bone's ancestor) and every mesh binds fully.
//! Everything else keeps the flat rigid spawn. Both answers are properties of the model, so they are
//! settled once, when the NIF is parsed: the vertices upload with bone weights only for a model that
//! will carry a `SkinnedMesh`, because a weighted vertex without one draws through the identity
//! palette slot, near the world origin.
//!
//! The binding itself is the loose-NIF path's `attach_nif_skin_binding`, fed the name map of the
//! placement's node tree ([`super::graph_nodes`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use byroredux_core::animation::{AnimationClipRegistry, AnimationPlayer, AnimationStack};
use byroredux_core::ecs::components::skinned_mesh::MAX_BONES_PER_MESH;
use byroredux_core::ecs::storage::Component;
use byroredux_core::ecs::{EntityId, HierarchyTraversalGuard, Parent, SparseSetStorage, World};
use byroredux_core::string::{FixedString, StringPool};
use byroredux_nif::anim::AnimationClip;
use byroredux_nif::import::{ImportedCollision, ImportedMesh, ImportedNode};
use byroredux_nif::scene::NifScene;

use super::graph_nodes::{self, Decline, GraphNodes, SpawnedNodes};
use super::nif_import_registry::NifImportRegistry;
use super::spawn::mesh_instance::morph_targets;
use crate::scene::NodeByName;

/// Why an in-scope model keeps the rigid spawn (CSS-FALL-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Fallback {
    /// A bone or skeleton root with no node in the model.
    UnresolvedBone(Arc<str>),
    NodeTreeDeclined(Decline),
    /// A mesh with more bones than `MAX_BONES_PER_MESH`.
    BonesOverCeiling(usize),
}

impl Fallback {
    /// The report line's reason (CSS-FALL-002).
    pub(super) fn reason(&self) -> String {
        match self {
            Self::UnresolvedBone(name) => format!("unresolved-bone {name}"),
            Self::NodeTreeDeclined(decline) => format!("node-tree-declined {}", decline.reason()),
            Self::BonesOverCeiling(count) => format!("bones-over-ceiling {count}"),
        }
    }
}

/// What the cell spawn does with an in-scope skinned model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CellSkin {
    Bound,
    Fallback(Fallback),
}

/// Whether a placement of a model with this decision binds. The vertex upload (bone weights) and the
/// bone map (`SkinnedMesh`) both ask here, so one cannot happen without the other.
pub(super) fn binds(skin: Option<&CellSkin>) -> bool {
    matches!(skin, Some(CellSkin::Bound))
}

/// The names a placement's skins bind against: its node entities, and only where the model bound.
pub(super) fn bone_map(
    nodes: Option<&(&GraphNodes, SpawnedNodes)>,
    skin: Option<&CellSkin>,
    placement_root: EntityId,
) -> Option<NodeByName> {
    let (graph, spawned) = nodes.filter(|_| binds(skin))?;
    Some(spawned.by_name(graph, placement_root))
}

/// What one spawned mesh of a placement needs beside its draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MeshExtras {
    /// A GPU morph slot: the renderer reads one only through a `SkinnedMesh` (CSS-BIND-003).
    pub(super) morph_slot: bool,
    /// A handle-keyed static BLAS: a bound mesh is traced through its own (CSS-BIND-005).
    pub(super) static_blas: bool,
}

/// Bind `mesh` to the placement's node entities, where it has them, through the loose-NIF path's
/// translation (CSS-BIND-001), and say what else the mesh needs. `fresh_for_rt` is whether this
/// spawn uploaded geometry that rays should see.
pub(super) fn bind_mesh(
    world: &mut World,
    entity: EntityId,
    mesh: &ImportedMesh,
    bone_map: Option<&NodeByName>,
    fresh_for_rt: bool,
) -> MeshExtras {
    let bound = bone_map.is_some_and(|map| crate::scene::attach_nif_skin_binding(world, entity, mesh, None, map));
    MeshExtras { morph_slot: bound && morph_targets(mesh).is_some(), static_blas: fresh_for_rt && !bound }
}

/// The names of every node a model's skins depend on: the bones and their ancestors below the model
/// root, lowercased. The root is the placement root, which the placement moves, not a bone driver.
pub(super) fn driven_node_names(meshes: &[ImportedMesh], nodes: &[ImportedNode]) -> HashSet<String> {
    let mut driven = HashSet::new();
    for skin in meshes.iter().filter_map(|mesh| mesh.skin.as_ref()) {
        for name in skin.bones.iter().map(|bone| &bone.name) {
            driven.insert(name.to_ascii_lowercase());
            let mut node = node_named(nodes, name);
            while let Some(index) = node.filter(|&index| nodes[index].parent_node.is_some()) {
                if let Some(name) = &nodes[index].name {
                    driven.insert(name.to_ascii_lowercase());
                }
                node = nodes[index].parent_node;
            }
        }
    }
    if let Some(root) = nodes.iter().find(|node| node.parent_node.is_none()).and_then(|node| node.name.as_ref()) {
        driven.remove(&root.to_ascii_lowercase());
    }
    driven
}

/// The first node called `name`, ignoring case.
pub(super) fn node_named(nodes: &[ImportedNode], name: &str) -> Option<usize> {
    nodes.iter().position(|node| node.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name)))
}

/// Whether `clip` has a channel aimed at one of the [`driven_node_names`].
pub(super) fn clip_drives(clip: &AnimationClip, driven: &HashSet<String>) -> bool {
    clip.channels.keys().any(|target| driven.contains(&target.to_ascii_lowercase()))
}

/// The nodes a model's skins need as entities (every bone and skeleton root), or why the model
/// cannot be fully bound (CSS-FALL-001).
fn bone_hosts(meshes: &[ImportedMesh], tree: Result<&GraphNodes, Decline>) -> Result<Vec<usize>, Fallback> {
    let skins = || meshes.iter().filter_map(|mesh| mesh.skin.as_ref());
    if let Some(count) = skins().map(|skin| skin.bones.len()).find(|&count| count > MAX_BONES_PER_MESH) {
        return Err(Fallback::BonesOverCeiling(count));
    }
    let tree = tree.map_err(Fallback::NodeTreeDeclined)?;
    let mut hosts = Vec::new();
    for skin in skins() {
        for name in skin.bones.iter().map(|bone| &bone.name).chain(skin.skeleton_root.iter()) {
            let index = tree.node_index(name).ok_or_else(|| Fallback::UnresolvedBone(name.clone()))?;
            hosts.push(index);
        }
    }
    hosts.sort_unstable();
    hosts.dedup();
    Ok(hosts)
}

/// Decide a parsed model from its node tree: the tree the spawn keeps, and what it does with the skin.
/// A graph-driven model keeps its tree when it falls back, as it did before it could bind.
fn decide(
    meshes: &[ImportedMesh],
    collisions: &[ImportedCollision],
    tree: Result<Arc<GraphNodes>, Decline>,
    graph_driven: bool,
) -> (Option<Arc<GraphNodes>>, CellSkin) {
    let hosts = bone_hosts(meshes, tree.as_deref().map_err(|&decline| decline));
    let mut tree = tree.ok();
    match hosts {
        Ok(hosts) => {
            if let Some(tree) = tree.as_mut() {
                let tree = Arc::make_mut(tree);
                tree.bone_hosts = hosts;
                // A sequence-only model's dynamic bodies stay detached, as on the flat spawn: a body
                // the solver moves cannot also hang from an animated node.
                if !graph_driven {
                    tree.release_dynamic_bodies(collisions);
                }
            }
            (tree, CellSkin::Bound)
        }
        Err(fallback) => (tree.filter(|_| graph_driven), CellSkin::Fallback(fallback)),
    }
}

/// The node tree a parsed model's placements keep, and what they do with its skin. `None` for the
/// second where the model has no skin or nothing drives its bones (physics-driven and undriven
/// models stay rigid, Q1).
pub(super) fn node_tree_for(
    scene: &NifScene,
    meshes: &[ImportedMesh],
    collisions: &[ImportedCollision],
    sequences: &[AnimationClip],
    graph_driven: bool,
) -> (Option<Arc<GraphNodes>>, Option<CellSkin>) {
    if meshes.iter().all(|mesh| mesh.skin.is_none()) {
        let tree = graph_driven
            .then(|| graph_nodes::build(scene, meshes, collisions, &mut StringPool::new()))
            .flatten();
        return (tree, None);
    }
    let in_scope = graph_driven || {
        let nodes = byroredux_nif::import::import_nif_scene(scene, &mut StringPool::new()).nodes;
        let driven = driven_node_names(meshes, &nodes);
        sequences.iter().any(|clip| clip_drives(clip, &driven))
            || byroredux_nif::anim::import_embedded_animations(scene).is_some_and(|clip| clip_drives(&clip, &driven))
    };
    if !in_scope {
        return (None, None);
    }
    let tree = graph_nodes::try_build(scene, meshes, collisions, &mut StringPool::new());
    let (tree, skin) = decide(meshes, collisions, tree, graph_driven);
    (tree, Some(skin))
}

/// What one placement of an in-scope skinned model got, on its placement root, for `skin.coverage`
/// (CSS-FALL-003). A `SparseSet`: few placements carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellSkinStatus {
    Bound,
    UnresolvedBone,
    NodeTreeDeclined,
    BonesOverCeiling,
}

impl Component for CellSkinStatus {
    type Storage = SparseSetStorage<Self>;
}

/// Mark `placement_root` with what its model's skin got, and report a fallback once per model and
/// reason (CSS-FALL-002).
pub(super) fn note_placement(world: &mut World, placement_root: EntityId, model: Option<&str>, skin: Option<&CellSkin>) {
    let status = match skin {
        None => return,
        Some(CellSkin::Bound) => CellSkinStatus::Bound,
        Some(CellSkin::Fallback(fallback)) => {
            let model = model.unwrap_or("<unkeyed model>");
            let reason = fallback.reason();
            let first = world
                .try_resource_mut::<NifImportRegistry>()
                .is_none_or(|mut registry| registry.note_skin_fallback(model, &reason));
            if first {
                log::warn!("skinned placement of '{model}' stays rigid: {reason}");
            }
            match fallback {
                Fallback::UnresolvedBone(_) => CellSkinStatus::UnresolvedBone,
                Fallback::NodeTreeDeclined(_) => CellSkinStatus::NodeTreeDeclined,
                Fallback::BonesOverCeiling(_) => CellSkinStatus::BonesOverCeiling,
            }
        }
    };
    world.insert(placement_root, status);
}

/// The transform channels playing on `bound` placements: how many there are, and the name of each
/// one that no entity of its placement answers to (CSS-ANIM-001). A target is looked up in the same
/// subtree name map `animation_system` scopes a player to, so one listed here is one it skips.
fn channel_targets(world: &World, bound: &HashSet<EntityId>) -> (usize, Vec<String>) {
    // (placement root, clip) of every player and stack layer on a bound placement. One guard at a time.
    let mut playing: Vec<(EntityId, u32)> = Vec::new();
    if let Some(players) = world.query::<AnimationPlayer>() {
        for (_, player) in players.iter() {
            if let Some(root) = player.root_entity.filter(|root| bound.contains(root)) {
                playing.push((root, player.clip_handle));
            }
        }
    }
    if let Some(stacks) = world.query::<AnimationStack>() {
        for (_, stack) in stacks.iter() {
            if let Some(root) = stack.root_entity.filter(|root| bound.contains(root)) {
                playing.extend(stack.layers.iter().map(|layer| (root, layer.clip_handle)));
            }
        }
    }
    let channels: Vec<(EntityId, Vec<FixedString>)> = {
        let Some(registry) = world.try_resource::<AnimationClipRegistry>() else {
            return (0, Vec::new());
        };
        playing
            .into_iter()
            .filter_map(|(root, handle)| Some((root, registry.get(handle)?.channels.keys().copied().collect())))
            .collect()
    };
    let mut names_of = HashMap::new();
    let (mut total, mut unresolved) = (0usize, Vec::new());
    for (root, channels) in channels {
        let names = names_of.entry(root).or_insert_with(|| crate::anim_convert::build_subtree_name_map(world, root));
        total += channels.len();
        unresolved.extend(channels.into_iter().filter(|name| !names.contains_key(name)));
    }
    let Some(pool) = world.try_resource::<StringPool>() else {
        return (total, Vec::new());
    };
    let mut unresolved: Vec<String> =
        unresolved.into_iter().map(|name| pool.resolve(name).unwrap_or("?").to_owned()).collect();
    unresolved.sort_unstable();
    (total, unresolved)
}

/// The bound placement `entity` stands in, itself or an ancestor.
fn bound_placement_of(world: &World, entity: EntityId) -> Option<EntityId> {
    let mut guard = HierarchyTraversalGuard::new(world.next_entity_id() as usize, 0);
    let mut at = entity;
    loop {
        if world.get::<CellSkinStatus>(at).is_some_and(|status| *status == CellSkinStatus::Bound) {
            return Some(at);
        }
        at = world.get::<Parent>(at)?.0;
        if !guard.step() {
            return None;
        }
    }
}

/// The `skin.dump` line naming what plays on the placement that holds `bone`, one of a skinned
/// mesh's bones. `None` outside a cell-bound placement.
pub(crate) fn placement_line(world: &World, bone: EntityId) -> Option<String> {
    let root = bound_placement_of(world, bone)?;
    let (channels, lost) = channel_targets(world, &HashSet::from([root]));
    Some(format!(
        "  cell placement: entity {root}, {channels} transform channels playing, unresolved {}{}{}",
        lost.len(),
        if lost.is_empty() { "" } else { ": " },
        lost.join(", "),
    ))
}

/// The `skin.coverage` lines for the resident cell placements (CSS-FALL-003, CSS-ANIM-001).
pub(crate) fn coverage_lines(world: &World) -> [String; 3] {
    let [mut bound, mut unresolved, mut declined, mut over] = [0u32; 4];
    let mut roots = HashSet::new();
    if let Some(statuses) = world.query::<CellSkinStatus>() {
        for (root, status) in statuses.iter() {
            match status {
                CellSkinStatus::Bound => {
                    bound += 1;
                    roots.insert(root);
                }
                CellSkinStatus::UnresolvedBone => unresolved += 1,
                CellSkinStatus::NodeTreeDeclined => declined += 1,
                CellSkinStatus::BonesOverCeiling => over += 1,
            }
        }
    }
    let (channels, lost) = channel_targets(world, &roots);
    let mut named = lost.clone();
    named.dedup();
    named.truncate(8);
    [
        format!("  cell_bound_placements  = {bound}  (resident skinned placements with a SkinnedMesh)"),
        format!(
            "  cell_rigid_fallbacks   = {}  (unresolved-bone {unresolved}, node-tree-declined {declined}, \
             bones-over-ceiling {over})",
            unresolved + declined + over,
        ),
        format!(
            "  cell_channel_targets   = {channels}  (transform channels on bound placements; unresolved {}{}{})",
            lost.len(),
            if named.is_empty() { "" } else { ": " },
            named.join(", "),
        ),
    ]
}

#[cfg(test)]
#[path = "skinned_placement_tests.rs"]
mod tests;
