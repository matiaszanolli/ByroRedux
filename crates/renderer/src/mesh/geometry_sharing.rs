//! Exact-content sharing for immutable scene geometry. Source paths/materials
//! are not geometry identity; all vertex attributes, indices, and RT buffer
//! eligibility are. Deformation data stored outside the vertex buffer must
//! keep its own identity: the loader does not register skin/morph meshes here.
//!
//! The host keeps no copy of geometry the device holds (MRS-GEO-001), so two
//! meshes are the same when their SHA-256 digests, counts and RT flags are
//! equal, not when their bytes compare equal (MRS-GEO-004). The 64-bit
//! fingerprint stays a lookup accelerator: it picks the candidates, and the
//! digest decides.

use super::{MeshRegistry, SceneMeshUpload, index_slice_bytes, mesh_cache_key, vertex_slice_bytes};
use crate::vertex::Vertex;
use sha2::{Digest, Sha256};
use std::hash::{DefaultHasher, Hash, Hasher};

/// What the registry remembers of a mesh's bytes after the host copy is gone:
/// enough to prove two meshes identical (sharing) and to group duplicates (the
/// census), recorded while the bytes are still in the host tail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GeometryRecord {
    /// SHA-256 over the RT flag, both counts, then the vertex and index bytes.
    pub(super) digest: [u8; 32],
    pub(super) vertex_count: u32,
    pub(super) index_count: u32,
    pub(super) rt: bool,
    /// Any vertex binds a non-zero bone weight (content-derived, so it holds
    /// for an unannotated upload too).
    pub(super) skinned: bool,
}

impl GeometryRecord {
    pub(super) fn of(rt: bool, vertices: &[Vertex], indices: &[u32]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update([rt as u8]);
        hasher.update((vertices.len() as u64).to_le_bytes());
        hasher.update((indices.len() as u64).to_le_bytes());
        hasher.update(vertex_slice_bytes(vertices));
        hasher.update(index_slice_bytes(indices));
        Self {
            digest: hasher.finalize().into(),
            vertex_count: vertices.len() as u32,
            index_count: indices.len() as u32,
            rt,
            skinned: vertices.iter().any(|v| v.bone_weights != [0.0; 4]),
        }
    }

    /// Source bytes of the mesh: its vertices and indices.
    pub(super) fn bytes(&self) -> usize {
        self.vertex_count as usize * std::mem::size_of::<Vertex>()
            + self.index_count as usize * std::mem::size_of::<u32>()
    }

    /// Equal content: digest, counts and RT flag all agree. The skinned flag is
    /// derived from the bytes, so it needs no separate comparison.
    fn same_content(&self, other: &Self) -> bool {
        self.rt == other.rt
            && self.vertex_count == other.vertex_count
            && self.index_count == other.index_count
            && self.digest == other.digest
    }
}

impl SceneMeshUpload<'_> {
    /// Lookup accelerator only. Always confirm with `same_geometry` before
    /// sharing; a hash collision is not permission to substitute a mesh.
    pub fn geometry_fingerprint(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        self.rt_enabled.hash(&mut hash);
        vertex_slice_bytes(self.vertices).hash(&mut hash);
        index_slice_bytes(self.indices).hash(&mut hash);
        hash.finish()
    }

    pub fn same_geometry(&self, other: &Self) -> bool {
        self.rt_enabled == other.rt_enabled
            && vertex_slice_bytes(self.vertices) == vertex_slice_bytes(other.vertices)
            && self.indices == other.indices
    }
}

impl MeshRegistry {
    /// Opt in a successfully uploaded immutable mesh. Skins/morphs carry
    /// additional identity outside these buffers and must not opt in.
    pub fn register_scene_geometry_for_sharing(&mut self, handle: u32) {
        self.register_scene_geometry_for_sharing_with_fingerprint(handle, None);
    }

    /// Register geometry when the caller already computed its fingerprint
    /// from the sanitized upload payload.
    pub fn register_scene_geometry_for_sharing_with_fingerprint(
        &mut self,
        handle: u32,
        fingerprint: Option<u64>,
    ) {
        if self.deferred_compaction.is_some() {
            return;
        }
        let Some(mesh) = self.get(handle).filter(|m| m.is_scene_mesh) else {
            return;
        };
        if mesh.vertex_buffer.is_some() != mesh.index_buffer.is_some() {
            return;
        }
        let dedicated = mesh.vertex_buffer.is_some();
        // The bytes are read once, here, while the mesh is still in the host
        // tail: registration follows the upload in the same synchronous step,
        // and a flush runs only from the frame driver. A mesh the device
        // already holds has nothing left to read, so it cannot be shared.
        let (Some(vertices), Some(indices)) = (self.tail_vertex_span(mesh), self.tail_index_span(mesh))
        else {
            return;
        };
        let rt = mesh.rt_capable;
        let upload = SceneMeshUpload {
            vertices,
            indices,
            rt_enabled: rt,
            cache_key: None,
        };
        let fingerprint = fingerprint.unwrap_or_else(|| upload.geometry_fingerprint());
        let record = GeometryRecord::of(rt, vertices, indices);
        self.geometry_records.insert(handle, record);
        let bucket = self.geometry_cache.entry((fingerprint, dedicated)).or_default();
        if !bucket.contains(&handle) {
            bucket.push(handle);
        }
    }

    /// The mesh's vertices in the host tail, or `None` once they have flushed
    /// to the device (or while a compaction has moved the tail under the
    /// published offsets).
    pub(super) fn tail_vertex_span(&self, mesh: &super::GpuMesh) -> Option<&[Vertex]> {
        let start = (mesh.global_vertex_offset as usize).checked_sub(self.tail_origin_vertices)?;
        self.tail_vertices.get(start..start + mesh.vertex_count as usize)
    }

    /// The mesh's indices in the host tail; see [`Self::tail_vertex_span`].
    pub(super) fn tail_index_span(&self, mesh: &super::GpuMesh) -> Option<&[u32]> {
        let start = (mesh.global_index_offset as usize).checked_sub(self.tail_origin_indices)?;
        self.tail_indices.get(start..start + mesh.index_count as usize)
    }

    /// Acquire a byte-identical, dedicated-buffer mesh and cache the new model
    /// path as another alias. A hit owns one refcount, just like a path hit.
    /// Safe after admission closes: no buffers or source ranges are appended.
    pub fn acquire_matching_scene_mesh(&mut self, upload: &SceneMeshUpload<'_>) -> Option<u32> {
        self.acquire_matching_scene_mesh_with_fingerprint(upload).0
    }

    /// Like `acquire_matching_scene_mesh`, and also returns the fingerprint
    /// used for lookup so fresh uploads can reuse it when entering the cache.
    pub fn acquire_matching_scene_mesh_with_fingerprint(
        &mut self,
        upload: &SceneMeshUpload<'_>,
    ) -> (Option<u32>, u64) {
        self.acquire_matching_geometry_with_fingerprint(upload, true)
    }

    #[cfg(test)]
    fn acquire_matching_geometry(
        &mut self,
        upload: &SceneMeshUpload<'_>,
        dedicated: bool,
    ) -> Option<u32> {
        self.acquire_matching_geometry_with_fingerprint(upload, dedicated).0
    }

    fn acquire_matching_geometry_with_fingerprint(
        &mut self,
        upload: &SceneMeshUpload<'_>,
        dedicated: bool,
    ) -> (Option<u32>, u64) {
        let indices = Self::sanitize_scene_indices(upload.vertices.len(), upload.indices);
        let sanitized = SceneMeshUpload {
            indices: &indices,
            ..*upload
        };
        let fingerprint = sanitized.geometry_fingerprint();
        let Some(candidates) = self.geometry_cache.get(&(fingerprint, dedicated)) else {
            return (None, fingerprint);
        };
        // The digest of the upload is taken once, and only when a candidate
        // exists to compare it with: a fresh mesh pays for it at registration.
        // The candidates' own digests were recorded while their bytes were in
        // the host tail, so nothing here reads the pools (MRS-GEO-004) and a
        // rebuild in flight does not stop the lookup.
        let wanted = GeometryRecord::of(upload.rt_enabled, sanitized.vertices, sanitized.indices);
        let handle = candidates.iter().copied().find(|&handle| {
            // `refcount` is `None` for a released handle (it filters zero
            // out), so the guard tests that - `== Some(0)` could never hold
            // (#6112). This holds even where the cache was not pruned.
            if self.refcount(handle).is_none() {
                return false;
            }
            self.geometry_records
                .get(&handle)
                .is_some_and(|record| record.same_content(&wanted))
        });
        let acquired = handle.and_then(|handle| self.acquire_mesh_alias(handle, upload.cache_key));
        (acquired, fingerprint)
    }

    /// Acquire an already-validated representative for a same-batch duplicate.
    /// Every alias has its own lifetime; dropping one never frees its siblings.
    pub fn acquire_mesh_alias(&mut self, handle: u32, key: Option<(&str, u32)>) -> Option<u32> {
        self.get(handle)?;
        let refs = self.mesh_ref_counts.get_mut(handle as usize)?;
        if *refs == 0 {
            return None;
        }
        *refs = refs.checked_add(1)?;
        if let Some((path, sub)) = key {
            self.mesh_cache.insert(mesh_cache_key(path, sub), handle);
        }
        Some(handle)
    }

    pub(super) fn prune_shared_geometry(&mut self, mut freed: impl FnMut(u32) -> bool) {
        self.geometry_cache.retain(|_, bucket| {
            bucket.retain(|&handle| !freed(handle));
            !bucket.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vertex::Vertex;

    fn triangle() -> [Vertex; 3] {
        [Vertex::new([1.0; 3], [1.0; 3], [0.0, 1.0, 0.0], [0.0; 2]); 3]
    }

    #[test]
    fn different_paths_share_exact_bytes_and_release_only_the_last_holder() {
        let mut registry = MeshRegistry::new();
        let vertices = triangle();
        let handle = registry
            .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
            .unwrap();
        registry.register_scene_geometry_for_sharing(handle);
        let upload = SceneMeshUpload {
            vertices: &vertices,
            indices: &[0, 1, 2],
            rt_enabled: false,
            cache_key: Some(("second.nif", 7)),
        };
        // Exercise the same cache with device-free global-only storage. The
        // production dedicated-buffer lookup must not substitute that class.
        assert_eq!(registry.acquire_matching_scene_mesh(&upload), None);
        assert_eq!(
            registry.acquire_matching_geometry(&upload, false),
            Some(handle)
        );
        assert_eq!(registry.acquire_cached("second.nif", 7), Some(handle));
        assert_eq!(registry.tail_vertices.len(), 3);
        assert!(!registry.drop_mesh(handle));
        assert!(!registry.drop_mesh(handle));
        assert!(registry.drop_mesh(handle));
        assert!(registry.geometry_cache.is_empty());
        assert_eq!(registry.acquire_cached("second.nif", 7), None);
        assert_eq!(registry.acquire_matching_geometry(&upload, false), None);
    }

    /// #6112 - a released handle that still sits in the geometry cache must not
    /// shadow a live one of identical content. `acquire_mesh_alias` refuses a
    /// zero count too, but only after `find` has already settled on the dead
    /// candidate, so with an inert guard the live twin behind it was never
    /// shared with.
    #[test]
    fn a_released_handle_does_not_shadow_a_live_twin_in_the_cache() {
        let mut registry = MeshRegistry::new();
        let vertices = triangle();
        let released = registry
            .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
            .unwrap();
        let live = registry
            .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
            .unwrap();
        registry.register_scene_geometry_for_sharing(released);
        registry.register_scene_geometry_for_sharing(live);
        let upload = SceneMeshUpload {
            vertices: &vertices,
            indices: &[0, 1, 2],
            rt_enabled: false,
            cache_key: None,
        };
        // Release the first holder by hand, leaving its cache entry and slot.
        registry.mesh_ref_counts[released as usize] = 0;
        assert_eq!(registry.refcount(released), None);
        assert!(registry.get(released).is_some(), "the slot is still populated");
        assert_eq!(registry.acquire_matching_geometry(&upload, false), Some(live));
    }

    #[test]
    fn exact_content_hits_work_after_admission_closes_and_across_compaction() {
        let mut registry = MeshRegistry::new();
        let vertices = triangle();
        let dead = registry
            .upload_scene_mesh_global_only(&vertices, &[0, 2, 1])
            .unwrap();
        let handle = registry
            .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
            .unwrap();
        registry.register_scene_geometry_for_sharing(handle);
        registry.drop_mesh(dead);
        registry.compact_pending_geometry();
        registry.scene_geometry_admission_closed = true;
        let upload = SceneMeshUpload {
            vertices: &vertices,
            indices: &[0, 1, 2],
            rt_enabled: false,
            cache_key: None,
        };
        assert_eq!(
            registry.acquire_matching_geometry(&upload, false),
            Some(handle)
        );
        assert_eq!(registry.tail_vertices.len(), 3);
    }

    /// #6054 — an upload turned away at the pool limit is counted, whichever
    /// way the gate fired (latched closed, or this upload tripping the cap),
    /// so a bulk streaming step can tell its ring was starved.
    #[test]
    fn refused_scene_uploads_are_counted() {
        let mut registry = MeshRegistry::new();
        let vertices = triangle();
        assert_eq!(registry.scene_geometry_admission_rejections(), 0);
        registry
            .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
            .unwrap();
        assert_eq!(
            registry.scene_geometry_admission_rejections(),
            0,
            "an admitted upload is not a rejection"
        );
        registry.scene_geometry_admission_closed = true;
        for expected in 1..=3u64 {
            assert!(registry
                .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
                .is_err());
            assert_eq!(registry.scene_geometry_admission_rejections(), expected);
        }
    }

    #[test]
    fn hash_collisions_do_not_share_different_vertex_attributes_or_rt_eligibility() {
        let mut registry = MeshRegistry::new();
        let vertices = triangle();
        let handle = registry
            .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
            .unwrap();
        registry.register_scene_geometry_for_sharing(handle);
        let mut changed = vertices;
        changed[0].uv[0] = 0.25;
        let mut upload = SceneMeshUpload {
            vertices: &changed,
            indices: &[0, 1, 2],
            rt_enabled: false,
            cache_key: None,
        };
        // Force the wrong representative into the lookup bucket.
        registry
            .geometry_cache
            .insert((upload.geometry_fingerprint(), false), vec![handle]);
        assert_eq!(registry.acquire_matching_geometry(&upload, false), None);
        upload.vertices = &vertices;
        upload.rt_enabled = true;
        registry
            .geometry_cache
            .insert((upload.geometry_fingerprint(), false), vec![handle]);
        assert_eq!(registry.acquire_matching_geometry(&upload, false), None);
        assert_eq!(registry.refcount(handle), Some(1));
    }

    fn tri(reg: &mut MeshRegistry, color: f32) -> u32 {
        let (v, i) = crate::mesh::triangle_vertices([color, 0.0, 0.0]);
        reg.upload_scene_mesh_global_only(&v, &i).unwrap()
    }

    /// bytes still do not alias it, with no host bytes left to compare.
    #[test]
    fn sharing_matches_a_flushed_mesh_by_digest() {
        let mut reg = MeshRegistry::new();
        let (vertices, indices) = crate::mesh::triangle_vertices([0.4, 0.0, 0.0]);
        let handle = reg.upload_scene_mesh_global_only(&vertices, &indices).unwrap();
        reg.register_scene_geometry_for_sharing(handle);
        reg.simulate_flush();
        assert!(reg.tail_vertices.is_empty());

        let same = SceneMeshUpload {
            vertices: &vertices,
            indices: &indices,
            rt_enabled: false,
            cache_key: None,
        };
        assert_eq!(reg.acquire_matching_geometry(&same, false), Some(handle));
        assert_eq!(reg.refcount(handle), Some(2));

        let mut other = vertices.clone();
        other[1].uv[1] = 0.5;
        let different = SceneMeshUpload { vertices: &other, ..same };
        // Same bucket, different bytes: the digest refuses it.
        reg.geometry_cache
            .insert((different.geometry_fingerprint(), false), vec![handle]);
        assert_eq!(reg.acquire_matching_geometry(&different, false), None);
        let rt = SceneMeshUpload { rt_enabled: true, ..same };
        reg.geometry_cache.insert((rt.geometry_fingerprint(), false), vec![handle]);
        assert_eq!(reg.acquire_matching_geometry(&rt, false), None, "RT eligibility is identity");
    }

    /// would be a hash-only share.
    #[test]
    fn a_mesh_already_flushed_is_not_registered() {
        let mut reg = MeshRegistry::new();
        let handle = tri(&mut reg, 0.1);
        reg.simulate_flush();
        reg.register_scene_geometry_for_sharing(handle);
        assert!(reg.geometry_cache.is_empty() && reg.geometry_records.is_empty());
    }

    /// A released handle's record leaves with it, like its provenance.
    #[test]
    fn a_dropped_mesh_takes_its_record_with_it() {
        let mut reg = MeshRegistry::new();
        let handle = tri(&mut reg, 0.1);
        reg.register_scene_geometry_for_sharing(handle);
        assert_eq!(reg.geometry_records.len(), 1);
        assert!(reg.drop_mesh(handle));
        assert!(reg.geometry_records.is_empty());
    }

    #[test]
    fn lookup_fingerprint_can_register_fresh_geometry_after_index_sanitization() {
        let mut registry = MeshRegistry::new();
        let vertices = triangle();
        let upload = SceneMeshUpload {
            vertices: &vertices,
            indices: &[0, 1, 99],
            rt_enabled: false,
            cache_key: None,
        };
        let (missing, fingerprint) = registry.acquire_matching_geometry_with_fingerprint(&upload, false);
        assert_eq!(missing, None);
        // GPU uploads clamp indices to the last vertex. Registration must use
        // that identity, including when lookup returned no representative.
        let handle = registry.upload_scene_mesh_global_only(&vertices, upload.indices).unwrap();
        registry.register_scene_geometry_for_sharing_with_fingerprint(handle, Some(fingerprint));
        let sanitized = SceneMeshUpload { indices: &[0, 1, 2], ..upload };
        let (hit, reused_fingerprint) = registry.acquire_matching_geometry_with_fingerprint(&sanitized, false);
        assert_eq!(hit, Some(handle));
        assert_eq!(reused_fingerprint, fingerprint);
        assert_eq!(registry.acquire_matching_geometry(&upload, false), Some(handle));
    }
}
