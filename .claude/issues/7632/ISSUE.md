# #7632: MODS-D4-11: The published catalog marks unmeasured mechanisms D1: 30 of the 32 D1 pairs with corpus mods lack a full corpus pass, and 133 more have no corpus mod

Labels: medium, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

Recounted from HEAD TOML: 165 D1 pairs, 133 without a corpus mod, T12 reason 'not attempted'. But PRD 7.3 says D1 'only when every corpus mod exercising it passes', which is vacuously true for a pair with no corpus mod; the literal breach is in the 32 pairs that have corpus mods, of which only A9 and U6 have all of them passing.

### Correction (this overrides the finding text below where they differ)

**Correction to the rule reading.** §7.3 says "A mechanism is D1 for a game only when every corpus mod exercising it passes". For the 133 pairs with no corpus mod that condition is vacuously true, so §7.3's wording does not by itself forbid them (they are still unmeasured, which is the LMC-CLS-003 concern). The literal conflict is in the other 32 D1 pairs, which do have corpus mods: taking Interesting NPCs SE as the only recorded pass, only Skyrim `A9` and `U6` have every exercising mod passing, so 30 are D1 ahead of the rule (counting a bare corpus id as matching its components, per C12).

Counts re-measured at HEAD: 165 D1 pairs, 133 with no corpus mod (Oblivion 25/25, FO3 25/25, FO4 31/31, Starfield 27/27, FNV 13/25, Skyrim 12/32). The catalog header says `disposition` is the CURRENT disposition. T12 is D1 with the reason "not attempted".

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates (published claim)
- **Location**: `assets/legacy_mod_compat/mechanisms.toml` and the generated block in `docs/prd/legacy-mod-compatibility.md` §3.1; rule at §7.3 (line 1517); definition at §3
- **Status**: NEW (Related: #6669)
- **Description**: §3 defines D1 as "a supported engine input. The mod behaves as authored", §3.1 says the column is the **current** disposition, and §7.3 says "a mechanism is D1 for a game only when every corpus mod exercising it passes". Computed from the two TOML files: 165 D1 pairs; 133 have no corpus mod at all (Oblivion 25/25, FO3 25/25, FO4 31/31, Starfield 27/27 because the corpus lists only FNV and Skyrim; FNV 13/25; Skyrim 12/32). Only one corpus mod is `verified` and one scenario exists; no FNV mod is verified, so no FNV D1 can meet the rule. T12 (total conversions) is D1 with the reason "Content loads as content; **not attempted**". The preflight reads this catalog and prints these values for a user's mod. A caveat covers only rows with an open Phase 0 question and the example mod names.
- **Impact**: recognised or design-level support reads as supported (LMC-CLS-003), in the PRD table and in preflight output.
- **Suggested Fix**: either mark unmeasured D1 rows as such (e.g. a `measured` field the generator and preflight print) or reword §7.3/§3 so D1 means "designed to work, unmeasured" until a corpus run exists; move T12 off D1.
- **Mechanism**: all D1 rows, T12 in particular. **Game**: all six
- **Confidence**: high on the counts; medium that the owner reads §7.3 as binding on today's column
- **Disproof tried**: §3.1's "mod names are examples, not a compatibility claim about those mods" limits claims about mods, not about the mechanism.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
