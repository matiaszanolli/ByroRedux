# #8048: INC-21: the `mem:` line cannot report released references or the locator

Labels: low, performance, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-21.

- **Severity**: LOW
- **Dimension**: memory residency
- **Location**: `crates/plugin/src/esm/heap_bytes.rs:155-170`
- **Status**: NEW
- **Changed in**: 7c4d19d6e, 338898256
- **Description**: `placed_refs_released` is always 0 (the vector is empty), and `locator_heap_bytes` reaches only an example.
- **Suggested Fix**: add a locator row and drop or redefine the released row.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
