# #7848 — PERF-2026-12-07-D7-01: the legacy specular-mask spawn hook reads and inflates each source normal map on the main thread

Labels: medium, performance, renderer, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_PERFORMANCE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: `d20818e7c` touched a cited file. The cited code was re-checked and the reported condition is still present; line numbers may have shifted.

- **Severity**: MEDIUM
- **Dimension**: Streaming & Cells
- **Location**: `byroredux/src/legacy_mask.rs:271-279` (`bind_legacy_mask_maps`); callers through `byroredux/src/scene/mesh_entity.rs:204` (`spawn_mesh_entity`), reached from `byroredux/src/cell_loader/spawn/mesh_instance.rs:1226`
- **Description**: For each normal map whose derived pair is neither resident nor already queued, the hook calls `tex_provider.extract(normal)` before it submits the `legacy_mask` job. `extract` goes straight to the archives. It does not consult the prefetch store, and the texture resolve a few lines earlier has already read the same file (or taken the prefetched bytes). So the load pays a second whole-file read and inflate, on the thread that records frames. This is the cost that `texture_prefetch` exists to keep off that thread.
- **Evidence**:
  ```rust
  if !pool.holds(LEGACY_MASK, &keys[0]) {
      let Some(bytes) = tex_provider.extract(normal) else { ... };
      ctx.texture_registry.expect_whole_bytes(&keys[0], derived_bytes(&bytes));
      submit_derivation(&pool, keys[0].clone(), bytes);
  }
  ```
  `submit_derivation` has no other production caller, so every `legacy_mask` job counted in `docs/engine/worker-pool.md` is one main-thread read: 69 on the Goodsprings bike pose (§15) and 115 on the FNV `grid-cross` run (§16), where `texture_prefetch` ran 81 jobs. At the probed 1.377 ms per texture that is about 0.1-0.16 s of main-thread work per run (*derived*; a large DXT5 normal map costs several times the average, which includes DXT1 files).
- **Impact**: Longer cell loads and apply slices that overrun their budget by one read each, on FO3 and FNV. Not measured inside the engine.
- **Related**: #7787 (closed), the Worker Pool PRD. A source evicted with its cell is read again on the next visit.
- **Suggested Fix**: Move the read into the job with `TextureProvider::texture_archive_snapshot()`, as terrain height generation already does, and take the job footprint and `expect_whole_bytes` figure from the declared entry size.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
