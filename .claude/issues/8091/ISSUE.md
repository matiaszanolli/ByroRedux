# #8091: TD9-2026-12-23-01: `virtual_index_papyrus_get_mod_by_name_light` has failed since the commit that added it (2026-12-16), so `main` CI has not been green for 66 consecutive runs and three later breakages hid behind it

Labels: low, legacy-compat, test-gap, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (tech-debt default; no production defect, trivial fix. The lane has been red for eight days and the later breaks TD9-02..05 hid behind it, so it leads the quick-win queue)
- **Dimension**: 9 Test hygiene
- **Location**: `crates/sdk/src/virtual_legacy_index.rs:665-673` (test), `:415-421` (`adapt_papyrus_game_get_mod_by_name_virtual`)
- **Age**: e7ae0d915 (2026-12-16, "Implement Virtual Legacy Index", LMC-ID-005). 148a890f1 (2026-12-16) knew of it: its message says the suites "pass apart from one sdk test that was already failing (virtual_index_papyrus_get_mod_by_name_light)". Nothing touched the file after.
- **Status**: NEW (no issue names the test: `gh issue list --state all --search virtual_index_papyrus_get_mod_by_name_light` is empty)
- **Effort**: trivial
- **Description**: The test asserts `adapt_papyrus_game_get_mod_by_name_virtual(&index, "Missing.esl") == 0xFFFF`. The adapter returns `LEGACY_OBSCRIPT_MISSING_MOD_INDEX` (255) for any name `get_virtual_index_and_kind` does not know, because an unknown name has no kind; only an *overflow* light plugin returns `PAPYRUS_GAME_MISSING_LIGHT_MOD_INDEX` (0xFFFF) (doc at `:412-414`). CI panics `left: 255, right: 65535` at `virtual_legacy_index.rs:672`.
- **Evidence**: run 51363075769 log: `test result: FAILED. 120 passed; 1 failed` for `byroredux-sdk` in both `cargo test --workspace --no-fail-fast` and the lock-order step. `gh run list --branch main --workflow CI`: last green run is bbec28bfb (2026-12-15 21:33Z); of the 72 runs since, 66 failed, 5 were cancelled, 0 succeeded; the first failure is e7ae0d915 itself.
- **Impact**: Same class as TD9-2026-12-09-01 (#8010, closed): the lane stays red, so a later red test is not noticed. In the window the lane went red for three more independent reasons (TD9-02, TD9-03, TD9-04) that nobody saw as new.
- **Related**: #8010 / #8011 (the prior report's red-lane findings, closed), LMC-ID-005
- **Suggested Fix**: Decide the contract from the SKSE `GetModByName` text, then change one side: either the test expects 255 for a name not in the index (an unknown name has no kind), or the adapter infers `.esl` from the extension. Do not leave the failure acknowledged-but-unowned; file it and make the CI lane the gate.
- **Merge note**: the test lives in `crates/sdk/src/virtual_legacy_index.rs`, the file whose unrouted Papyrus adapters are TD8-2026-12-23-03. If the owner deletes that adapter family, this test goes with it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
