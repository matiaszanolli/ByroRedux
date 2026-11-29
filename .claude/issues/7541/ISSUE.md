# #7541: FO4-2026-11-29-D1-02: #6116 strips alias vertex arrays, but three spawn-path readers still read the alias `mesh`

Labels: low,renderer,import-pipeline,legacy-compat,game:fo4,bug

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: LOW. No vanilla effect on its own with default settings, apart from compounding D1-01.
- **Dimension**: M49 Precombined Geometry (spawn)
- **Location**:
  - `byroredux/src/cell_loader/spawn/mesh_instance.rs:789`: `prepare_fog_mesh_instance(pc, mesh, ..)` leads to `fog_volume_from_mesh`, which does `mesh.positions.first()?`.
  - `byroredux/src/scene/mesh_entity.rs:185`: `static_height::bind_synthetic_height(.., mesh, ..)`, which reads `mesh.uvs` (`mesh_qualifies`) and `mesh.positions` / `indices` (`units_per_uv`).
  - `byroredux/src/scene/mesh_entity.rs:324-325`: `attach_mesh_water` takes `positions: &mesh.positions, indices: &mesh.indices`.
- **Status**: NEW (#6116 closed 2026-11-21; incomplete reader migration)
- **Description**: `strip_alias_geometry` empties every non-representative's arrays, and `geometry_source` documents that every reader must go through it. `spawn_mesh_instance` still hands `&cached.meshes[index]`, the alias itself, to the shared `spawn_mesh_entity`. The fog check runs on the alias before the dedup branch.

  For a fog-classified object the representative returns `PreparedMeshUpload::Fog` and uploads nothing. Each alias then fails `positions.first()?` and is pushed to `shared`. `resolve_shared_geometry` finds no cached representative, so the alias stays `Failed`. Before #6116 every instance converted.
- **Evidence**: The code path above. `a_precombine_entry_keeps_one_copy_of_each_objects_geometry` checks only `geometry_source` and the stripped arrays, not the readers.
  - Fog: 813 multi-instance objects (2,236 alias instances) take this path in vanilla (D1-01).
  - Synthetic height: with `render.static_parallax_depth_m > 0` (a prototype, default 0), `uv_extent(&[])` is 0. A qualifying object gets relief on its first instance and stays flat on all the others.
  - Water: 0 of 1,755,163 vanilla precombine objects set `is_water_shader`, so that reader is latent (mod content only).
- **Impact**: Instances of one object are treated differently depending on which one is the representative. Any future geometry reader added to the shared spawn step inherits the same trap.
- **Related**: #6116, #3510, D1-01.
- **Suggested Fix**: Pass the geometry source alongside `mesh` into `MeshEntitySpawn` and into the fog check (transform and material from the alias, arrays from the source), and let a deduplicated alias inherit its representative's `Fog` outcome. Add a test that drives an alias through these readers.

**Checked before filing (042bdf374):** Code path confirmed: `spawn_mesh_instance` hands the alias `mesh` to `spawn_mesh_entity`, whose synthetic-height and water steps read its vertex arrays.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
