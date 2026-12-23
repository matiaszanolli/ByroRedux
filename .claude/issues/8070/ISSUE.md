# #8070: TD2-2026-12-23-08: #7973's FNV-1a consolidation left two bytewise test-side copies in crates that reach `core::hash`

Labels: low, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/save_io/serde_default_guard_tests.rs:596` (`save_shape_fingerprint`), `crates/spt/src/generate/tests.rs:642` (`digest`); home `crates/core/src/hash.rs` (`FNV1A_64_OFFSET`, `fnv1a_64_extend`, `Fnv1a64`)
- **Status**: Regression of #7973 (partial fix; closed with "removes the save and bench Hasher twins plus two stray copies")
- **Age**: serde guard 06f867420 (2026-08-24); spt test 2d106d100 (2026-11-28); both pre-date the 12-09 report but neither was in its list
- **Effort**: trivial
- **Description**: Both are the same `h ^= byte; h = h.wrapping_mul(0x100000001b3)` loop starting at `0xcbf29ce484222325`. `spt` already depends on `byroredux-core` and the bin tests can reach `byroredux_core::hash` (30 call sites do). Not touched: `binkaudio/tests/fixture.rs:28` and `bink2/tests/probe_stream.rs:20` (crates without a core dependency, test-only) and the word-fold hashes (`caustic.rs`, `groundcover_bench.rs:994`, `render/skinned.rs`, `created.rs::mix_key`), which are a different hash.
- **Suggested Fix**: both call `fnv1a_64_extend(FNV1A_64_OFFSET, bytes)`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
