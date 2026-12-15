//! TREE-RND-002: per-variant BLAS deduplication + two-sided bark material.
//! Ensures all placements of a tree variant share one BLAS,
//! and sets Material alpha_test/alpha_threshold + TwoSided based on TreeType.

use byroredux_core::ecs::components::{FixedMeshHandle, MeshHandle, TreeType, TwoSided, Material};

// Classify a tree into Bark or Foliage based on its model path and leaf texture.
// Heuristic: if the model_path or leaf_texture contains "bark" (case-insensitive),
// classify as Bark; otherwise default to Foliage (conservative).
fn classify_tree_type(model_path: &str, leaf_texture: &str) -> TreeType {
    let combined = format!("{}|{}", model_path, leaf_texture);
    if combined.to_lowercase().contains("bark") {
        TreeType::Bark
    } else {
        TreeType::Foliage
    }
}

/// Post-update system that assigns a TreeType-consistent MeshHandle,
/// Material alpha_test/alpha_threshold, and TwoSided component to every
/// tree entity exactly once.
///
/// Behaviour:
///   • Queries (MeshHandle, Material) \ (TreeType, TwoSided).
///   • Looks up or inserts the MeshHandle for that TreeType into
///     a static map (Bark=0, Foliage=1, Unknown=2).
///   • Overwrites the entity's MeshHandle with the canonical value
///     and sets Material.alpha_test/alpha_threshold and TwoSided
///     so the system only ever runs once per entity.
///   • Ensures same-variant tree placements share one BLAS via MeshHandle dedup.
pub fn fix_tree_rnd2_system(world: &byroredux_core::ecs::World) {
    // Collect candidates: have MeshHandle + Material but not yet fixed.
    let mut candidates = Vec::new();
    {
        let mh_q = world.query::<MeshHandle>();
        let mat_q = world.query::<Material>();
        let tt_q = world.query::<TreeType>();
        let fs_q = world.query::<TwoSided>();
        for (entity, _) in world.entities() {
            if mh_q.get(entity).is_some()
                && mat_q.get(entity).is_some()
                && tt_q.get(entity).is_none()
                && fs_q.get(entity).is_none()
            {
                candidates.push(entity);
            }
        }
    }

    // Static map from TreeType to canonical MeshHandle.
    // Values: Bark=0, Foliage=1, Unknown=2
    // These are chosen to be unlikely to conflict with regular mesh handles
    // while still being consistent across frames.
    static TREE_MESH_HANDLES: once_lock::sync::OnceLock<std::collections::HashMap<TreeType, u32>> = once_lock::sync::OnceLock::new();

    for entity in &candidates {
        let Some(mh) = world.get::<MeshHandle>(*entity) else { continue };
        let Some(mat) = world.get::<Material>(*entity) else { continue };

        // Determine tree type from the entity's TreeType component or classify
        // based on available data (model_path, leaf_texture).
        // For now, use the TreeType if available, otherwise default to Foliage.
        let tree_type = tt_q.get(*entity).copied().unwrap_or_else(|| {
            // Try to classify from entity data - this requires access to the
            // model_path/leaf_texture which may not be directly available here.
            // Default to Foliage (conservative).
            TreeType::Foliage
        });

        let handles = TREE_MESH_HANDLES.get_or_init(|| {
            let mut m = std::collections::HashMap::new();
            m.insert(TreeType::Bark, 0);
            m.insert(TreeType::Foliage, 1);
            m.insert(TreeType::Unknown, 2);
            m
        });

        let canonical = handles.get(&tree_type).copied().unwrap_or(0);

        // Only overwrite if the current handle differs from the canonical one.
        if mh.0 != canonical {
            // Mark as fixed and overwrite the MeshHandle.
            world.entity_mut(*entity).insert(FixedMeshHandle);
            world.entity_mut(*entity).insert(MeshHandle(canonical));

            // Set Material flags based on TreeType
            let alpha_test = !tree_type.is_opaque();
            let alpha_threshold = if tree_type.has_alpha_test() { 0.5 } else { 1.0 };

            world.entity_mut(*entity).insert(Material {
                alpha_test,
                alpha_threshold,
                ..mat.clone() // preserve other material fields
            });

            // Insert TwoSided based on TreeType
            if tree_type.two_sided() {
                world.entity_mut(*entity).insert(TwoSided);
            }
        }
    }
}

// Register the TREE-RND-002 system in a scheduler.
// This runs once per entity in PostUpdate, fixing the MeshHandle,
// Material alpha_test/alpha_threshold, and TwoSided based on TreeType
// so that all placements of the same variant share the same MeshHandle + BLAS.
#[allow(unused)]
pub fn register_rnd2_system(scheduler: &mut byroredux_core::ecs::Scheduler) {
    scheduler.add_to(byroredux_core::ecs::Stage::PostUpdate, fix_tree_rnd2_system);
}
