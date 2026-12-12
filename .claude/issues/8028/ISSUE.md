# #8028: INC-01: `main` does not compile

Labels: critical, save-load, physics, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-01.

- **Severity**: CRITICAL
- **Dimension**: build
- **Location**: `byroredux/src/save_io/live_load.rs:787`, `byroredux/src/ragdoll_pose_tests.rs:29-99`, `byroredux/src/ragdoll_pose.rs:601`
- **Status**: NEW
- **Changed in**: 28c0d70d4 (titled "Add plan…"), 1859d9ada
- **Description**: three separate errors in `byroredux`. A log statement was collapsed into one comment line, which swallows the block it opens and leaves a delimiter unclosed. A doc block and two new test functions were pasted between a test's signature and its body. `AccumRootBind` lost `#[derive(Debug, Clone, Copy)]`.
- **Evidence**: `this file contains an unclosed delimiter`; ``expected one of `->`, `where`, or `{` ``; `E0507` at `ragdoll_pose.rs:982`.
- **Impact**: the engine cannot be built from `origin/main`. CI's test, clippy and Vulkan validation lanes cannot reach the code. Failures that appeared behind it (INC-02 (#8029), INC-06 (#8033), INC-18 (#8045)) went unnoticed.
- **Suggested Fix**: restore the closing `};` and put the log statement on real lines; restore the test signature and drop both placeholder tests (one takes arguments, so it cannot be a `#[test]`); restore the derive.

## Notes
- The added log statement also reads `report.absent` after the loop has moved it, and `removed_mod_report` already logs the same absences per plugin, so the local fix drops the statement.
- A local fix is written and not pushed yet. With it, `cargo test --workspace` passes (14,534 tests, lock-order detector off and on).
- CI stays red after that fix: see the clippy and shader-parity findings (INC-18 (#8045), INC-02 (#8029)).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
