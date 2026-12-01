# #7629: MODS-D4-05: Rate arithmetic can show 100% from one mod: denominator is mods run, and dotted mechanism ids form separate one-mod rows

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD summarise keys rows on the literal mechanism string and print_summary divides by run-minus-blocked; running it on the real corpus with one passing mod gave '1/1' and green S4.covered and N1.facilities while bare S4 (4 mods) and N1 (2) stay open, although C12 treats the bare id as matching components.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:512-541`, `:556-562`; `scripts/check-lmc-catalog.py:130-134` (C12)
- **Status**: NEW
- **Description**: (a) PRD §8 defines corpus pass rate as passing mods ÷ **corpus mods**. The runner prints `activated a/scored, passed p/scored` with `scored = run - blocked`, so uninstalled mods leave the denominator and `--mod` selects it. (b) C12 says a bare `N1` on a corpus row matches the components `N1.facilities`/`N1.binary`, but `summarise` keys rows on the literal string. A row only the verified mod spells with the suffix goes `pass` although other corpus mods exercise it through the bare id, breaking §7.3 "D1 for a game only when **every** corpus mod exercising it passes".
- **Evidence**: `summarise` over the real Skyrim corpus with only sky-interesting-npcs marked passing: line `skyrim: ran 1 of 36 listed, 0 blocked; activated 1/1, passed 1/1`; green rows `A7.xwma.music, A9, S4.covered, N1.facilities, U6`, while `S4` (4 mods, 0 measured) and `N1` (2 mods, 0 measured) are `open`. `S4.covered` and `N1.facilities` are therefore false greens.
- **Impact**: the number §8 would publish in ROADMAP can read 100% with 35 of 36 listed mods unmeasured. Nothing is published there today.
- **Suggested Fix**: print passed/listed (blocked shown apart) as the rate and label any `--mod` run partial; expand bare ids to their catalog components before aggregating.
- **Mechanism**: N1.facilities, S4.covered (and every split row). **Game**: Skyrim SE (arithmetic: all)
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
