# #8052: INC-25: `memmap2` was added without a recorded approval

Labels: low, dependencies, tech-debt, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-25.

- **Severity**: LOW
- **Dimension**: dependencies
- **Location**: `Cargo.toml:186`, `docs/prd/memory-residency.md:680-681`
- **Status**: NEW
- **Changed in**: 8f082597c (titled as an ECS refactor)
- **Description**: the PRD says MRS-IDX-008 "waits for the owner's call on a memory-mapping dependency". Approval may exist outside the repository.
- **Suggested Fix**: record the decision, or remove the dependency.
