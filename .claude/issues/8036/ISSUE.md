# #8036: INC-09: release by FormID can empty the wrong interior (latent)

Labels: high, esm-plugin, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-09.

- **Severity**: HIGH (floor; unreachable while INC-13 (#8040) stands)
- **Dimension**: esm
- **Location**: `crates/plugin/src/esm/cell/index.rs:884-890`
- **Status**: NEW
- **Changed in**: 8ac90276d
- **Description**: the lookup finds the right key, converts it to `editor_id`, and looks up by name. Two interiors sharing a name resolve to the first.
- **Evidence**: `locate_refr` handles this case (#7829); the release does not.
- **Impact**: a possibly loaded cell is emptied and the unloaded one stays held.
- **Suggested Fix**: release through `self.cells.get_mut(&key)`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
