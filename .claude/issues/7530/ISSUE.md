# #7530: TD8-2026-11-28-01: The `--all-targets` lane is red, and `byroredux-spt` failing as a library now keeps the plugin's test targets and the whole binary from being linted

https://github.com/matiaszanolli/ByroRedux/issues/7530
labels: low, tech-debt, bug, test-gap

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW (the skill's lower-priority non-blocking bucket; no promotion trigger)
- **Dimension**: 8 - Dead Code & Backwards-Compat Cruft (clippy lane)
- **Location**: `crates/spt/src/recon/mod.rs:100,111`; `crates/plugin/Cargo.toml:34-35`; the sites below
- **Age**: the shadow dates from c6950b759 (2026-11-28), which added `byroredux-spt = { features = ["recon"] }` to plugin's dev-dependencies. The `recon` lint sites date from 8b77cb7c2 (2026-05-09), but under this lane the module's non-test library build first compiled with that commit. The other sites date from 2026-11-19 to 11-24.
- **Effort**: small
- **Labels**: tech-debt, test-gap
- **Description**: with all targets, resolver 2 unifies plugin's dev-dependency feature, so the `byroredux-spt` **library** is built with `recon` and fails on two `collapsible_if`. It is a normal dependency of `byroredux` and a dev-dependency of `byroredux-plugin`. `--keep-going` therefore never schedules plugin's test and example targets or any `byroredux` target. The step log has no `Checking byroredux-plugin` and no `Checking byroredux ` line. The blocking gate does not enable `recon`, so it stays green.
- **Evidence**:
  - Printed at a8ee65d44, 12 sites:
    - `spt/src/recon/mod.rs:100,111` (lib, `collapsible_if`) and `:210,:214,:226` (lib test, `needless_range_loop`)
    - `native-ui/src/page_strings_tests.rs:386` (`needless_update`)
    - `nif/examples/kf_root_probe.rs:15` (`needless_borrows_for_generic_args`)
    - `renderer/src/mesh.rs:2364` (`manual_is_multiple_of`), `renderer/src/vulkan/context/resources.rs:1134` (`useless_asref`), `renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:2154` (`collapsible_if`)
    - `scripting/src/jcontainers.rs:744` (`bool_comparison`), `scripting/src/vm_state.rs:283` (`items_after_test_module`)
  - `error: could not compile byroredux-spt (lib) due to 2 previous errors`.
  - **Hidden at HEAD, 16 more.** Run 46162099467 (f03562092, before the shadow in effect) reached the downstream targets and reported these. The cited source lines are still present at a8ee65d44:
    - `byroredux/examples/door_motion_census.rs:113` (`collapsible_if`)
    - `byroredux` bin test: `duplicate_mod` on `crates/xwma/tests/support/fixture.rs` (`#[path]` mounted at `asset_provider/tests/xwma_effects.rs:6`, `systems/dialogue_voice.rs:82`, `commands/assets.rs:163`); `cell_loader/references/synth_child_tests.rs:207,213` (`needless_borrow`); `bow.rs:753` and `inventory/tests.rs:3618` (`field_reassign_with_default`); `commands/depth.rs:448` and `menuxml_rest.rs:401,451` (`chunks_exact_to_as_chunks`)
    - `byroredux-plugin` lib test: `esm/records/items.rs:2963,2964,2965` (two on 2965), `:2981` (`needless_borrows_for_generic_args`); `esm/records/misc/location.rs:391` (`unnecessary_to_owned`); `esm/records/list_merge_tests.rs:92` (`needless_borrow`)
    - The ninth bin-test error of that run, in `cell_loader/references/import_tests.rs`, has since been fixed (50abc1c22 rewrote the line).
  - So at least 28 sites. Plugin and binary targets may hold newer ones that no CI run has reported.
- **Impact**: lints in the two largest test bodies now accumulate with no signal at all, not even a line in the non-blocking log. Fixing only the 12 printed sites would surface at least 16 more.
- **Related**: #6492, #5621. Same commit also made the `ci.yml:188-189` comment false ("`cargo test --workspace` leaves `recon` off"), which is the stated reason for the separate recon test step; that comment is Dim 3 / Dim 9 material and is not filed separately here.
- **Suggested Fix**: fix the two library lints in `recon/mod.rs` first, then re-run the lane and clear what appears (mount the xwma fixture once in the binary and `use` it from the other two). Correct the `ci.yml` comment in the same change.

**Checked before filing:** The two library lint sites and plugin's `recon` dev-dependency were confirmed at b6449ff48. The other sites come from CI logs. CI runs for newer commits were still in progress when this was filed.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
