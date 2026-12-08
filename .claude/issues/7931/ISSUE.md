# #7931 — TD9-2026-12-07-01: `texture_registry::SOURCES` says it holds every production file and omits three of seven

Labels: low, renderer, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `crates/renderer/src/texture_registry/mod.rs` (`SOURCES`); consumer `texture_alpha_and_avg_rgb_are_not_hashed_by_texture_handle` in `crates/renderer/src/vulkan/context/mod.rs`
- **Effort**: trivial
- **Description**: The constant concatenates `lookup.rs`, `release.rs`, `upload.rs` and `mod.rs`. `budget.rs`, `residency.rs` and `dynamic_rgba.rs` (about 1100 lines) are not in it. Its own doc names the failure: a negative assertion over a shrunken corpus passes by not looking.
- **Evidence**: The `concat!` list against `ls crates/renderer/src/texture_registry/`.
- **Impact**: The forbidden per-handle hash maps could return in any of the three files with the guard green. TD1-01 proposes moving more code into two of them.
- **Suggested Fix**: Add the three files (keeping `mod.rs` last), or walk the directory at test time.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
