# #8173: PAR-D4-2026-12-30-03: The Fallout 4 BA2 gate fails after a clean full extraction

**Labels** bug, game:fo4, import-pipeline, medium, test-gap

**Source report** `docs/audits/AUDIT_PARSERS_2026-12-30.md` at `61b973bb2`

**Severity** MEDIUM

**Dimension** Corpus Gates

## Location

`crates/bsa/tests/ba2_real.rs:747-794`, `fo4_ba2_vanilla_corpus_full_extract_zero_errors`

## Trigger Input

A Fallout 4 data directory whose installed base-game, DLC and Creation Club archives differ from the historical corpus counts.

## Description

The test selects every `Fallout4 `, `DLC` and `CC` BA2, extracts each entry, then demands exactly 117 archives and 547,808 entries. The count assertions run before the all-entries-extracted assertion.

## Evidence

A strict release run opened 121 archives and extracted all 548,138 entries with zero errors. It failed at the archive-count equality after 568.99 seconds. The directory contains 21 selected base-named archives, 32 DLC-named archives and 68 CC-named archives.

## Impact

A healthy installed corpus now produces a standing red result in the strict archive lane on this machine. Catalog changes and extraction regressions can both fail the same run.

## Related

#5903, which introduced the pins, and #6482, which corrected the corresponding Fallout 76 gate.

## Suggested Fix

Choose and document which Fallout 4 corpus the gate promises. Check every extraction and use a named reference manifest or documented coverage floors for installations with variable DLC or Creation Club content. Report drift separately.

## Completeness Checks

- [ ] **SIBLING** Compare the Fallout 76 census policy and document the supported Fallout 4 fixture.
- [ ] **TESTS** Verify clean extraction with the supported corpus and ensure missing required content or extraction errors still fail.
