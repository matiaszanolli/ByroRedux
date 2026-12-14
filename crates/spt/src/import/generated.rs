//! A generated variant as an [`ImportedScene`] (TREE-RND-001): the same scene
//! type the placeholder returns, so no per-game renderer path is added.
//!
//! A variant is at most two meshes under one root: the **bark**, opaque and
//! single-sided, and the **leaf cards**, alpha-tested and two-sided
//! (TREE-RND-003). Neither carries a collider (TREE-COL-003: the engine adds
//! none to a scene that authors none for it, see `collision_authoring`).

use std::sync::Arc;

use byroredux_core::string::{FixedString, StringPool};
use byroredux_nif::import::{
    ImportedMaterial, ImportedMesh, ImportedNode, ImportedScene, MaterialTextureSet,
};

use super::placeholder_root_node;
use crate::generate::{LeafShape, Outcome, Prepared, Tree, TreeTextures};

/// Foliage is matte and non-metallic, like the placeholder's.
const LEAF_ROUGHNESS: f32 = 0.85;
/// Bark is rougher still.
const BARK_ROUGHNESS: f32 = 0.95;

/// One variant grown from a definition's bytes, as a scene.
#[derive(Debug, Clone)]
pub struct GeneratedVariant {
    pub scene: ImportedScene,
    /// The seed it grew from.
    pub seed: u32,
    /// Generated, or Partial with the reasons in [`Self::reasons`]; a Fallback
    /// is an `Err` of [`import_variant`].
    pub outcome: Outcome,
    pub reasons: Vec<String>,
}

/// A variant grown but not yet imported: plain data, so a worker thread can
/// grow it and the main thread import it against the world's string pool
/// (TREE-GEN-014). See [`grow_variant`].
#[derive(Debug, Clone)]
pub struct GrownVariant {
    tree: Tree,
    textures: TreeTextures,
    /// The seed it grew from.
    pub seed: u32,
    /// Generated or Partial.
    pub outcome: Outcome,
    /// Why it is Partial, empty when it is Generated.
    pub reasons: Vec<String>,
}

impl GrownVariant {
    /// The variant as a scene, its materials interned into `pool`.
    pub fn import(self, pool: &mut StringPool) -> Result<GeneratedVariant, String> {
        let scene = import_generated(&self.tree, &self.textures, pool);
        if scene.meshes.is_empty() {
            return Err(format!("seed {:#x}: the variant has no geometry", self.seed));
        }
        Ok(GeneratedVariant {
            scene,
            seed: self.seed,
            outcome: self.outcome,
            reasons: self.reasons,
        })
    }
}

/// Read `definition` (the bytes of an `.spt`), resolve its textures against
/// the archives (`exists` answers for a path under `textures\`) and grow the
/// variant of `seed` (the definition's own main seed when `None`). `icon` and
/// `leaf` are the `TREE` record's `ICON` and `CNAM` values. Needs no string
/// pool, so it runs on a worker; [`GrownVariant::import`] finishes it.
///
/// The error says why there is no geometry: the caller draws the placeholder
/// instead (TREE-GEN-010). A hostile definition ends here and never panics
/// (TREE-GEN-012).
pub fn grow_variant(
    definition: &[u8],
    icon: Option<&str>,
    leaf: Option<LeafShape>,
    seed: Option<u32>,
    exists: &dyn Fn(&str) -> bool,
) -> Result<GrownVariant, String> {
    grow_prepared(Prepared::new(definition, icon, leaf, exists)?, seed)
}

/// The growing half of [`grow_variant`], for a caller that read the
/// definition on one thread and grows it on another: `prepared` already
/// holds everything the archives were needed for.
pub fn grow_prepared(prepared: Prepared, seed: Option<u32>) -> Result<GrownVariant, String> {
    let seed = seed.unwrap_or(prepared.read.main_seed);
    let result = prepared.grow(seed);
    let outcome = Outcome::of(&result);
    let reasons = prepared.reasons(&result);
    let tree = result.map_err(|fallback| format!("seed {seed:#x}: {fallback}"))?;
    Ok(GrownVariant {
        tree,
        textures: prepared.textures,
        seed,
        outcome,
        reasons,
    })
}

/// [`grow_variant`] and [`GrownVariant::import`] in one call, for a caller
/// that need not grow on another thread.
pub fn import_variant(
    definition: &[u8],
    icon: Option<&str>,
    leaf: Option<LeafShape>,
    seed: Option<u32>,
    exists: &dyn Fn(&str) -> bool,
    pool: &mut StringPool,
) -> Result<GeneratedVariant, String> {
    grow_variant(definition, icon, leaf, seed, exists)?.import(pool)
}

/// Build the scene of `tree`, textured with what `textures` found. A part
/// whose texture did not resolve is drawn without one, which the renderer
/// shows as its missing-texture placeholder (a Partial variant, TREE-GEN-017).
pub fn import_generated(
    tree: &Tree,
    textures: &TreeTextures,
    pool: &mut StringPool,
) -> ImportedScene {
    let mut handle = |found: &Option<String>| found.as_deref().map(|path| pool.intern(path));
    let bark_texture = handle(&textures.bark.found);
    let leaf_texture = handle(&textures.foliage.found);
    let frond_texture = handle(&textures.fronds.found);

    let mut meshes = Vec::new();
    if !tree.bark.positions.is_empty() {
        meshes.push(mesh(
            "SptTreeBark",
            &tree.bark.positions,
            &tree.bark.normals,
            &tree.bark.uvs,
            &tree.bark.indices,
            bark_material(bark_texture),
        ));
    }
    if !tree.leaves.positions.is_empty() {
        meshes.push(mesh(
            "SptTreeLeaves",
            &tree.leaves.positions,
            &tree.leaves.normals,
            &tree.leaves.uvs,
            &tree.leaves.indices,
            leaf_material(leaf_texture),
        ));
    }
    if !tree.fronds.positions.is_empty() {
        meshes.push(mesh(
            "SptTreeFronds",
            &tree.fronds.positions,
            &tree.fronds.normals,
            &tree.fronds.uvs,
            &tree.fronds.indices,
            frond_material(frond_texture),
        ));
    }

    ImportedScene {
        nodes: vec![root_node()],
        bs_bound: bound(&meshes),
        meshes,
        particle_emitters: Vec::new(),
        bsx_flags: None,
        phantom_bounds: None,
        attach_points: None,
        child_attach_connections: None,
        furniture_markers: Vec::new(),
        embedded_clip: None,
        ragdoll: None,
        lights: Vec::new(),
    }
}

fn root_node() -> ImportedNode {
    ImportedNode {
        name: Some(Arc::from("SptTreeRoot")),
        ..placeholder_root_node(false)
    }
}

fn bark_material(texture: Option<FixedString>) -> ImportedMaterial {
    ImportedMaterial {
        textures: MaterialTextureSet {
            base_color: texture,
            ..Default::default()
        },
        // The tubes are closed, so only their outside is ever seen.
        two_sided: false,
        metalness_override: Some(0.0),
        roughness_override: Some(BARK_ROUGHNESS),
        ..Default::default()
    }
}

fn leaf_material(texture: Option<FixedString>) -> ImportedMaterial {
    ImportedMaterial {
        textures: MaterialTextureSet {
            base_color: texture,
            ..Default::default()
        },
        // Cutout alpha, as every vanilla leaf sheet is drawn, and either face
        // can face the camera.
        alpha_test: true,
        alpha_threshold: 0.5,
        alpha_test_func: 6,
        two_sided: true,
        metalness_override: Some(0.0),
        roughness_override: Some(LEAF_ROUGHNESS),
        ..Default::default()
    }
}

fn frond_material(texture: Option<FixedString>) -> ImportedMaterial {
    ImportedMaterial {
        textures: MaterialTextureSet {
            base_color: texture,
            ..Default::default()
        },
        // Cutout alpha, like leaf cards.
        alpha_test: true,
        alpha_threshold: 0.5,
        alpha_test_func: 6,
        two_sided: true,
        metalness_override: Some(0.0),
        roughness_override: Some(LEAF_ROUGHNESS),
        ..Default::default()
    }
}

fn mesh(
    name: &str,
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
    material: ImportedMaterial,
) -> ImportedMesh {
    let (center, half) = extent(positions);
    ImportedMesh {
        positions: positions.to_vec(),
        // No per-vertex colour: consumers read white.
        colors: Vec::new(),
        normals: normals.to_vec(),
        tangents: Vec::new(),
        uvs: uvs.to_vec(),
        indices: indices.to_vec(),
        translation: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: 1.0,
        material,
        name: Some(Arc::from(name)),
        parent_node: Some(0),
        skin: None,
        local_bound_center: center,
        local_bound_radius: (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt(),
        flags: 0,
        bs_lod_cutoffs: None,
        bs_sub_index: None,
        bs_geometry_lod_slot: None,
        billboard_mode: None,
        morph_targets: None,
    }
}

/// The centre and half extents of the box round `positions`.
fn extent(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for position in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(position[axis]);
            max[axis] = max[axis].max(position[axis]);
        }
    }
    if positions.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    let center = std::array::from_fn(|axis| (min[axis] + max[axis]) * 0.5);
    let half = std::array::from_fn(|axis| (max[axis] - min[axis]) * 0.5);
    (center, half)
}

/// The box round every mesh, as `ImportedScene::bs_bound` holds it (Y-up).
fn bound(meshes: &[ImportedMesh]) -> Option<([f32; 3], [f32; 3])> {
    let all: Vec<[f32; 3]> = meshes
        .iter()
        .flat_map(|mesh| mesh.positions.iter().copied())
        .collect();
    (!all.is_empty()).then(|| extent(&all))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::tests::Synth;
    use crate::generate::{TextureNames, TreeTextures};

    fn found(path: &str) -> TreeTextures {
        TextureNames {
            bark: "C:\\art\\Bark01.tga".to_owned(),
            ..Default::default()
        }
        .resolve(Some("Leaves.dds"), &|p| {
            p == path || p == "trees\\leaves\\Leaves.dds" || p == "trees\\branches\\bark01.dds"
        })
    }

    #[test]
    fn a_variant_is_an_opaque_bark_mesh_and_alpha_tested_leaf_cards() {
        let tree = Synth::tree().tree_at(7);
        let mut pool = StringPool::new();
        let scene = import_generated(&tree, &found("trees\\leaves\\Leaves.dds"), &mut pool);

        assert_eq!(scene.nodes.len(), 1);
        let [bark, leaves] = scene.meshes.as_slice() else {
            panic!("bark and leaves, got {} meshes", scene.meshes.len());
        };
        assert_eq!(bark.positions, tree.bark.positions);
        assert_eq!(bark.indices, tree.bark.indices);
        assert!(!bark.material.alpha_test && !bark.material.two_sided);
        assert!(leaves.material.alpha_test && leaves.material.two_sided);
        assert_eq!(leaves.positions.len(), tree.leaves.positions.len());
        for mesh in &scene.meshes {
            assert_eq!(mesh.parent_node, Some(0));
            assert_eq!(mesh.billboard_mode, None, "cards keep their orientation");
            assert!(mesh.material.textures.base_color.is_some());
            assert!(
                mesh.indices
                    .iter()
                    .all(|&i| (i as usize) < mesh.positions.len())
            );
        }
    }

    #[test]
    fn a_part_whose_texture_did_not_resolve_is_drawn_without_one() {
        let tree = Synth::tree().tree_at(7);
        let mut pool = StringPool::new();
        let unresolved = TextureNames::default().resolve(None, &|_| false);
        let scene = import_generated(&tree, &unresolved, &mut pool);
        assert!(
            scene
                .meshes
                .iter()
                .all(|mesh| mesh.material.textures.base_color.is_none())
        );
    }

    #[test]
    fn the_scene_bound_holds_every_vertex_and_the_tree_stands_on_the_ground() {
        let tree = Synth::tree().tree_at(7);
        let mut pool = StringPool::new();
        let scene = import_generated(&tree, &found(""), &mut pool);
        let (center, half) = scene.bs_bound.expect("a bound");
        for mesh in &scene.meshes {
            for p in &mesh.positions {
                for axis in 0..3 {
                    assert!((p[axis] - center[axis]).abs() <= half[axis] + 1e-3);
                }
            }
        }
        let lowest = scene
            .meshes
            .iter()
            .flat_map(|mesh| mesh.positions.iter().map(|p| p[1]))
            .fold(f32::INFINITY, f32::min);
        assert!(
            lowest.abs() < 1.0,
            "the foot is at the ground, got {lowest}"
        );
    }

    #[test]
    fn a_definition_grows_into_a_scene_and_a_broken_one_says_why_not() {
        let definition = Synth::tree().bytes();
        let mut pool = StringPool::new();
        let exists = |path: &str| path.starts_with("trees\\leaves\\");
        let grow = |seed, pool: &mut StringPool| {
            import_variant(&definition, Some("Leaves.dds"), None, seed, &exists, pool)
        };
        let one = grow(Some(5), &mut pool).expect("grows");
        assert_eq!(one.seed, 5);
        assert_eq!(one.scene.meshes.len(), 2, "bark and leaf cards");
        // Only the leaf folder resolves, so the bark texture is missing.
        assert_eq!(one.outcome, Outcome::Partial);
        assert!(!one.reasons.is_empty());
        // The same seed, the same bytes; another seed, another tree.
        let again = grow(Some(5), &mut pool).unwrap();
        assert_eq!(one.scene.meshes[0].positions, again.scene.meshes[0].positions);
        assert_ne!(
            one.scene.meshes[0].positions,
            grow(Some(6), &mut pool).unwrap().scene.meshes[0].positions
        );
        // No seed: the definition's own.
        assert_eq!(grow(None, &mut pool).unwrap().seed, 1234);

        let error = import_variant(b"not an spt", None, None, Some(1), &|_| true, &mut pool)
            .expect_err("does not read");
        assert!(!error.is_empty());
    }

    #[test]
    fn a_tree_with_no_geometry_gives_a_scene_with_no_meshes_and_no_bound() {
        let mut tree = Synth::tree().tree_at(7);
        tree.bark = Default::default();
        tree.leaves = Default::default();
        let mut pool = StringPool::new();
        let scene = import_generated(&tree, &TreeTextures::default(), &mut pool);
        assert!(scene.meshes.is_empty() && scene.bs_bound.is_none());
    }
    /// The worker half carries no string pool, so it can cross a thread, and
    /// finishing it later gives the scene one call would have (TREE-GEN-014).
    #[test]
    fn a_grown_variant_crosses_threads_and_imports_like_the_one_call_route() {
        fn assert_send<T: Send>() {}
        assert_send::<GrownVariant>();

        let definition = Synth::tree().bytes();
        let exists = |_: &str| true;
        let grown = std::thread::scope(|scope| {
            scope
                .spawn(|| grow_variant(&definition, Some("Leaves.dds"), None, Some(9), &exists))
                .join()
                .unwrap()
        })
        .expect("a synthetic definition grows");
        assert_eq!(grown.seed, 9);

        let late = grown.import(&mut StringPool::new()).unwrap();
        let direct =
            import_variant(&definition, Some("Leaves.dds"), None, Some(9), &exists, &mut StringPool::new())
                .unwrap();
        assert_eq!(late.scene.meshes.len(), direct.scene.meshes.len());
        for (a, b) in late.scene.meshes.iter().zip(&direct.scene.meshes) {
            assert_eq!(a.positions, b.positions);
            assert_eq!(a.indices, b.indices);
        }
    }
}
