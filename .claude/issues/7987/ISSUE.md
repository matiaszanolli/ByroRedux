# #7987: TD3-2026-12-09-08: `sneak-detection.md` §7 "Today" column names three deleted sight tests as current, in a BUILT doc

Labels: low, gameplay, ai, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/sneak-detection.md:376-382,405-425` (§5 "replaces ... at HEAD", §7 table column "Today (HEAD `00472c4a1`)")
- **Status**: NEW
- **Age**: PRD SHIPPED 2026-11-19; the table is the Phase 0 plan
- **Effort**: trivial
- **Description**: `actor_detects`, `actor_sees_corpse`, `in_sight`, `actor_has_line_of_sight` and `crime.rs:72` exist nowhere
  (`detection::detects`, `detection::sees` and `crime::witnesses` do). The section opens "Built in Phase 2: ... the count still on a sight
  test of its own is zero", then the table reads as the current state.
- **Evidence**: `grep -rn "fn actor_detects\|fn actor_sees_corpse\|fn in_sight" byroredux` is empty.
- **Impact**: The doc cites functions an auditor will not find; the "Today" column reads as a bug list.
- **Suggested Fix**: Retitle the column "At Phase 0 (HEAD `00472c4a1`)" and italicise the retired names, or drop the column.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
