# #7915 — TD1-2026-12-07-01: `texture_registry/upload.rs` crossed 2000 production lines (1993 to 2135)

Labels: low, renderer, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/renderer/src/texture_registry/upload.rs`
- **Effort**: medium
- **Description**: The file holds two jobs. One is DDS enqueue and batch recording (`enqueue_dds_*`, `flush_upload_batch`, `record_queued_upload`, `install_staged`). The other is streaming and budget policy (`BudgetRow`, `EvictionCursor`, `FundingPool`, `apply_wanted`, `spend_budget`, promotion and demotion, `fill_residency_telemetry`).
- **Evidence**: `prod_loc` gives 2135; 1993 at a8ee65d44.
- **Impact**: Every streaming-policy change and every upload change edits the same file.
- **Related**: TD1-02, TD9-01, closed #6948
- **Suggested Fix**: Move the policy half into the existing `budget.rs` / `residency.rs` siblings (or a `streaming.rs`). Update `texture_registry::SOURCES`, `texture_registry_tests.rs` and `function_size_pin_tests.rs`, which read this file as text.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
