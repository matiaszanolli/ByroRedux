# #7630: MODS-D4-06: The fold oracle decides which record types to check from the engine's own dump, so a dropped record type passes

Labels: medium, legacy-compat, bug, game:fo3, game:fnv, game:skyrim, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD lmc-fold-oracle.py sets walked = set(engine_types.values()); any winner tag outside it goes to 'unwalked' for forms and provenance, which only prints a line; no expected-type pin or zero-check floor, and the gate script adds none.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-fold-oracle.py:261`, `:272-278`, `:289-293`, `:326-327`, `:348`
- **Status**: NEW
- **Description**: `walked = set(engine_types.values())`. Any record type absent from `record_types.txt` is classed "the parser does not walk (not checked)", for both the missing-form check and the provenance-winner check. If the fold stops keeping a whole type (the failure the gate exists to catch), the type moves to the unchecked list and the run ends `fold conformance: ok`. No expected-type list or floor exists. Only the references, navmeshes and surviving-tombstone checks are independent of this set.
- **Evidence**: two synthetic plugins (WEAP override and WEAP delete) with a stand-in binary that keeps no WEAP and names the loser as winner: output `provenance winners checked: 0; not checked in groups the parser skips: WEAP 1` ... `fold conformance: ok`, exit 0.
- **Impact**: a regression that loses a record category from the merged index (every mod override of it) goes through `lmc-fold-conformance.sh` as PASS; only an informational line changes.
- **Suggested Fix**: pin the unchecked types per game (fail when a type outside the pin is unchecked) and fail when forms or winners checked is zero while the oracle asked questions.
- **Mechanism**: R1/R2 fold. **Game**: FO3, FNV, Skyrim SE, FO4
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
