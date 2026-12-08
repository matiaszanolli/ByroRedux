# #7908 — SPT-2026-12-07-GEN-01: A huge but finite tree size passes the generator and yields an infinite bound radius

Labels: low, speedtree, terrain-exterior, bug

**Source**: `docs/audits/AUDIT_SPEEDTREE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring (generated route; the generator has no dimension of its own, #7799)
- **Location**: `crates/spt/src/generate/skeleton.rs:255` (the only check on size), `crates/spt/src/import/generated.rs:231` (`local_bound_radius`)
- **Description**: The size (tag 2006) only has to be finite and positive. `Limits` bounds counts, not extent. With coordinates past about 1.8e19 every vertex is still finite, but squaring the half extents overflows `f32`, so `local_bound_radius` is infinite. The placeholder clamps its quad to 16–8192 units for this class of input (#3529); the generated route has no equivalent.
- **Evidence**: Synthetic definition with tag 2006 patched, through `import_variant`: size 1e12 builds with a finite bound; 1e19, 1e22 and 1e30 build with finite vertices and a non-finite bound; 3e38 ends as a Fallback.
- **Impact**: Corrupt or hostile mod definitions only, with the preview on. The infinite radius reaches the mesh's `LocalBound` and the bounds folded from it, and a tree of astronomical size is uploaded and put in a BLAS. No vanilla file is affected.
- **Related**: #3529, TREE-GEN-012
- **Suggested Fix**: End a variant whose extent or bound radius is not finite, or is past a stated size limit, as a Fallback that names it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
