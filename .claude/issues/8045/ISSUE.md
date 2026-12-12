# #8045: INC-18: the clippy gate fails apart from the compile errors

Labels: medium, tech-debt, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-18.

- **Severity**: MEDIUM
- **Dimension**: build
- **Location**: `texture_registry/mod.rs:596`; 29 errors in `byroredux`
- **Status**: NEW
- **Changed in**: d5e77e983, 54d675f7d, 8f082597c, and 7d3f5d179 (before this window)
- **Description**: the renderer lint stops clippy before it reaches the binary. Behind it, 13 errors come from this window and 16 (`transition.rs`, `gait.rs` and related) from 12-08.
- **Evidence**: clippy run in the worktree with the renderer line patched.
- **Impact**: the blocking lane stays red after INC-01 (#8028) is fixed.
- **Suggested Fix**: fix or remove the unused stubs along with the lints.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
