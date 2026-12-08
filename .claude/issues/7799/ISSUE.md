# #7799 — INC-08: No SpeedTree audit dimension covers the generator

Labels: low, tech-debt, speedtree, bug

- **Severity**: LOW
- **Dimension**: tech-debt (audit tooling)
- **Location**: `.claude/commands/audit-speedtree/SKILL.md`
- **Source**: `docs/audits/AUDIT_INCREMENTAL_2026-12-07.md`; re-checked against `main` at eb99ff9c6

## Description

None of the six dimensions has `crates/spt/src/generate/` on its `Paths:` line. A delta audit runs only the dimensions whose paths intersect the diff, so a change to the tree generator selects none of them.

## Impact

Generator changes can pass a delta audit unexamined.

## Suggested fix

Add a generator dimension with `Paths: crates/spt/src/generate/`, using the skill's scope-section generator rules as its checklist.
