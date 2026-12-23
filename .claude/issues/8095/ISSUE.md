# #8095: TD9-2026-12-23-05: a new test-harness helper in `cloud_noise/metrics.rs` took over `deck_table`'s doc, which fails the `Text-source integrity` job

Labels: low, renderer, test-gap, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (the job is red; the splice is a doc, not behaviour)
- **Dimension**: 9 Test hygiene (the file is `#[cfg(test)] mod metrics;`, `crates/renderer/src/vulkan/cloud_noise.rs:328-329`, so this is a test-doc splice)
- **Location**: `crates/renderer/src/vulkan/cloud_noise/metrics.rs:617-621` (doc block + `fn opaque_follows_coverage`) and `:642` (`unsafe fn deck_table`, now with no doc)
- **Age**: d44366090 (2026-12-21) wrote `/// The deck's own numbers (§8 of the PRD): one row per sky.` above `deck_table`; 77087f049 (2026-12-23) inserted `opaque_follows_coverage` and its own doc directly below that line (blame lines 617-621).
- **Status**: NEW
- **Effort**: trivial
- **Description**: The new helper's doc now reads "The deck's own numbers (§8 of the PRD): one row per sky. CLD-WX-003: a type 0 deck renders opaque within ..." and the helper is documented as the deck table; `deck_table` lost the line. `scripts/check-rust-doc-owners.py` is built to catch exactly this transfer.
- **Evidence**: run 51421316838 (77087f049), job `Text-source integrity`, step "Check Rust doc comment ownership in the change range": `crates/renderer/src/vulkan/cloud_noise/metrics.rs:621: opaque_follows_coverage picked up documentation from deck_table`, exit code 1.
- **Impact**: A red hosted gate on every push until fixed; the table's doc is wrong for both functions.
- **Suggested Fix**: Move the "deck's own numbers" line down to sit directly above `unsafe fn deck_table` (`:642`) and keep the CLD-WX-003 lines on `opaque_follows_coverage`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
