# #7650: MODS-D4-13: The feature matrix says lmc-conformance.py measures the fold against a raw-record oracle

Labels: low, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD docs/feature-matrix.md:363 names scripts/lmc-conformance.py as measuring the fold; that script compares no records and never references lmc-fold-oracle.py, which lmc-fold-conformance.sh calls.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates (published claim)
- **Location**: `docs/feature-matrix.md:363`
- **Status**: NEW
- **Description**: the "Fold conformance" ✓ row names `scripts/lmc-conformance.py` and `lmc-fold-conformance.sh`. The former is the corpus runner: it compares no records and never calls `lmc-fold-oracle.py`. The oracle is `scripts/lmc-fold-oracle.py`. The ✓ also inherits the D4-06 limit.
- **Suggested Fix**: name `scripts/lmc-fold-oracle.py`.
- **Mechanism**: fold. **Game**: FO3, FNV, Skyrim SE, FO4
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
