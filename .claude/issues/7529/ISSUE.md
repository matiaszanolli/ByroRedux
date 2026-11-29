# #7529: TD7-2026-11-28-06: `decode_probe.rs` re-declares the record-header "deleted" bit that `reader.rs` was consolidated to hold once

https://github.com/matiaszanolli/ByroRedux/issues/7529
labels: low, esm-plugin, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 7 (magic numbers). Location is `crates/plugin/src/esm/`, one level above the listed `records/` path.
- **Location**: `crates/plugin/src/esm/decode_probe.rs:27` (`const FLAG_DELETED: u32 = 0x20;`); test-side `crates/plugin/src/esm/opaque.rs:329` (`head.flags & 0x20 != 0`); canonical `crates/plugin/src/esm/reader.rs:33`
- **Age**: `55f4f8bee` (2026-11-23, LMC-REC-010)
- **Effort**: trivial
- **Description**: the canonical constant is `pub(crate)` and its doc says it is so "because two independent consumers test this bit and used to declare it twice ... One name, one bit." `decode_probe.rs` already imports `FLAG_COMPRESSED` from the same module (`:25`) and declares its own deleted bit two lines below.
- **Evidence**: `use super::reader::{EsmReader, EsmVariant, FLAG_COMPRESSED};` followed by `const FLAG_DELETED: u32 = 0x20;`.
- **Impact**: the probe builds the "which sub-records do parsers decode" table that opaque retention depends on. Its idea of a deleted record can drift from the reader's, and a grep for users of the canonical constant misses it.
- **Suggested Fix**: import `FLAG_DELETED` from `super::reader` in both places.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
