# #7970: TD1-2026-12-09-02: `prod_loc` counts `cloud_noise/metrics.rs` (608 lines, test-only) as production

Labels: low, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 1 Complexity (measurement tool)
- **Location**: `.claude/commands/audit-tech-debt/prod_loc.sh:40-46` (the pure-test file list) and its self-test (`:243-250`); the file is `crates/renderer/src/vulkan/cloud_noise/metrics.rs`
- **Status**: NEW (a recurrence of the #7517 class: "a new test-only file under another name is counted as production until it is listed")
- **Age**: 3592dd30c, 2026-12-08 (Cloud Styles Phase 0/1)
- **Effort**: trivial
- **Description**: `crates/renderer/src/vulkan/cloud_noise.rs:328-329` declares `#[cfg(test)] mod metrics;`. The whole file is the `#[ignore]`d `cloud_deck_metrics` Vulkan measurement test plus its helpers, but it has no `#[cfg(test)]` inside it and its name is not `tests.rs` / `*_tests.rs`, so `prod_loc` reports 608.
- **Evidence**: `prod_loc crates/renderer/src/vulkan/cloud_noise/metrics.rs` prints 608. A sweep of every `#[cfg(test)] mod x;` declaration in `crates/`, `byroredux/` and `tools/`, followed to its file, found exactly this one file and `crates/plugin/src/esm/test_paths.rs` with a non-zero count; `test_paths` is deliberately compiled unconditionally (`crates/plugin/src/esm/mod.rs:22-28` says why), so it is correct. Its unpinned `unsafe fn measure` (235 code lines) shows up in any function-size scan for the same reason.
- **Impact**: Today none (608 is far from 2000), but the watch list, the per-directory sizes and the function scan all count 608 test lines as production, and a test fixture that grows past 2000 would be filed as a split candidate.
- **Suggested Fix**: add `*crates/renderer/src/vulkan/cloud_noise/metrics.rs` to the second `case` arm group and a `_prod_loc_expect_listed crates/renderer/src/vulkan/cloud_noise/metrics.rs crates/renderer/src/vulkan/cloud_noise.rs metrics` line to the self-test.
- **Related**: #7517.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
