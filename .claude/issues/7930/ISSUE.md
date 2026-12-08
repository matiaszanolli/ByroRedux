# #7930 — TD8-2026-12-07-01: Two `MeshRegistry` methods have no production caller

Labels: low, renderer, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 8 Dead code
- **Location**: `crates/renderer/src/mesh.rs` (`admit_uncached_prop_upload`, `tree_resident_vertices`)
- **Effort**: trivial
- **Description**: `admit_uncached_prop_upload` is a prop-only wrapper that only this file's tests call; production calls `admit_uncached_upload`, whose doc still defers to the wrapper. `tree_resident_vertices` has no caller at all.
- **Evidence**: `grep -rnw` over `crates` and `byroredux`.
- **Impact**: rustc does not report unused `pub` items in a library, so they stay.
- **Suggested Fix**: Delete both, moving the #7539 sentence onto `admit_uncached_upload`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
