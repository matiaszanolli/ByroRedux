# #8009: TD8-2026-12-09-09: Two crates build an example named `inspect`, and cargo warns it will become a hard error

Labels: low, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (build hygiene; closest fit, route if another dimension owns it)
- **Location**: `crates/hkx/examples/inspect.rs`, `crates/plugin/examples/inspect.rs`
- **Status**: NEW
- **Age**: b997ea133 (Fix #5856, 2026-10-15) folded the one-liner examples into one `inspect.rs` per crate
- **Effort**: trivial
- **Description**: The CI test job (`cargo test --workspace --no-fail-fast`) prints "warning: output filename collision at
  .../target/debug/examples/inspect" and the same for `inspect.dwp`: both packages' `inspect` example write to the same file,
  and cargo says "this may become a hard error in the future" (rust-lang/cargo#6313). The collision also means the two binaries
  can overwrite each other in `target/`.
- **Evidence**: `/tmp/audit/tech-debt/ci_failed.log`, first lines of the `Test + lock-order detector` job. No `[[example]]`
  rename exists in either `Cargo.toml`.
- **Impact**: Today a warning; one cargo release from a workspace-wide build error.
- **Suggested Fix**: Name them `hkx_inspect` and `plugin_inspect` (via `[[example]] name`/`path` or by renaming the files) and
  update the `cargo run --example plugin_inspect` and `cargo run --example hkx_inspect` mentions in docs.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
