# #8092: TD9-2026-12-23-02: `every_inspectable_component_is_registered` fails because `SleepSurface` carries the `inspect` derive but has no debug registration

Labels: low, test-gap, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (same lane as TD9-01)
- **Dimension**: 9 Test hygiene
- **Location**: `crates/debug-server/src/registration.rs:748` (test, scan at `:725-750`); component at `crates/core/src/ecs/components/furniture.rs:118-129`; registration site `crates/debug-server/src/registration.rs:217-222` (next to `Furniture`, `Seated`)
- **Age**: 869d93f9f (2026-12-23, "lay Fallout 4 sleepers down on a decoded lying-down enter clip")
- **Status**: NEW (same class as #4755, which the test's own message cites; and as TD9-2026-12-09-01/02: a commit verified by the bin's tests only)
- **Effort**: trivial
- **Description**: The commit added `SleepSurface` with `#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]` and added it to `byroredux/src/save_io/registry_completeness_tests.rs` (so the bin's guard was satisfied), but not to `register_components` in the debug-server crate. The roster test scans core's component sources for the derive and requires `register_component::<Name>` in `registration.rs`.
- **Evidence**: run 51363075769: `["SleepSurface"] carry the inspect derive but have no debug registration — byro-dbg cannot inspect them (#4755)`, `test result: FAILED. 28 passed; 1 failed` for `byroredux-debug-server`, in both test steps. `git log -S SleepSurface` over registration.rs is empty.
- **Impact**: `byro-dbg` cannot inspect the component that selects a sleeper's enter clip, the thing the commit's own feature needs to debug; and the lane is red (TD9-01).
- **Related**: #4755, TD9-2026-12-09-01 (the `-p byroredux --bin byroredux`-only verification gap named in CLAUDE.md §Toolchain)
- **Suggested Fix**: Add `register_component::<SleepSurface>(registry, "SleepSurface", vec![]);` beside `Seated` (`registration.rs:222`). Process: a core component change needs `cargo test -p byroredux-debug-server` in the verify recipe, or CLAUDE.md's "verify any `byroredux/src/` change this way" line should say `--workspace` after adding a component.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
