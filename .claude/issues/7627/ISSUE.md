# #7627: MODS-D4-03: Conformance rule 1 is activation only, yet a pass is credited to every mechanism the corpus row declares, observed or not

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

HEAD: CATALOG is only defined, judge_activation sees no dispositions or mechanism list, and summarise credits the verdict to every id in the corpus row. But preflight.rs report_json fills each disposition via disposition_of(catalog,...), so comparing preflight dispositions with the catalog would be tautological.

### Correction (this overrides the finding text below where they differ)

**Correction to the cause and fix.** The dispositions in `preflight.json` are looked up from the same `mechanisms.toml` (`byroredux/src/preflight.rs`, `report_json` -> `disposition_of(catalog, game, id)`). Comparing `mechanisms[].disposition` with the catalog's per-game value can therefore never differ, and would not catch a "wrong disposition". What is actually missing is a check that every mechanism the corpus row declares was observed in the mod's files (or is explicitly marked as not file-observable), plus any independent check of engine behaviour against the predicted disposition. Until then a `pass` should not be credited to unobserved mechanisms.

The runner docstring and PRD LMC-DX-003 both state that rule 1 is measured as activation; the docstring's reason ("until the preflight exists") is out of date.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:23-30` (docstring), `:86` (`CATALOG`), `:236-258` (`judge_activation`), `:512-541` (`summarise`)
- **Status**: NEW
- **Description**: §7.3 rule 1 is "activates **with every mechanism reported at the disposition the catalog predicts**". The runner checks only that plugins load. `CATALOG` is defined and never read. `preflight.json` already carries each observed mechanism with its disposition, but it is never compared with the catalog or with the corpus row's `mechanisms`. `summarise` then adds the mod's verdict to every declared mechanism id, including ones no file of the mod exercised. The rule is still recorded as `pass`, not `n/a`, so it counts towards a mod pass, contrary to the docstring's own "only passes count ... never runs ahead of what was checked". The docstring still says the disposition check waits for a preflight that now exists (the PRD's LMC-DX-003 text also still defines rule 1 as activation).
- **Evidence**: `grep -n CATALOG scripts/lmc-conformance.py` gives one line (the definition). `judge_activation` takes only report text, exit status, plugin names and root label.
- **Impact**: a mod can reach `pass`, and turn a mechanism row green, with a wrong disposition or with the mechanism absent from its files.
- **Suggested Fix**: compare each `mechanisms[].disposition` with the catalog's per-game value and require every declared mechanism to be observed (or listed as not file-observable); until then record rule 1 as partial so no mod verdict is `pass`.
- **Mechanism**: all. **Game**: FNV, Skyrim SE
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
