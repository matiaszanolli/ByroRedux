# #7910 — SPT-2026-12-07-D3-03: Source comments predate the generator and the single reader

Labels: low, speedtree, documentation, doc-rot

**Source**: `docs/audits/AUDIT_SPEEDTREE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Taken from the audit; not re-checked at filing.

- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring / Per-Game Variants
- **Location**: see below
- **Description**:
  - `crates/plugin/src/esm/records/tree.rs:175-176`: `tree_data` "No importer reads it yet". The generated route reads it (`leaf_shape`).
  - `byroredux/src/cell_loader/references/import.rs:461` on: says real branch and leaf meshes would come from a future direction. `import_generated` builds them now.
  - `byroredux/src/cell_loader/references/tree_geometry.rs:434`: "`Ok(None)` is a definition that does not parse". `parse_and_import_spt` always returns `Some` (#3078); a bad definition draws the placeholder.
  - `crates/spt/src/version.rs:6` and `:27`: Oblivion "likely needs its own parser" with a "distinct header layout". One walker and one magic read all 159 files.
  - `crates/spt/src/import/mod.rs:114`: sends the open size-source question to #3740, which is closed; #7459 tracks it.
- **Evidence**: The lines named, against `leaf_shape`, `spt_cached_import` and the corpus gate.
- **Impact**: A reader could re-add a negative-cache path or a per-game parser that the code has ruled out.
- **Suggested Fix**: Correct the five comments.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
