# #8090: TD8-2026-12-23-04: The non-blocking `--all-targets` clippy lane is red at 77087f049: 19 lints in five crates, all in test code

Labels: low, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (lower-priority bucket per the skill; the blocking `cargo clippy --workspace --keep-going -- -D warnings` step finished green in the same job, no `error` lines)
- **Dimension**: 8 Dead code & cruft (clippy gate, non-blocking lane)
- **Location**: from job 158890399714 (run 51421316838, still in progress at audit time), step `cargo clippy --workspace --all-targets --keep-going -- -D warnings`:
  - `crates/spt/src/generate/tests.rs:1453` unused `mut`;
  - `crates/renderer/src/radiance_cache.rs:385,538` assertions on constants; `crates/renderer/src/vulkan/cloud_noise/metrics.rs:533` `chunks_exact` with a constant size, `:1448` loop variable `repeat` indexes `means[k]`;
  - `crates/scripting/src/fragment/vm/tests.rs:6` and `crates/scripting/src/obscript_more/tests.rs:6` unused import `GlobalSlot as PluginGlobalSlot`; `crates/sdk/src/virtual_legacy_index.rs:560` unused import `FormRef`;
  - `byroredux/src/systems/travel.rs:1572,1606,1645,1675` hex literals not in equal groups; `byroredux/src/cornell/recede_lab.rs:197` assertion on a constant; `byroredux/src/systems/eat_sleep.rs:1389,1504` field assignment after `Default::default()` and `:1453,1494` `type_complexity`; `byroredux/src/systems/sandbox.rs:983` `type_complexity`, `:1003` field assignment.
- **Status**: NEW (the earlier re-zeroings #7530, 3c9949ec9 are closed; this is accumulation since; the lane's own annotation reads "test/example-target lints have accumulated (non-blocking, #5621 / #6492)")
- **Age**: eat_sleep.rs, sandbox.rs and travel.rs are all touched by the head commit `77087f049`; metrics.rs by the same commit; the rest not dated (budget)
- **Effort**: trivial per site, small in all
- **Description**: 1 + 4 + 3 + 11 = 19 `error` lines (the bin's "11 previous errors" = travel 4 + recede_lab 1 + eat_sleep 4 + sandbox 2). Because `byroredux-spt`, `byroredux-renderer`, `byroredux-scripting` and `byroredux-sdk` fail as "lib test" targets, their remaining test-target lints are not shown either; this list is a lower bound.
- **Impact**: Hides further test-target lints behind the first failure per crate; the lane stays red-but-green-reporting until someone sweeps it, the usual accumulation pattern.
- **Suggested Fix**: One sweep commit (`cargo clippy --workspace --all-targets --keep-going` in a side target dir, per the `--keep-going` note), then re-read the crates it unhid.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
