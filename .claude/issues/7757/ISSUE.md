# #7757 — INC-02: comments still say only a streaming worker stages tree variants

URL: https://github.com/matiaszanolli/ByroRedux/issues/7757
Labels: low,speedtree,documentation,doc-rot

**Severity**: LOW
**Dimension**: Tech debt, doc rot
**Location**: `byroredux/src/cell_loader/references/tree_geometry.rs` (doc comment of `import_spt_placement`); `byroredux/src/save_io/registry_completeness_tests.rs` (`GrownTreeVariants` row)
**Source**: `docs/audits/AUDIT_INCREMENTAL_2026-12-05.md`, INC-02

## Description
a1342ae19 added off-thread growth for interior loads and corrected the `GrownTreeVariants` doc to "a worker", but two other places still say only a streaming worker stages variants.

## Evidence
- `tree_geometry.rs`: "variant a streaming worker staged (TREE-GEN-014), else one grown here"
- `registry_completeness_tests.rs`: "the .spt variants a streaming worker grew for the cell being applied"

## Impact
Misleads the next reader about what fills the resource. No behaviour effect.

## Suggested fix
Say "a worker thread" in both.

## Completeness Checks
- [ ] **SIBLING**: Other comments about who stages variants checked
