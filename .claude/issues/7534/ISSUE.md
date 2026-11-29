# #7534: TD9-2026-11-28-05: A new test builds the forbidden weak `#[cfg(test)]` cut with `concat!`, which the guard cannot see

https://github.com/matiaszanolli/ByroRedux/issues/7534
labels: low, test-gap, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 9 (source-scan tests)
- **Location**: `crates/video/src/lib.rs:1128-1129` (`the_soundtrack_temp_file_is_created_exclusively`); the guard is `no_source_scan_cuts_with_the_weak_cfg_test_needle`, `byroredux/src/workspace_hygiene_tests.rs:843-912`
- **Age**: b08c28ebb (2026-11-21, Fix #7143)
- **Effort**: trivial
- **Description**: the test slices `include_str!("lib.rs")` at `.find(concat!("#[cfg(", "test)]"))`. That is the bare weak needle, which truncates at any earlier `#[cfg(test)]` item. The guard matches contiguous spellings such as `find("#[cfg(test)]")` line by line, so the split literal passes, and the file is not on its allowlist.
- **Evidence**: `let production = &include_str!("lib.rs")[..include_str!("lib.rs").find(concat!("#[cfg(", "test)]")).unwrap()];`. A grep for `concat!("#[cfg(` over `crates`, `byroredux` and `tools` finds only this line.
- **Impact**: correct today, because the first match is the test module at line 854. Adding a `#[cfg(test)] fn` or `use` above the soundtrack code would silently shrink the scanned text, and the `File::create(` ban would pass vacuously.
- **Related**: #5469, #7143. `video` has no dependency obstacle: it already uses `byroredux_core::atomic_file`.
- **Suggested Fix**: use `byroredux_core::source_scan::production_text(include_str!("lib.rs"))`. Optionally teach the guard to reject a `find`/`split` whose argument is a `concat!` containing `#[cfg(`.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
