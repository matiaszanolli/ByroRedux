# #8031: INC-04: New Vegas breakdown recipes grant too many of their first output

Labels: high, gameplay, inventory, game:fnv, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-04.

- **Severity**: HIGH
- **Dimension**: gameplay
- **Location**: `byroredux/src/crafting.rs:304-327`
- **Status**: NEW
- **Changed in**: 54d675f7d
- **Description**: the first output's count became the sum of every output's count, and the other outputs are still granted.
- **Evidence**: 14 of the 105 `RCPE` records in `FalloutNV.esm` have several outputs. `RecipeBreakdown127mm` gives 40 cases instead of 1; `RecipeBreakdown50MG` gives 86 of its first output instead of 20. The test expectation was edited from `1` to `40`.
- **Impact**: items are duplicated and saved. Breaks CRFT-DATA-002.
- **Suggested Fix**: restore the first output's own count and the old expectation.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
