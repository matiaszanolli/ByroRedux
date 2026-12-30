# #8170: INC-002: audit-sync skips renamed Codex skill wrappers

Labels: documentation, low, tech-debt, doc-rot

From `docs/audits/AUDIT_INCREMENTAL_2026-12-30.md` (INC-002, Tech-debt 4). The finding comes from local changes against 56c56ebbb. Reproduce with the working-tree changes described below.

**Location**  
`.claude/commands/audit-sync/SKILL.md:46`

**Changed in**  
`.agents/skills/source-command-audit-sync-skill/SKILL.md` and the other 38 wrapper renames (working tree)

**Description**  
The meta group's instruction still selects .agents/skills/source-command-* after the renames.

**Evidence**  
The old pattern now selects only prd, session-close and trace-flow. It misses 38 audit wrappers and fix-issue. The broader group description in groups.txt still assigns the whole skills directory to meta.

**Impact**  
An auditor following the explicit pattern can miss future drift between Codex descriptions and canonical commands.

**Related**  
The historical scripting description mismatch in AUDIT_TECH_DEBT_2026-10-15.md concerns a separate change.

**Suggested Fix**  
Enumerate `.agents/skills/*/SKILL.md` and follow each wrapper’s canonical reference.

## Completeness Checks

- [ ] **SIBLING** Check the audit-sync group instructions and helpers for other references to the former prefix.
- [ ] **TESTS** Verify discovery covers the 38 audit wrappers, fix-issue and the three remaining prefixed wrappers.
