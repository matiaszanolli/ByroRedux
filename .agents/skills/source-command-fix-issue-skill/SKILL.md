---
name: source-command-fix-issue-skill
description: Implement and verify fixes for ByroRedux GitHub issues. Use when the user supplies an issue number, list, or range to fix.
---

# Fix Issue

Read [the canonical fix-issue command](../../../.claude/commands/fix-issue/SKILL.md) and follow its phases. Treat the supplied number, list, or range as `$ARGUMENTS`. Process issues in order and read each `.claude/issues/<number>/ISSUE.md` if it exists. Fetch only missing issue records.

Use `AGENTS.md` for graph-first code discovery and crate-specific test requirements. Scope the changes to the approved fix and check with the user if the work requires a significant scope expansion. Use the user's authorization for commits and GitHub closures.
