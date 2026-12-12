# #8047: INC-20: FNV `IMOD` items never read the Quest Item flag

Labels: low, esm-plugin, inventory, game:fnv, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-20.

- **Severity**: LOW (no vanilla `IMOD` sets it)
- **Dimension**: esm
- **Location**: `crates/plugin/src/esm/records/dispatch_misc_gameplay_b.rs:123-129`
- **Status**: NEW
- **Changed in**: d0936aaf0
- **Description**: the arm uses a walker that drops record flags. **Impact**: a mod's quest weapon mod could be dropped or sold.
- **Suggested Fix**: use the flags walker and `header_quest_item`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
