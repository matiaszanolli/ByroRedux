# #7992: TD4-2026-12-09-02: `audit-concurrency` records the lock-order lane as clean from a 2026-11-23 measurement; CI shows it red since #7837, and the counts have moved

Labels: low, concurrency, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW (the sentence carries a date, and the skill's own First step would catch the red; it has not yet misled a run)
- **Dimension**: 4 Audit-finding rot
- **Location**: `.claude/commands/audit-concurrency/SKILL.md:249` ("Measured 2026-11-23 at 901d899e7 ... `-p byroredux-scripting --lib` is green (1492 passed, 11 ignored) and `-p byroredux --bin byroredux` is green (4136 passed, 132 ignored), so the lane is clean on both. The last red states were ...")
- **Status**: NEW for the skill text. The red test itself is not in this finding: CI run 48397546657 (`ci_failed.log`) fails
  `inventory::tests::a_non_playable_item_is_not_listed_and_stays_on_its_source` on an `Inventory` -> `EquipmentSlots` -> `Inventory` cycle
  (`crates/core/src/ecs/lock_tracker.rs:516`); the test came in with 86e8a2f8b (Fix #7837, closed, merged before the re-sync base 4d8be3be9). No open or closed issue
  names that cycle (searched "lock order Inventory EquipmentSlots", "detector"); #7468 is the earlier `worn_form` direction of the same pair. Whoever owns the CI red should file it; Dim 9/CI owns it, not this dimension.
- **Age**: sentence 2026-11-23; the cycle landed with 86e8a2f8b, 2026-12-09
- **Effort**: trivial (a measured sentence), once the cycle itself is fixed
- **Description**: The skill's "last red states" list ends at #7063 and #7093 and concludes "the lane is clean on both". Two parts of that no longer hold:
  1. The detector step is red at the audit's own commit lineage (a new third `Inventory` / `EquipmentSlots` direction), so "clean" is wrong for the current tree.
  2. The figures are off: CI's plain run of `byroredux` has **4755 passed, 191 ignored** against the skill's 4136 / 132 (+15% passed, +45% ignored); the scripting lib has 1635 / 11 against 1492 / 11 (+10%).
- **Evidence**: `/tmp/audit/tech-debt/ci_failed.log` (`test result: FAILED. 4754 passed; 1 failed; 191 ignored` for the detector run; the plain run 4755 / 191); skill line 249.
- **Impact**: An auditor who trusts "clean on both" treats a detector failure as noise or as their own change; the 2026-11-14 to 2026-11-23 red lane (98aa53db9 to 4c1d54cc0) is the case the skill's own text says to take seriously.
- **Related**: TD9-2026-12-09-02 (the test itself), #7468 (CLOSED, same lock pair, other direction), #7837 (CLOSED, source of the test)
- **Suggested Fix**: Drop the green figures (the skill already says "re-run the First step") or re-measure them once the cycle is fixed, and add the new `Inventory` / `EquipmentSlots` cycle to the "last red states" list with its issue number.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
