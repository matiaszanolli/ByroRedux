# #7646: MODS-D4-08: lmc-fold-conformance.sh can print PASS after silently leaving out games and DLC

Labels: low, legacy-compat, bug, game:fo3, game:fnv, game:skyrim, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD lmc-fold-conformance.sh does a bare continue for a missing base master, filters absent DLC/.ccc names silently, exits 77 only when orders.txt is empty and prints a plain PASS; the oracle has no zero-check floor.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates
- **Location**: `docs/smoke-tests/lmc-fold-conformance.sh:68-77`, `:116-122`
- **Status**: NEW
- **Description**: a game whose base master is absent hits a bare `continue` with no message; absent DLC/CC plugins are filtered out of the list with no message. Exit 77 happens only when no game is left. With one game installed the gate ends `smoke[lmc-fold-conformance]: PASS`; with only a base master installed the order has no override to compare, and the oracle has no zero-check floor. The header documents the game skip, but the output never says which of the four games ran (only the per-run oracle headers) and never says a DLC was dropped. `check-playable-smoke-contracts.sh` pins only the all-data-absent case.
- **Suggested Fix**: print a SKIP line per absent game and missing official plugin, end with "PASS (n of 4 games)", and treat a one-plugin order as skipped.
- **Mechanism**: fold. **Game**: FO3, FNV, Skyrim SE, FO4
- **Confidence**: high (by reading; the gate was not run, it builds with cargo)

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
