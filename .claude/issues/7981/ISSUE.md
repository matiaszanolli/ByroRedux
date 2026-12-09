# #7981: TD3-2026-12-09-02: Comments in five files still name the REFR XATO / XTXR producers that #7944 deleted, and three deleted symbols

Labels: low, esm-plugin, nif-parser, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `byroredux/src/cell_loader/spawn/mesh_instance.rs:329,378-379,510-518,535,2001-2020,2237`;
  `byroredux/src/cell_loader/refr.rs:83,101`; `crates/nif/src/import/material/mod.rs:473`;
  `crates/nif/src/import/types/material.rs:713-718`; `crates/plugin/src/esm/records/mswp.rs:43`;
  `crates/plugin/src/esm/cell/base_objects.rs:119-125`
- **Status**: NEW for the comments. The dead overlay fields and their `pick` routing are Existing: #7954 (OPEN), which does
  not mention comments or the nif/plugin files.
- **Age**: 49df86404 (#7944), 2026-12-09
- **Effort**: small (comment-only, one file per commit)
- **Description**: #7944 removed the XATO / XTXR walker reads, `apply_slot_swap`, `merge_from_texture_set`, and
  `TXST_FLAG_MODEL_SPACE_NORMALS`. The comments above still describe them as the live source of overlay slots:
  - `mesh_instance.rs:515-518,2003,2020` calls `apply_slot_swap` "always lands slot 5 in `env_mask`", and `:510` names
    `merge_from_texture_set`. Neither function exists.
  - `base_objects.rs:123` (`DecalData` doc) says the DNAM sibling "IS consumed (`TXST_FLAG_MODEL_SPACE_NORMALS` in
    `byroredux/src/cell_loader/refr.rs`)". The const is gone and no production reader of the REFR-side flag remains.
  - `nif/import/material/mod.rs:473` and `types/material.rs:713-718` say the overlay resolves an `XTXR` slot through
    `shader_type`. No XTXR is parsed.
  - `mswp.rs:43` names an "XATO MNAM-only TXST case" that no longer reaches the loader.
  - `mesh_instance.rs:378-379,535` and `refr.rs:83,101` say the wire-slot picks are "the TXST/XTXR path".
- **Evidence**: `git show 49df86404 --stat`; `grep -rnw "apply_slot_swap\|merge_from_texture_set\|TXST_FLAG_MODEL_SPACE_NORMALS" crates byroredux --include=*.rs` returns only comments.
- **Impact**: A reader looking for who fills `env_mask` or the wrinkle pick follows a producer that was deleted.
- **Suggested Fix**: Fold the comment edits into the #7954 cleanup for `refr.rs` / `mesh_instance.rs`; rewrite the
  nif, plugin and `base_objects.rs` ones now (the `DecalData` paragraph can lose its "asymmetry" sentence).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
