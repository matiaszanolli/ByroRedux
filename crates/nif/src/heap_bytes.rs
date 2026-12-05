//! Heap bytes the imported scene types hold, for the engine's memory report
//! (Memory Residency PRD MRS-TEL-001; `docs/engine/memory-budget.md`
//! § Memory report, owner row 14 "other": the NIF import cache).
//!
//! Sized by capacity, because capacity is what the allocator handed out. An
//! estimate: material and node names and other short strings are not counted,
//! and a type's inline bytes are counted where its container holds them.

use std::mem::size_of;

use crate::anim::{AnimationClip, TextureFlipChannel};
use crate::import::{ImportedCollision, ImportedMesh, ImportedScene, ImportedSkin};

fn vec<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}

impl ImportedScene {
    /// Bytes this scene owns out of line: its node, mesh, emitter, marker
    /// and light vectors, each mesh's streams and the embedded clip. A node's
    /// collision shape and the ragdoll are not counted.
    pub fn heap_bytes(&self) -> usize {
        vec(&self.nodes)
            + vec(&self.meshes)
            + self.meshes.iter().map(ImportedMesh::heap_bytes).sum::<usize>()
            + vec(&self.particle_emitters)
            + self.attach_points.as_ref().map_or(0, vec)
            + vec(&self.furniture_markers)
            + self.embedded_clip.as_ref().map_or(0, AnimationClip::heap_bytes)
            + vec(&self.lights)
    }
}

impl ImportedMesh {
    /// Bytes this mesh owns out of line: vertex streams, indices, skin and
    /// morph deltas.
    pub fn heap_bytes(&self) -> usize {
        vec(&self.positions)
            + vec(&self.colors)
            + vec(&self.normals)
            + vec(&self.tangents)
            + vec(&self.uvs)
            + vec(&self.indices)
            + self.skin.as_ref().map_or(0, ImportedSkin::heap_bytes)
            + self.morph_targets.as_ref().map_or(0, |targets| {
                vec(targets) + targets.iter().map(|t| vec(&t.deltas)).sum::<usize>()
            })
    }
}

impl ImportedSkin {
    /// Bytes the bone list and per-vertex weights hold.
    pub fn heap_bytes(&self) -> usize {
        vec(&self.bones)
            + vec(&self.vertex_bone_indices)
            + vec(&self.vertex_bone_weights)
            + vec(&self.body_part_flags)
            + vec(&self.triangle_body_parts)
    }
}

impl ImportedCollision {
    /// Bytes the collision shape owns out of line.
    pub fn heap_bytes(&self) -> usize {
        self.shape.heap_bytes()
    }
}

impl TextureFlipChannel {
    /// Bytes the keys and the source path list hold.
    pub fn heap_bytes(&self) -> usize {
        vec(&self.keys) + vec(&self.source_paths) + self.source_paths.iter().map(|p| p.len()).sum::<usize>()
    }
}

impl AnimationClip {
    /// Bytes this clip owns out of line: its channels and keys.
    pub fn heap_bytes(&self) -> usize {
        self.name.capacity()
            + self.channels.capacity() * size_of::<(std::sync::Arc<str>, crate::anim::TransformChannel)>()
            + self.channels.values().map(|c| c.heap_bytes()).sum::<usize>()
            + vec(&self.float_channels)
            + self.float_channels.iter().map(|(_, c)| c.heap_bytes()).sum::<usize>()
            + vec(&self.color_channels)
            + self.color_channels.iter().map(|(_, c)| c.heap_bytes()).sum::<usize>()
            + vec(&self.bool_channels)
            + self.bool_channels.iter().map(|(_, c)| c.heap_bytes()).sum::<usize>()
            + vec(&self.texture_flip_channels)
            + self.texture_flip_channels.iter().map(|(_, c)| c.heap_bytes()).sum::<usize>()
            + vec(&self.text_keys)
            + self.text_keys.iter().map(|(_, label)| label.capacity()).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flip_channel_counts_its_keys_by_capacity_and_its_path_bytes() {
        let mut keys = Vec::with_capacity(4);
        keys.push(crate::anim::AnimFloatKey { time: 0.0, value: 1.0 });
        let channel = TextureFlipChannel {
            texture_slot: 0,
            source_paths: vec![std::sync::Arc::from("ab.dds")],
            keys,
        };
        assert_eq!(
            channel.heap_bytes(),
            4 * size_of::<crate::anim::AnimFloatKey>() + size_of::<std::sync::Arc<str>>() + 6
        );
    }
}
