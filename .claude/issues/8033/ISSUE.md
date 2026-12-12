# #8033: INC-06: the SpeedTree review module was rewritten, not consolidated

Labels: high, speedtree, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-06.

- **Severity**: HIGH
- **Dimension**: speedtree
- **Location**: `crates/spt/src/review.rs`, `crates/spt/examples/spt_review.rs:37`
- **Status**: NEW (#7973 is still open)
- **Changed in**: b2b327d2b
- **Description**: the commit deleted `Ledger`, `Manifest`, `Original`, `Status`, `Tally`, `Verdict` and `mod tests;`. The surviving hashes compute something new: `fingerprint` no longer hashes `cnam`, `obnd`, `bnam` or `modb`, length prefixes and None/Some tags are gone, and `usize::to_le_bytes` ties the result to pointer width.
- **Evidence**: `E0432` in `spt_review`; 12 tests in `review/tests.rs` are orphaned. `original-manifest.tsv` holds fingerprints and `held-out-scores.tsv` a generator version made by the old code.
- **Impact**: `cargo test --workspace` and CI's recon check fail; the held-out review tool is gone; an edited tree can fingerprint as the original.
- **Suggested Fix**: restore `review.rs` from `b2b327d2b^`; `Fnv1a` can delegate to `core::hash::fnv1a_64_extend`.

## Notes
- Related: #7973.
- A local fix is written and not pushed yet. With it, `cargo test --workspace` passes (14,534 tests, lock-order detector off and on).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
