# #8037: INC-10: every cell load now does locator lookups over the whole load order

Labels: high, esm-plugin, performance, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-10.

- **Severity**: HIGH (floor; by impact MEDIUM, cost not measured)
- **Dimension**: performance
- **Location**: `crates/plugin/src/esm/cell/index.rs:1340-1392`, `byroredux/src/asset_provider/script.rs:1190`
- **Status**: NEW
- **Changed in**: 52289ea04
- **Description**: walkers that iterated vectors now call `locate_refr` per reference, which allocates two strings for each interior one. Several run on every interior load.
- **Evidence**: up to about ten full passes per door; FO4 has 1.25M references. Activate-parent child order also became random per run.
- **Impact**: likely load-time stall on the frame thread.
- **Suggested Fix**: walk resident `cell.references` once, decoding only released cells; measure with the locator timing mode.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
