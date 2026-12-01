# #7648: MODS-D4-10: CI exercises neither the fold oracle nor the runner paths that decide rules 3 and 4

Labels: low, legacy-compat, bug, test-gap

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD ci.yml runs the catalog self-test/check and the runner self-test, and check-playable-smoke-contracts.sh covers the three lmc gates' SKIP path; lmc-fold-oracle.py has no self-test, self_test() calls no run_scenario/run_save_rule/main, and no Rust test names report_json's keys.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates
- **Location**: `.github/workflows/ci.yml:81-86`, `scripts/lmc-conformance.py:588-774`
- **Status**: NEW
- **Description**: CI runs the catalog self-test and check, the runner self-test, and (playable-smoke-contracts) the all-data-absent SKIP of all three `lmc-*.sh`. `lmc-fold-oracle.py` has no self-test. The runner self-test calls no `run_scenario`, `run_save_rule`, `EngineSession` or `main` path (only the pure helpers), and no test pins the `report_json` keys the Python side reads. No workflow runs any LMC gate with data (expected: LMC-LEGAL-001 and no data runner, #5905); that part is not a finding.
- **Suggested Fix**: add a stand-in-binary self-test for the oracle, fake-session cases for rules 3/4, and a JSON-shape test in `preflight_tests.rs`.
- **Mechanism**: all. **Game**: all
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
