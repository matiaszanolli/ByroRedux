# #8000: TD7-2026-12-09-05: SOUN `SDSC` is decoded with a hand-indexed `from_le_bytes`, beside an existing `read_u32_sub` (regression of #6188)

Labels: low, esm-plugin, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

**Regression of closed #6188** (the class: a `get(..N)` gate paired with hand-indexed `from_le_bytes` instead of `SubReader` / `read_u32_sub`).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers (also Dim 2)
- **Location**: `crates/plugin/src/esm/records/soun.rs:160-168`
- **Status**: Regression of #6188 (the class: a `get(..4)` gate paired with `from_le_bytes([bytes[0], …, bytes[3]])` instead of `SubReader` / `core::bytes::le_*_at`)
- **Age**: cfc00afae, 2026-12-09 (#7804)
- **Effort**: trivial
- **Description**: The new `descriptor` field finds the sub-record with `.iter().find(…)`. It then slices `data.get(..4)` and rebuilds the `u32` by hand. `common::read_u32_sub(subs, b"SDSC")` (`records/common.rs:336`) does exactly this through `le_u32_at`, and `tree.rs:216` already uses it for `PFIG`.
- **Evidence**: `.and_then(|s| s.data.get(..4)).map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))`
- **Impact**: The gate length and the four indexes must be edited together. A fifth copy of the pattern lands in a file whose neighbours already use the helper.
- **Suggested Fix**: `descriptor: read_u32_sub(subs, b"SDSC").filter(|&form| form != 0).map(|form| remap_fid(form, remap))`

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
