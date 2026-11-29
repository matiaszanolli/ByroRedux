# #7516: TD4-2026-11-28-05: `audit-speedtree` says the tree-size source question has no tracking issue; #7459 now tracks it

https://github.com/matiaszanolli/ByroRedux/issues/7516
labels: low, speedtree, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-speedtree/SKILL.md:158-162`
- **Age**: text from ecd30d6d9 (2026-10-10); falsified when #7459 was filed (2026-11-28 22:00 UTC, before the 18b998998 sync)
- **Effort**: trivial
- **Description**: A "no tracking issue" statement missed the issue filed with the SpeedTree geometry PRD.
- **Evidence**: Skill: "whether Oblivion should size from BNAM or MODB is an unanswered format question with no tracking issue (#3740 closed 2026-08-31 for its comment half only...)". Measured: #7459 is OPEN, "SpeedTree geometry: settle which size fixes a tree's world height (TREE-GEN-008)". Its body weighs the definition size, `BNAM`, `OBND` and `MODB`, and reports that Oblivion `MODB` equals a function of `BNAM` in 132 of 142 records. The same skill already cites the PRD and #7445-#7451 at lines 32-35. The precedence it states (`image_framed_size` first, then OBND, BNAM, MODB, default) matches `crates/spt/src/import/mod.rs:307-352`.
- **Impact**: An auditor with new evidence would file a duplicate instead of adding to #7459.
- **Suggested Fix**: Point the sentence at #7459. Keep "a finding needs a source".

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
