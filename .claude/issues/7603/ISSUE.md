# #7603: MODS-D2-06: Items that will not load are counted as D1 "works"

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

preflight.rs:294-314 classifies disabled/not-in-profile plugins and unpaired archives before testing load state, and :496-499 adds every tally to coverage; replica matcher gives archiveinvalidationinvalidated!.bsa = A2 D1 (A4 has no paths); archive_pairing.rs Skyrim pairs only rest.is_empty().

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:294-314,496-499`
- **Mechanism**: R1, A2, A4
- **Game**: all
- **Status**: NEW (CONFIRMED)
- **Description**:
  - A plugin that is "disabled by activation" or "not in the profile" is classified R1 first and adds to `coverage["D1"]`.
  - An unpaired archive is classified A2 D1 before the "does not open" note, then `continue`s.
  - `ArchiveInvalidationInvalidated!.bsa` classifies as **A2 D1** (replica run), although A4 and LMC-AST-004 say a redirection archive is skipped as D2 with a note. A4 has no `paths`.
  - On Skyrim, only `<stem>.bsa` pairs (`archive_pairing.rs`, `GameKind::Skyrim => rest.is_empty()`). A mod's `<stem> - Textures.bsa` does not open, yet it counts A2 D1. The catalog records that pairing as unverified.
- **Impact**: The `coverage:` line overstates what works. The conformance tally and JSON `mechanisms.count` carry the same numbers.
- **Suggested Fix**: Count non-loading items in a separate "not loaded" bucket and give A4 a pattern for the redirection archive.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
