# #8005: TD8-2026-12-09-05: `OblivionDamageSettings::condition_factor` and `hand_to_hand` have no production caller

Labels: low, character, combat, game:oblivion, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (CHARAL formulas built ahead of a consumer)
- **Location**: `crates/core/src/combat.rs:153` (`condition_factor`), `:173` (`hand_to_hand`)
- **Status**: NEW (the closed #6762 set `condition_factor`'s doc; no issue covers the missing consumer)
- **Age**: `12189f685` (Fix #7199, 2026-11-22) made the settings load-order driven; the methods are older
- **Effort**: small (delete) or medium (wire a melee consumer)
- **Description**: The only production consumer of `OblivionDamageSettings` is the bow (`crates/core/src/character/bow.rs:233,237`:
  `weapon_multiplier` and `fatigue_factor`). `condition_factor` (documented as "the caller multiplies ... by `condition_factor`",
  #6762) and `hand_to_hand` are called only from this file's own tests. So the Oblivion melee and unarmed damage path the docs
  describe has no caller; nothing in `byroredux/src` calls `weapon_multiplier` at all.
- **Evidence**: `grep -rnw "condition_factor\|hand_to_hand" crates byroredux --include='*.rs'`: combat.rs definitions and tests,
  plus unrelated `hand_to_hand` skill-name parameters in `armor_rating.rs` and `byroredux/src/combat.rs` tests.
- **Impact**: Doc and tests give the impression the melee formula is live. If melee damage in Oblivion should use these, that is a
  correctness gap for `/audit-gameplay` or `/audit-character`; if it is a deliberate later phase, it is the skill's "note, do not
  delete" class.
- **Related**: #6762, #7199.
- **Suggested Fix**: Confirm with the owner whether Oblivion melee is planned; if so file the wiring against the combat PRD and
  keep these; if not, delete both with their tests.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
