# #8035: INC-08: a released cell would load empty (latent)

Labels: high, esm-plugin, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-08.

- **Severity**: HIGH (floor; unreachable while INC-13 (#8040) stands)
- **Dimension**: esm
- **Location**: `crates/plugin/src/esm/cell/index.rs:1400-1427`
- **Status**: NEW
- **Changed in**: 338898256, 8ac90276d
- **Description**: release sets `references = Vec::new()`, persistent references included. No load path decodes them again.
- **Evidence**: `cell.references` is read directly at `load.rs:630`, `exterior/apply_job.rs:362`, `exterior/persistent.rs:442`, `streaming/pre_parse.rs:735`; only `locate_refr` and `heap_bytes.rs` consult `references_released`.
- **Impact**: once release works, revisiting a cell spawns none of its objects. Door graph, audio markers, mines and saved corpse state would miss entries too.
- **Suggested Fix**: restore references through the decoder before any load reads them, keep persistent ones, and log a decode mismatch.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
