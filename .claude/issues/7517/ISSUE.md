# #7517: TD4-2026-11-28-06: the Dimension 1 helper `prod_loc.sh` counts several kinds of test-only code as production

https://github.com/matiaszanolli/ByroRedux/issues/7517
labels: low, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 4 (audit tooling and baseline; the Dim 1 lead, confirmed and widened)
- **Location**: `.claude/commands/audit-tech-debt/prod_loc.sh` (the path `case` and the `cfg` regex); claim at `.claude/commands/audit-tech-debt/SKILL.md:67-69`
- **Age**: the `any(test, feature = "test-support")` case since 7f4f32c72 (2026-11-15, #6951); the test-directory case since at least bd45caa4c (2026-05-14)
- **Effort**: small
- **Description**: The skill says the helper reports 0 for pure-test files and removes test-gated items. Three shapes escape. (a) The awk matches only `#[cfg(test…` and `#[cfg(all(test…`, so `#[cfg(any(test, feature = "test-support"))]` is counted. (b) The path filter is `*/tests/*|*tests.rs`, so files under `*_tests/` directories whose own names do not end in `tests.rs` are counted. (c) Files gated by their parent (`#[cfg(test)] mod x;`) with other names are counted.
- **Evidence** (measured; self-test prints "ok"):
  - (a) `crates/sfmaterial/src/index.rs`: `prod_loc` = 1784. A scratch copy with only the line-1152 attribute rewritten to `#[cfg(test)]` reads 1152, so the figure is 55% high. The module comment says it "never ships in the library", and the only enabler outside tests is the bin's dev-dependency (`byroredux/Cargo.toml:83`). `sfmaterial/src/lib.rs:76` has the same attribute (small).
  - (b) 16 files under `crates/nif/src/blocks/{dispatch_tests,shader_tests}/` read non-zero, 8,240 "production" lines in total; the largest is `dispatch_tests/nodes.rs` at 1098. Both directories are declared under `#[cfg(test)]`.
  - (c) `byroredux/src/acquisition_scan.rs` reads 633 (`#[cfg(test)] mod acquisition_scan;`, `main.rs:12-13`); `crates/plugin/src/esm/records/test_support.rs` reads 47. The two `source_scan.rs` copies in renderer and physics read 29 and 8.
  - The other `cfg(any(..))` sites, `any(debug_assertions, test)` and `any(test, feature = "debug-server")`, do ship in some builds and are counted correctly.
- **Impact**: No current ">2000" count changes. `sfmaterial/index.rs` sits 16 lines under the 1800 band while shipping about 1150. A test file in these shapes that grows past 2000 would be filed as a production finding.
- **Related**: #6951 (closed) moved the fixtures behind the feature; the helper was not taught the new gate.
- **Suggested Fix**: Match `any(test, feature = "test-support")` explicitly, not every `any(test, ..)`, because the `debug-server` form ships. Add `*_tests/*` to the zero arm. Either list the parent-gated files or state the limit in the header. Add one self-test fixture for each.

**Checked before filing:** The helper still reads 1784 for `sfmaterial/src/index.rs` and 633 for `acquisition_scan.rs`. The 1152 and 8,240 figures were not re-measured.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
