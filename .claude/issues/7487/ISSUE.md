# #7487: TD9-2026-11-28-01: The only tests that run the closed-HIGH #2963 lifecycle-class fix are `#[ignore]`d, and the pin list has no `ui` lane

https://github.com/matiaszanolli/ByroRedux/issues/7487
labels: medium, ui, test-gap, tech-debt, bug, game:fo4

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: MEDIUM (skill trigger: an `#[ignore]`d test that guards a fix from a closed HIGH issue)
- **Dimension**: 9 (test hygiene)
- **Location**: `crates/ui/src/avm2_host.rs:1674-1699` (`installed_menus_without_destroy_trait_report_the_partial_lifecycle`), `:2027-2084` (`all_installed_fallout4_swfs_round_trip_through_injection`); the fix is the class predicate at `:191-200`; `.github/real-data-pins.txt`; the lane map in `scripts/run-real-data-pins.sh`
- **Age**: e35452ad7 (2026-11-15, Fix #6999) turned these from self-skipping plain tests into `#[ignore]`d ones. Before that, they ran in every `cargo test` on a machine with FO4 installed.
- **Effort**: small
- **Description**: #2963 (`high`, closed) was four vanilla FO4 menus failing to load because `inject_host_object_adapter` required the `onCodeObjDestruction` trait. The fix requires only `property` and `on_create`. No non-ignored test sends a two-trait lifecycle class through that predicate:
  - `generated_adapter_omits_destroy_helper_when_class_lacks_the_trait` (`:1529`) calls `build_adapter_abc(.., false)` directly, so it starts after the class has already been found.
  - `marker_without_a_lifecycle_class_degrades_to_not_present` (`:2086`) is the only non-ignored caller of `inject_host_object_adapter`. Its ABC has `instances: Vec::new()`, so it passes with either predicate.
  - The synthetic AVM2 movie in `avm2_host/path_helpers.rs` (`driver_abc`, `start`) calls the installer directly and never runs the finder.
- **Evidence**: a grep for `inject_host_object_adapter(` over `crates/ui` and `byroredux/src` gives the definition, four calls inside ignored tests (`:1688`, `:2044`, `:2262`/`:2276`, `:2322`/`:2341`) and the one `NotPresent` call at `:2112`. `grep -c all_installed_fallout4_swfs .github/real-data-pins.txt` is 0. The script's lanes are `plugin-lib`, `plugin-esm`, `scripting-lib`, `scripting-catalog`, `bin` and `nif-corpus`.
- **Impact**: by reading the code (not by mutation), adding `object.on_destroy` back to the required set would pass `cargo test --workspace` and the pin runner, while DialogueMenu, TerminalMenu, SPECIALMenu and MultiActivateMenu lost their host object. The `parsers` job does run `ui --ignored`, but the workflow is manual-only with no registered runner (#5905).
- **Related**: #2963, #6999, #5905, #6183.
- **Suggested Fix**: add a synthetic default-lane test: an ABC instance with `BGSCodeObj` + `onCodeObjCreate` only, asserting `AdapterInjectedWithoutDestroyHook`. `patch_root_constructor` needs a matching constructor body in the fixture. Alternatively, add a `ui-lib` lane (`-p byroredux-ui --lib`) to the script and pin both tests.

**Checked before filing:** The two `#[ignore]` attributes and the missing `ui` pin were confirmed at b6449ff48. The claim that reverting the fix would still pass was not tried.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
