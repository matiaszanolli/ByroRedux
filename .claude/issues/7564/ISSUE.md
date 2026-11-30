# #7564 — EXT-D6-2026-11-30-01: A refused Oblivion tree-card upload releases the billboard atlas that the whole ring owns

**Labels**: high,terrain-exterior,renderer,bug,game:oblivion

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: HIGH (rubric: GPU resource lifetime affecting rendering correctness; the trigger is narrow, see below)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod.rs:686-696` (`spawn_tree_lod_mesh` error arm);
  `byroredux/src/cell_loader/tree_lod_legacy.rs:643-648` (caller), `:345-349` and `:683-688` (ring ownership and release)
- **Status**: NEW (introduced by 510e7dc4d; no match in open issues, closed-issue search, or docs/audits)
- **Tier Violated**: n/a
- **Game Affected**: Oblivion
- **Description**: `spawn_tree_lod_mesh` was made `pub(super)` and shared. On a failed upload it releases `atlas`, on
  the contract that "the atlas refcount taken by the caller is released". The Skyrim caller takes one reference per
  quad (`resolve_texture`, tree_lod.rs:656). The Oblivion caller takes none: it passes the ring's single
  `register_rgba` handle (`ref_count: 1`) and zeroes `block.texture_handle` only on success.
- **Evidence**:
  ```rust
  // tree_lod.rs, Err arm
  let textures: Vec<u32> = (atlas != 0).then_some(atlas).into_iter().collect();
  release_lod_gpu_resources(ctx, &[], &textures);
  // tree_lod_legacy.rs, Oblivion arm: no acquire before this call
  let mut block = spawn_tree_lod_mesh(world, ctx, &mesh, atlas_handle, Some(name), &path, 0)?;
  block.texture_handle = 0;
  ```
  `drop_textures` takes the count from 1 to 0, frees the image and redirects the bindless slot to the fallback
  (release.rs:35-82). `ring.atlas` stays `Some(Some(..))` and is only rebuilt after `drain()`.
- **Trigger conditions**: any `Err` from `upload_scene_mesh_global_only` on this path. That is the prop-tier pool
  refusal (the case LodLoadGate exists for: `gate.admit` sees admission open, this upload crosses the ceiling) or
  mesh-slot overflow. The ring only draws when its 7-cell reach exceeds what is resident (reduced `--radius`). The audit did
  not measure whether vanilla Oblivion can fill the pool at such a radius.
- **Impact**: every resident Oblivion tree card, and every one built after the pool reopens, samples the fallback
  texture until the worldspace is torn down. A second refusal and the final `release_legacy_tree_atlas` release a
  dead handle (warning only; slots are never recycled, so no other texture is hit).
- **Related**: #6092 / #6955 (starvation retry assumes a refusal has no side effect).
- **Suggested Fix**: do not release textures inside `spawn_tree_lod_mesh`; have the Skyrim caller release its own
  per-quad reference on `None`. Add a guard that the legacy path never releases the ring's handle.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The upload-error arm releases `atlas`, and the Oblivion caller takes no reference of its own. Not reproduced.

## Completeness Checks
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
