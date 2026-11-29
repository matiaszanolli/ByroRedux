# #7496: TD2-2026-11-28-05: the BLAS triangle-geometry description is built four times, and the new patch BLAS also re-spells the AS create sequence

https://github.com/matiaszanolli/ByroRedux/issues/7496
labels: low, renderer, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 2
- **Location**: triangle geometry at `acceleration/blas_static.rs:680-690` (+`:866-871`), `blas_skinned.rs:110-129` (build), `blas_skinned.rs:604-617` (refit), `blas_terrain_patch.rs:620-640` (`patch_geometry`, already a free function). Size query, AS-storage buffer, `create_acceleration_structure`, destroy-buffer-on-error at `blas_static.rs:880-935`, `blas_skinned.rs:143-182`, `blas_terrain_patch.rs:262-300`, plus `tlas.rs:1036-1070`
- **Description**: the four geometry blocks are the same (`R32G32B32_SFLOAT`, stride, `max_vertex = count - 1`, `UINT32`, `OPAQUE`, TRIANGLES). The skinned build and refit copies are coupled: an UPDATE must describe the same geometry shape as its BUILD, and nothing but matching text ensures it. The patch set has its own `patch_geometry`, which is the helper the others lack.
- **Divergent history**: none found in the geometry blocks; they agree today.
- **Suggested Fix**: move `patch_geometry` to `acceleration/predicates.rs` (or a new `build.rs`) as `triangle_geometry(vertex_address, index_address, vertex_stride, vertex_count)` and use it at all four sites. Optionally add `create_accel(loader, device, allocator, ty, size) -> (accel, GpuBuffer)` there. Re-check the source scans that read these files (`blas_static_tests.rs`, `scratch_tests.rs`, `predicates_tests.rs:1093`) in the same commit.
- **Age**: patch copy ff339f658; the others older. **Effort**: small.
- Note: `TerrainPatchPass::destroy` (`terrain_patch.rs` near the end of the impl) is another hand-written compute-pass teardown. Existing: #6371 (OPEN); add it to that issue's site list rather than filing.

**Checked before filing:** The four triangle-geometry blocks were found again at b6449ff48. The repeated create sequences were not re-checked. This issue does not cover the compute-pass teardown note, which belongs on #6371.

## Completeness Checks
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
