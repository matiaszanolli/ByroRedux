# Incremental audit — 2026-12-30

**HEAD**: 56c56ebbb · **Baseline**: AUDIT_INCREMENTAL_2026-12-12.md (c17604a3e) · **Audited**: working tree, tech-debt dimensions 3 and 4 · **Unchanged since baseline (skimmed)**: outside scope

## Change summary

Two documentation findings. The tracked diff against HEAD contains 39 deleted Codex skill wrappers and three edited PRDs. I paired the deletions with 39 untracked replacements to review the actual renames. Each pair matches byte for byte after substituting the frontmatter name. The new paths must be staged along with the deletions. Untracked issue snapshots fall outside the working-tree diff.

## Routing map

The router assigned all 42 tracked paths to tech-debt at LOW risk.

| Paths | Checks |
|---|---|
| .agents/skills/source-command-audit-* → audit-* (35 commands and three helpers), source-command-fix-issue-skill → fix-issue | Dimension 4, command discovery, canonical references and sync coverage |
| docs/prd/ammo-case-recovery.md | Dimension 3, tracking and revision history |
| docs/prd/enemy-health-hud.md | Dimension 3, activation, tracking and revision history |
| docs/prd/item-wear-field-repair.md | Dimension 3, approval history, requirements, implementation and tracking |

All 13 parent and phase titles (#8156–#8168) match their tracking lines. #8147 and #8148 are closed, #8149 remains open. The new wear and ammunition phase issues overlap work in 202f47e7b and efefaf67e. Reconcile their exits against the existing implementations before scheduling work.

## Findings

### INC-001 — Item wear revision 5 silently changes the approved repair rules

- **Severity**: LOW
- **Dimension**: Tech-debt 3
- **Location**: `docs/prd/item-wear-field-repair.md:77-82`, lines 140–145 and 163–164
- **Changed in**: `docs/prd/item-wear-field-repair.md` (working tree)
- **Status**: NEW
- **Description**: Revision 5 describes a tracking edit. The diff also rewrites the approved revision 4 entry, reopens verified wear amounts and replaces the skill-based repair formula with donor condition minus a loss. Q3 now calls the choice a recommendation immediately above its decision.
- **Evidence**: Compare HEAD revision 4 with the working copy. The implementation reads fDamageToWeaponValue in `byroredux/src/item_condition.rs:93-98` and checks the repair family and uses the repair settings in field_repair at lines 249–315. The log rules in `docs/prd/README.md:275-278` require recording requirement changes and reopening review for changed promises.
- **Impact**: A maintainer following the edited specification could replace the shipped calculation while believing the owner approved that change.
- **Related**: #8147, #8157, #8160. The survey issue covers verification work. It does not cover corruption of the approval history.
- **Suggested Fix**: Preserve the original revision 4 record and restore its requirements for a tracking-only update. If the rule changes are intentional, document them explicitly in a new revision for review.

### INC-002 — The audit-sync path skips every renamed audit wrapper

- **Severity**: LOW
- **Dimension**: Tech-debt 4
- **Location**: `.claude/commands/audit-sync/SKILL.md:46`
- **Changed in**: `.agents/skills/source-command-audit-sync-skill/SKILL.md` and the other 38 wrapper renames (working tree)
- **Status**: NEW
- **Description**: The meta group's instruction still selects .agents/skills/source-command-* after the renames.
- **Evidence**: The old pattern now selects only prd, session-close and trace-flow. It misses 38 audit wrappers and fix-issue. The broader group description in groups.txt still assigns the whole skills directory to meta.
- **Impact**: An auditor following the explicit pattern can miss future drift between Codex descriptions and canonical commands.
- **Related**: The historical scripting description mismatch in AUDIT_TECH_DEBT_2026-10-15.md concerns a separate change.
- **Suggested Fix**: Enumerate .agents/skills/*/SKILL.md and follow each wrapper's canonical reference.

## Missing tests and checks

- A discovery check should compare the canonical command directories with the wrappers covered by audit-sync. The manual comparison covered all 39 renamed files.
- The PRD checker passed 55 PRDs with 55 warnings and zero errors. Its date and sequence checks allow an existing approval row to be rewritten. A diff check for modified historical approval rows would catch INC-001.
- Git diff whitespace checks passed. The shared audit validator failed on 10 suspect symbol names and flagged stale material/merge.rs references in unchanged canonical skills. Those predate these renames and fall outside this delta. The optional issue-state sweep was disabled. Deduplication used the open issue list, targeted closed-title searches and prior audit reports.
- No runtime or shader files changed. No engine tests were required for this delta.
