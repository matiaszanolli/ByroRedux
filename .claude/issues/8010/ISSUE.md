# #8010: TD9-2026-12-09-01: `relative_mo2_sources_import_and_persist_the_same_absolute_roots` still seeds the boot request the way #7881 now refuses, so the default test lane is red

Labels: low, legacy-compat, tech-debt, bug, test-gap

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW (tech-debt default; the failure is in the default `cargo test` lane, so the orchestrator may raise it)
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/tests/load_order_cli.rs:21-58`; rule in `byroredux/src/load_order_import.rs:117-135`
- **Age**: rule landed in ae38f67d2 (2026-12-09, Fix #7881); the test last changed in ce4492fc2 (2026-12-03)
- **Status**: NEW (owned by the #7881 follow-up, not by the CI lane; no open issue names the test)
- **Effort**: trivial
- **Description**: #7881 made `--import-load-order --write` with no `--game` keep an existing profile-style request only when the profile's
  Data directory (resolved through the profile registry) is the Data directory the import ran for. The test writes
  `BootRequest::for_profile("fnv")` into `boot.toml`, then runs the CLI four times with `--esm <tmp>/Data/FalloutNV.esm` and no `--game`.
  `fnv` resolves to the registry's install, not the tempdir, so the first run bails: "the existing boot request is for profile 'fnv', whose Data directory is not .../Data". The commit touched only `load_order_import.rs`; this test was not updated.
- **Evidence**: CI run 48397546657 (f60c80b8a, after ae38f67d2): `tests/load_order_cli.rs:57` panics with the message above (`/tmp/audit/tech-debt/ci_failed.log` line 5171). `git log -- byroredux/tests/load_order_cli.rs` has nothing after 12-03. The error text names the fix ("Give --game <key> for this game, write to another path, or delete the file").
- **Impact**: This is a real behaviour change, not a flaky or vacuous test, so the failure is correct and the fixture is stale. It keeps `Test + lock-order detector` red on both of its steps' first half, so a later red test hides behind it. The suite the project's own instructions prescribe for a `byroredux/src/` change (`cargo test -p byroredux --bin byroredux`, CLAUDE.md) does not build `byroredux/tests/*.rs`, which is how the change landed green locally.
- **Related**: #7881 (closed), #7753, #7746; TD9-2026-12-09-02 (same "bin-only verification" gap)
- **Suggested Fix**: Pass `--game fnv` in the test (and make the seeded Data directory resolve, e.g. via `--games-root`), or seed the request so `is_self_contained()` holds; add a case for the refusal itself. Add `cargo test -p byroredux --tests` to the `docs/contributing.md` §Tests recipe for `byroredux/src/` changes.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
