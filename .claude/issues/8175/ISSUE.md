# #8175: PAR-D4-2026-12-30-02: The texture-floor test samples a different corpus on each run

**Labels** bug, game:fnv, game:skyrim, import-pipeline, low, test-gap

**Source report** `docs/audits/AUDIT_PARSERS_2026-12-30.md` at `61b973bb2`

**Severity** LOW

**Dimension** Corpus Gates

## Location

`crates/bsa/src/archive/tests.rs:1561-1583`, `crates/bsa/src/archive/mod.rs:54,111-113`

## Trigger Input

An installed New Vegas or Skyrim SE texture archive with more than 2,000 DDS entries.

## Description

The test takes the first 2,000 paths in hash-map iteration order. It only asserts that at least one selected file could be sliced.

## Evidence

Two strict runs against the same archives and binaries produced 525 and 539 sliced New Vegas DDS files, and 1,200 and 1,202 on Skyrim SE. The floor byte checks passed in both samples.

## Impact

A coverage regression limited to specific files can appear only intermittently. Different totals make it harder to compare audit runs.

## Related

TXS-SRC-002 and #6631.

## Suggested Fix

Use a reproducible sample with stable coverage of raw and compressed records and relevant formats. Report or pin the selected and sliced counts for each installed fixture.

## Completeness Checks

- [ ] **SIBLING** Review other capped archive samples for dependence on map iteration order.
- [ ] **TESTS** Check identical selections on repeated runs and retain byte comparisons for compressed and raw entries.
